//! Roundabouts: a junction upgraded to a one-way ring inside its own box.
//!
//! # Representation
//!
//! A roundabout is a setting of a junction node (`JunctionState::ring`,
//! set with `Command::SetRoundabout`), not road pieces: the road graph,
//! the zoning lattices along the roads and the save body stay as they are.
//! The arms are shortened to the ring (their stop lines become give-way
//! lines just outside it) and the junction's movements become ring paths:
//! an entry curve from the give-way line onto one of the ring's lanes, an
//! arc of that lane in the direction of circulation and an exit curve onto
//! the out-lane of the arm it leaves by ([`RingPath`]). The land the ring
//! needs beyond the old junction is a disc round the node
//! ([`RingDims::reserve_r`]): zone cells under it are blocked as under a
//! road, buildings on it are taken down when the ring is built.
//!
//! Traffic drives on the right, so the ring runs with the island on the
//! driver's left: in sim axes (the right of `d` is `(-d.y, d.x)`) the
//! angle round the centre *decreases* along the circulation.
//!
//! # Rules of the ring (see `drive`)
//!
//! * Entering traffic gives way to every car whose path will pass the
//!   entry's merge point (on the ring, or entering upstream): it goes only
//!   when that car reaches the point at least `RING_SAFETY_S` after the
//!   entering car's rear has cleared it, judged from both cars' speed and
//!   distance (and acceleration from a stand).
//! * A car enters only when its exit has room for it and everyone in the
//!   ring heading there (as at any junction) and the ring just beyond its
//!   merge point is not standing: a full ring cannot lock itself up.
//! * Cars on the ring follow whatever is ahead on their own path: a car in
//!   their lane, or a car crossing it. On a two-lane ring a car leaving
//!   from the inner lane across the outer one waits for a gap there (it
//!   never cuts across a car beside it); lanes are chosen by exit.
//! * Speed on the ring follows its radius (`RING_LATERAL_ACCEL`).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::curve::{ArcTable, Curve};
use crate::junction::{Arm, Movement, Turn};
use crate::roads::{NodeId, RoadKind, RoadNetwork, SegmentId};
use crate::zoning::CellRef;
use crate::{BuildingId, World, balance, geom};

mod fit;
mod geometry;
mod rules;
mod size;
pub(crate) use fit::*;
pub use geometry::*;
pub(crate) use rules::*;
pub use size::*;

// ------------------------------------------------------------- geometry ----

/// Derived geometry and tables of a roundabout (rebuilt with the junction,
/// not saved).
#[derive(Debug, Clone)]
pub struct Ring {
    pub size: RoundaboutSize,
    pub center: [f32; 2],
    pub dims: RingDims,
    /// In the junction's arm order.
    pub arms: Vec<RingArm>,
    /// Per movement: its conflict points.
    pub(crate) points: Vec<Vec<ConflictPoint>>,
    /// `passes[(mx * MAX_POINTS + c) * n + my]`: metres along movement
    /// `my` where its path passes conflict point `c` of `mx` (infinite if
    /// it never does).
    pub(crate) passes: Vec<f32>,
    /// `arm_clear[mx * n + my]` for movements from neighbouring lanes of one
    /// arm whose entries cross or squeeze: how far along `mx` a car must be
    /// before a car may enter on `my` (0: never in its way).
    pub(crate) arm_clear: Vec<f32>,
    /// Movements.
    pub(crate) n: usize,
    /// What the geometry was built from (reused while unchanged).
    sig: Vec<(SegmentId, Curve, RoadKind)>,
    /// The movements built with it (reused with it).
    movements: Vec<Movement>,
}

impl PartialEq for Ring {
    fn eq(&self, o: &Self) -> bool {
        self.size == o.size && self.center == o.center && self.arms == o.arms
    }
}

pub(crate) const MAX_POINTS: usize = 3;

impl Ring {
    /// How far along `mx` a car must be before one may enter on `my` from
    /// a neighbouring lane of the same arm (0: never in its way).
    pub(crate) fn arm_clear(&self, mx: usize, my: usize) -> f32 {
        if mx >= self.n || my >= self.n {
            return 0.0;
        }
        self.arm_clear.get(mx * self.n + my).copied().unwrap_or(0.0)
    }

    /// [`Ring::arm_clear`] (diagnostics).
    pub fn debug_arm_clear(&self, mx: usize, my: usize) -> f32 {
        self.arm_clear(mx, my)
    }

    pub(crate) fn passes(&self, mx: usize, c: usize, my: usize) -> f32 {
        if mx >= self.n || my >= self.n {
            return f32::INFINITY;
        }
        self.passes
            .get((mx * MAX_POINTS + c) * self.n + my)
            .copied()
            .unwrap_or(f32::INFINITY)
    }
}

/// The size of the roundabout at node `n`, if it is one.
pub fn roundabout(world: &World, n: NodeId) -> Option<RoundaboutSize> {
    world.traffic.junction_states.get(n).and_then(|j| j.ring)
}

/// Ring geometry of the roundabout at node `n` (renderers, the interface).
pub fn ring(world: &World, n: NodeId) -> Option<&Ring> {
    world
        .traffic
        .junction_states
        .get(n)
        .and_then(|j| j.ring_geom.0.as_deref())
}

/// Which sizes fit at node `n` (in size order), with the reason for each
/// that does not.
pub fn sizes(world: &World, n: NodeId) -> Vec<(RoundaboutSize, Result<(), RingProblem>)> {
    RoundaboutSize::ALL
        .iter()
        .map(|&s| (s, fit(&world.roads, &world.traffic.junction_states, n, s).map(|_| ())))
        .collect()
}

/// The size a roundabout of `size` at node `n` keeps after a road edit
/// (`roads` as they are now, `states` the junctions as they were): its own
/// if it still fits, else the largest smaller size that does, else none (an
/// ordinary junction again).
pub(crate) fn size_after(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, crate::junction::JunctionState>,
    n: NodeId,
    size: RoundaboutSize,
) -> Option<RoundaboutSize> {
    if !roads.nodes.contains_key(n) {
        return None;
    }
    RoundaboutSize::ALL
        .iter()
        .rev()
        .copied()
        .filter(|&s| s <= size)
        .find(|&s| fit(roads, states, n, s).is_ok())
}

/// The ring of `size` at node `n` as it would be built, for the tool's
/// preview: geometry, or why it does not fit.
pub fn plan_ring(world: &World, n: NodeId, size: RoundaboutSize) -> Result<Ring, RingProblem> {
    let ring_arms = fit(&world.roads, &world.traffic.junction_states, n, size)?;
    let (mut arms, _) = crate::junction::build_geometry(&world.roads, n);
    let (ring, _) = build(&world.roads, n, size, ring_arms, &mut arms, None, false);
    Ok(Arc::unwrap_or_clone(ring))
}

/// Make node `n` a roundabout of `size` (or an ordinary junction again):
/// the junction is rebuilt with the roads (`versions.roads`), its land
/// taken or given back to zoning.
pub(crate) fn set(world: &mut World, n: NodeId, size: Option<RoundaboutSize>) {
    let Some(pos) = world.roads.nodes.get(n).map(|x| x.pos) else {
        return;
    };
    let before = world.traffic.junction_states.get(n).and_then(|j| j.ring);
    if let Some(j) = world.traffic.junction_states.get_mut(n) {
        j.ring = size;
        j.ring_geom = crate::junction::RingCache::default();
    }
    // Its roads are the same, but it must be built again (with or without
    // the ring): the incremental sync keys on roads alone.
    world.cache.junction_inputs.remove(n);
    if let Some(d) = &mut world.cache.junction_dirty {
        d.push(n);
    }
    world.versions.roads += 1;
    world.traffic.control_version += 1;
    // Rebuild the junctions now (zoning and the drawn roads follow them).
    crate::traffic::sync_junctions(world);
    let r = [before, size]
        .iter()
        .flatten()
        .map(|s| s.dims().reserve_r())
        .fold(0.0f32, f32::max);
    let boxes = [([pos[0] - r, pos[1] - r], [pos[0] + r, pos[1] + r])];
    world.cache.ring_changes.push((n, boxes[0]));
    let doomed = crate::blocks::refresh_boxes(world, &boxes);
    crate::growth::remove_buildings(world, &doomed);
    // Cars on an arm that now stand past the ring's give-way line (the ring
    // reaches further out than the junction did) go back to the line, one
    // behind another (lane by lane, front first).
    let arms: Vec<SegmentId> = world.roads.nodes[n].segments.clone();
    let mut on_arms: Vec<(SegmentId, bool, u8, f32, crate::VehicleId)> = world
        .vehicles
        .iter()
        .filter_map(|(id, v)| {
            let s = v.segment?;
            let seg = world.roads.segments.get(s)?;
            // (A turn pocket's cars join the inner lane: a ring has none.)
            (v.junction.is_none() && arms.contains(&s) && (if v.forward { seg.b } else { seg.a }) == n).then_some((
                s,
                v.forward,
                v.lane.min(seg.lane_count().saturating_sub(1)),
                v.progress,
                id,
            ))
        })
        .collect();
    on_arms.sort_by(|x, y| {
        (x.0, x.1, x.2)
            .cmp(&(y.0, y.1, y.2))
            .then(y.3.total_cmp(&x.3))
            .then(x.4.cmp(&y.4))
    });
    let mut lane: Option<(SegmentId, bool, u8)> = None;
    let mut room = 0.0f32;
    let mut back = Vec::new();
    for (s, fwd, l, progress, id) in on_arms {
        // `room`: where the next car's front may be at most.
        if lane != Some((s, fwd, l)) {
            lane = Some((s, fwd, l));
            room = crate::drive::drivable_range(world, s, fwd).map_or(f32::INFINITY, |r| r.1 - balance::STOP_LINE_M);
        }
        let lo = crate::drive::drivable_range(world, s, fwd).map_or(0.0, |r| r.0);
        let half = crate::drive::vehicle_body(world, id).half_len;
        if progress + half > room && room - half < lo + balance::MIN_GAP_M {
            // No room left on the arm: back along its way.
            back.push((s, id));
            continue;
        }
        let to = progress.min(room - half).max(0.0);
        if world.vehicles[id].lane != l {
            let v = &mut world.vehicles[id];
            v.lane = l;
            v.lane_shift = 1.0;
        }
        if to < progress {
            let v = &mut world.vehicles[id];
            v.progress = to;
            v.speed = 0.0;
            crate::traffic::set_pose(&world.roads, v);
        }
        room = to - half - (balance::MIN_GAP_M - balance::CAR_BODY_M[0]);
    }
    for (s, id) in back {
        if !move_back(world, n, s, id) {
            // Nowhere at all (a lone arm): off the road, as when a road goes.
            let mut ended = Vec::new();
            crate::traffic::remove_vehicle(world, id, crate::traffic::TripEnd::Vanished, &mut ended);
            crate::day::end_trips(world, ended);
        }
    }
    clear_out_lanes(world, n, &arms);
}

/// A car on arm `s` of ring `n` with no room left there: to the nearest
/// free place on a road leading into the arm's far end (the last place of
/// its kerb lane's queue), with the arm put back at the head of its route.
/// False when there is none.
fn move_back(world: &mut World, n: NodeId, s: SegmentId, id: crate::VehicleId) -> bool {
    let Some(seg) = world.roads.segments.get(s) else {
        return false;
    };
    let far = if seg.a == n { seg.b } else { seg.a };
    let half = crate::drive::vehicle_body(world, id).half_len;
    let mut best: Option<(f32, SegmentId, bool, f32)> = None;
    for &t in &world.roads.nodes[far].segments {
        if t == s {
            continue;
        }
        let tseg = &world.roads.segments[t];
        let fwd = tseg.b == far;
        let Some((lo, hi)) = crate::drive::drivable_range(world, t, fwd) else {
            continue;
        };
        // Behind the last car of its kerb lane, or changing lanes there (a
        // car halfway into or out of the kerb lane holds it too).
        // (Where the last car's rear bumper is.)
        let rear = world
            .vehicles
            .values()
            .filter(|v| {
                v.junction.is_none()
                    && v.segment == Some(t)
                    && v.forward == fwd
                    && (v.lane == 0 || (v.lane == 1 && v.lane_shift != 0.0))
            })
            .map(|v| v.progress - v.class.dims()[0] * 0.5)
            .fold(f32::INFINITY, f32::min);
        let at = if rear.is_finite() {
            rear - balance::BUMPER_GAP_M - half
        } else {
            hi - half - balance::STOP_LINE_M
        };
        let spare = at - lo - half;
        if spare >= 0.0 && best.is_none_or(|b| spare > b.0) {
            best = Some((spare, t, fwd, at));
        }
    }
    let Some((_, t, fwd, at)) = best else {
        return false;
    };
    let v = &mut world.vehicles[id];
    v.segment = Some(t);
    v.forward = fwd;
    v.lane = 0;
    v.lane_shift = 0.0;
    v.progress = at;
    v.speed = 0.0;
    v.junction = None;
    v.route.insert(0, s);
    crate::traffic::set_pose(&world.roads, v);
    true
}

/// Cars on the ring's arms driving away from it that are now inside its
/// land (short of the new box edge): to the box edge, one behind another.
fn clear_out_lanes(world: &mut World, n: NodeId, arms: &[SegmentId]) {
    for &s in arms {
        let Some(seg) = world.roads.segments.get(s) else {
            continue;
        };
        let fwd = seg.a == n;
        let Some((lo, _)) = crate::drive::drivable_range(world, s, fwd) else {
            continue;
        };
        for l in 0..seg.lane_count() {
            let mut cars: Vec<(f32, crate::VehicleId, f32)> = world
                .vehicles
                .iter()
                .filter(|(_, v)| v.junction.is_none() && v.segment == Some(s) && v.forward == fwd && v.lane == l)
                .map(|(id, v)| (v.progress, id, v.class.dims()[0] * 0.5))
                .collect();
            cars.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            // (The rear bumper of the car ahead.)
            let mut ahead = f32::INFINITY;
            for (p, id, half) in cars {
                let want = p.max(lo).min(ahead - balance::BUMPER_GAP_M - half);
                if want > p + 1e-3 {
                    let v = &mut world.vehicles[id];
                    v.progress = want;
                    v.speed = 0.0;
                    crate::traffic::set_pose(&world.roads, v);
                }
                ahead = want.max(p.min(want)) - half;
            }
        }
    }
}

// -------------------------------------------------------------- driving ----

/// After loading a save: the roundabouts of the extension block, their
/// junctions rebuilt (counters, setting and the cars on the ring kept).
pub(crate) fn restore(world: &mut World, rings: &[(NodeId, RoundaboutSize)]) {
    let mut any = false;
    for &(n, size) in rings {
        if let Some(j) = world.traffic.junction_states.get_mut(n) {
            j.ring = Some(size);
            any = true;
        }
    }
    if !any {
        return;
    }
    for &(n, _) in rings {
        let Some(old) = world.traffic.junction_states.remove(n) else {
            continue;
        };
        let mut fresh = crate::junction::build_saved_state(&world.roads, &world.traffic.junction_states, n, Some(&old));
        fresh.queue = old.queue;
        fresh.signal = old.signal;
        world.traffic.junction_states.insert(n, fresh);
    }
}

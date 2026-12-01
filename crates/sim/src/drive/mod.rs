//! Driving: lanes, lane changes, junction boxes, signals and priority.
//!
//! [`step`] runs one tick in phases, each in a module of its own:
//! 0. Cars that lost their road leave it; every other tick, lane changes
//!    (`lanes`): into the lane the next turn needs when close to the
//!    junction, otherwise keep right unless a slow queue ahead can be
//!    overtaken. A change needs a safe gap ahead and behind in the target
//!    lane; `lane_shift` lets renderers ease the car across.
//! 1. Who is where (`queues`): cars on lanes front first, cars in boxes,
//!    each lane's rear, front and count, cars in boxes by the lane they came
//!    from and by the out-lane they head for.
//! 2. The front car of each lane close to its stop line (`fronts`), with
//!    its movement, arrival time and exit lane.
//! 3. Signals advance (`fronts::call_signals`, `signals`), actuated by
//!    those fronts and by people waiting to cross.
//! 4. Junction entry (`entry`): each front asks to enter the box for its
//!    movement. It may only when
//!    * no car inside the box is on a conflicting movement,
//!    * its out-lane has room for it beyond the box (nobody enters a
//!      junction they cannot leave, so a blocked exit never blocks the box),
//!    * the control allows it: green (yellow only when too close to stop);
//!      permissive left turns and give-way approaches yield to conflicting
//!      cars with precedence that would arrive within the critical gap.
//!
//!    Cars are processed in precedence order per junction and each entry
//!    counts at once, so two conflicting cars never enter together. At a
//!    roundabout entering cars give way to the ring.
//! 5. Cars in boxes (`boxes`) follow their movement curve (and the car
//!    ahead on it) and join their out-lane at its start; on a ring every car
//!    follows whatever its path runs into.
//! 6. What followers keep their distance to besides the car ahead
//!    (`motion::ghosts`): cars easing out of a lane, zip-merge gaps.
//! 7. Cars on lanes (`motion::move_lanes`), lane by lane, front to back:
//!    follow the car ahead, stop at the line when not allowed in, slow for
//!    turns, enter the box they were let into, arrive.
//! 8. Last resorts (`waits`): a car stuck inside a box (only possible after
//!    a road edit) is removed (`deadlocks_resolved`); a car stuck in a queue
//!    re-plans, then after `STUCK_REMOVE_AFTER_S` gives up
//!    (`stuck_removed`).

use crate::derived::Access;
use crate::idmap::{IdMap, key_index};
use crate::junction::{Aspect, JunctionControl, JunctionState, Turn};
use crate::roads::{NodeId, RoadNetwork, RoadSegment, SegmentId};
use crate::traffic::{self, DT, Ended, JunctionMove, TrafficState, TripEnd, VehicleId, secs_to_ticks};
use crate::{World, balance};

mod body;
mod boxes;
mod entry;
mod fronts;
mod lanes;
mod motion;
mod queues;
mod rules;
mod signals;
mod tables;
mod waits;
pub use body::*;
use lanes::*;
pub(crate) use queues::LaneTables;
use queues::{LaneTable, Queues};
pub use rules::*;
use signals::*;
pub use tables::*;

/// Lanes per direction the lane index space allows (two through lanes and
/// an avenue's turn pocket).
const LANE_SLOTS: usize = 3;

/// What every phase of a tick reads and nobody changes during it.
pub(super) struct Net<'a> {
    pub(super) roads: &'a RoadNetwork,
    pub(super) walking: &'a crate::walk::Walking,
    /// Stop lines per segment slot (`build_setbacks`).
    pub(super) setbacks: &'a [[f32; 2]],
    /// Turn pocket lengths per segment slot (`build_pockets`).
    pub(super) pockets: &'a [[f32; 2]],
    /// Who is looking for a place to park (a kerb bay takes longer).
    pub(super) parking: &'a crate::parking::Parking,
    /// Line vehicles: how long each stands at its stop.
    pub(super) transit: &'a crate::transit::Transit,
    pub(super) now: u64,
}

/// One tick of driving, in phases (the order is the model: see the module
/// docs and `docs/simulation.md`).
pub(crate) fn step(world: &mut World, ended: &mut Vec<Ended>) {
    use crate::prof::span;
    let now = world.time.tick;
    let prep = span("drive.prepare");
    // People waiting at signalled crossings call their phase (`walk`).
    let walk_calls = crate::walk::calls(world);
    // Stop lines for the current junction geometry.
    ensure_tables(world);
    remove_lost(world, ended);
    drop(prep);
    // Lane choices are made every other tick (a car decides a twentieth
    // of a second later; half the cost).
    if now.is_multiple_of(2) {
        let _p = span("drive.lanes");
        lane_changes(world);
    }

    let World {
        roads,
        vehicles,
        traffic,
        cache,
        walking,
        parking,
        transit,
        ..
    } = world;
    let setbacks = std::mem::take(&mut cache.setbacks);
    let pockets = std::mem::take(&mut cache.pockets);
    let net = Net {
        roads,
        walking,
        setbacks: &setbacks,
        pockets: &pockets,
        parking,
        transit,
        now,
    };
    // 1. Who is where.
    let p = span("drive.queues");
    let tables = std::mem::take(&mut cache.lane_tables);
    let (mut queues, held_by_red) = Queues::of(roads, vehicles, &mut cache.car_order, &mut cache.car_marks, tables);
    drop(p);
    // 2. The front cars close to their stop lines.
    let p = span("drive.fronts");
    let (mut fronts, front_of) = fronts::gather(&net, traffic, vehicles, &queues);
    drop(p);
    // 3. Signals, by the demand of those fronts and of people waiting.
    let p = span("drive.signals");
    fronts::call_signals(&net, traffic, vehicles, &fronts, &queues, &walk_calls);
    drop(p);
    // 4. Who may enter which box.
    let p = span("drive.entry");
    let held_by_red = entry::decide(&net, traffic, cache, vehicles, &mut fronts, &mut queues, held_by_red);
    drop(p);
    // 5. Cars inside boxes move (and leave them).
    let p = span("drive.boxes");
    boxes::move_boxed(&net, traffic, cache, vehicles, &mut queues);
    drop(p);
    // 6. and 7. Cars on lanes move (and enter boxes, arrive).
    let p = span("drive.motion");
    let ghosts = motion::ghosts(&net, traffic, vehicles, &queues);
    let motion::Moved { entered, mut done } =
        motion::move_lanes(&net, traffic, cache, vehicles, &fronts, &front_of, &queues, &ghosts);
    drop(p);
    // 8. Waiting, re-planning, giving up; deadlocks inside boxes.
    let p = span("drive.waits");
    waits::count_waits(&net, traffic, cache, vehicles, &held_by_red, &entered, &mut done);
    drop(p);
    // Where the cars are, for the people at zebras (walk.rs; a car that
    // changed lanes or entered a box this tick is still found by its
    // junction).
    cache.walk_lanes.clear();
    cache
        .walk_lanes
        .extend(queues.cars.iter().map(|c| (c.0 / (2 * LANE_SLOTS as u32), c.2)));
    cache.walk_boxed.clear();
    cache.walk_boxed.extend(queues.boxed.iter().map(|b| (b.0, b.3)));
    cache.lane_tables = queues.into_tables(held_by_red);
    world.cache.setbacks = setbacks;
    world.cache.pockets = pockets;
    // A line's vehicle at the end of its trip is at a stop (or done there, or
    // home at the depot): the line goes on with it.
    let mut at_stops: Vec<VehicleId> = Vec::new();
    for (id, f) in done {
        if matches!(f, TripEnd::Arrived(_)) && world.transit.is_bus(id) {
            at_stops.push(id);
        } else {
            traffic::remove_vehicle(world, id, f, ended);
        }
    }
    for id in at_stops {
        crate::transit::arrived(world, id);
    }
}

/// Vehicles that lost their road leave it.
#[inline(never)]
fn remove_lost(world: &mut World, ended: &mut Vec<Ended>) {
    let lost: Vec<VehicleId> = world
        .vehicles
        .iter()
        .filter(|(_, v)| v.segment.is_none_or(|s| !world.roads.segments.contains_key(s)))
        .map(|(id, _)| id)
        .collect();
    for id in lost {
        traffic::remove_vehicle(world, id, TripEnd::Vanished, ended);
    }
}

/// Lateral offset of a vehicle from the centre line, metres to the right of
/// travel, including an unfinished lane change. On a road with one lane
/// each way, a lane beyond it is the bay at a stop (`transit::BAY_LANE`).
pub fn lane_offset(kind: crate::RoadKind, lane: u8, shift: f32) -> f32 {
    let one = kind.lane_count() == 1;
    let at = |l: u8| {
        if one && l >= 1 {
            bay_offset(kind)
        } else {
            kind.lane_offset_m(l)
        }
    };
    let here = at(lane);
    if one {
        // Into the bay (from the lane to its left) or out of it.
        return if shift > 0.0 && lane >= 1 {
            here + shift * (at(0) - here)
        } else if shift < 0.0 && lane == 0 {
            here - shift * (bay_offset(kind) - here)
        } else {
            here
        };
    }
    if shift > 0.0 {
        here + shift * (at(lane.saturating_add(1)) - here)
    } else if shift < 0.0 {
        here - shift * (at(lane.saturating_sub(1)) - here)
    } else {
        here
    }
}

/// The lane a tram runs in on a road of `kind` (`transit::track`): the inner
/// lane where there are two each way (on a reserved strip, cars keep out of
/// it), else the only one.
pub fn tram_lane(kind: crate::RoadKind) -> u8 {
    if kind.lane_count() >= 2 { 1 } else { 0 }
}

/// Where a vehicle stands in a bay at a stop: in the parking lane beside the
/// carriageway, metres right of the centre line.
pub fn bay_offset(kind: crate::RoadKind) -> f32 {
    kind.half_width_m() + balance::KERB_BAY_W_M * 0.5 - 0.15
}

/// Exact drawing pose of a vehicle: position in its lane (or on its
/// junction curve) and unit travel direction. `Vehicle::pos` is on the
/// centre line; this adds the lane offset.
pub fn vehicle_pose(world: &World, v: &traffic::Vehicle) -> ([f32; 2], [f32; 2]) {
    if let Some(jm) = &v.junction
        && let Some(m) = world
            .traffic
            .junction_states
            .get(jm.node)
            .and_then(|j| j.movements.get(jm.movement as usize))
    {
        return m.pose_at(jm.distance);
    }
    let Some(seg) = v.segment.and_then(|s| world.roads.segments.get(s)) else {
        return (v.pos, [1.0, 0.0]);
    };
    let off = lane_offset(seg.kind, v.lane, v.lane_shift);
    let p = seg.pose_dir(v.forward, v.progress.clamp(0.0, seg.length), off);
    (p.pos, p.dir)
}

//! The way a car drives, as a line along its lanes: the rest of its
//! segment in its lane, then at every junction the turn path drivers take
//! there from the lane nearest to theirs (round a ring, not across its
//! island), then the next segment from the box edge to the stop line,
//! easing across lanes shortly before a turn, as drivers do, up to where the
//! car will stop (`Trip::dest`). For a car on the road ([`vehicle_path`])
//! and for the route a car would take now ([`planned_path`]). Sim metres.

use crate::inspect::PlannedRoute;
use crate::{Access, SegmentId, VehicleId, World, drive, junction};

/// Sample spacing along curved roads, metres.
const STEP_M: f32 = 3.0;

/// A lane change before a turn: it starts this far before the stop line and
/// takes `LANE_CHANGE_M`.
const LANE_CHANGE_BEFORE_M: f32 = 42.0;

const LANE_CHANGE_M: f32 = 18.0;

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Length of a polyline, metres.
pub fn path_length(pts: &[[f32; 2]]) -> f32 {
    pts.windows(2).map(|w| dist(w[0], w[1])).sum()
}

fn push(out: &mut Vec<[f32; 2]>, p: [f32; 2]) {
    if out.last().is_none_or(|&q| dist(p, q) > 0.05) {
        out.push(p);
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Segment `s` driven in direction `fwd` from `from` to `to` metres (along
/// travel), `off0` metres right of the centre line at the start and `off1`
/// at the end (the change happens shortly before the end, as a car moves
/// over for its turn). Curved roads are sampled at whole multiples of
/// `STEP_M` from the segment's start, so the samples ahead of a moving car
/// stay put.
#[allow(clippy::too_many_arguments)]
fn trace_segment(
    world: &World,
    s: SegmentId,
    fwd: bool,
    from: f32,
    to: f32,
    off0: f32,
    off1: f32,
    change_by: Option<f32>,
    out: &mut Vec<[f32; 2]>,
) {
    let Some(seg) = world.roads.segments.get(s) else {
        return;
    };
    let (from, to) = (from.clamp(0.0, seg.length), to.clamp(0.0, seg.length));
    if to < from {
        return;
    }
    // Where the lane change is done: given (a turn pocket's mouth), else
    // a little before the stop line.
    let change_end = change_by
        .unwrap_or(to - (LANE_CHANGE_BEFORE_M - LANE_CHANGE_M))
        .clamp(from, to);
    let change_start = (change_end - LANE_CHANGE_M).max(from);
    let offset = |d: f32| {
        if (off1 - off0).abs() < 0.01 {
            off0
        } else if change_end - change_start < 0.5 {
            if d >= change_end { off1 } else { off0 }
        } else {
            off0 + (off1 - off0) * smoothstep((d - change_start) / (change_end - change_start))
        }
    };
    let mut ds = vec![from, to];
    if !seg.curve.is_straight() {
        let mut d = (from / STEP_M).floor() * STEP_M + STEP_M;
        while d < to {
            ds.push(d);
            d += STEP_M;
        }
    }
    if (off1 - off0).abs() >= 0.01 {
        let mut d = change_start;
        while d < change_end {
            ds.push(d);
            d += 2.0;
        }
        ds.push(change_end);
    }
    ds.sort_by(f32::total_cmp);
    ds.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    for d in ds {
        if d < from - 1e-3 || d > to + 1e-3 {
            continue;
        }
        push(out, seg.pose_dir(fwd, d, offset(d)).pos);
    }
}

/// Lane offset (metres right of the centre line) of lane `lane` on `s`.
fn lane_off(world: &World, s: SegmentId, lane: f32) -> f32 {
    let Some(seg) = world.roads.segments.get(s) else {
        return 0.0;
    };
    let l = lane.round().clamp(0.0, (seg.lane_count().max(1) - 1) as f32) as u8;
    seg.kind.lane_offset_m(l)
}

/// From `seg` (driven `fwd`, `progress` metres along, `off` metres right of
/// the centre line, in lane `lane`) along `route` to `end`.
#[allow(clippy::too_many_arguments)]
fn trace_route(
    world: &World,
    mut seg_id: SegmentId,
    mut fwd: bool,
    mut progress: f32,
    mut off: f32,
    mut lane: u8,
    route: &[SegmentId],
    end: Option<Access>,
    out: &mut Vec<[f32; 2]>,
) {
    for i in 0..=route.len() {
        let Some(seg) = world.roads.segments.get(seg_id) else {
            return;
        };
        let len = seg.length;
        let node = if fwd { seg.b } else { seg.a };
        let Some(&to) = route.get(i) else {
            // The last segment: up to where the car stops.
            let stop = end
                .filter(|a| a.segment == seg_id)
                .map_or(len, |a| if fwd { a.from_a } else { len - a.from_a });
            trace_segment(world, seg_id, fwd, progress, stop.max(progress), off, off, None, out);
            return;
        };
        let Some(next) = world.roads.segments.get(to) else {
            trace_segment(world, seg_id, fwd, progress, len, off, off, None, out);
            return;
        };
        let to_fwd = if next.a == node {
            true
        } else if next.b == node {
            false
        } else {
            // Not joined: the route is stale (the car re-plans).
            trace_segment(world, seg_id, fwd, progress, len, off, off, None, out);
            return;
        };
        // The turn drivers take here from the lane nearest to this one.
        let movement = world.traffic.junction_states.get(node).and_then(|j| {
            let (a, b) = (j.arm_of(seg_id)?, j.arm_of(to)?);
            j.movements_between(a, b)
                .map(|(_, m)| m)
                .min_by_key(|m| (!m.preferred, (m.from_lane as i32 - lane as i32).abs(), m.to_lane))
        });
        match movement {
            Some(m) => {
                let stop = len - junction::setback(world, node, seg_id);
                let want = seg.kind.lane_offset_m(m.from_lane);
                // Into a left-turn pocket just past where it opens.
                let by = (seg.kind.pocket_lane() == Some(m.from_lane))
                    .then(|| junction::turn_pocket(world, seg_id, fwd).map(|p| p.start_m + 8.0))
                    .flatten();
                trace_segment(world, seg_id, fwd, progress, stop.max(progress), off, want, by, out);
                // (Round a roundabout's ring, not across its island.)
                for p in m.points(0.5) {
                    push(out, p);
                }
                lane = m.to_lane;
                progress = junction::setback(world, node, to);
            }
            None => {
                // A plain bend: the lanes run straight on.
                trace_segment(world, seg_id, fwd, progress, len, off, off, None, out);
                lane = lane.min(next.lane_count().saturating_sub(1));
                progress = 0.0;
            }
        }
        seg_id = to;
        fwd = to_fwd;
        off = lane_off(world, seg_id, lane as f32);
    }
}

/// The way still ahead of a car, from its exact lane pose to where it will
/// stop. `None` for a car not on the road.
pub fn vehicle_path(world: &World, id: VehicleId) -> Option<Vec<[f32; 2]>> {
    let v = world.vehicles.get(id)?;
    let end = world.traffic.trips.get(id).and_then(|t| t.dest);
    let mut out = Vec::with_capacity(64);
    push(&mut out, drive::vehicle_pose(world, v).0);
    match &v.junction {
        Some(jm) => {
            let m = world
                .traffic
                .junction_states
                .get(jm.node)
                .and_then(|j| j.movements.get(jm.movement as usize));
            if let Some(m) = m {
                let mut d = jm.distance;
                while d < m.length {
                    push(&mut out, m.pose_at(d).0);
                    d += 1.0;
                }
                push(&mut out, m.pose_at(m.length).0);
            }
            let route = match v.route.first() {
                Some(&s) if s == jm.to => &v.route[1..],
                _ => &v.route[..],
            };
            let progress = junction::setback(world, jm.node, jm.to);
            let off = lane_off(world, jm.to, jm.to_lane as f32);
            trace_route(
                world,
                jm.to,
                jm.to_forward,
                progress,
                off,
                jm.to_lane,
                route,
                end,
                &mut out,
            );
        }
        None => {
            let s = v.segment?;
            let seg = world.roads.segments.get(s)?;
            let off = drive::lane_offset(seg.kind, v.lane, v.lane_shift);
            trace_route(world, s, v.forward, v.progress, off, v.lane, &v.route, end, &mut out);
        }
    }
    Some(out)
}

/// The way a car would take for a planned route, from where it pulls out.
pub fn planned_path(world: &World, r: &PlannedRoute) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(64);
    let Some(seg) = world.roads.segments.get(r.start.segment) else {
        return out;
    };
    let progress = if r.forward {
        r.start.from_a
    } else {
        seg.length - r.start.from_a
    };
    let off = seg.kind.lane_offset_m(0);
    trace_route(
        world,
        r.start.segment,
        r.forward,
        progress,
        off,
        0,
        &r.segments,
        Some(r.end),
        &mut out,
    );
    out
}

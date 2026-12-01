//! Phase 6 and 7 of a driving tick: what followers on a lane keep their distance to besides the car ahead (cars
//! still easing out of the lane, zip-merge gaps asked for), then every car on a lane moves, lane by lane, front to
//! back: following, stopping at its line or entering the box it was let into, arriving.

use super::*;

/// Places on lanes that followers keep their distance to as if a car stood
/// there: (lane key, progress, half its body), sorted.
#[inline(never)]
pub(super) fn ghosts(
    net: &Net<'_>,
    traffic: &TrafficState,
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
    queues: &Queues,
) -> Vec<(u32, f32, f32)> {
    let (roads, setbacks, pockets) = (net.roads, net.setbacks, net.pockets);
    let cars = &queues.cars;
    // Cars still easing out of a lane, by that lane: followers there keep
    // their distance until the change is done.
    let mut ghosts: Vec<(u32, f32, f32)> = cars
        .iter()
        .filter_map(|&(_, p, id)| {
            let v = &vehicles[id];
            if v.lane_shift.abs() <= 0.05 {
                return None;
            }
            Some((
                lane_key(v.segment?, v.forward, lane_left(v)) as u32,
                p,
                v.class.dims()[0] * 0.5,
            ))
        })
        .collect();
    // Zip merging: a slow car that must change lanes for its next turn (a
    // standing queue leaves no gap) asks for one; the car behind it in the
    // lane it needs holds back a car's length so it can move over.
    for &(_, p, id) in cars {
        let v = &vehicles[id];
        if v.speed >= balance::MERGE_ASK_SPEED || v.lane_shift.abs() > 0.05 {
            continue;
        }
        let Some(s) = v.segment else { continue };
        let seg = &roads.segments[s];
        if seg.lane_count() < 2 {
            continue;
        }
        let (start, stop) = lane_range(setbacks, s, v.forward, seg.length);
        let d_line = stop - p;
        if !(balance::MERGE_MIN_LINE_M..=balance::LANE_PREPARE_M).contains(&d_line)
            || p < start + balance::NO_LANE_CHANGE_AFTER_BOX_M
        {
            continue;
        }
        // (Towards a turn pocket: the inner lane first.)
        let n = seg.lane_count();
        if let Some((_, mask)) = next_turn(roads, traffic, pockets, v)
            && mask & (1 << v.lane.min(7)) == 0
            && let Some(want) = (0..n)
                .filter(|l| mask & (1 << l) != 0)
                .min_by_key(|l| l.abs_diff(v.lane))
                .or_else(|| (mask & !((1u8 << n) - 1) != 0 && v.lane + 1 < n).then(|| v.lane + 1))
        {
            ghosts.push((
                lane_key(s, v.forward, want) as u32,
                p - balance::MERGE_ROOM_M,
                v.class.dims()[0] * 0.5,
            ));
        }
    }
    ghosts.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    ghosts
}

/// The lane a car changing lanes is leaving (its own lane when it is not
/// changing).
fn lane_left(v: &traffic::Vehicle) -> u8 {
    if v.lane_shift > 0.0 {
        v.lane.saturating_add(1)
    } else {
        v.lane.saturating_sub(1)
    }
}

/// What moving the lanes produced: cars that entered a box, trips that
/// ended (arrived).
pub(super) struct Moved {
    pub(super) entered: Vec<VehicleId>,
    pub(super) done: Vec<(VehicleId, TripEnd)>,
}

/// Move every car on a lane (see the module docs).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(super) fn move_lanes(
    net: &Net<'_>,
    traffic: &mut TrafficState,
    cache: &mut crate::derived::Derived,
    vehicles: &mut IdMap<VehicleId, traffic::Vehicle>,
    fronts: &[Front],
    front_of: &[usize],
    queues: &Queues,
    ghosts: &[(u32, f32, f32)],
) -> Moved {
    let (roads, setbacks, now) = (net.roads, net.setbacks, net.now);
    let cars = &queues.cars;
    let mut moved = Moved {
        entered: Vec::new(),
        done: Vec::new(),
    };
    let mut i = 0;
    while i < cars.len() {
        let key = cars[i].0;
        // The car ahead on the lane once it moved: progress, half its body.
        let mut leader: Option<(f32, f32, f32)> = None;
        // This lane's ghosts (found once for all its cars).
        let g0 = ghosts.partition_point(|g| g.0 < key);
        let lane_ghosts = &ghosts[g0..g0 + ghosts[g0..].partition_point(|g| g.0 == key)];
        while i < cars.len() && cars[i].0 == key {
            let id = cars[i].2;
            let front = fronts.get(front_of[i]).copied();
            let v = &mut vehicles[id];
            let s = v.segment.expect("checked");
            let seg = &roads.segments[s];
            let len = seg.length;
            let (_, stop) = lane_range(setbacks, s, v.forward, len);
            let trip = traffic.trips.get(id);
            let (target, arrive_at, enter) =
                lane_target(net, traffic, cache, v, id, key, front, leader, queues, lane_ghosts);
            let half = v.class.dims()[0] * 0.5;
            let speed = (v.speed + v.class.acceleration() * DT).min(target).max(0.0);
            v.braking = speed + 0.01 < v.speed;
            v.go = front.is_some_and(|f| f.permit);
            let mut adv = speed * DT;
            v.speed = speed;
            let mut finished: Option<TripEnd> = None;
            if let Some(a) = arrive_at
                && v.progress + adv >= a - 0.05
            {
                // Parking: the car stands at the kerb for a moment before it
                // is gone (on a one-lane street everyone behind waits; on an
                // avenue they pass in the other lane).
                // (Parallel parking into a kerb bay takes a few seconds,
                // `parking`; the cars behind wait.)
                let kerb = trip
                    .and_then(|t| t.citizen)
                    .and_then(|c| net.parking.trips.get(&c))
                    .is_some_and(|t| {
                        matches!(
                            t.leg,
                            crate::parking::Leg::Searching(crate::parking::SpotKey::Kerb { .. })
                        )
                    });
                let dwell = secs_to_ticks(if kerb {
                    balance::KERB_PARK_DWELL_S
                } else {
                    balance::PARK_DWELL_S
                }) as u32;
                // A line's vehicle stands at its stop until its time is up.
                let held = net
                    .transit
                    .buses
                    .get(id)
                    .is_some_and(|b| b.state == crate::transit::BusState::AtStop && now < b.until);
                if held {
                    v.progress = a.max(v.progress);
                    v.speed = 0.0;
                    adv = 0.0;
                } else if trip.is_none_or(|t| t.wait_ticks >= dwell) {
                    let secs = trip.map_or(0.0, |t| (now - t.requested_tick.min(now)) as f32 * DT);
                    finished = Some(TripEnd::Arrived(secs));
                } else {
                    v.progress = a.max(v.progress);
                    v.speed = 0.0;
                    adv = 0.0;
                }
            }
            if finished.is_none() {
                match enter {
                    Some(f) if v.progress + adv >= stop - 0.01 => {
                        let j = traffic.junction_states.get_mut(f.node).expect("front junction");
                        let over = (v.progress + adv - stop).max(0.0);
                        v.progress = stop;
                        let jm = enter_box(j, cache, v, s, &f, over, now);
                        moved.entered.push(id);
                        leader = Some((stop + jm.distance, half, v.speed));
                    }
                    _ => {
                        if v.progress + adv > stop {
                            adv = (stop - v.progress).max(0.0);
                            v.speed = adv / DT;
                        }
                        v.progress += adv;
                        traffic::set_pose(roads, v);
                        leader = Some((v.progress, half, v.speed));
                    }
                }
            } else {
                leader = Some((v.progress, half, v.speed));
            }
            if v.lane_shift != 0.0 {
                let step = DT / balance::LANE_CHANGE_S;
                v.lane_shift = if v.lane_shift > 0.0 {
                    (v.lane_shift - step).max(0.0)
                } else {
                    (v.lane_shift + step).min(0.0)
                };
            }
            if let Some(f) = finished {
                moved.done.push((id, f));
            }
            i += 1;
        }
    }
    moved
}

/// The speed a car on a lane aims for this tick (`key` its lane, `front` its
/// place at the junction ahead if it is the lane's front car, `leader` the
/// progress of the car ahead on the lane once it moved): where it stops to
/// arrive, and the front it enters the box as if it was let in and gets
/// there.
#[allow(clippy::too_many_arguments)]
fn lane_target(
    net: &Net<'_>,
    traffic: &TrafficState,
    cache: &mut crate::derived::Derived,
    v: &traffic::Vehicle,
    id: VehicleId,
    key: u32,
    front: Option<Front>,
    leader: Option<(f32, f32, f32)>,
    queues: &Queues,
    // The ghosts on this car's lane (`key`), by progress.
    ghosts: &[(u32, f32, f32)],
) -> (f32, Option<f32>, Option<Front>) {
    let (roads, walking, setbacks, pockets) = (net.roads, net.walking, net.setbacks, net.pockets);
    let rear = &queues.rear;
    let s = v.segment.expect("checked");
    let seg = &roads.segments[s];
    let len = seg.length;
    let (_, stop) = lane_range(setbacks, s, v.forward, len);
    // Congestion shows up through car following and the stop lines;
    // the volume-delay curve is a routing estimate only (applied
    // here too it slowed every car on a segment with a queue at its
    // far end).
    let mut target = seg.speed_limit * driver(v.seed);
    if v.siren {
        // Lights on: a little over the limit.
        target = seg.speed_limit * balance::SIREN_SPEED_FACTOR;
    }
    let hw = headway_of(seg.kind);
    let trip = traffic.trips.get(id);
    let class = v.class;
    let half = class.dims()[0] * 0.5;
    let mut arrive_at: Option<f32> = None;
    if v.route.is_empty() {
        let dest: Option<Access> = trip.and_then(|t| if t.needs_route { None } else { t.dest });
        // It stops with its front at the stop line at the latest (never
        // into the box).
        let last = stop - stop_back_m(class);
        match dest {
            Some(d) if d.segment == s => {
                let at = if v.forward { d.from_a } else { len - d.from_a };
                arrive_at = Some(at.clamp(v.progress.min(last), last));
            }
            _ if trip.is_none() => arrive_at = Some(last),
            _ => {}
        }
    }
    let mut enter: Option<Front> = None;
    // Half way through a lane change the car is still partly in the
    // lane it left: keep the distance to the car ahead there too.
    if v.lane_shift.abs() > 0.05 {
        let ok = lane_key(s, v.forward, lane_left(v)) as u32;
        let mut ahead: Option<(f32, f32)> = None;
        for k in queues.lane(ok) {
            let c = queues.cars[k];
            if c.1 > v.progress {
                ahead = Some((c.1, queues.half[k]));
            } else {
                break;
            }
        }
        if let Some((p, h)) = ahead {
            target = target.min(follow_speed(p - h - v.progress - half, hw));
        }
    }
    {
        let lo = ghosts.partition_point(|g| g.1 <= v.progress);
        if let Some(&(_, gp, gh)) = ghosts.get(lo) {
            target = target.min(follow_speed(gp - gh - v.progress - half, hw));
        }
    }
    // A left turner in the inner lane that has not got into its turn
    // pocket (full) waits at the pocket's entry: the queue spills back
    // into the inner lane.
    if let Some(pl) = seg.kind.pocket_lane()
        && v.lane + 1 == pl
        && arrive_at.is_none()
        && let Some(p0) = pocket_start(pockets, s, v.forward, stop)
    {
        let entry = p0 + balance::POCKET_ENTRY_M;
        if v.progress <= entry + 0.5
            && entry - v.progress < 40.0
            && next_turn(roads, traffic, pockets, v).is_some_and(|(_, m)| m & (1 << pl) != 0)
        {
            target = target.min(stop_speed(entry - v.progress));
        }
    }
    // A mid-block zebra ahead: stop short of it for people on it, or
    // while there is no room beyond it (keep it clear) (walk.rs).
    if let Some((near, far, held)) = crate::walk::zebra_ahead(walking, s, v.forward, len, v.progress)
        && v.progress + half <= near + 0.05
    {
        // (Behind a car that stands with its rear on or just past the
        // zebra; a moving queue is followed across.)
        let full = leader.is_some_and(|(lp, lh, ls)| lp - lh < far + 1.0 && ls < balance::WAIT_SPEED * 2.0);
        if held || full {
            target = target.min(stop_speed(near - balance::STOP_LINE_M - half - v.progress));
            cache.walk_holds[if held { 3 } else { 4 }] += 1;
        }
    }
    // The front car of the lane keeps its distance to the last car let into
    // the box from it, whatever else it does (it may still stand right
    // beyond the line).
    if leader.is_none()
        && let Some((d, h)) = queues.nearest_in_box_from(key as usize)
    {
        target = target.min(follow_speed(stop - v.progress + d - h - half, hw));
    }
    if let Some((lp, lh, _)) = leader {
        target = target.min(follow_speed(lp - lh - v.progress - half, hw));
        if let Some(a) = arrive_at {
            target = target.min(stop_speed(a - v.progress + 0.3));
        }
    } else if let Some(a) = arrive_at {
        target = target.min(stop_speed(a - v.progress + 0.3));
    } else if let Some(f) = front {
        let j = traffic.junction_states.get(f.node).expect("front junction");
        let m = &j.movements[f.movement];
        let tv = match j.ring_geom.0.as_ref() {
            Some(ring) => crate::roundabout::path_speed(ring, j, f.movement) * class.turn_factor(),
            None => turn_speed(f.turn, roads.segments[f.to].speed_limit, class),
        };
        target = target.min((tv * tv + 2.0 * balance::BRAKING * f.d_line).sqrt());
        if f.permit {
            // The nearest car ahead from this lane inside the box,
            // else the rear of the out-lane: the room between bumpers.
            let mut gap = f32::INFINITY;
            if let Some((d, h)) = queues.nearest_in_box_from(key as usize) {
                gap = f.d_line + d - h - half;
            }
            if gap.is_infinite() && rear[f.exit_key].is_finite() {
                gap = f.d_line + m.length + rear[f.exit_key] - f.exit_start - queues.rear_half[f.exit_key] - half;
            }
            if gap.is_finite() {
                target = target.min(follow_speed(gap, hw));
                // Not past where it waits unless it can get into the box:
                // nobody stands with its nose over the line behind a car
                // stopped just inside.
                if gap - balance::BUMPER_GAP_M < f.d_line + 0.5 {
                    target = target.min(stop_speed(f.d_line - f.back));
                }
            }
            if f.reaches {
                enter = Some(f);
            }
        } else {
            target = target.min(stop_speed(f.d_line - f.back));
            // The car just let in from this lane may stand right beyond the
            // line (waiting in the box): keep the gap to it.
            if let Some((d, h)) = queues.nearest_in_box_from(key as usize) {
                target = target.min(follow_speed(f.d_line + d - h - half, hw));
            }
            // A car standing just beyond a short box (a bend, a join
            // of curves) is closer than the stop line: keep the gap.
            if rear[f.exit_key].is_finite() {
                let bumpers =
                    f.d_line + m.length + rear[f.exit_key] - f.exit_start - queues.rear_half[f.exit_key] - half;
                target = target.min(follow_speed(bumpers, hw));
            }
        }
    } else {
        // Junction too far to decide, or no way on: stop at the line.
        target = target.min(stop_speed(stop - v.progress - stop_back_m(class)));
    }
    (target, arrive_at, enter)
}

/// The front car `f` crosses its stop line into the box, `over` metres
/// past it: its junction move, and the junction's counters (vehicles let
/// in, the stream being served).
fn enter_box(
    j: &mut JunctionState,
    cache: &mut crate::derived::Derived,
    v: &mut traffic::Vehicle,
    s: SegmentId,
    f: &Front,
    over: f32,
    now: u64,
) -> JunctionMove {
    let m = &j.movements[f.movement];
    let jm = JunctionMove {
        node: f.node,
        from: s,
        to: f.to,
        to_forward: f.to_forward,
        movement: f.movement as u16,
        turn: f.turn,
        from_lane: v.lane,
        to_lane: f.to_lane,
        distance: over.min(m.length),
        length: m.length,
    };
    let (p, d) = m.pose_at(jm.distance);
    v.pos = p;
    v.heading = libm::atan2f(d[1], d[0]);
    v.junction = Some(jm);
    v.lane_shift = 0.0;
    j.entered_minute = j.entered_minute.saturating_add(1);
    if j.arm_of(s).is_some_and(|a| !j.arms[a].major) && j.arms.iter().any(|a| a.major) {
        j.minor_minute = j.minor_minute.saturating_add(1);
    }
    j.clear_at = now;
    cache.turns[match f.turn {
        Turn::Straight => 0,
        Turn::Right => 1,
        Turn::Left => 2,
        Turn::UTurn => 3,
    }] += 1;
    let arm = j.arm_of(s).unwrap_or(0) as u8;
    let same = arm == j.last_served || j.arms[arm as usize].opposite == Some(j.last_served);
    if same {
        j.phase_count = j.phase_count.saturating_add(1);
    } else {
        j.last_served = arm;
        j.phase_count = 1;
    }
    jm
}

//! Phase 2 and 3 of a driving tick: the front car of each lane close to its stop line, with what it needs to ask
//! for its movement, and the signals advanced by the demand those fronts make.

use super::*;

/// The fronts close enough to their stop line to decide, by node then lane
/// order, and for each car of `queues.cars` its index among them
/// (`usize::MAX`: not a front).
#[inline(never)]
pub(super) fn gather(
    net: &Net<'_>,
    traffic: &TrafficState,
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
    queues: &Queues,
) -> (Vec<Front>, Vec<usize>) {
    let (roads, setbacks, pockets) = (net.roads, net.setbacks, net.pockets);
    let cars = &queues.cars;
    let mut fronts: Vec<Front> = Vec::new();
    for (i, &(k, p, id)) in cars.iter().enumerate() {
        if i > 0 && cars[i - 1].0 == k {
            continue;
        }
        let v = &vehicles[id];
        let s = v.segment.expect("checked");
        let seg = &roads.segments[s];
        let (_, stop) = lane_range(setbacks, s, v.forward, seg.length);
        let d_line = (stop - p).max(0.0);
        if d_line > balance::DECIDE_DISTANCE_M.max(v.speed * v.speed / (2.0 * balance::BRAKING) + 5.0) {
            continue;
        }
        let trip = traffic.trips.get(id);
        if trip.is_some_and(|t| t.needs_route) {
            continue;
        }
        let Some(st) = next_step(roads, s, v.forward, &v.route) else {
            continue;
        };
        let Some(j) = traffic.junction_states.get(st.node) else {
            continue;
        };
        let (Some(a), Some(b)) = (j.arm_of(s), j.arm_of(st.to)) else {
            continue;
        };
        let Some(m) = j.movement(a, v.lane, b) else { continue };
        let mv = &j.movements[m];
        let to_len = roads.segments[st.to].length;
        let (exit_start, exit_stop) = lane_range(setbacks, st.to, st.to_forward, to_len);
        let class = v.class;
        let reach = (v.speed + class.acceleration() * DT) * DT + 0.02;
        let len = class.dims()[0];
        let mut back = stop_back_m(class) + (j.lane_hold(a as u8, v.lane) - balance::STOP_LINE_M);
        // A long vehicle in the box on a movement that sweeps beyond this
        // lane's set-back line (`JunctionState::sweep_hold`): wait clear of it.
        if j.has_sweep_holds() {
            let slot = key_index(st.node) as u32;
            let lo = queues.boxed.partition_point(|b| b.0 < slot);
            for b in queues.boxed[lo..].iter().take_while(|b| b.0 == slot) {
                if body_of(vehicles[b.3].class).tier() >= 2 {
                    let x = j.sweep_hold(b.1 as usize, a as u8, v.lane);
                    if x > 0.0 {
                        back = back.max(stop_back_m(class) + x - balance::STOP_LINE_M);
                    }
                }
            }
        }
        fronts.push(Front {
            idx: i,
            node: st.node,
            arm: a as u8,
            movement: m,
            turn: mv.turn,
            d_line,
            back,
            half: len * 0.5,
            tier: body_of(class).tier(),
            class,
            room_m: len * 0.5 + balance::BUMPER_GAP_M,
            len_m: len + balance::BUMPER_GAP_M,
            speed: v.speed,
            eta: arrival_s(d_line, v.speed, seg.speed_limit, class.acceleration()),
            wait: trip.map_or(0, |t| t.wait_ticks),
            go_before: v.go,
            to: st.to,
            to_forward: st.to_forward,
            to_lane: mv.to_lane,
            exit_key: lane_key(st.to, st.to_forward, mv.to_lane),
            exit_start,
            exit_stop,
            permit: false,
            held_by_box: false,
            reaches: d_line <= reach,
            pocket_cars: if seg.kind.pocket_lane().is_some_and(|pl| v.lane >= pl) {
                queues.on_lane[k as usize]
            } else {
                0
            },
            courtesy: false,
            pocket_room: pockets
                .get(key_index(s))
                .map_or(0, |p| (p[usize::from(!v.forward)] / balance::VEHICLE_SPACING_M) as u16),
        });
    }
    // By node, then lane order: the fronts were found in lane order, so a
    // count of them by node puts them in place (the records are large: each
    // is copied once).
    let mut start = vec![0u32; roads.nodes.slot_count() + 1];
    for f in &fronts {
        start[key_index(f.node) + 1] += 1;
    }
    for k in 1..start.len() {
        start[k] += start[k - 1];
    }
    let mut place = vec![0u32; fronts.len()];
    for (i, f) in fronts.iter().enumerate() {
        let at = &mut start[key_index(f.node)];
        place[*at as usize] = i as u32;
        *at += 1;
    }
    let fronts: Vec<Front> = place.iter().map(|&i| fronts[i as usize]).collect();
    let mut front_of = vec![usize::MAX; cars.len()];
    for (p, f) in fronts.iter().enumerate() {
        front_of[f.idx] = p;
    }
    (fronts, front_of)
}

/// Advance every signal by the demand of the fronts and of the people
/// waiting at its crossings (`walk_calls`).
#[inline(never)]
pub(super) fn call_signals(
    net: &Net<'_>,
    traffic: &mut TrafficState,
    vehicles: &crate::idmap::IdMap<VehicleId, traffic::Vehicle>,
    fronts: &[Front],
    queues: &Queues,
    walk_calls: &[(usize, u8)],
) {
    let (rear, rear_speed, cars) = (&queues.rear, &queues.rear_speed, &queues.cars);
    let _ = &queues.rear_half;
    // A car whose exit lane is jammed (its last car standing with no room
    // behind it) does not call for green: the light serves those who can go
    // instead of showing green to a queue that cannot move.
    let can_go: Vec<bool> = fronts
        .iter()
        .map(|f| {
            let r = rear[f.exit_key];
            !(r.is_finite()
                && rear_speed[f.exit_key] < balance::WAIT_SPEED
                && r - f.exit_start - queues.rear_half[f.exit_key] < f.room_m + balance::VEHICLE_SPACING_M)
        })
        .collect();
    // Cars within detection of the line in each front's lane (a platoon
    // holds its green; a car or two arriving does not against a queue).
    let near_cars: Vec<u16> = fronts
        .iter()
        .map(|f| {
            let (k, p, _) = cars[f.idx];
            let stop = p + f.d_line;
            cars[f.idx..]
                .iter()
                .take_while(|c| c.0 == k && stop - c.1 <= balance::SIGNAL_DETECT_M)
                .count()
                .min(u16::MAX as usize) as u16
        })
        .collect();
    // A vehicle with its lights on in a front's lane, within twice the
    // detection range: its arm gets the green (`junction::tick_signal`).
    let any_siren = vehicles.values().any(|v| v.siren);
    let sirens: Vec<bool> = fronts
        .iter()
        .map(|f| {
            if !any_siren {
                return false;
            }
            let (k, p, _) = cars[f.idx];
            let stop = p + f.d_line;
            cars[f.idx..]
                .iter()
                .take_while(|c| c.0 == k && stop - c.1 <= 2.0 * balance::SIGNAL_DETECT_M)
                .any(|c| vehicles.get(c.2).is_some_and(|v| v.siren))
        })
        .collect();
    tick_signals(
        traffic,
        net.roads,
        fronts,
        &can_go,
        &near_cars,
        &sirens,
        &queues.boxed,
        walk_calls,
        net.now,
    );
}

//! Driving: lanes, lane changes, junction boxes, signals and priority.
//!
//! Per tick, in this order:
//! 1. Lane changes on multi-lane roads: into the lane the next turn needs
//!    (left lane for left turns, kerb lane for right turns) when close to
//!    the junction, otherwise keep right unless a slow queue ahead can be
//!    overtaken. A change needs a safe gap ahead and behind in the target
//!    lane; `lane_shift` lets renderers ease the car across.
//! 2. Signals advance (actuated by the cars approaching them).
//! 3. Junction entry: the front car of each lane that is close to its stop
//!    line asks to enter the box for its movement. It may only when
//!    * no car inside the box is on a conflicting movement,
//!    * its out-lane has room for it beyond the box (nobody enters a
//!      junction they cannot leave, so a blocked exit never blocks the box),
//!    * the control allows it: green (yellow only when too close to stop);
//!      permissive left turns and give-way approaches yield to conflicting
//!      cars with precedence that would arrive within the critical gap.
//!
//!    Cars are processed in precedence order per junction and each entry
//!    counts at once, so two conflicting cars never enter together.
//! 4. Cars in boxes follow their movement curve (and the car ahead on it)
//!    and join their out-lane at its start; cars on lanes follow the car
//!    ahead, stop at the line when not allowed in, slow for turns.
//! 5. Last resorts: a car stuck inside a box (only possible after a road
//!    edit) is moved out or removed (`deadlocks_resolved`); a car stuck in
//!    a queue for `STUCK_REMOVE_AFTER_S` gives up (`stuck_removed`).

use crate::derived::Access;
use crate::idmap::key_index;
use crate::junction::{Aspect, JunctionControl, JunctionState, Turn};
use crate::roads::{NodeId, RoadNetwork, RoadSegment, SegmentId};
use crate::traffic::{self, DT, Ended, JunctionMove, TrafficState, TripEnd, VehicleId, secs_to_ticks};
use crate::{World, balance};

mod lanes;
mod rules;
mod signals;
mod tables;
use lanes::*;
pub use rules::*;
use signals::*;
pub use tables::*;

/// Lanes per direction the lane index space allows (two through lanes and
/// an avenue's turn pocket).
const LANE_SLOTS: usize = 3;

pub(crate) fn step(world: &mut World, ended: &mut Vec<Ended>) {
    let now = world.time.tick;
    // People waiting at signalled crossings call their phase (`walk`).
    let walk_calls = crate::walk::calls(world);
    // Stop lines for the current junction geometry.
    ensure_tables(world);

    // Vehicles that lost their road.
    let lost: Vec<VehicleId> = world
        .vehicles
        .iter()
        .filter(|(_, v)| v.segment.is_none_or(|s| !world.roads.segments.contains_key(s)))
        .map(|(id, _)| id)
        .collect();
    for id in lost {
        traffic::remove_vehicle(world, id, TripEnd::Vanished, ended);
    }

    // Lane choices are made every other tick (a car decides a twentieth
    // of a second later; half the cost).
    if now.is_multiple_of(2) {
        lane_changes(world);
    }

    let World {
        roads,
        vehicles,
        traffic,
        cache,
        walking,
        parking,
        ..
    } = world;
    let roads: &RoadNetwork = roads;
    let walking: &crate::walk::Walking = walking;
    let traffic: &mut TrafficState = traffic;
    let setbacks_vec: Vec<[f32; 2]> = std::mem::take(&mut cache.setbacks);
    let setbacks: &[[f32; 2]] = &setbacks_vec;
    let pockets_vec: Vec<[f32; 2]> = std::mem::take(&mut cache.pockets);
    let pockets: &[[f32; 2]] = &pockets_vec;
    let nkeys = roads.segments.slot_count() * 2 * LANE_SLOTS;

    // Lane lists (front first) and box lists.
    let mut cars: Vec<(u32, f32, VehicleId)> = Vec::with_capacity(vehicles.len());
    let mut boxed: Vec<(u32, u16, f32, VehicleId)> = Vec::new();
    for (id, v) in vehicles.iter() {
        let s = v.segment.expect("checked");
        match &v.junction {
            Some(jm) => boxed.push((key_index(jm.node) as u32, jm.movement, jm.distance, id)),
            None => cars.push((lane_key(s, v.forward, v.lane) as u32, v.progress, id)),
        }
    }
    // By lane, front first (descending progress), then id: one integer key.
    cars.sort_unstable_by_key(|c| (((c.0 as u64) << 32) | !ordered_bits(c.1) as u64, c.2));
    boxed.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(b.2.total_cmp(&a.2))
            .then(a.3.cmp(&b.3))
    });
    let mut rear = vec![f32::INFINITY; nkeys];
    let mut rear_speed = vec![0.0f32; nkeys];
    let mut on_lane = vec![0u16; nkeys];
    // Progress of the front car of each lane.
    let mut lane_front = vec![f32::NEG_INFINITY; nkeys];
    for &(k, p, id) in &cars {
        on_lane[k as usize] = on_lane[k as usize].saturating_add(1);
        lane_front[k as usize] = lane_front[k as usize].max(p);
        let r = &mut rear[k as usize];
        if p < *r {
            *r = p;
            rear_speed[k as usize] = vehicles[id].speed;
        }
    }
    // Cars inside boxes by the lane they came from (key, distance in).
    let mut box_from: Vec<(usize, f32)> = boxed
        .iter()
        .map(|b| {
            let v = &vehicles[b.3];
            let jm = v.junction.expect("boxed");
            (lane_key(jm.from, v.forward, jm.from_lane), jm.distance)
        })
        .collect();
    box_from.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    // Cars inside boxes heading for each out-lane.
    let mut inbox = vec![0u8; nkeys];
    for &(_, _, _, id) in &boxed {
        let jm = vehicles[id].junction.expect("boxed");
        let k = lane_key(jm.to, jm.to_forward, jm.to_lane);
        inbox[k] = inbox[k].saturating_add(1);
    }

    // Fronts close to their stop line.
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
        let reach = (v.speed + balance::ACCELERATION * DT) * DT + 0.02;
        fronts.push(Front {
            idx: i,
            node: st.node,
            arm: a as u8,
            movement: m,
            turn: mv.turn,
            d_line,
            back: stop_back_m(is_truck(trip)),
            speed: v.speed,
            eta: arrival_s(d_line, v.speed, seg.speed_limit),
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
                on_lane[k as usize]
            } else {
                0
            },
            courtesy: false,
            pocket_room: pockets
                .get(key_index(s))
                .map_or(0, |p| (p[usize::from(!v.forward)] / balance::VEHICLE_SPACING_M) as u16),
        });
    }
    fronts.sort_by_key(|f| (key_index(f.node), f.idx));
    let mut front_of = vec![usize::MAX; cars.len()];
    for (p, f) in fronts.iter().enumerate() {
        front_of[f.idx] = p;
    }

    // Signals. A car whose exit lane is jammed (its last car standing with
    // no room behind it) does not call for green: the light serves those
    // who can go instead of showing green to a queue that cannot move.
    let can_go: Vec<bool> = fronts
        .iter()
        .map(|f| {
            let r = rear[f.exit_key];
            !(r.is_finite()
                && rear_speed[f.exit_key] < balance::WAIT_SPEED
                && r - f.exit_start < balance::MIN_GAP_M + balance::VEHICLE_SPACING_M)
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
    tick_signals(traffic, roads, &fronts, &can_go, &near_cars, &boxed, &walk_calls, now);
    // Lanes whose front car waits at a red light: waiting there is normal
    // (a red can last a whole cycle), so it does not count towards giving
    // up.
    let mut held_by_red = vec![false; nkeys];

    // Entry decisions per junction.
    let mut b0 = 0;
    let mut k = 0;
    while k < fronts.len() {
        let node = fronts[k].node;
        let slot = key_index(node) as u32;
        let mut e = k;
        while e < fronts.len() && fronts[e].node == node {
            e += 1;
        }
        while b0 < boxed.len() && boxed[b0].0 < slot {
            b0 += 1;
        }
        let mut b1 = b0;
        while b1 < boxed.len() && boxed[b1].0 == slot {
            b1 += 1;
        }
        let denials = &mut cache.denials;
        let j = traffic.junction_states.get_mut(node).expect("front has a junction");
        // A roundabout: entering traffic gives way to the ring.
        if let Some(ring) = j.ring_geom.0.clone() {
            let j: &JunctionState = j;
            let mut ring_cars: Vec<crate::roundabout::RingCar> = boxed[b0..b1]
                .iter()
                .map(|b| {
                    let v = &vehicles[b.3];
                    let jm = v.junction.expect("boxed");
                    let half = stop_back_m(is_truck(traffic.trips.get(b.3))) - balance::STOP_LINE_M;
                    crate::roundabout::RingCar::new(j, jm.movement as usize, jm.distance, v.speed, half)
                })
                .collect();
            let mut order: Vec<usize> = (k..e).collect();
            order.sort_by(|&x, &y| {
                let (fx, fy) = (&fronts[x], &fronts[y]);
                fy.go_before
                    .cmp(&fx.go_before)
                    .then(fx.eta.total_cmp(&fy.eta))
                    .then(fx.idx.cmp(&fy.idx))
            });
            // (front, its car in `ring_cars`), and whether its exit had room.
            let mut let_in: Vec<(usize, usize)> = Vec::new();
            let mut rooms = vec![true; e - k];
            for fi in order {
                let f = fronts[fi];
                let half = f.back - balance::STOP_LINE_M;
                let mlen = j.movements[f.movement].length;
                let room = exit_room(roads, &f, mlen, &rear, &rear_speed, &on_lane, &inbox);
                rooms[fi - k] = room;
                // Let go and too close to stop: keeps going.
                let committed = f.go_before && f.speed * f.speed / (2.0 * balance::BRAKING) > f.d_line - f.back + 0.3;
                // A car not in its path's own lane (a turn pocket the ring
                // has no use for) waits while that lane has a car at the line.
                let car = &vehicles[cars[f.idx].2];
                let mv_lane = j.movements[f.movement].from_lane;
                let lane_busy = mv_lane != car.lane && {
                    let other = lane_key(car.segment.expect("on a lane"), car.forward, mv_lane);
                    lane_front[other] > car.progress + f.d_line - stop_back_m(false) - balance::MIN_GAP_M
                };
                let ok = committed
                    || (room
                        && !lane_busy
                        && crate::roundabout::may_enter(&ring, j, f.movement, f.d_line, f.speed, half, &ring_cars));
                fronts[fi].permit = ok;
                if ok {
                    let_in.push((fi, ring_cars.len()));
                    ring_cars.push(crate::roundabout::RingCar::new(j, f.movement, -f.d_line, f.speed, half));
                    if f.reaches {
                        inbox[f.exit_key] = inbox[f.exit_key].saturating_add(1);
                    }
                }
            }
            // Entries let in this tick give way to each other too: one whose
            // merge another's path passes too soon waits (unless it can no
            // longer stop).
            for &(fi, x) in &let_in {
                let f = fronts[fi];
                let committed = f.go_before && f.speed * f.speed / (2.0 * balance::BRAKING) > f.d_line - f.back + 0.3;
                if committed {
                    continue;
                }
                let others: Vec<crate::roundabout::RingCar> = ring_cars
                    .iter()
                    .enumerate()
                    .filter(|&(y, c)| y != x && c.movement != usize::MAX)
                    .map(|(_, c)| *c)
                    .collect();
                if !crate::roundabout::may_enter(&ring, j, f.movement, f.d_line, f.speed, ring_cars[x].half, &others) {
                    fronts[fi].permit = false;
                    ring_cars[x].movement = usize::MAX;
                    if f.reaches {
                        inbox[f.exit_key] = inbox[f.exit_key].saturating_sub(1);
                    }
                }
            }
            for fi in k..e {
                let f = fronts[fi];
                if f.permit {
                    if let Some(x) = cache.last_denial.get_mut(key_index(cars[f.idx].2)) {
                        *x = 255;
                    }
                } else if f.d_line < f.back + 1.0 {
                    let reason = if rooms[fi - k] { 3 } else { 1 };
                    denials[reason] += 1;
                    let slot = key_index(node);
                    if cache.node_denials.len() <= slot {
                        cache.node_denials.resize(slot + 1, [0; 4]);
                    }
                    cache.node_denials[slot][reason] += 1;
                    let vs = key_index(cars[f.idx].2);
                    if cache.last_denial.len() <= vs {
                        cache.last_denial.resize(vs + 1, 255);
                    }
                    cache.last_denial[vs] = reason as u8;
                }
            }
            b0 = b1;
            k = e;
            continue;
        }
        j.ensure_clear();
        // (movement, lane the car really came from, distance along)
        let mut occupied: Vec<(usize, usize, f32)> = boxed[b0..b1]
            .iter()
            .map(|b| {
                let v = &vehicles[b.3];
                let jm = v.junction.expect("boxed");
                (b.1 as usize, lane_key(jm.from, v.forward, jm.from_lane), jm.distance)
            })
            .collect();
        // Conflict with a car in the box: crossing / merging paths it has
        // not yet passed, or the same lane's paths taken by a car from
        // another lane (a car that could not reach its turning lane borrows
        // that lane's path).
        let clash = |j: &JunctionState, m: usize, lane: usize, o: (usize, usize, f32)| {
            j.blocks(o.0, o.2, m) || {
                let (a, b) = (&j.movements[m], &j.movements[o.0]);
                (a.from_arm, a.from_lane) == (b.from_arm, b.from_lane) && lane != o.1
            }
        };
        // Precedence order: class, then who was already let go, then the
        // platoon being served (a busy stream keeps going for a few cars
        // before the junction switches), then first come, first served.
        let in_batch = |f: &Front| {
            j.control == JunctionControl::Priority
                && j.phase_count < balance::PHASE_MAX_CARS
                && (f.arm == j.last_served
                    || j.arms.get(f.arm as usize).and_then(|a| a.opposite) == Some(j.last_served))
        };
        let all_way = j.control == JunctionControl::Priority && !j.arms.iter().any(|a| a.major);
        // All-way stops: the next driver sets off a moment after the box
        // empties (`clear_at`: last tick anyone was in it).
        if !occupied.is_empty() {
            j.clear_at = now;
        }
        let reacted = now >= j.clear_at + secs_to_ticks(balance::ALL_WAY_REACTION_S);
        // Courtesy: a minor-road car that has waited long at its line is let
        // in when every conflicting car with priority is creeping (on an
        // avenue or a priority street alike: in a town of streets the main
        // streets' queues held side streets until their cars gave up).
        let has_major = j.arms.iter().any(|a| a.major);
        if j.control == JunctionControl::Priority && !all_way && has_major {
            let long = secs_to_ticks(balance::COURTESY_WAIT_S) as u32;
            for x in k..e {
                let f = &fronts[x];
                if f.wait < long || f.d_line > f.back + 1.0 || class(j, f) >= 2 {
                    continue;
                }
                let creeping = (k..e).all(|y| {
                    let o = &fronts[y];
                    y == x
                        || !j.conflict(f.movement, o.movement)
                        || class(j, o) <= class(j, f)
                        || o.speed < balance::COURTESY_SPEED
                });
                fronts[x].courtesy = creeping;
            }
        }
        let mut order: Vec<usize> = (k..e).collect();
        order.sort_by(|&x, &y| {
            let (fx, fy) = (&fronts[x], &fronts[y]);
            if all_way {
                // All-way stop: whoever has stood at the line longest goes
                // first (cars already let go keep their turn).
                return fy
                    .go_before
                    .cmp(&fx.go_before)
                    .then(at_stop(fy).cmp(&at_stop(fx)))
                    .then(fy.wait.cmp(&fx.wait))
                    .then(fx.eta.total_cmp(&fy.eta))
                    .then(fx.idx.cmp(&fy.idx));
            }
            // Committed first: a car let go last tick is pulling up to its
            // line and keeps its turn (it stops behind the line, so it needs
            // a moment to get there; taking the turn back would stall it).
            // Two cars both let go (side by side, merging): the one nearer
            // its line keeps going first (a key that does not flip while
            // they creep, unlike the arrival time).
            let both_go = fx.go_before && fy.go_before;
            fy.go_before
                .cmp(&fx.go_before)
                .then(class(j, fy).cmp(&class(j, fx)))
                .then(if both_go {
                    (fx.d_line - fx.back).total_cmp(&(fy.d_line - fy.back))
                } else {
                    std::cmp::Ordering::Equal
                })
                .then(in_batch(fy).cmp(&in_batch(fx)))
                .then(fx.eta.total_cmp(&fy.eta))
                .then(fy.wait.cmp(&fx.wait))
                .then(fx.idx.cmp(&fy.idx))
        });
        for (rank, &fi) in order.iter().enumerate() {
            let f = fronts[fi];
            let my_lane = cars[f.idx].0 as usize;
            let mut ok = !occupied.iter().any(|&o| clash(j, f.movement, my_lane, o));
            let box_blocked = !ok;
            // A car that could not reach its turning lane takes that lane's
            // path: only while no car waits at that lane's stop line.
            let mv_lane = j.movements[f.movement].from_lane;
            let car = &vehicles[cars[f.idx].2];
            if ok && mv_lane != car.lane {
                let other = lane_key(car.segment.expect("on a lane"), car.forward, mv_lane);
                let stop = car.progress + f.d_line;
                if lane_front[other] > stop - stop_back_m(false) - balance::MIN_GAP_M {
                    ok = false;
                }
            }
            // Room beyond the box.
            if ok {
                let mlen = j.movements[f.movement].length;
                ok = exit_room(roads, &f, mlen, &rear, &rear_speed, &on_lane, &inbox);
            }
            if ok {
                ok = match j.control {
                    JunctionControl::Signal => match j.movement_aspect(f.movement) {
                        Some(Aspect::Green) => true,
                        Some(Aspect::Yellow) => {
                            (f.speed * f.speed / (2.0 * balance::BRAKING) > f.d_line + 0.5 && f.speed > 1.0)
                                // A permissive left turner waiting at the
                                // line clears out at the end of green.
                                || (matches!(f.turn, Turn::Left)
                                    && !j.protected(f.movement)
                                    && f.d_line < f.back + 1.0
                                    && f.speed < balance::STOP_SIGN_SPEED)
                        }
                        _ => false,
                    },
                    // (Roundabouts decide above.)
                    JunctionControl::Roundabout => true,
                    // All-way stop (no major road): every car halts at
                    // the line before it goes; once let go it pulls up to
                    // the line and in (it stands a little back from it).
                    JunctionControl::Priority => {
                        j.arms.iter().any(|a| a.major)
                            || f.go_before
                            || (at_stop(&f) && (reacted || !occupied.is_empty()))
                    }
                };
            }
            // People on the zebras it would cross (walk.rs).
            if ok
                && let Some(ci) = crate::walk::blocks_entry(
                    walking,
                    roads,
                    node,
                    f.arm,
                    j.arm_of(f.to).map(|b| b as u8),
                    j.control == JunctionControl::Signal,
                )
            {
                ok = false;
                if f.speed < balance::WAIT_SPEED && f.d_line < f.back + 2.0 {
                    // Diagnostics: entering at signals / elsewhere, by the
                    // zebra of its own arm or the one it turns onto.
                    let own = crate::walk::held_at(walking, roads, node, f.arm, true);
                    let k = usize::from(j.control != JunctionControl::Signal) + if own { 0 } else { 5 };
                    cache.walk_holds[k] += 1;
                    cache.walk_waits.push(ci);
                }
            }
            if ok {
                // Yield to conflicting cars with precedence arriving soon.
                let mine = class(j, &f);
                for &oi in &order[..rank] {
                    let o = &fronts[oi];
                    if !j.conflict(f.movement, o.movement) {
                        continue;
                    }
                    // All-way stop: nobody jumps the turn of a conflicting
                    // car that has waited longer, even while the box keeps
                    // it waiting.
                    if all_way && at_stop(o) && !f.go_before {
                        ok = false;
                        break;
                    }
                    if j.control == JunctionControl::Signal && j.movement_aspect(o.movement) != Some(Aspect::Green) {
                        continue;
                    }
                    let theirs = class(j, o);
                    // A car with precedence waiting at its line only for the
                    // box to clear goes next: nobody of lower precedence
                    // slips in ahead of it (a chain of permissive left turns
                    // would otherwise starve the oncoming stream).
                    if o.held_by_box && theirs > mine && o.d_line < o.back + 1.5 {
                        ok = false;
                        break;
                    }
                    if !(o.go_before || o.permit) {
                        continue;
                    }
                    let gap = gap_s(j, mine, theirs);
                    // Earlier in the order and arriving before this one
                    // could clear; a car already let go ahead of it always.
                    let blocks = (o.go_before && f.go_before) || o.eta < f.eta + gap;
                    if blocks {
                        ok = false;
                        break;
                    }
                }
            }
            fronts[fi].permit = ok;
            fronts[fi].held_by_box = box_blocked && !ok;
            if !ok && j.control == JunctionControl::Signal && j.movement_aspect(f.movement) != Some(Aspect::Green) {
                held_by_red[my_lane] = true;
            }
            if ok {
                let vs = key_index(cars[f.idx].2);
                if let Some(x) = cache.last_denial.get_mut(vs) {
                    *x = 255;
                }
            }
            if !ok && f.d_line < f.back + 1.0 {
                let reason = if j.control == JunctionControl::Signal
                    && !matches!(j.movement_aspect(f.movement), Some(Aspect::Green | Aspect::Yellow))
                {
                    2
                } else if occupied.iter().any(|&o| clash(j, f.movement, my_lane, o)) {
                    0
                } else {
                    let room = rear[f.exit_key] - f.exit_start;
                    if rear[f.exit_key].is_finite()
                        && room < balance::VEHICLE_SPACING_M * inbox[f.exit_key] as f32 + balance::MIN_GAP_M
                    {
                        1
                    } else {
                        3
                    }
                };
                denials[reason] += 1;
                let slot = key_index(node);
                if cache.node_denials.len() <= slot {
                    cache.node_denials.resize(slot + 1, [0; 4]);
                }
                cache.node_denials[slot][reason] += 1;
                let vs = key_index(cars[f.idx].2);
                if cache.last_denial.len() <= vs {
                    cache.last_denial.resize(vs + 1, 255);
                }
                cache.last_denial[vs] = reason as u8;
            }
            if ok && f.reaches {
                occupied.push((f.movement, my_lane, 0.0));
                inbox[f.exit_key] = inbox[f.exit_key].saturating_add(1);
            }
        }
        let _ = j;
        b0 = b1;
        k = e;
    }

    // Move cars inside boxes.
    let mut done: Vec<(VehicleId, TripEnd)> = Vec::new();
    let mut i = 0;
    while i < boxed.len() {
        let (slot, mv, _, _) = boxed[i];
        // Roundabouts: every car of the ring at once.
        let node = vehicles[boxed[i].3].junction.expect("boxed").node;
        if let Some(ring) = traffic.junction_states.get(node).and_then(|j| j.ring_geom.0.clone()) {
            let mut e = i;
            while e < boxed.len() && boxed[e].0 == slot {
                e += 1;
            }
            let j = traffic.junction_states.get(node).expect("ring junction");
            let ids: Vec<VehicleId> = boxed[i..e].iter().map(|b| b.3).collect();
            let ring_cars: Vec<crate::roundabout::RingCar> = ids
                .iter()
                .map(|&id| {
                    let v = &vehicles[id];
                    let jm = v.junction.expect("boxed");
                    let half = stop_back_m(is_truck(traffic.trips.get(id))) - balance::STOP_LINE_M;
                    crate::roundabout::RingCar::new(j, jm.movement as usize, jm.distance, v.speed, half)
                })
                .collect();
            let free = crate::roundabout::free_ahead(&ring, j, &ring_cars);
            for (x, &id) in ids.iter().enumerate() {
                let hold = crate::roundabout::crossing_hold(&ring, j, &ring_cars[x], &ring_cars);
                let truck = is_truck(traffic.trips.get(id));
                let v = &mut vehicles[id];
                let mut jm = v.junction.expect("boxed");
                let Some(m) = j.movements.get(jm.movement as usize) else {
                    continue;
                };
                let Some(path) = m.ring_path() else { continue };
                let exit_seg = &roads.segments[jm.to];
                let (exit_start, _) = lane_range(setbacks, jm.to, jm.to_forward, exit_seg.length);
                let ek = lane_key(jm.to, jm.to_forward, jm.to_lane);
                let lane_v = ring.size.lane_speed(path.ring_lane) * if truck { balance::RING_TRUCK_SPEED } else { 1.0 };
                let mut target = if jm.distance < path.entry_len + path.arc_len {
                    lane_v
                } else {
                    // Leaving: speeding up to the road's limit.
                    let out = jm.distance - path.entry_len - path.arc_len;
                    (lane_v + out * 0.8).min(exit_seg.speed_limit)
                } * driver(v.seed);
                let f = free[x];
                if f.is_finite() {
                    target = target.min(f / balance::RING_HEADWAY_S).min(stop_speed(f - 0.2));
                }
                if let Some(h) = hold {
                    target = target.min(stop_speed(h));
                }
                // People on the zebra of its exit: stop between the ring and
                // the zebra, a car length out (walk.rs).
                if crate::walk::ring_exit_held(walking, roads, jm.node, jm.to) {
                    let half = if truck {
                        balance::TRUCK_BODY_M[0]
                    } else {
                        balance::CAR_BODY_M[0]
                    } * 0.5;
                    let stop =
                        m.length + balance::RING_ZEBRA_M - balance::ZEBRA_WIDTH_M * 0.5 - balance::STOP_LINE_M - half;
                    if jm.distance <= stop + 0.05 {
                        target = target.min(stop_speed(stop - jm.distance));
                    }
                }
                if rear[ek].is_finite() {
                    let hw = headway_of(exit_seg.kind);
                    target = target.min(follow_speed(m.length - jm.distance + rear[ek] - exit_start, hw));
                }
                let speed = (v.speed + balance::ACCELERATION * DT).min(target).max(0.0);
                v.braking = speed + 0.01 < v.speed;
                v.speed = speed;
                jm.distance += speed * DT;
                if jm.distance >= m.length {
                    let over = jm.distance - m.length;
                    v.junction = None;
                    v.segment = Some(jm.to);
                    v.forward = jm.to_forward;
                    v.lane = jm.to_lane;
                    v.lane_shift = 0.0;
                    let mut p = exit_start + over;
                    if rear[ek].is_finite() {
                        p = p.min((rear[ek] - balance::MIN_GAP_M).max(exit_start));
                    }
                    v.progress = p.min(exit_seg.length);
                    if v.route.first() == Some(&jm.to) {
                        v.route.remove(0);
                    }
                    traffic::set_pose(roads, v);
                    rear[ek] = rear[ek].min(v.progress);
                } else {
                    let (p, d) = m.pose_at(jm.distance);
                    v.pos = p;
                    v.heading = libm::atan2f(d[1], d[0]);
                    v.junction = Some(jm);
                }
            }
            i = e;
            continue;
        }
        let mut lead: Option<f32> = None;
        while i < boxed.len() && boxed[i].0 == slot && boxed[i].1 == mv {
            let id = boxed[i].3;
            let v = &mut vehicles[id];
            let mut jm = v.junction.expect("boxed");
            let Some(j) = traffic.junction_states.get(jm.node) else {
                i += 1;
                continue;
            };
            let Some(m) = j.movements.get(jm.movement as usize) else {
                i += 1;
                continue;
            };
            let exit_seg = &roads.segments[jm.to];
            let (exit_start, _) = lane_range(setbacks, jm.to, jm.to_forward, exit_seg.length);
            let mut target = turn_speed(m.turn, exit_seg.speed_limit) * driver(v.seed);
            let ek = lane_key(jm.to, jm.to_forward, jm.to_lane);
            let hw = headway_of(exit_seg.kind);
            match lead {
                Some(d) => target = target.min(follow_speed(d - jm.distance, hw)),
                None => {
                    if rear[ek].is_finite() {
                        target = target.min(follow_speed(m.length - jm.distance + rear[ek] - exit_start, hw));
                    }
                }
            }
            // People on the zebra it turns onto: wait short of it (walk.rs).
            if let Some(b) = j.arm_of(jm.to)
                && crate::walk::held_at(walking, roads, jm.node, b as u8, false)
            {
                let half = stop_back_m(is_truck(traffic.trips.get(id))) - balance::STOP_LINE_M;
                let near = m.length - balance::ZEBRA_INSET_M - balance::ZEBRA_WIDTH_M;
                if jm.distance + half <= near {
                    target = target.min(stop_speed(near - balance::STOP_LINE_M - half - jm.distance));
                    cache.walk_holds[2] += 1;
                }
            }
            let speed = (v.speed + balance::ACCELERATION * DT).min(target).max(0.0);
            v.braking = speed + 0.01 < v.speed;
            v.speed = speed;
            jm.distance += speed * DT;
            if jm.distance >= m.length {
                let over = jm.distance - m.length;
                v.junction = None;
                v.segment = Some(jm.to);
                v.forward = jm.to_forward;
                v.lane = jm.to_lane;
                v.lane_shift = 0.0;
                let mut p = exit_start + over;
                if rear[ek].is_finite() {
                    p = p.min((rear[ek] - balance::MIN_GAP_M).max(exit_start));
                }
                v.progress = p.min(exit_seg.length);
                if v.route.first() == Some(&jm.to) {
                    v.route.remove(0);
                }
                traffic::set_pose(roads, v);
                rear[ek] = rear[ek].min(v.progress);
                lead = None;
            } else {
                let (p, d) = m.pose_at(jm.distance);
                v.pos = p;
                v.heading = libm::atan2f(d[1], d[0]);
                v.junction = Some(jm);
                lead = Some(jm.distance);
            }
            i += 1;
        }
    }

    // Cars still easing out of a lane, by that lane: followers there keep
    // their distance until the change is done.
    let mut ghosts: Vec<(u32, f32)> = cars
        .iter()
        .filter_map(|&(_, p, id)| {
            let v = &vehicles[id];
            if v.lane_shift.abs() <= 0.05 {
                return None;
            }
            let old = if v.lane_shift > 0.0 {
                v.lane.saturating_add(1)
            } else {
                v.lane.saturating_sub(1)
            };
            Some((lane_key(v.segment?, v.forward, old) as u32, p))
        })
        .collect();
    // Zip merging: a slow car that must change lanes for its next turn
    // (a standing queue leaves no gap) asks for one; the car behind it in
    // the lane it needs holds back a car's length so it can move over.
    for &(_, p, id) in &cars {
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
            ghosts.push((lane_key(s, v.forward, want) as u32, p - balance::MERGE_ROOM_M));
        }
    }
    ghosts.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));

    // Move cars on lanes, lane by lane, front to back.
    let mut entered: Vec<VehicleId> = Vec::new();
    let mut i = 0;
    while i < cars.len() {
        let key = cars[i].0;
        let mut leader: Option<f32> = None;
        while i < cars.len() && cars[i].0 == key {
            let id = cars[i].2;
            let front = fronts.get(front_of[i]).copied();
            let v = &mut vehicles[id];
            let s = v.segment.expect("checked");
            let seg = &roads.segments[s];
            let len = seg.length;
            let (_, stop) = lane_range(setbacks, s, v.forward, len);
            // Congestion shows up through car following and the stop lines;
            // the volume-delay curve is a routing estimate only (applied
            // here too it slowed every car on a segment with a queue at its
            // far end).
            let mut target = seg.speed_limit * driver(v.seed);
            let hw = headway_of(seg.kind);
            let trip = traffic.trips.get(id);
            let mut arrive_at: Option<f32> = None;
            if v.route.is_empty() {
                let dest: Option<Access> = trip.and_then(|t| if t.needs_route { None } else { t.dest });
                match dest {
                    Some(d) if d.segment == s => {
                        let at = if v.forward { d.from_a } else { len - d.from_a };
                        arrive_at = Some(at.clamp(v.progress.min(stop), stop));
                    }
                    _ if trip.is_none() => arrive_at = Some(stop),
                    _ => {}
                }
            }
            let mut enter: Option<Front> = None;
            // Half way through a lane change the car is still partly in the
            // lane it left: keep the distance to the car ahead there too.
            if v.lane_shift.abs() > 0.05 {
                let old = if v.lane_shift > 0.0 {
                    v.lane.saturating_add(1)
                } else {
                    v.lane.saturating_sub(1)
                };
                let ok = lane_key(s, v.forward, old) as u32;
                let lo = cars.partition_point(|c| c.0 < ok);
                let hi = cars.partition_point(|c| c.0 <= ok);
                let mut ahead: Option<f32> = None;
                for c in &cars[lo..hi] {
                    if c.1 > v.progress {
                        ahead = Some(c.1);
                    } else {
                        break;
                    }
                }
                if let Some(p) = ahead {
                    target = target.min(follow_speed(p - v.progress, hw));
                }
            }
            {
                let lo = ghosts.partition_point(|g| g.0 < key || (g.0 == key && g.1 <= v.progress));
                if let Some(&(gk, gp)) = ghosts.get(lo)
                    && gk == key
                {
                    target = target.min(follow_speed(gp - v.progress, hw));
                }
            }
            // A left turner in the inner lane that has not got into its
            // turn pocket (full) waits at the pocket's entry: the queue
            // spills back into the inner lane.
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
            if let Some((near, far, held)) = crate::walk::zebra_ahead(walking, s, v.forward, len, v.progress) {
                let half = stop_back_m(is_truck(trip)) - balance::STOP_LINE_M;
                if v.progress + half <= near + 0.05 {
                    let full = leader.is_some_and(|lp| lp - balance::CAR_BODY_M[0] < far + 1.0);
                    if held || full {
                        target = target.min(stop_speed(near - balance::STOP_LINE_M - half - v.progress));
                        cache.walk_holds[if held { 3 } else { 4 }] += 1;
                    }
                }
            }
            if let Some(lp) = leader {
                target = target.min(follow_speed(lp - v.progress, hw));
                if let Some(a) = arrive_at {
                    target = target.min(stop_speed(a - v.progress + 0.3));
                }
            } else if let Some(a) = arrive_at {
                target = target.min(stop_speed(a - v.progress + 0.3));
            } else if let Some(f) = front {
                let j = traffic.junction_states.get(f.node).expect("front junction");
                let m = &j.movements[f.movement];
                let tv = match j.ring_geom.0.as_ref() {
                    Some(ring) => crate::roundabout::path_speed(ring, j, f.movement),
                    None => turn_speed(f.turn, roads.segments[f.to].speed_limit),
                };
                target = target.min((tv * tv + 2.0 * balance::BRAKING * f.d_line).sqrt());
                if f.permit {
                    // The nearest car ahead from this lane inside the box,
                    // else the rear of the out-lane.
                    let mut gap = f32::INFINITY;
                    let here = key as usize;
                    let at = box_from.partition_point(|b| b.0 < here);
                    if let Some(&(k, d)) = box_from.get(at)
                        && k == here
                    {
                        // Sorted by distance: the first is the nearest.
                        gap = f.d_line + d;
                    }
                    if gap.is_infinite() && rear[f.exit_key].is_finite() {
                        gap = f.d_line + m.length + rear[f.exit_key] - f.exit_start;
                    }
                    if gap.is_finite() {
                        target = target.min(follow_speed(gap, hw));
                    }
                    if f.reaches {
                        enter = Some(f);
                    }
                } else {
                    target = target.min(stop_speed(f.d_line - f.back));
                    // At a roundabout the car just let in from this lane may
                    // stand right beyond the line: keep the gap to it.
                    if j.ring_geom.0.is_some() {
                        let here = key as usize;
                        let at = box_from.partition_point(|b| b.0 < here);
                        if let Some(&(k, d)) = box_from.get(at)
                            && k == here
                        {
                            target = target.min(follow_speed(f.d_line + d, hw));
                        }
                    }
                    // A car standing just beyond a short box (a bend, a join
                    // of curves) is closer than the stop line: keep the gap.
                    if rear[f.exit_key].is_finite() {
                        target = target.min(follow_speed(f.d_line + m.length + rear[f.exit_key] - f.exit_start, hw));
                    }
                }
            } else {
                // Junction too far to decide, or no way on: stop at the line.
                target = target.min(stop_speed(stop - v.progress - stop_back_m(is_truck(trip))));
            }
            let speed = (v.speed + balance::ACCELERATION * DT).min(target).max(0.0);
            v.braking = speed + 0.01 < v.speed;
            v.go = front.is_some_and(|f| f.permit);
            let mut adv = speed * DT;
            v.speed = speed;
            let mut finished: Option<TripEnd> = None;
            if let Some(a) = arrive_at
                && v.progress + adv >= a - 0.05
            {
                // Parking: the car stands at the kerb for a moment before it
                // is gone (on a one-lane street everyone behind waits; on
                // an avenue they pass in the other lane).
                // (Parallel parking into a kerb bay takes a few seconds,
                // `parking`; the cars behind wait.)
                let kerb = trip
                    .and_then(|t| t.citizen)
                    .and_then(|c| parking.trips.get(&c))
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
                if trip.is_none_or(|t| t.wait_ticks >= dwell) {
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
                        let m = &j.movements[f.movement];
                        let over = (v.progress + adv - stop).max(0.0);
                        v.progress = stop;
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
                        entered.push(id);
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
                        leader = Some(stop + jm.distance);
                    }
                    _ => {
                        if v.progress + adv > stop {
                            adv = (stop - v.progress).max(0.0);
                            v.speed = adv / DT;
                        }
                        v.progress += adv;
                        traffic::set_pose(roads, v);
                        leader = Some(v.progress);
                    }
                }
            } else {
                leader = Some(v.progress);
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
                done.push((id, f));
            }
            i += 1;
        }
    }

    // Time stuck inside a box counts from entering it.
    for id in entered {
        if let Some(t) = traffic.trips.get_mut(id) {
            t.wait_ticks = 0;
        }
    }
    // Waiting, re-planning, giving up; deadlocks inside boxes.
    let replan_ticks = secs_to_ticks(balance::REPLAN_AFTER_WAIT_S) as u32;
    let stuck_ticks = secs_to_ticks(balance::STUCK_REMOVE_AFTER_S) as u32;
    let box_stuck_ticks = secs_to_ticks(balance::BOX_DEADLOCK_S) as u32;
    let mut unbox: Vec<VehicleId> = Vec::new();
    for (id, v) in vehicles.iter() {
        if done.iter().any(|d| d.0 == id) {
            continue;
        }
        let Some(t) = traffic.trips.get_mut(id) else { continue };
        let at_red = v.junction.is_none()
            && v.segment.is_some_and(|s| {
                held_by_red
                    .get(lane_key(s, v.forward, v.lane))
                    .copied()
                    .unwrap_or(false)
            });
        if v.speed >= balance::WAIT_SPEED {
            t.wait_ticks = 0;
        } else if !at_red || now.is_multiple_of(2) {
            // At a red light the timer runs at half speed: giving up takes
            // twice `STUCK_REMOVE_AFTER_S`, longer than any signal cycle.
            t.wait_ticks += 1;
        }
        if v.junction.is_some() && t.wait_ticks >= box_stuck_ticks {
            unbox.push(id);
        } else if t.wait_ticks >= stuck_ticks {
            let secs = (now - t.requested_tick.min(now)) as f32 * DT;
            done.push((id, TripEnd::GaveUp(secs)));
            traffic.stuck_removed += 1;
            if let Some(s) = v.segment
                && let Some(seg) = roads.segments.get(s)
            {
                let (_, stop) = lane_range(setbacks, s, v.forward, seg.length);
                if cache.gave_up.len() < 100_000 {
                    cache.gave_up.push((now, s, v.forward, stop - v.progress, v.lane));
                }
                let r = cache.last_denial.get(key_index(id)).copied().unwrap_or(255);
                cache.gave_up_reasons[(r as usize).min(4)] += 1;
            }
        } else if t.wait_ticks > 0 && t.wait_ticks.is_multiple_of(replan_ticks) && !t.queued && v.junction.is_none() {
            t.queued = true;
            traffic.replan.push_back(id);
        }
    }
    for id in unbox {
        traffic.deadlocks_resolved += 1;
        let secs = traffic
            .trips
            .get(id)
            .map_or(0.0, |t| (now - t.requested_tick.min(now)) as f32 * DT);
        done.push((id, TripEnd::GaveUp(secs)));
    }
    // Where the cars are, for the people at zebras (walk.rs; a car that
    // changed lanes or entered a box this tick is still found by its
    // junction).
    cache.walk_lanes.clear();
    cache
        .walk_lanes
        .extend(cars.iter().map(|c| (c.0 / (2 * LANE_SLOTS as u32), c.2)));
    cache.walk_boxed.clear();
    cache.walk_boxed.extend(boxed.iter().map(|b| (b.0, b.3)));
    world.cache.setbacks = setbacks_vec;
    world.cache.pockets = pockets_vec;
    for (id, f) in done {
        traffic::remove_vehicle(world, id, f, ended);
    }
}

/// Lateral offset of a vehicle from the centre line, metres to the right of
/// travel, including an unfinished lane change.
pub fn lane_offset(kind: crate::RoadKind, lane: u8, shift: f32) -> f32 {
    let here = kind.lane_offset_m(lane);
    if shift > 0.0 {
        here + shift * (kind.lane_offset_m(lane.saturating_add(1)) - here)
    } else if shift < 0.0 {
        here - shift * (kind.lane_offset_m(lane.saturating_sub(1)) - here)
    } else {
        here
    }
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

//! Phase 4 of a driving tick: which fronts may enter their junction box. Per junction, in precedence order, each
//! entry counting at once; at a roundabout the entering cars give way to the ring.

use super::*;

/// Decide every front's entry (`Front::permit`, `held_by_box`). Returns, by
/// lane key, whether that lane's front car waits at a red light (waiting
/// there does not count towards giving up).
#[inline(never)]
pub(super) fn decide(
    net: &Net<'_>,
    traffic: &mut TrafficState,
    cache: &mut crate::derived::Derived,
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
    fronts: &mut [Front],
    queues: &mut Queues,
    mut held_by_red: LaneTable<bool>,
) -> LaneTable<bool> {
    let boxed = std::mem::take(&mut queues.boxed);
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
        let j = traffic.junction_states.get_mut(node).expect("front has a junction");
        if let Some(ring) = j.ring_geom.0.clone() {
            let j: &JunctionState = j;
            ring_entries(
                net,
                node,
                cache,
                vehicles,
                j,
                &ring,
                &mut fronts[k..e],
                &boxed[b0..b1],
                queues,
            );
        } else {
            junction_entries(
                net,
                node,
                cache,
                vehicles,
                j,
                &mut fronts[k..e],
                &boxed[b0..b1],
                queues,
                &mut held_by_red,
            );
        }
        b0 = b1;
        k = e;
    }
    queues.boxed = boxed;
    held_by_red
}

/// Let go and too close to stop: keeps going.
fn committed(f: &Front) -> bool {
    f.go_before && f.speed * f.speed / (2.0 * balance::BRAKING) > f.d_line - f.back + 0.3
}

/// Its front is already past its line (it was let go, then held): its body
/// is in the box, so it goes on as soon as nothing is in its way, and the
/// others treat it as in the box.
fn body_in_box(f: &Front) -> bool {
    f.d_line < f.half - 0.2
}

/// Would long vehicle `f` sweep over a car waiting in another lane
/// (`JunctionState::sweep_hold`)?
fn sweeps_waiting(
    j: &JunctionState,
    f: &Front,
    fronts: &[Front],
    cars: &[(u32, f32, VehicleId)],
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
) -> bool {
    fronts.iter().any(|g| {
        g.idx != f.idx && {
            let x = j.sweep_hold(f.movement, g.arm, vehicles[cars[g.idx].2].lane);
            x > 0.0 && g.d_line - g.half < x + 0.5
        }
    })
}

/// Would long vehicle `f`, turning into a ring from an inner lane, swing over
/// a vehicle waiting near the line in a lane to its right (ring entries have
/// no set-back lines for long vehicles)?
fn sweeps_ring_neighbour(
    f: &Front,
    fronts: &[Front],
    cars: &[(u32, f32, VehicleId)],
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
) -> bool {
    let lane = vehicles[cars[f.idx].2].lane;
    lane > 0
        && fronts.iter().any(|g| {
            g.idx != f.idx
                && g.arm == f.arm
                && vehicles[cars[g.idx].2].lane < lane
                && g.d_line - g.half < balance::RING_LONG_SWEEP_M
        })
}

/// A car that could not reach its turning lane takes that lane's path: only
/// while no car waits at that lane's stop line.
fn borrows_busy_lane(j: &JunctionState, f: &Front, car: &traffic::Vehicle, lane_front: &LaneTable<f32>) -> bool {
    let mv_lane = j.movements[f.movement].from_lane;
    if mv_lane == car.lane {
        return false;
    }
    let other = lane_key(car.segment.expect("on a lane"), car.forward, mv_lane);
    let stop = car.progress + f.d_line;
    lane_front[other] > stop - f.back - (f.room_m + balance::CAR_BODY_M[0] * 0.5)
}

/// Debug bookkeeping: the car was let in.
fn note_permit(cache: &mut crate::derived::Derived, id: VehicleId) {
    if let Some(x) = cache.last_denial.get_mut(key_index(id)) {
        *x = 255;
    }
}

/// Debug bookkeeping: the car was refused at its line, for `reason` (0 the
/// box, 1 no exit room, 2 red, 3 other).
fn note_denial(cache: &mut crate::derived::Derived, node: NodeId, id: VehicleId, reason: usize) {
    cache.denials[reason] += 1;
    let slot = key_index(node);
    if cache.node_denials.len() <= slot {
        cache.node_denials.resize(slot + 1, [0; 4]);
    }
    cache.node_denials[slot][reason] += 1;
    let vs = key_index(id);
    if cache.last_denial.len() <= vs {
        cache.last_denial.resize(vs + 1, 255);
    }
    cache.last_denial[vs] = reason as u8;
}

/// A roundabout: entering traffic gives way to the ring (`fronts` and
/// `boxed` are this junction's).
#[allow(clippy::too_many_arguments)]
fn ring_entries(
    net: &Net<'_>,
    node: NodeId,
    cache: &mut crate::derived::Derived,
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
    j: &JunctionState,
    ring: &crate::roundabout::Ring,
    fronts: &mut [Front],
    boxed: &[(u32, u16, f32, VehicleId)],
    queues: &mut Queues,
) {
    let roads = net.roads;
    let cars = &queues.cars;
    let mut ring_cars: Vec<crate::roundabout::RingCar> = boxed
        .iter()
        .map(|b| {
            let v = &vehicles[b.3];
            let jm = v.junction.expect("boxed");
            crate::roundabout::RingCar::new(j, jm.movement as usize, jm.distance, v.speed, v.class)
        })
        .collect();
    let mut order: Vec<usize> = (0..fronts.len()).collect();
    order.sort_by(|&x, &y| {
        let (fx, fy) = (&fronts[x], &fronts[y]);
        fy.go_before
            .cmp(&fx.go_before)
            .then(fx.eta.total_cmp(&fy.eta))
            .then(fx.idx.cmp(&fy.idx))
    });
    // Fronts with their nose past the line are in the others' way already.
    let mut nose_of = vec![usize::MAX; fronts.len()];
    for (fi, f) in fronts.iter().enumerate() {
        if body_in_box(f) {
            nose_of[fi] = ring_cars.len();
            ring_cars.push(crate::roundabout::RingCar::new(
                j, f.movement, -f.d_line, f.speed, f.class,
            ));
        }
    }
    // (front, its car in `ring_cars`), and whether its exit had room.
    let mut let_in: Vec<(usize, usize)> = Vec::new();
    let mut rooms = vec![true; fronts.len()];
    for fi in order {
        let f = fronts[fi];
        let half = f.half;
        let mlen = j.movements[f.movement].length;
        let room = exit_room(
            roads,
            &f,
            mlen,
            &queues.rear,
            &queues.rear_half,
            &queues.rear_speed,
            &queues.on_lane,
            &queues.inbox,
        ) && passes_oncoming(roads, &queues.wide, f.to, f.to_forward, f.class.dims()[1] * 0.5);
        rooms[fi] = room;
        // A car not in its path's own lane (a turn pocket the ring has no
        // use for) waits while that lane has a car at the line.
        let car = &vehicles[cars[f.idx].2];
        let mv_lane = j.movements[f.movement].from_lane;
        let lane_busy = mv_lane != car.lane && {
            let other = lane_key(car.segment.expect("on a lane"), car.forward, mv_lane);
            queues.lane_front[other] > car.progress + f.d_line - f.back - (f.room_m + balance::CAR_BODY_M[0] * 0.5)
        };
        let mine = nose_of[fi];
        let others: Vec<crate::roundabout::RingCar> = if mine == usize::MAX {
            Vec::new()
        } else {
            ring_cars
                .iter()
                .enumerate()
                .filter(|&(y, _)| y != mine)
                .map(|(_, c)| *c)
                .collect()
        };
        let seen = if mine == usize::MAX { &ring_cars } else { &others };
        let ok = if committed(&f) || body_in_box(&f) {
            crate::roundabout::way_in_free(ring, f.movement, f.d_line, half, seen)
                && crate::roundabout::way_in_clear_now(j, f.movement, f.d_line, f.class, seen)
        } else {
            // (A long vehicle turning in from an inner lane swings over the
            // lanes to its right: it waits while one stands at the line
            // there.)
            let sweeps = f.tier >= 2 && sweeps_ring_neighbour(&f, fronts, cars, vehicles);
            room && !lane_busy
                && !sweeps
                && crate::roundabout::may_enter(ring, j, f.movement, f.d_line, f.speed, f.class, seen)
        };
        fronts[fi].permit = ok;
        if ok {
            if mine == usize::MAX {
                let_in.push((fi, ring_cars.len()));
                ring_cars.push(crate::roundabout::RingCar::new(
                    j, f.movement, -f.d_line, f.speed, f.class,
                ));
            } else {
                let_in.push((fi, mine));
            }
            claim_way(&mut queues.wide, f.to, f.to_forward, f.class.dims()[1] * 0.5);
            if f.reaches {
                queues.inbox[f.exit_key] += f.len_m;
            }
        }
    }
    // Entries let in this tick give way to each other too: one whose merge
    // another's path passes too soon waits (unless it can no longer stop).
    for &(fi, x) in &let_in {
        let f = fronts[fi];
        if committed(&f) || body_in_box(&f) {
            continue;
        }
        let others: Vec<crate::roundabout::RingCar> = ring_cars
            .iter()
            .enumerate()
            .filter(|&(y, c)| y != x && c.movement != usize::MAX)
            .map(|(_, c)| *c)
            .collect();
        if !crate::roundabout::may_enter(ring, j, f.movement, f.d_line, f.speed, f.class, &others) {
            fronts[fi].permit = false;
            if nose_of[fi] == usize::MAX {
                ring_cars[x].movement = usize::MAX;
            }
            if f.reaches {
                queues.inbox[f.exit_key] = (queues.inbox[f.exit_key] - f.len_m).max(0.0);
            }
        }
    }
    for (fi, f) in fronts.iter().enumerate() {
        let id = cars[f.idx].2;
        if f.permit {
            note_permit(cache, id);
        } else if f.d_line < f.back + 1.0 {
            note_denial(cache, node, id, if rooms[fi] { 3 } else { 1 });
        }
    }
}

/// An ordinary junction: signals, priority or all-way (`fronts` and `boxed`
/// are this junction's).
#[allow(clippy::too_many_arguments)]
fn junction_entries(
    net: &Net<'_>,
    node: NodeId,
    cache: &mut crate::derived::Derived,
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
    j: &mut JunctionState,
    fronts: &mut [Front],
    boxed: &[(u32, u16, f32, VehicleId)],
    queues: &mut Queues,
    held_by_red: &mut LaneTable<bool>,
) {
    let (roads, walking, now) = (net.roads, net.walking, net.now);
    j.ensure_clear();
    // (movement, lane the car really came from, distance along, tier, it
    // goes, the front it is (usize::MAX: a car in the box or a tail))
    let mut occupied: Vec<(usize, usize, f32, u8, bool, usize)> = boxed
        .iter()
        .map(|b| {
            let v = &vehicles[b.3];
            let jm = v.junction.expect("boxed");
            let long = body_of(v.class).tier();
            (
                b.1 as usize,
                lane_key(jm.from, v.forward, jm.from_lane),
                jm.distance,
                long,
                true,
                usize::MAX,
            )
        })
        .collect();
    // Cars let go whose front is past their line go on: they count as in
    // the box already, so nobody enters across them.
    let cars = &queues.cars;
    let in_box = occupied.len();
    // Cars that have just left the box with their rear still in it: in the
    // way of what any movement onto their lane would still be in the way of
    // there (which one they came by is not kept).
    for (arm_i, arm) in j.arms.iter().enumerate() {
        let Some(seg) = roads.segments.get(arm.segment) else {
            continue;
        };
        let out_fwd = seg.a == node;
        let (exit_start, _) = lane_range(net.setbacks, arm.segment, out_fwd, seg.length);
        for lane in 0..arm.lanes_out {
            let k = lane_key(arm.segment, out_fwd, lane);
            let r = queues.rear[k];
            if !r.is_finite() {
                continue;
            }
            let body = body_of(
                vehicles
                    .get(queues.rear_id[k])
                    .map_or(traffic::VehicleClass::Car, |v| v.class),
            );
            let out = r - exit_start;
            if out >= body.half_len + 0.5 {
                continue;
            }
            for (mi, m) in j.movements.iter().enumerate() {
                if m.to_arm as usize == arm_i && m.to_lane == lane && m.turn != Turn::UTurn {
                    let from = j.arms[m.from_arm as usize].segment;
                    let from_fwd = roads.segments.get(from).is_some_and(|s| s.b == node);
                    occupied.push((
                        mi,
                        lane_key(from, from_fwd, m.from_lane),
                        m.length + out,
                        body.tier(),
                        true,
                        usize::MAX,
                    ));
                }
            }
        }
    }
    // Which entries of `occupied` really go (cars in the box; a car with
    // its nose in the box once it is let on), and each such car's entry.
    for (fi, f) in fronts.iter().enumerate().filter(|x| body_in_box(x.1)) {
        occupied.push((f.movement, cars[f.idx].0 as usize, -f.d_line, f.tier, false, fi));
    }
    // Conflict with a car in the box: crossing / merging paths it has not
    // yet passed, or the same lane's paths taken by a car from another lane
    // (a car that could not reach its turning lane borrows that lane's
    // path).
    let clash = |j: &JunctionState, m: usize, lane: usize, tier: u8, o: (usize, usize, f32, u8, bool, usize)| {
        let (a, b) = (&j.movements[m], &j.movements[o.0]);
        // A tail (out of the box) on the lane this one goes to: it follows
        // it there.
        if o.2 > b.length && (a.to_arm, a.to_lane) == (b.to_arm, b.to_lane) {
            return false;
        }
        j.blocks(o.0, o.2, m, o.3, tier) || {
            let (a, b) = (&j.movements[m], &j.movements[o.0]);
            (a.from_arm, a.from_lane) == (b.from_arm, b.from_lane) && lane != o.1
        }
    };
    // All-way stops: the next driver sets off a moment after the box empties
    // (`clear_at`: last tick anyone was in it).
    if in_box > 0 {
        j.clear_at = now;
    }
    let j: &JunctionState = j;
    // Precedence order: class, then who was already let go, then the
    // platoon being served (a busy stream keeps going for a few cars before
    // the junction switches), then first come, first served.
    let in_batch = |f: &Front| {
        j.control == JunctionControl::Priority
            && j.phase_count < balance::PHASE_MAX_CARS
            && (f.arm == j.last_served || j.arms.get(f.arm as usize).and_then(|a| a.opposite) == Some(j.last_served))
    };
    let all_way = j.control == JunctionControl::Priority && !j.arms.iter().any(|a| a.major);
    let reacted = now >= j.clear_at + secs_to_ticks(balance::ALL_WAY_REACTION_S);
    // Courtesy: a minor-road car that has waited long at its line is let in
    // when every conflicting car with priority is creeping (on an avenue or
    // a priority street alike: in a town of streets the main streets' queues
    // held side streets until their cars gave up).
    let has_major = j.arms.iter().any(|a| a.major);
    if j.control == JunctionControl::Priority && !all_way && has_major {
        let long = secs_to_ticks(balance::COURTESY_WAIT_S) as u32;
        for x in 0..fronts.len() {
            let f = &fronts[x];
            if f.wait < long || f.d_line > f.back + 1.0 || class(j, f) >= 2 {
                continue;
            }
            let creeping = (0..fronts.len()).all(|y| {
                let o = &fronts[y];
                y == x
                    || !j.conflict_for(f.movement, o.movement, f.tier, o.tier)
                    || class(j, o) <= class(j, f)
                    || o.speed < balance::COURTESY_SPEED
            });
            fronts[x].courtesy = creeping;
        }
    }
    let mut order: Vec<usize> = (0..fronts.len()).collect();
    // Each front's class and batch, worked out once for the sort.
    let keys: Vec<(u8, bool)> = if all_way || j.arms.len() < 3 {
        Vec::new()
    } else {
        fronts.iter().map(|f| (class(j, f), in_batch(f))).collect()
    };
    order.sort_by(|&x, &y| {
        let (fx, fy) = (&fronts[x], &fronts[y]);
        if all_way {
            // All-way stop: whoever has stood at the line longest goes first
            // (cars already let go keep their turn).
            return fy
                .go_before
                .cmp(&fx.go_before)
                .then_with(|| at_stop(fy).cmp(&at_stop(fx)))
                .then_with(|| fy.wait.cmp(&fx.wait))
                .then_with(|| fx.eta.total_cmp(&fy.eta))
                .then_with(|| fx.idx.cmp(&fy.idx));
        }
        // Committed first: a car let go last tick is pulling up to its line
        // and keeps its turn (it stops behind the line, so it needs a moment
        // to get there; taking the turn back would stall it). Two cars both
        // let go (side by side, merging): the one nearer its line keeps
        // going first (a key that does not flip while they creep, unlike
        // the arrival time).
        let both_go = fx.go_before && fy.go_before;
        // A bend or a merge (two arms): lanes merging take turns, the one
        // that has waited longer first (zip merging).
        if j.arms.len() < 3 {
            return fy
                .wait
                .cmp(&fx.wait)
                .then_with(|| fy.go_before.cmp(&fx.go_before))
                .then_with(|| fx.idx.cmp(&fy.idx));
        }
        fy.go_before
            .cmp(&fx.go_before)
            .then_with(|| keys[y].0.cmp(&keys[x].0))
            .then_with(|| {
                if both_go {
                    (fx.d_line - fx.back).total_cmp(&(fy.d_line - fy.back))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| keys[y].1.cmp(&keys[x].1))
            .then_with(|| fx.eta.total_cmp(&fy.eta))
            .then_with(|| fy.wait.cmp(&fx.wait))
            .then_with(|| fx.idx.cmp(&fy.idx))
    });
    for (rank, &fi) in order.iter().enumerate() {
        let f = fronts[fi];
        let my_lane = cars[f.idx].0 as usize;
        if body_in_box(&f) {
            // Past signals and priority: it only waits for what is
            // physically in its way (a car in the box, no room beyond,
            // people on the zebras it is crossing: they finish crossing,
            // and nobody steps out in front of it).
            let mlen = j.movements[f.movement].length;
            let ok = crate::walk::blocks_entry(
                walking,
                roads,
                node,
                f.arm,
                j.arm_of(f.to).map(|b| b as u8),
                // (Turning right, the tight corner, its body sweeps over the
                // end of the zebra it turns onto before its front reaches
                // it: it waits at the line, as at signals.)
                j.control == JunctionControl::Signal || f.turn == Turn::Right,
            )
            .is_none()
                && !occupied
                    .iter()
                    .any(|&o| o.5 != fi && o.4 && clash(j, f.movement, my_lane, f.tier, o))
                && !borrows_busy_lane(j, &f, &vehicles[cars[f.idx].2], &queues.lane_front)
                && exit_room(
                    roads,
                    &f,
                    mlen,
                    &queues.rear,
                    &queues.rear_half,
                    &queues.rear_speed,
                    &queues.on_lane,
                    &queues.inbox,
                )
                && passes_oncoming(roads, &queues.wide, f.to, f.to_forward, f.class.dims()[1] * 0.5);
            fronts[fi].permit = ok;
            if let Some(o) = occupied.iter_mut().find(|o| o.5 == fi) {
                o.4 = ok;
            }
            if ok {
                note_permit(cache, cars[f.idx].2);
                claim_way(&mut queues.wide, f.to, f.to_forward, f.class.dims()[1] * 0.5);
                if f.reaches {
                    queues.inbox[f.exit_key] += f.len_m;
                }
            }
            continue;
        }
        let mut ok = !occupied.iter().any(|&o| clash(j, f.movement, my_lane, f.tier, o));
        let box_blocked = !ok;
        // A car that could not reach its turning lane takes that lane's
        // path: only while no car waits at that lane's stop line.
        if ok && borrows_busy_lane(j, &f, &vehicles[cars[f.idx].2], &queues.lane_front) {
            ok = false;
        }
        // A long vehicle on a movement long vehicles do not make (it could
        // not reach its lane) sweeps over where cars wait in other lanes,
        // beyond their set-back lines: only while none stands there.
        if ok && f.tier >= 2 && j.has_sweep_holds() && sweeps_waiting(j, &f, fronts, cars, vehicles) {
            ok = false;
        }
        // Room beyond the box.
        if ok {
            let mlen = j.movements[f.movement].length;
            ok = exit_room(
                roads,
                &f,
                mlen,
                &queues.rear,
                &queues.rear_half,
                &queues.rear_speed,
                &queues.on_lane,
                &queues.inbox,
            ) && passes_oncoming(roads, &queues.wide, f.to, f.to_forward, f.class.dims()[1] * 0.5);
        }
        if ok {
            ok = match j.control {
                JunctionControl::Signal => match j.movement_aspect(f.movement) {
                    Some(Aspect::Green) => true,
                    Some(Aspect::Yellow) => {
                        (f.speed * f.speed / (2.0 * balance::BRAKING) > f.d_line + 0.5 && f.speed > 1.0)
                            // A permissive left turner waiting at the line
                            // clears out at the end of green.
                            || (matches!(f.turn, Turn::Left)
                                && !j.protected(f.movement)
                                && f.d_line < f.back + 1.0
                                && f.speed < balance::STOP_SIGN_SPEED)
                    }
                    _ => false,
                },
                // (Roundabouts decide in `ring_entries`.)
                JunctionControl::Roundabout => true,
                // All-way stop (no major road): every car halts at the line
                // before it goes; once let go it pulls up to the line and in
                // (it stands a little back from it).
                JunctionControl::Priority => {
                    j.arms.iter().any(|a| a.major) || f.go_before || (at_stop(&f) && (reacted || in_box > 0))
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
                // (Turning right, the tight corner, its body sweeps over the
                // end of the zebra it turns onto before its front reaches
                // it: it waits at the line, as at signals.)
                j.control == JunctionControl::Signal || f.turn == Turn::Right,
            )
        {
            ok = false;
            if f.speed < balance::WAIT_SPEED && f.d_line < f.back + 2.0 {
                // Diagnostics: entering at signals / elsewhere, by the zebra
                // of its own arm or the one it turns onto.
                let own = crate::walk::held_at(walking, roads, node, f.arm, true);
                let k = if !own && f.turn == Turn::Right && j.control != JunctionControl::Signal {
                    7
                } else {
                    usize::from(j.control != JunctionControl::Signal) + if own { 0 } else { 5 }
                };
                cache.walk_holds[k] += 1;
                cache.walk_waits.push(ci);
            }
        }
        if ok {
            // Yield to conflicting cars with precedence arriving soon.
            let mine = class(j, &f);
            for &oi in &order[..rank] {
                let o = &fronts[oi];
                if !j.conflict_for(f.movement, o.movement, f.tier, o.tier) {
                    continue;
                }
                // All-way stop: nobody jumps the turn of a conflicting car
                // that has waited longer, even while the box keeps it
                // waiting.
                if all_way && at_stop(o) && !f.go_before {
                    ok = false;
                    break;
                }
                if j.control == JunctionControl::Signal && j.movement_aspect(o.movement) != Some(Aspect::Green) {
                    continue;
                }
                let theirs = class(j, o);
                // A car with precedence waiting at its line only for the box
                // to clear goes next: nobody of lower precedence slips in
                // ahead of it (a chain of permissive left turns would
                // otherwise starve the oncoming stream).
                if o.held_by_box && (theirs > mine || j.arms.len() < 3) && o.d_line < o.back + 1.5 {
                    ok = false;
                    break;
                }
                if !(o.go_before || o.permit) {
                    continue;
                }
                // From the same approach, further from where it stops (a
                // car let go but waiting to move into the turn pocket this
                // one stands in): not ahead of it.
                if o.arm == f.arm && o.d_line - o.back > f.d_line - f.back + 0.5 {
                    continue;
                }
                let gap = gap_s(j, mine, theirs);
                // Earlier in the order and arriving before this one could
                // clear; a car already let go ahead of it always.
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
        let id = cars[f.idx].2;
        if ok {
            note_permit(cache, id);
        }
        if !ok && f.d_line < f.back + 1.0 {
            let reason = if j.control == JunctionControl::Signal
                && !matches!(j.movement_aspect(f.movement), Some(Aspect::Green | Aspect::Yellow))
            {
                2
            } else if occupied.iter().any(|&o| clash(j, f.movement, my_lane, f.tier, o)) {
                0
            } else {
                let room = queues.rear[f.exit_key] - f.exit_start;
                if queues.rear[f.exit_key].is_finite()
                    && room < queues.rear_half[f.exit_key] + queues.inbox[f.exit_key] + f.room_m
                {
                    1
                } else {
                    3
                }
            };
            note_denial(cache, node, id, reason);
        }
        if ok {
            claim_way(&mut queues.wide, f.to, f.to_forward, f.class.dims()[1] * 0.5);
        }
        if ok && f.reaches {
            occupied.push((f.movement, my_lane, 0.0, f.tier, true, usize::MAX));
            queues.inbox[f.exit_key] += f.len_m;
        }
    }
}

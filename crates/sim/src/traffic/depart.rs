//! Departures: trips waiting to start get a route and a car on the road while the vehicle budget and the search
//! budget allow.

use super::*;

/// A vehicle on a lane, for the driveway checks: lane, progress, standing,
/// half its length, half its width.
type OnLane = (usize, f32, bool, f32, f32);

pub(super) fn depart_some(world: &mut World, budget: &mut i64, ended: &mut Vec<Ended>) {
    let mut tries = world.traffic.pending.len().min(balance::DEPARTURES_PER_TICK);
    let mut lanes: Option<Vec<OnLane>> = None;
    let mut marks = std::mem::take(&mut world.cache.depart_marks);
    let mut marked: Vec<usize> = Vec::new();
    while tries > 0 && *budget > 0 {
        tries -= 1;
        let Some(dep) = world.traffic.pending.pop_front() else {
            break;
        };
        if let Some(h) = dep.household
            && !world.households.contains_key(h)
        {
            continue;
        }
        let gone = |end| Ended {
            household: dep.household,
            citizen: dep.citizen,
            owner: dep.citizen,
            purpose: dep.purpose,
            end,
            to: dep.to,
            to_building: dep.to_building,
            at: None,
            vehicle: None,
            from_building: dep.from_building,
            requested_tick: dep.requested_tick,
        };
        let waited = world.time.tick.saturating_sub(dep.requested_tick);
        if waited > secs_to_ticks(balance::MAX_DEPARTURE_WAIT_S) {
            ended.push(gone(TripEnd::Cancelled));
            continue;
        }
        let (Some(from), Some(to)) = (
            super::routing::resolve_end_cached(world, dep.from, dep.purpose, dep.household, dep.from_building),
            super::routing::resolve_end_cached(world, dep.to, dep.purpose, dep.household, dep.to_building),
        ) else {
            ended.push(gone(TripEnd::NoRoute));
            continue;
        };
        let from_seg = world.roads.segments[from.segment].clone();
        // Cars per lane, for the driveway check (built on first use).
        if lanes.is_none() {
            // Only the segments this tick's departures start on (the first
            // `tries` in the queue; blocked ones go to its back).
            // (Where each really starts: a pedestrian street's end moved to
            // the road beside it, `resolve_end`.)
            let starts: Vec<_> = world
                .traffic
                .pending
                .iter()
                .take(tries)
                .map(|d| (d.from, d.purpose, d.household, d.from_building))
                .collect();
            for (p, purpose, household, building) in starts {
                if let Some(a) = super::routing::resolve_end_cached(world, p, purpose, household, building) {
                    marked.push(key_index(a.segment));
                }
            }
        }
        let lanes = lanes.get_or_insert_with(|| {
            marks.resize(world.roads.segments.slot_count(), false);
            marked.push(key_index(from.segment));
            for &i in &marked {
                marks[i] = true;
            }
            let mut l: Vec<OnLane> = world
                .vehicles
                .values()
                .filter_map(|v| {
                    let s = v.segment?;
                    marks.get(key_index(s)).copied().unwrap_or(false).then(|| {
                        (
                            lane_of(s, v.forward),
                            v.progress,
                            v.stopped(),
                            v.class.dims()[0] * 0.5,
                            v.class.dims()[1] * 0.5,
                        )
                    })
                })
                .collect();
            l.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            l
        });
        // The vehicle that would go (a household's own car, a van, a lorry;
        // chosen by the trip, so trying again later chooses the same).
        let class_seed = (dep.requested_tick as u32).wrapping_mul(0x9e37_79b9) ^ from.from_a.to_bits();
        let class = if dep.purpose.is_service() {
            // (A run that is over: its departure is dropped.)
            let Some(c) = crate::services::departure_class(world, &dep) else {
                continue;
            };
            c
        } else {
            class_for(world, dep.purpose, dep.from, dep.to, dep.citizen, class_seed)
        };
        let my_half = class.dims()[0] * 0.5;
        let my_half_w = class.dims()[1] * 0.5;
        // Where the car would start in direction `fwd`: at its access point,
        // but on the road, not inside a junction box.
        let setbacks_ok = world.cache.setbacks_key == Some(world.traffic.junctions_version);
        let setbacks = &world.cache.setbacks;
        let start_at = |fwd: bool| {
            let p = if fwd {
                from.from_a
            } else {
                from_seg.length - from.from_a
            };
            if setbacks_ok {
                let (lo, hi) = crate::drive::lane_range(setbacks, from.segment, fwd, from_seg.length);
                // Not with its nose over the stop line either.
                let hi = if hi < from_seg.length - 0.01 {
                    (hi - my_half - balance::STOP_LINE_M).max(lo.min(hi))
                } else {
                    hi
                };
                // Clear of the first metres of the lane, where cars coming
                // out of the box (or over a join) are.
                let lo = (lo + balance::NO_LANE_CHANGE_AFTER_BOX_M).min(hi);
                p.clamp(lo, hi)
            } else {
                p
            }
        };
        let (start_fwd, start_back) = (start_at(true), start_at(false));
        // Blocked: a car right at the driveway, or a standing queue just
        // ahead of it (nobody pulls out into a jam: the trip waits, and in
        // the end goes without the car).
        let blocked = |fwd: bool| {
            let lane = lane_of(from.segment, fwd);
            let progress = if fwd { start_fwd } else { start_back };
            let start = lanes.partition_point(|&(l, _, _, _, _)| l < lane);
            let in_lane =
                lanes[start..]
                    .iter()
                    .take_while(|&&(l, _, _, _, _)| l == lane)
                    .any(|&(_, p, stopped, h, _)| {
                        (p - progress).abs() < balance::SPAWN_CLEARANCE_M + (h + my_half - balance::CAR_BODY_M[0])
                            || (stopped && p > progress && p - progress < balance::SPAWN_QUEUE_M)
                    });
            // On a carriageway too narrow for two side by side: nobody
            // oncoming too wide to pass (`drive::rules::passes_oncoming`).
            let room = 2.0 * from_seg.kind.lane_offset_m(0);
            let back = lane_of(from.segment, !fwd);
            let at = lanes.partition_point(|&(l, _, _, _, _)| l < back);
            let oncoming = lanes[at..]
                .iter()
                .take_while(|&&(l, _, _, _, _)| l == back)
                .any(|&(_, _, _, _, w)| w + my_half_w > room);
            in_lane || oncoming
        };
        if blocked(true) && blocked(false) {
            world.traffic.pending.push_back(dep);
            continue;
        }
        // Starting direction(s) and route.
        let (forward, route, last) = if from.segment == to.segment {
            (to.from_a >= from.from_a, Vec::new(), None)
        } else {
            let mut scratch = std::mem::take(&mut world.cache.path);
            let found = search_route(&world.roads, &world.cache, &mut scratch, from, dep.from, to, budget);
            world.cache.path = scratch;
            match found {
                Some(found) => (found.first == from_seg.b, found.segments, Some(found.last_node)),
                None => {
                    ended.push(gone(TripEnd::NoRoute));
                    continue;
                }
            }
        };
        let progress = if forward { start_fwd } else { start_back };
        if from.segment == to.segment && (to.from_a - from.from_a).abs() < 2.0 {
            ended.push(gone(TripEnd::Arrived(0.0)));
            continue;
        }
        // Driveway clear in the chosen direction?
        if blocked(forward) {
            world.traffic.pending.push_back(dep);
            continue;
        }
        let lane = lane_of(from.segment, forward);
        let pos = lanes.partition_point(|&(l, p, _, _, _)| l < lane || (l == lane && p < progress));
        lanes.insert(pos, (lane, progress, true, my_half, my_half_w));
        let seed = world.rng.next_u64() as u32;
        let mut v = Vehicle {
            pos: [0.0; 2],
            heading: 0.0,
            segment: Some(from.segment),
            progress,
            forward,
            speed: 0.0,
            route,
            destination: last,
            household: dep.household,
            seed,
            class,
            ..Vehicle::default()
        };
        set_pose(&world.roads, &mut v);
        let id = world.vehicles.insert(v);
        // People at zebras see it this tick too (`walk`).
        let slot = crate::idmap::key_index(from.segment) as u32;
        let at = world.cache.walk_lanes.partition_point(|x| x.0 < slot);
        world.cache.walk_lanes.insert(at, (slot, id));
        world.traffic.trips.insert(
            id,
            Trip {
                purpose: dep.purpose,
                to: dep.to,
                dest: Some(to),
                requested_tick: dep.requested_tick,
                wait_ticks: 0,
                needs_route: false,
                queued: false,
                citizen: dep.citizen,
                owner: dep.citizen,
                from: dep.from,
                from_building: dep.from_building,
                to_building: dep.to_building,
                party: dep.party,
                cargo: dep.cargo,
                started_tick: world.time.tick,
            },
        );
        if dep.purpose.is_service() {
            crate::services::departed(world, id, &dep);
        } else if let Some(c) = dep.citizen {
            board(world, c, id);
        } else if let Some(h) = dep.household.and_then(|h| world.households.get_mut(h))
            && h.citizens.is_empty()
        {
            h.vehicle = Some(id);
        }
    }
    for i in marked {
        marks[i] = false;
    }
    world.cache.depart_marks = marks;
}

/// The car of `driver` started: they and their passengers are in it.
pub(super) fn board(world: &mut World, driver: CitizenId, v: VehicleId) {
    let Some(c) = world.citizens.get_mut(driver) else {
        return;
    };
    let Location::Travelling(j) = &mut c.location else {
        return;
    };
    j.vehicle = Some(v);
    let hid = c.household;
    crate::day::boarded(world, driver, v);
    let members = world
        .households
        .get(hid)
        .map(|h| h.citizens.clone())
        .unwrap_or_default();
    for m in members {
        if let Some(mc) = world.citizens.get_mut(m)
            && let Location::Travelling(j) = &mut mc.location
            && j.mode == TravelMode::Passenger
            && j.driver == Some(driver)
        {
            j.vehicle = Some(v);
        }
    }
    crate::people::refresh_household(world, hid);
}

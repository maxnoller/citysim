//! Trips that end: arrival at the destination (work, shops, home, venues), buying, recording commutes, and trips
//! that could not go on.

use super::*;

/// A walker reached the door: they (and the children with them) arrive.
pub(crate) fn walk_arrived(world: &mut World, id: CitizenId, party: &[CitizenId]) {
    if crate::transit::walk_done(world, id) || car::walk_done(world, id, party) {
        return;
    }
    arrive(world, id);
    for &p in party {
        if world.citizens.get(p).is_some_and(
            |c| matches!(c.location, Location::Travelling(j) if j.mode == TravelMode::Walking && j.driver == Some(id)),
        ) {
            arrive(world, p);
        }
    }
}

/// Trips that could not go on or ended (cars removed, routes lost,
/// arrivals), in order: each traveller's day carries on.
pub(crate) fn end_trips(world: &mut World, ended: Vec<Ended>) {
    for e in ended {
        trip_ended(world, e);
    }
}

/// A car trip ended (traffic callback).
pub(crate) fn trip_ended(world: &mut World, e: Ended) {
    if e.purpose == TripPurpose::Service {
        crate::services::trip_ended(world, e);
        return;
    }
    if e.purpose == TripPurpose::Goods {
        crate::errands::delivered(world, e.to, e.to_building);
        return;
    }
    if let Some(hid) = e.household
        && let Some(h) = world.households.get_mut(hid)
        && h.citizens.is_empty()
    {
        // Legacy household without citizens: nothing more to do.
        h.vehicle = None;
        return;
    }
    let Some(id) = e.citizen.filter(|&c| world.citizens.contains_key(c)) else {
        // A car whose people already got out on the calendar finished its
        // drive: its commute still counts for its owner.
        if let Some(o) = e.owner.filter(|&c| world.citizens.contains_key(c))
            && let TripEnd::Arrived(s) | TripEnd::GaveUp(s) = e.end
        {
            record_commute(world, o, e.purpose, s, matches!(e.end, TripEnd::GaveUp(_)));
        }
        return;
    };
    let Location::Travelling(j) = world.citizens[id].location else {
        return;
    };
    let riders = riders_of(world, id);
    let now = world.time.tick;
    match e.end {
        TripEnd::Arrived(s) => {
            record_commute(world, id, j.purpose, s, false);
            // Parked: on foot from the car to the door.
            if car::arrived(world, id, &riders) {
                return;
            }
            arrive(world, id);
            for r in riders {
                arrive(world, r);
            }
        }
        TripEnd::GaveUp(_) | TripEnd::Vanished => {
            car::abandon_off_map(world, id);
            // The car was taken off the road (stuck too long, or its road
            // was removed): its people make the rest of the way off screen,
            // from where the car was.
            if let TripEnd::GaveUp(s) = e.end {
                record_commute(world, id, j.purpose, s, true);
            }
            let (from, to) = (pos_of(world, j.from), pos_of(world, Some(j.to)));
            let t = offmap_arrival(world, id, TravelMode::Driving, e.at, from, to, j.departed_tick);
            for m in std::iter::once(id).chain(riders) {
                if let Location::Travelling(mj) = world.citizens[m].location {
                    let nj = Journey {
                        vehicle: None,
                        arrive_tick: Some(t),
                        due_tick: t,
                        ..mj
                    };
                    people::set_place(world, m, Activity::Travelling, Location::Travelling(nj), t);
                }
            }
        }
        TripEnd::Cancelled => {
            car::abandon_off_map(world, id);
            // Could not start in time: off screen, counted as a hopeless
            // commute (the driveway or the network was jammed).
            record_commute(world, id, j.purpose, balance::MAX_DEPARTURE_WAIT_S, true);
            let (from, to) = (pos_of(world, j.from), pos_of(world, Some(j.to)));
            let t = offmap_arrival(world, id, TravelMode::Driving, Some(from), from, to, now);
            for m in std::iter::once(id).chain(riders) {
                if let Location::Travelling(mj) = world.citizens[m].location {
                    let nj = Journey {
                        vehicle: None,
                        arrive_tick: Some(t),
                        due_tick: mj.due_tick.max(t),
                        ..mj
                    };
                    people::set_place(world, m, Activity::Travelling, Location::Travelling(nj), t);
                }
            }
        }
        TripEnd::NoRoute => {
            car::abandon(world, id);
            // No way there: back where they started. A job that cannot be
            // reached is given up.
            let hid = world.citizens[id].household;
            let home = world.households[hid].home;
            for m in std::iter::once(id).chain(riders) {
                let back = j.from.filter(|b| world.buildings.contains_key(*b)).unwrap_or(home);
                if back == home {
                    world.citizens[m].has_car = false;
                }
                people::set_place(world, m, Activity::Home, Location::In(back), now + HOUR / 2);
                if j.purpose == TripPurpose::ToWork {
                    people::fire(world, m, true);
                }
            }
            let h = &mut world.households[hid];
            if h.shopper == Some(id) {
                h.shopper = None;
            }
        }
    }
}

pub(super) fn record_commute(world: &mut World, id: CitizenId, purpose: TripPurpose, s: f32, gave_up: bool) {
    if !matches!(purpose, TripPurpose::ToWork | TripPurpose::ToHome) || s <= 0.0 {
        return;
    }
    let c = &mut world.citizens[id];
    c.last_commute_s = s;
    if s > balance::HOPELESS_COMMUTE_S || gave_up {
        c.hopeless_commutes = c.hopeless_commutes.saturating_add(1);
    } else {
        c.hopeless_commutes = 0;
    }
    let hid = c.household;
    world.households[hid].last_commute_s = s;
    people::refresh_household(world, hid);
}

/// A rider reaches the door after `s` seconds door to door (`transit`): their commute counts as any.
pub(crate) fn transit_arrived(world: &mut World, id: CitizenId, s: f32) {
    if let Some(c) = world.citizens.get(id)
        && let Location::Travelling(j) = c.location
    {
        record_commute(world, id, j.purpose, s, false);
    }
    arrive(world, id);
}

/// The citizen reaches the end of their journey.
pub(super) fn arrive(world: &mut World, id: CitizenId) {
    let now = world.time.tick;
    let c = &world.citizens[id];
    let Location::Travelling(j) = c.location else { return };
    let hid = c.household;
    let home = world.households[hid].home;
    let to = if world.buildings.contains_key(j.to) { j.to } else { home };
    // Here at last: any car trip of theirs is over (its walks to and from
    // the car were no time lost in traffic).
    let walk_s = world.parking.trips.get(&id).map_or(0.0, |t| t.walk_s);
    car::abandon(world, id);
    if j.mode == TravelMode::Driving {
        car::arrived_offmap(world, id, to);
    }
    let c = &world.citizens[id];
    world.people.trip_times_today.add(
        now.saturating_sub(j.departed_tick),
        matches!(j.purpose, TripPurpose::ToWork | TripPurpose::ToHome),
        j.purpose.index() as u8,
        j.arrive_tick.is_some(),
    );
    if j.purpose == TripPurpose::ToWork && c.workplace() == Some(to) {
        // Door to door, waiting for the car included: they plan the next
        // commute by it.
        let took = now.saturating_sub(j.departed_tick).min(u32::MAX as u64) as u32;
        world.citizens[id].commute_ticks = took.max(1);
        if j.mode == TravelMode::Transit {
            world.transit.commuters.insert(id, ());
        } else {
            world.transit.commuters.remove(id);
        }
    } else if j.purpose == TripPurpose::ToWork
        && c.job.is_none()
        && crate::services::education::school_of(world, id) == Some(to)
    {
        // A pupil's trip to school: they plan the next by it, as a worker.
        let took = now.saturating_sub(j.departed_tick).min(u32::MAX as u64) as u32;
        world.citizens[id].commute_ticks = took.max(1);
    }
    let c = &world.citizens[id];
    let commute = matches!(j.purpose, TripPurpose::ToWork | TripPurpose::ToHome) && c.job.is_some();
    if j.arrive_tick.is_none() && j.mode == TravelMode::Walking && commute {
        // A walk to work is a fine commute: as long as the drive would be.
        world.citizens[id].last_commute_s = estimate_s(pos_of(world, j.from), pos_of(world, Some(j.to)));
    }
    let c = &world.citizens[id];
    if j.arrive_tick.is_some() && matches!(j.purpose, TripPurpose::ToWork | TripPurpose::ToHome) && c.job.is_some() {
        // Off screen: the estimated drive (the commute a car would have,
        // in today's traffic; on foot without it).
        let (a, b) = (pos_of(world, j.from), pos_of(world, Some(j.to)));
        let s = match j.mode {
            TravelMode::Walking => estimate_s(a, b),
            m => offmap_s(world, m, free_s(m, a, b, 1.0)),
        };
        world.citizens[id].last_commute_s = s;
    }
    // Commuters' time lost in traffic costs business (by the driver /
    // traveller: each person's own trip).
    if matches!(j.purpose, TripPurpose::ToWork | TripPurpose::ToHome) && world.citizens[id].job.is_some() {
        // (Less the walks to and from a parked car.)
        let took = (now.saturating_sub(j.departed_tick) as f32 / TICKS_PER_SECOND as f32 - walk_s).max(0.0);
        // Walkers lose no time to traffic; a ride, what its timetable promised.
        let free = match j.mode {
            TravelMode::Walking => took,
            TravelMode::Transit => {
                let due = j.due_tick.saturating_sub(j.departed_tick) as f32 / TICKS_PER_SECOND as f32;
                took.min(due.max(estimate_s(pos_of(world, j.from), pos_of(world, Some(j.to)))))
            }
            _ => estimate_s(pos_of(world, j.from), pos_of(world, Some(j.to))),
        };
        crate::economy::record_commute_time(world, took, free);
    }
    if to == home {
        world.citizens[id].has_car = false;
        let h = &mut world.households[hid];
        if h.shopper == Some(id) {
            h.shopper = None;
        }
        people::set_place(world, id, Activity::Home, Location::In(home), now);
        return;
    }
    // A pupil at school: there until lessons end (`services::education`).
    if j.purpose == TripPurpose::ToWork
        && world.citizens[id].workplace() != Some(to)
        && let Some(until) = crate::services::education::arrived(world, id, to)
    {
        people::set_place(world, id, Activity::Working, Location::In(to), until);
        return;
    }
    let c = &world.citizens[id];
    if j.purpose == TripPurpose::Leisure
        && c.workplace() == Some(to)
        && let Some(end) = on_shift(world, id)
    {
        // Back from a lunch break: work until the shift ends.
        people::set_place(world, id, Activity::Working, Location::In(to), at(end));
        return;
    }
    match j.purpose {
        TripPurpose::ToWork if c.workplace() == Some(to) => {
            let job = c.job.expect("checked");
            let (_, _, end) = shift_times(world, id, job.shift, c.worked_day);
            let left = (end - now as i64).clamp(0, job.shift.length as i64) as u64;
            world.economy.attendance.worked_ticks += left;
            if end > now as i64 + HOUR as i64 / 4 {
                let (_, start, _) = shift_times(world, id, job.shift, c.worked_day);
                let until = lunch_tick(world, id, c.worked_day, start, end)
                    .filter(|&t| t > now as i64)
                    .map_or(end, |t| t.min(end));
                people::set_place(world, id, Activity::Working, Location::In(to), at(until));
            } else {
                // Too late for the shift: turn round.
                people::set_place(world, id, Activity::Home, Location::In(to), now);
            }
        }
        TripPurpose::Shopping => {
            let tod = world.time.hour();
            let close = now + hours((balance::SHOP_CLOSE_H - tod).max(0.0)) as u64;
            if !(balance::SHOP_OPEN_H..balance::SHOP_CLOSE_H).contains(&tod) {
                // Shut by the time they got there: home again.
                people::set_place(world, id, Activity::Home, Location::In(to), now);
                return;
            }
            buy(world, id, to);
            let t = (now + hours(balance::SHOP_DURATION_H) as u64).min(close.max(now + 1));
            people::set_place(world, id, Activity::Shopping, Location::In(to), t);
        }
        TripPurpose::Leisure => {
            let tod = world.time.hour();
            if !(balance::LEISURE_OPEN_H..balance::LEISURE_LAST_H).contains(&tod) {
                // The venue has closed: home again.
                people::set_place(world, id, Activity::Home, Location::In(to), now);
                return;
            }
            let close = now + hours(balance::LEISURE_LAST_H - tod) as u64;
            let c = &world.citizens[id];
            let d = if on_shift(world, id).is_some() {
                balance::LUNCH_BREAK_VISIT_H
            } else if midday_visit(tod) {
                balance::MIDDAY_VISIT_H + habit(c.seed, 0x1E1) * balance::MIDDAY_VISIT_SPREAD_H
            } else {
                balance::LEISURE_DURATION_H + habit(c.seed, 0x1E1) * balance::LEISURE_DURATION_SPREAD_H
            };
            if c.drives() {
                let h = &mut world.households[hid];
                h.money -= balance::LEISURE_COST;
                h.ledger.leisure += balance::LEISURE_COST;
                h.today.leisure += balance::LEISURE_COST;
            }
            // Home by `LEISURE_HOME_BY_H` in today's traffic, if the
            // visit can still be a short one.
            let trip_home = secs_to_ticks(road_s(world, pos_of(world, Some(to)), pos_of(world, Some(home))));
            let home_by =
                at(midnight(world, world.time.day) + hours(balance::LEISURE_HOME_BY_H) as i64 - trip_home as i64);
            let end = (now + hours(d) as u64)
                .min(close.max(now + 1))
                .min(home_by.max(now + HOUR / 4));
            people::set_place(world, id, Activity::Leisure, Location::In(to), end);
        }
        _ => people::set_place(world, id, Activity::Home, Location::In(to), now),
    }
}

/// Buy goods for the household at `shop`.
pub(super) fn buy(world: &mut World, id: CitizenId, shop: BuildingId) {
    let hid = world.citizens[id].household;
    let h = &world.households[hid];
    let n = h.citizens.len() as f32;
    let days = if h.austerity {
        balance::AUSTERITY_BUY_DAYS
    } else {
        balance::BUY_UP_TO_DAYS
    };
    let want = (n * days - h.goods).max(0.0);
    let cap = world.buildings.get(shop).map_or(0.0, crate::errands::stock_cap);
    let p = people::place(world, shop);
    let got = want.min(p.stock).floor();
    if got <= 0.0 {
        return;
    }
    p.stock -= got;
    p.sold_today += got;
    let restock = p.stock < cap * balance::RESTOCK_BELOW && !p.delivery_pending;
    if restock {
        p.delivery_pending = true;
        world.people.restock.push_back(shop);
    }
    let cost = (got * balance::GOODS_PRICE).round() as i64;
    let h = &mut world.households[hid];
    h.goods += got;
    h.money -= cost;
    h.ledger.shopping += cost;
    h.today.shopping += cost;
}

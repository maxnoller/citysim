//! Starting a trip: on foot, by car on the map or off screen, with the household members riding along; moving in;
//! turning back.

use super::*;

/// The driver of a car stuck on its way to a shop or venue that has closed
/// turns back home, with everyone in the car.
pub(super) fn turn_back(world: &mut World, driver: CitizenId, home: BuildingId) {
    let Location::Travelling(j) = world.citizens[driver].location else {
        return;
    };
    let Some(v) = j.vehicle else { return };
    let Some(place) = place_of(world, home) else { return };
    let Some(at) = world.vehicles.get(v).map(|car| car.pos) else {
        return;
    };
    traffic::redirect(world, v, place, Some(home));
    let due = world.time.tick + secs_to_ticks(estimate_s(at, pos_of(world, Some(home))));
    for m in std::iter::once(driver).chain(riders_of(world, driver)) {
        if let Location::Travelling(mj) = world.citizens[m].location {
            let nj = Journey {
                to: home,
                due_tick: due,
                ..mj
            };
            people::set_place(
                world,
                m,
                Activity::Travelling,
                Location::Travelling(nj),
                world.citizens[m].until_tick,
            );
        }
    }
}

/// Start a trip from where `id` is to `to`, taking `passengers` along when
/// travelling by car.
pub(crate) fn go(world: &mut World, id: CitizenId, to: BuildingId, purpose: TripPurpose, passengers: &[CitizenId]) {
    let now = world.time.tick;
    let c = &world.citizens[id];
    let hid = c.household;
    let from = c.location.building();
    let at_home = from == Some(world.households[hid].home);
    let (fp, tp) = (pos_of(world, from), pos_of(world, Some(to)));
    // On foot when the way is short enough (a share that falls with its
    // length); a worker's lunch may be walked though the car is at work.
    let car_with_them = c.has_car && c.drives();
    let lunch_break = purpose == TripPurpose::Leisure && on_shift(world, id).is_some();
    let walk = if !car_with_them || lunch_break {
        walk_choice(world, id, from, to, purpose)
    } else {
        None
    };
    let c = &world.citizens[id];
    let mode = if walk.is_some() {
        TravelMode::Walking
    } else if (c.has_car && c.drives()) || (c.drives() && at_home && world.households[hid].free_cars(world) > 0) {
        TravelMode::Driving
    } else {
        TravelMode::NoCar
    };
    // On foot the roads do not matter; by car or otherwise they do.
    let est = match &walk {
        Some(r) => {
            let mut pace = crate::walk::pace(world, id);
            for &p in passengers {
                pace = pace.min(crate::walk::pace(world, p));
            }
            r.len / pace
        }
        None => trip_s(world, purpose, fp, tp),
    };
    // Every car trip is a car on the road while the budget allows.
    let lunch = purpose == TripPurpose::Leisure && midday_visit(world.time.hour());
    let drawn = if lunch {
        traffic::drawn_lunch(world, id)
    } else {
        traffic::drawn_driver(world, id)
    };
    let visible = mode == TravelMode::Driving && traffic::has_room(world) && drawn;
    if mode == TravelMode::Driving {
        world.citizens[id].has_car = true;
    }
    let f = if mode == TravelMode::NoCar {
        balance::CARLESS_TIME_FACTOR
    } else {
        1.0
    };
    // A walk is walked on the map while there is room for it.
    let walked = mode == TravelMode::Walking
        && from.is_some()
        && world.walking.walkers.len() < crate::walk::walker_budget(world)
        && !world.walking.walkers.contains_key(&id);
    let arrive_tick = if walked {
        None
    } else if mode == TravelMode::Walking {
        Some(now + secs_to_ticks(est))
    } else {
        (!visible).then(|| now + secs_to_ticks(offscreen_s(world, est * f)))
    };
    let expected = if mode == TravelMode::Walking {
        secs_to_ticks(est)
    } else if purpose == TripPurpose::ToWork && world.citizens[id].workplace() == Some(to) {
        expected_commute_ticks(world, id)
    } else {
        secs_to_ticks(est)
    };
    let due_tick = arrive_tick.unwrap_or(now + expected);
    let journey = Journey {
        purpose,
        from,
        to,
        mode,
        driver: None,
        vehicle: None,
        departed_tick: now,
        arrive_tick,
        due_tick,
    };
    if visible {
        let mut d = Departure::new(world, purpose, Place::At(fp), Place::At(tp));
        d.household = Some(hid);
        d.citizen = Some(id);
        d.from_building = from;
        d.to_building = Some(to);
        traffic::request_trip(world, d);
    }
    let until = arrive_tick.unwrap_or(now + HOUR);
    people::set_place(world, id, Activity::Travelling, Location::Travelling(journey), until);
    people::count_trip(world, purpose);
    crate::walk::count_trip(world, mode == TravelMode::Walking);
    if walked && let Some(route) = walk {
        // Children walk along with them (car-sharing riders do not: below).
        let party: Vec<CitizenId> = if purpose == TripPurpose::ToWork {
            Vec::new()
        } else {
            passengers.to_vec()
        };
        crate::walk::start(world, id, &party, from, to, route);
    }
    for &p in passengers {
        if purpose == TripPurpose::ToWork {
            match world.citizens[p].workplace() {
                // Car-sharing: off at their own workplace.
                Some(w) if mode == TravelMode::Driving => {
                    let j = Journey {
                        mode: TravelMode::Passenger,
                        driver: Some(id),
                        to: w,
                        ..journey
                    };
                    people::set_place(world, p, Activity::Travelling, Location::Travelling(j), until);
                }
                // No lift after all: they make their own way.
                Some(w) => go(world, p, w, TripPurpose::ToWork, &[]),
                None => {}
            }
            continue;
        }
        // Children (and teens) come along however the adult travels.
        let j = if mode == TravelMode::Driving {
            Journey {
                mode: TravelMode::Passenger,
                driver: Some(id),
                ..journey
            }
        } else if mode == TravelMode::Walking {
            // On foot beside them (`walk::walker_of` finds them by it).
            Journey {
                driver: Some(id),
                ..journey
            }
        } else {
            journey
        };
        people::set_place(world, p, Activity::Travelling, Location::Travelling(j), until);
    }
}

/// Newcomers drive in from the highway together (`driver` drives).
pub(crate) fn move_in(world: &mut World, hid: crate::HouseholdId, driver: CitizenId, members: &[CitizenId], now: u64) {
    let home = world.households[hid].home;
    let drives = world.households[hid].cars > 0 && world.citizens[driver].drives();
    // Drawn on the road (the car share and the budget allow), or driving in
    // off screen.
    let has_car = drives && traffic::has_room(world) && traffic::drawn_driver(world, driver);
    let journey = Journey {
        purpose: TripPurpose::MoveIn,
        from: None,
        to: home,
        mode: if drives { TravelMode::Driving } else { TravelMode::NoCar },
        driver: None,
        vehicle: None,
        departed_tick: now,
        arrive_tick: None,
        due_tick: now + due_after(world, None, Some(home)),
    };
    let to = place_of(world, home).expect("home exists");
    let journey = if has_car {
        world.citizens[driver].has_car = true;
        let mut d = Departure::new(world, TripPurpose::MoveIn, Place::Entry, to);
        d.household = Some(hid);
        d.citizen = Some(driver);
        d.to_building = Some(home);
        traffic::request_trip(world, d);
        journey
    } else {
        let (from, to) = (pos_of(world, None), pos_of(world, Some(home)));
        let t = if drives {
            now + secs_to_ticks(offscreen_s(world, road_s(world, from, to)))
        } else {
            now + secs_to_ticks(estimate_s(from, to) * balance::CARLESS_TIME_FACTOR)
        };
        Journey {
            arrive_tick: Some(t),
            due_tick: journey.due_tick.max(t),
            ..journey
        }
    };
    let until = journey.arrive_tick.unwrap_or(now + HOUR);
    people::set_place(
        world,
        driver,
        Activity::Travelling,
        Location::Travelling(journey),
        until,
    );
    people::count_trip(world, TripPurpose::MoveIn);
    for &m in members {
        if m == driver {
            continue;
        }
        let j = if has_car {
            Journey {
                mode: TravelMode::Passenger,
                driver: Some(driver),
                ..journey
            }
        } else {
            journey
        };
        people::set_place(world, m, Activity::Travelling, Location::Travelling(j), until);
    }
}

/// A trip that cannot (or can no longer) be on the road finishes off
/// screen: arrival after the estimated time from now.
pub(crate) fn continue_off_screen(world: &mut World, id: CitizenId) {
    let now = world.time.tick;
    let Some(c) = world.citizens.get(id) else { return };
    let Location::Travelling(j) = c.location else { return };
    let est = if j.mode == TravelMode::Walking {
        let at = crate::walk::walker_of(world, id).map_or(pos_of(world, j.from), |(_, w)| w.pos);
        walk_s(world, id, at, pos_of(world, Some(j.to)))
    } else {
        trip_s(world, j.purpose, pos_of(world, j.from), pos_of(world, Some(j.to)))
    };
    let t = now + secs_to_ticks(offscreen_s(world, est) * 0.5);
    let j = Journey {
        vehicle: None,
        arrive_tick: Some(t),
        due_tick: j.due_tick.max(t),
        mode: if j.mode == TravelMode::Passenger {
            TravelMode::NoCar
        } else {
            j.mode
        },
        driver: None,
        ..j
    };
    people::set_place(world, id, Activity::Travelling, Location::Travelling(j), t);
}

/// Members riding with `driver` right now.
pub(super) fn riders_of(world: &World, driver: CitizenId) -> Vec<CitizenId> {
    let Some(c) = world.citizens.get(driver) else {
        return Vec::new();
    };
    world.households[c.household]
        .citizens
        .iter()
        .copied()
        .filter(|&m| {
            world.citizens.get(m).is_some_and(
                |m| matches!(&m.location, Location::Travelling(j) if j.mode == TravelMode::Passenger && j.driver == Some(driver)),
            )
        })
        .collect()
}

/// Walk this trip? A route along the pavements no longer than this
/// citizen walks, and the person's draw for it below the share that walks
/// that far (a habit for commutes, a daily choice otherwise).
pub(super) fn walk_choice(
    world: &mut World,
    id: CitizenId,
    from: Option<BuildingId>,
    to: BuildingId,
    purpose: TripPurpose,
) -> Option<crate::walk::Route> {
    let c = &world.citizens[id];
    if c.stage == LifeStage::Child {
        return None;
    }
    let senior = c.stage == LifeStage::Senior;
    let seed = c.seed;
    let from = from?;
    let max = balance::WALK_MAX_M * if senior { balance::WALK_SENIOR_RANGE } else { 1.0 };
    let draw = match purpose {
        TripPurpose::ToWork | TripPurpose::ToHome => habit(seed, 0x3A1F),
        _ => daily(seed, world.time.day, 0x3A20 + purpose.index() as u64),
    };
    let (a, b) = (world.buildings.get(from)?, world.buildings.get(to)?);
    let who = crate::idmap::key_index(c.household) as u64;
    if geom::dist(crate::walk::door_for(a, who), crate::walk::door_for(b, who)) > max {
        return None;
    }
    let commute = matches!(purpose, TripPurpose::ToWork | TripPurpose::ToHome);
    let k = if commute { balance::WALK_COMMUTE_FACTOR } else { 1.0 };
    // Cheap first: a draw no walk of this kind would beat.
    if draw >= k * crate::walk::walk_share(0.0, senior) {
        return None;
    }
    // Not further than they walk in `WALK_MAX_H`.
    let hours = if commute {
        balance::WALK_COMMUTE_MAX_H
    } else if purpose == TripPurpose::Leisure && midday_visit(world.time.hour()) {
        // Lunch is not worth a long walk.
        balance::LUNCH_WALK_MAX_TRIP_H
    } else {
        balance::WALK_MAX_H
    };
    let max = max.min(hours * HOUR as f32 / TICKS_PER_SECOND as f32 * crate::walk::pace(world, id));
    let route = crate::walk::route_between(world, from, to, who, max)?;
    (draw < k * crate::walk::walk_share(route.len, senior)).then_some(route)
}

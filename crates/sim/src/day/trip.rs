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
    car::heading_home(world, driver, home);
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
/// travelling by car, the way [`mode`] chooses.
pub(crate) fn go(world: &mut World, id: CitizenId, to: BuildingId, purpose: TripPurpose, passengers: &[CitizenId]) {
    let from = world.citizens[id].location.building();
    let ask = Ask {
        id,
        from,
        to,
        purpose,
        passengers,
    };
    let choice = mode(world, &ask);
    depart(world, &ask, choice);
}

/// Set off on a trip the way `choice` says (from [`mode`]).
pub(crate) fn depart(world: &mut World, ask: &Ask<'_>, choice: Choice) {
    let (id, to, purpose, passengers) = (ask.id, ask.to, ask.purpose, ask.passengers);
    let now = world.time.tick;
    let hid = world.citizens[id].household;
    let from = ask.from;
    let (fp, tp) = (pos_of(world, from), pos_of(world, Some(to)));
    let Choice {
        mode,
        walk,
        free_s,
        ride,
    } = choice;
    // A car trip is a car on the road when it is one of the car share's
    // (`traffic::drawn_driver`, `drawn_lunch`) and the budget allows.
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
    // A walk is walked on the map while there is room for it.
    let walked = mode == TravelMode::Walking
        && walk.is_some()
        && from.is_some()
        && world.walking.walkers.len() < crate::walk::walker_budget(world)
        && !world.walking.walkers.contains_key(&id);
    let offmap = offmap_s(world, mode, free_s);
    let riding = mode == TravelMode::Transit && ride.is_some();
    let arrive_tick = if walked || visible || riding {
        None
    } else {
        Some(now + secs_to_ticks(offmap))
    };
    let expected = if mode != TravelMode::Walking
        && purpose == TripPurpose::ToWork
        && world.citizens[id].workplace() == Some(to)
    {
        expected_commute_ticks(world, id)
    } else {
        secs_to_ticks(offmap)
    };
    let due_tick = match &ride {
        Some(o) if riding => now + secs_to_ticks(o.time_s),
        _ => arrive_tick.unwrap_or(now + expected),
    };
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
        // To the car first (with everyone coming along), then the drive.
        car::start_drawn(world, id, from, to, passengers, d);
    } else if mode == TravelMode::Driving {
        car::leave_offmap(world, id, from);
    }
    let until = arrive_tick.unwrap_or(now + HOUR);
    people::set_place(world, id, Activity::Travelling, Location::Travelling(journey), until);
    people::count_trip(world, purpose);
    people::count_mode(world, mode);
    crate::walk::count_trip(world, mode == TravelMode::Walking);
    if riding && let Some(o) = &ride {
        crate::transit::start(world, id, from, to, o);
    }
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
        let t = offmap_arrival(world, driver, journey.mode, Some(from), from, to, now);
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
    people::count_mode(world, journey.mode);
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
/// screen, by the one arrival rule ([`offmap_arrival`]): from where the
/// walker or the car is, else the whole way less the time already under
/// way.
pub(crate) fn continue_off_screen(world: &mut World, id: CitizenId) {
    if world.transit.riders.get(id).is_some() {
        // A ride goes on off the map from where the rider is.
        crate::transit::give_up(world, id);
        return;
    }
    car::abandon_off_map(world, id);
    let Some(c) = world.citizens.get(id) else { return };
    let Location::Travelling(j) = c.location else { return };
    let at = match j.mode {
        TravelMode::Walking => crate::walk::walker_of(world, id).map(|(_, w)| w.pos),
        _ => j.vehicle.and_then(|v| world.vehicles.get(v)).map(|v| v.pos),
    };
    let mode = if matches!(j.mode, TravelMode::Passenger | TravelMode::Transit) {
        TravelMode::NoCar
    } else {
        j.mode
    };
    let (from, to) = (pos_of(world, j.from), pos_of(world, Some(j.to)));
    let t = offmap_arrival(world, id, mode, at, from, to, j.departed_tick);
    let j = Journey {
        vehicle: None,
        arrive_tick: Some(t),
        due_tick: j.due_tick.max(t),
        mode,
        driver: None,
        ..j
    };
    // Anyone riding with them (on foot beside them to the car) goes the
    // same way, and so do the children walking with them (their walker was
    // this one's).
    let riders = match j.mode {
        TravelMode::Driving => riders_of(world, id),
        TravelMode::Walking => party_of(world, id),
        _ => Vec::new(),
    };
    let walking = j.mode == TravelMode::Walking;
    people::set_place(world, id, Activity::Travelling, Location::Travelling(j), t);
    for r in riders {
        if let Location::Travelling(rj) = world.citizens[r].location {
            let rj = Journey {
                vehicle: None,
                arrive_tick: Some(t),
                due_tick: rj.due_tick.max(t),
                mode: if walking {
                    TravelMode::Walking
                } else {
                    TravelMode::NoCar
                },
                driver: None,
                ..rj
            };
            people::set_place(world, r, Activity::Travelling, Location::Travelling(rj), t);
        }
    }
}

/// Members on foot on the map with `lead` right now (in their walker's
/// party).
fn party_of(world: &World, lead: CitizenId) -> Vec<CitizenId> {
    let Some(c) = world.citizens.get(lead) else {
        return Vec::new();
    };
    world.households[c.household]
        .citizens
        .iter()
        .copied()
        .filter(|&m| {
            m != lead
                && world.citizens.get(m).is_some_and(|m| {
                    matches!(&m.location, Location::Travelling(j) if j.mode == TravelMode::Walking
                        && j.driver == Some(lead) && j.arrive_tick.is_none())
                })
        })
        .collect()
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

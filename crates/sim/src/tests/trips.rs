//! Rule tests for trips and running costs, each in both directions: short
//! trips are walked, the vehicle budget, people stay in their car until it
//! arrives, a car taken off the road leaves its people on their way, a
//! driver heading for a shop that has closed turns back, services cost more
//! per resident in a bigger city.

use crate::citizens::{Activity, CitizenId, Location, TravelMode};
use crate::traffic::{self, Departure, Place, TripEnd, TripPurpose};
use crate::{
    BuildingId, Cell, Command, RoadKind, World, Zone, balance, day, economy, geom, parking, people, scenarios,
};

const DAY: u64 = balance::TICKS_PER_DAY as u64;

/// A long street with housing, shops and industry, grown for half a day.
fn town(seed: u64) -> World {
    let mut w = World::new(seed);
    w.apply(Command::BuildRoad {
        from: Cell::new(11, 128),
        to: Cell::new(90, 128),
        kind: RoadKind::Street,
    })
    .unwrap();
    scenarios::zone(&mut w, (12, 126), (90, 127), Zone::Residential);
    scenarios::zone(&mut w, (12, 129), (50, 130), Zone::Commercial);
    scenarios::zone(&mut w, (51, 129), (90, 130), Zone::Industrial);
    // Grown until the next day's 15:00: shops are open (they close at
    // 19:30), the morning rush and lunch are over and the evening rush has
    // not begun (driveways are free).
    for _ in 0..DAY + 6 * balance::TICKS_PER_HOUR as u64 {
        w.step();
    }
    w.check_sim_invariants().unwrap();
    w
}

fn centre(w: &World, b: BuildingId) -> [f32; 2] {
    crate::derived::rect_center(w.buildings[b].footprint)
}

/// A driver at home with a free car (everyone else in the household too),
/// and two shops: the nearest one and one far away.
fn driver_at_home(w: &mut World) -> (CitizenId, BuildingId, BuildingId) {
    driver_at_home_where(w, false)
}

/// Today's draw of a citizen for walking a shopping trip.
fn walk_draw(w: &World, c: CitizenId) -> f32 {
    let ci = &w.citizens[c];
    people::daily(ci.seed, w.time.day, 0x3A20 + TripPurpose::Shopping.index() as u64)
}

/// [`driver_at_home`] whose driver walks short ways today (`walks`) or
/// takes the car whatever the distance.
fn driver_at_home_where(w: &mut World, walks: bool) -> (CitizenId, BuildingId, BuildingId) {
    let now = w.time.tick;
    let shop_pos: Vec<[f32; 2]> = w
        .buildings
        .iter()
        .filter(|(_, b)| b.has_customers())
        .map(|(b, _)| centre(w, b))
        .collect();
    // The household with a car living nearest to a shop.
    let (_, hid, id) = w
        .households
        .iter()
        .filter_map(|(hid, h)| {
            // Nobody of it on the road right now (teleporting a driver home
            // would leave their car without them).
            let driving = h
                .citizens
                .iter()
                .any(|&c| matches!(w.citizens[c].location, Location::Travelling(j) if j.vehicle.is_some()));
            if driving {
                return None;
            }
            let d = h.citizens.iter().copied().find(|&c| {
                w.citizens[c].drives()
                    && if walks {
                        // (Not a senior: they walk less far.)
                        walk_draw(w, c) < 0.5 && w.citizens[c].stage == crate::citizens::LifeStage::Adult
                    } else {
                        // Someone whose car trips are drawn on the road.
                        walk_draw(w, c) >= balance::WALK_SHARE_NEAR && traffic::drawn_driver(w, c)
                    }
            })?;
            let hp = centre(w, h.home);
            let near = shop_pos.iter().map(|&p| geom::dist(hp, p)).fold(f32::MAX, f32::min);
            (h.cars > 0).then_some((near, hid, d))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("a household with a car");
    let home = w.households[hid].home;
    for m in w.households[hid].citizens.clone() {
        w.traffic.pending.retain(|d| d.citizen != Some(m));
        w.walking.walkers.remove(&m);
        w.citizens[m].has_car = false;
        people::set_place(w, m, Activity::Home, Location::In(home), now + DAY);
    }
    cars_home(w, hid);
    let hp = centre(w, home);
    let mut shops: Vec<(f32, BuildingId)> = w
        .buildings
        .iter()
        .filter(|(_, b)| b.has_customers())
        .map(|(b, _)| (geom::dist(hp, centre(w, b)), b))
        .collect();
    shops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let near = shops.first().expect("shops").1;
    let far = shops.last().unwrap().1;
    (id, near, far)
}

/// The cars of `hid`, whose members a test has just put at home: free,
/// parked near home (not where someone last left one), no car trip under
/// way.
fn cars_home(w: &mut World, hid: crate::HouseholdId) {
    for m in w.households[hid].citizens.clone() {
        if let (Some(s), Some(k)) = (parking::held_space(w, m), parking::car_of(w, m)) {
            w.parking.trips.remove(&m);
            parking::release_hold(w, s, k);
        }
        w.parking.trips.remove(&m);
    }
    let home = w.households[hid].home;
    let cars: Vec<parking::CarKey> = w
        .parking
        .cars
        .range((hid, 0)..=(hid, u8::MAX))
        .map(|(k, _)| *k)
        .collect();
    for k in cars {
        if let Some(c) = w.parking.cars.get_mut(&k) {
            c.holder = None;
        }
        parking::put(w, k, parking::CarAt::Away);
        parking::park_near(w, k, home);
    }
}

fn journey(w: &World, id: CitizenId) -> crate::Journey {
    *w.citizens[id].location.journey().expect("travelling")
}

#[test]
fn short_trips_are_walked_longer_ones_driven() {
    let mut w = town(31);
    // Whether a trip of this length is walked is each person's daily
    // draw: someone who walks short ways today, someone who drives.
    let (walker, near, far) = driver_at_home_where(&mut w, true);
    let (driver, _, _) = driver_at_home_where(&mut w, false);
    let id = walker;
    let home = w.households[w.citizens[id].household].home;
    let d_near = geom::dist(centre(&w, home), centre(&w, near));
    // (The far shop is the driver's: measured from the driver's home.)
    let driver_home = w.households[w.citizens[driver].household].home;
    let d_far = geom::dist(centre(&w, driver_home), centre(&w, far));
    assert!(d_far > balance::WALK_NEAR_M, "{d_far}");
    assert!(d_near <= balance::WALK_NEAR_M, "a shop across the street: {d_near}");
    {
        let id = walker;
        let before = w.traffic.pending.len();
        day::go(&mut w, id, near, TripPurpose::Shopping, &[]);
        let j = journey(&w, id);
        assert_eq!(j.mode, TravelMode::Walking);
        assert!(j.arrive_tick.is_none(), "on foot on the map");
        assert!(w.walking.walkers.contains_key(&id), "a walker on the pavement");
        assert_eq!(w.traffic.pending.len(), before, "no car");
        assert!(!w.citizens[id].has_car);
        let home = w.households[w.citizens[id].household].home;
        let now = w.time.tick;
        people::set_place(&mut w, id, Activity::Home, Location::In(home), now + DAY);
        w.walking.walkers.remove(&id);
    }
    // Someone who does not walk today: the car, on the road.
    let id = driver;
    let before = w.traffic.pending.len();
    day::go(&mut w, id, far, TripPurpose::Shopping, &[]);
    let j = journey(&w, id);
    assert_eq!(j.mode, TravelMode::Driving);
    if traffic::drawn_driver(&w, id) {
        assert!(j.arrive_tick.is_none(), "a car on the road ends the trip");
        assert_eq!(w.traffic.pending.len(), before + 1);
    }
    assert!(w.citizens[id].has_car);
    w.check_sim_invariants().unwrap();
}

#[test]
fn over_the_vehicle_budget_a_car_trip_happens_off_screen() {
    let mut w = town(32);
    let (id, _, far) = driver_at_home(&mut w);
    // Fill the budget with waiting trucks.
    let budget = traffic::vehicle_budget(&w);
    while traffic::has_room(&w) {
        let d = Departure::new(&w, TripPurpose::Goods, Place::Entry, Place::Entry);
        traffic::request_trip(&mut w, d);
    }
    assert!(w.vehicles.len() + w.traffic.pending.len() >= budget);
    let before = w.traffic.pending.len();
    day::go(&mut w, id, far, TripPurpose::Shopping, &[]);
    let j = journey(&w, id);
    assert_eq!(j.mode, TravelMode::Driving, "they still take the car");
    assert!(j.arrive_tick.is_some(), "off screen");
    assert_eq!(w.traffic.pending.len(), before, "no car on the road");
    // Room again: the next trip is a car on the road.
    let mut w = town(32);
    let (id, _, far) = driver_at_home(&mut w);
    assert!(traffic::has_room(&w));
    day::go(&mut w, id, far, TripPurpose::Shopping, &[]);
    assert!(journey(&w, id).arrive_tick.is_none());
}

/// Start a car trip of `id` to `to` and step until the car is on the road
/// (after the walk to it; a start the busy street did not let through
/// within `MAX_DEPARTURE_WAIT_S` goes off screen: try again from home, the
/// car parked near it; on the town's main road at the rush that can take a
/// few in-game hours).
fn drive_off(w: &mut World, id: CitizenId, to: BuildingId) -> crate::VehicleId {
    let home = w.households[w.citizens[id].household].home;
    for _ in 0..16 {
        let now = w.time.tick;
        w.citizens[id].has_car = false;
        people::set_place(w, id, Activity::Home, Location::In(home), now + DAY);
        cars_home(w, w.citizens[id].household);
        day::go(w, id, to, TripPurpose::Shopping, &[]);
        for _ in 0..8000 {
            w.step();
            let j = w.citizens[id].location.journey();
            if let Some(v) = j.and_then(|j| j.vehicle) {
                return v;
            }
            if j.is_none_or(|j| j.arrive_tick.is_some()) {
                break;
            }
        }
    }
    panic!("the car never started");
}

#[test]
fn people_stay_in_the_car_until_it_arrives() {
    let mut w = town(33);
    // (In the morning: a shop found shut at night sends the shopper home.)
    while w.time.hour() < 9.0 || w.time.hour() > 12.0 {
        w.step();
    }
    let (id, _, far) = driver_at_home(&mut w);
    let v = drive_off(&mut w, id, far);
    let due = journey(&w, id).due_tick;
    let mut ticks = 0;
    while w.vehicles.contains_key(v) {
        // In the car the whole way, past the expected arrival too.
        let j = journey(&w, id);
        assert_eq!(j.vehicle, Some(v), "tick {}", w.time.tick);
        w.step();
        ticks += 1;
        if ticks >= 20 * 60 * 15 {
            let car = &w.vehicles[v];
            let s = car.segment.unwrap();
            let len = w.roads.segments[s].length;
            panic!(
                "the car never arrived: {:?} p {} len {} speed {} fwd {} jm {:?} zebra {:?} route {:?} walkers {}",
                s,
                car.progress,
                len,
                car.speed,
                car.forward,
                car.junction,
                crate::walk::zebra_ahead(&w.walking, s, car.forward, len, car.progress),
                car.route,
                w.walking.walkers.len()
            );
        }
    }
    // The car arrived (parked): they are in the shop, walking to it from
    // the car, or on the way home from it.
    let c = &w.citizens[id];
    let walking_in = crate::parking::stage(&w, id) == Some(crate::parking::CarStage::WalkingFromCar);
    assert!(
        c.location == Location::In(far) || walking_in || c.location.journey().is_some_and(|j| j.from == Some(far)),
        "{:?} {:?}, due {due}, far {far:?}, now {}",
        c.activity,
        c.location,
        w.time.hour()
    );
}

#[test]
fn a_car_taken_off_the_road_leaves_its_people_on_their_way() {
    for end in [TripEnd::GaveUp(90.0), TripEnd::Arrived(30.0)] {
        let mut w = town(34);
        let (id, _, far) = driver_at_home(&mut w);
        let v = drive_off(&mut w, id, far);
        let mut ended = Vec::new();
        traffic::remove_vehicle(&mut w, v, end, &mut ended);
        for e in ended {
            crate::day::trip_ended(&mut w, e);
        }
        let now = w.time.tick;
        match end {
            TripEnd::GaveUp(_) => {
                // Not at the shop yet: they go on off screen.
                let j = journey(&w, id);
                assert!(j.vehicle.is_none());
                assert!(j.arrive_tick.is_some_and(|t| t > now), "{j:?}");
                assert_eq!(j.to, far);
            }
            // Parked: in the shop, or walking to it from the car.
            _ => assert!(
                w.citizens[id].location == Location::In(far)
                    || crate::parking::stage(&w, id) == Some(crate::parking::CarStage::WalkingFromCar),
                "arrived"
            ),
        }
        w.check_sim_invariants().unwrap();
    }
}

#[test]
fn a_driver_heading_for_a_shop_that_has_closed_turns_back() {
    for closed in [true, false] {
        let mut w = town(35);
        let (id, _, far) = driver_at_home(&mut w);
        let home = w.households[w.citizens[id].household].home;
        let v = drive_off(&mut w, id, far);
        // Pretend the clock has moved on (only the time of day matters).
        let h = if closed { balance::SHOP_CLOSE_H + 0.5 } else { 14.0 };
        w.time.tick_of_day = (h * balance::TICKS_PER_HOUR as f32) as u32;
        day::decide(&mut w, id);
        let j = journey(&w, id);
        let trip = traffic::trip_of(&w, v).unwrap();
        if closed {
            assert_eq!(j.to, home, "back home");
            assert_eq!(trip.to_building, Some(home));
            assert!(trip.needs_route);
        } else {
            assert_eq!(j.to, far, "carries on");
            assert_eq!(trip.to_building, Some(far));
        }
        assert_eq!(j.vehicle, Some(v), "still in the car");
    }
}

#[test]
fn services_cost_more_per_resident_in_a_bigger_denser_city() {
    let w = town(36);
    let small = economy::running_costs(&w);
    let pop: u32 = w.buildings.values().map(|b| b.residents()).sum();
    assert!(pop > 0);
    // The same homes fifteen times as full (a town of some 10,000), one
    // level denser.
    let mut big = w.clone();
    for b in big.buildings.values_mut() {
        if let Some(h) = b.slot_mut(crate::Use::Homes) {
            h.occupied *= 15;
            b.level = (b.level + 1).min(3);
        }
    }
    let large = economy::running_costs(&big);
    // (The services the player runs are their own lines.)
    let per = |c: &economy::RunningCosts, n: u32| c.services_per_resident() as f64 / n as f64;
    // (By 8 % in this town, whose houses hold one household each.)
    assert!(per(&large, pop * 15) > per(&small, pop) * 1.05, "{small:?} {large:?}");
    assert!(large.services_city_size > small.services_city_size * 15);
    assert!(large.services_density > small.services_density);
    // The base cost per resident is the same.
    let base = |c: &economy::RunningCosts, n: u32| c.services_base as f64 / n as f64;
    assert!((base(&large, pop * 15) - base(&small, pop)).abs() < 0.01);
    // Traffic lights cost upkeep: more lights, more upkeep.
    assert_eq!(
        small.signals,
        small.signal_count as i64 * balance::SIGNAL_UPKEEP_PER_DAY
    );
    assert_eq!(small.road_upkeep(), economy::budget_now(&w).road_upkeep);
}

#[test]
fn nobody_goes_out_for_longer_on_the_way_than_at_the_venue() {
    // The same citizen, the same evening, a venue far away: with the
    // household's car free a night out is on; with no car (a long trip off
    // screen) it is not.
    for car_free in [true, false] {
        let mut w = town(37);
        // A household and a shop about 50 s of driving apart (an hour and
        // a quarter: worth it for a night out by car, not without one).
        let mut best: Option<(f32, crate::HouseholdId, BuildingId)> = None;
        for (hid, h) in w.households.iter() {
            if h.cars == 0 || !h.citizens.iter().any(|&c| w.citizens[c].drives()) {
                continue;
            }
            for (b, bb) in w.buildings.iter() {
                if bb.has_customers() {
                    let off = (day::estimate_s(centre(&w, h.home), centre(&w, b)) - 50.0).abs();
                    if best.is_none_or(|x| off < x.0) {
                        best = Some((off, hid, b));
                    }
                }
            }
        }
        let (_, hid, far) = best.unwrap();
        let home = w.households[hid].home;
        let id = w.households[hid]
            .citizens
            .iter()
            .copied()
            .find(|&c| w.citizens[c].drives())
            .unwrap();
        let now = w.time.tick;
        for m in w.households[hid].citizens.clone() {
            w.traffic.pending.retain(|d| d.citizen != Some(m));
            w.citizens[m].has_car = false;
            people::set_place(&mut w, m, Activity::Home, Location::In(home), now + DAY);
        }
        // The far shop is the only venue (the others become workshops).
        for (b, bb) in w.buildings.iter_mut() {
            if b != far && bb.has_customers() {
                bb.zone = Zone::Industrial;
                bb.uses = crate::Uses::one(crate::Use::Industry, bb.uses.jobs());
            }
        }
        w.versions.buildings += 1;
        crate::people::place(&mut w, far).staff_present = 1;
        if !car_free {
            w.households[hid].cars = 0;
        }
        w.time.tick_of_day = 17 * balance::TICKS_PER_HOUR;
        // (Traffic is fine: this is about the trip's length.)
        w.traffic.delay_factor = 1.0;
        let est = day::estimate_s(centre(&w, home), centre(&w, far));
        let hours = |s: f32| s * crate::TICKS_PER_SECOND as f32 / balance::TICKS_PER_HOUR as f32;
        assert!(
            hours(est) <= balance::LEISURE_DURATION_H,
            "by car it is worth it: {est:.0} s"
        );
        assert!(
            hours(est * balance::CARLESS_TIME_FACTOR) > balance::LEISURE_DURATION_H,
            "without a car it is not: {est:.0} s"
        );
        assert_eq!(day::go_leisure(&mut w, id), car_free, "car free: {car_free}");
    }
}

/// The middle of the day: workers out for a lunch break go back to work
/// until their shift ends; people with the day free go out for lunch; both
/// are real trips whose reason the interface can show.
#[test]
fn lunch_breaks_go_back_to_work_and_the_day_free_go_out_for_lunch() {
    use crate::inspect::{self, TripReason};
    use std::collections::BTreeSet;
    let mut w = town(3);
    for _ in 0..19 * balance::TICKS_PER_HOUR {
        w.step();
    }
    let (mut breaks, mut outings, mut back) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    // Cars and plans name the trip as the traveller's own view does.
    let (mut lunch_cars, mut home_from_lunch_plans) = (0, 0);
    // From 10:00 to 15:00.
    for t in 0..5 * balance::TICKS_PER_HOUR {
        w.step();
        if t % 10 != 0 {
            continue;
        }
        for id in w.citizens.keys() {
            match inspect::citizen(&w, id).and_then(|v| v.trip).map(|t| t.reason) {
                Some(TripReason::LunchBreak) => {
                    breaks.insert(id);
                }
                Some(TripReason::BackToWork) => {
                    back.insert(id);
                }
                Some(TripReason::OutForLunch) => {
                    outings.insert(id);
                }
                _ => {}
            }
            let Some(p) = inspect::plan(&w, id) else { continue };
            if p.trip.is_none()
                && p.activity == Activity::Leisure
                && day::on_shift(&w, id).is_none()
                && let Some(n) = p.next
                && n.activity == Activity::Travelling
            {
                let r = n.reason.expect("a planned trip has a reason");
                assert!(
                    matches!(r, TripReason::HomeFromLunch | TripReason::HomeFromNightOut),
                    "{r:?}"
                );
                home_from_lunch_plans += usize::from(r == TripReason::HomeFromLunch);
            }
        }
        for (vid, _) in w.vehicles.iter() {
            let Some(v) = inspect::vehicle(&w, vid) else { continue };
            if let Some(trip) = v.driver.and_then(|d| inspect::citizen(&w, d)).and_then(|c| c.trip)
                && trip.vehicle == Some(vid)
            {
                assert_eq!(v.reason, trip.reason, "car {vid:?}");
            }
            lunch_cars += usize::from(matches!(
                v.reason,
                TripReason::LunchBreak | TripReason::BackToWork | TripReason::OutForLunch | TripReason::HomeFromLunch
            ));
        }
    }
    assert!(lunch_cars > 0, "no car named a lunch trip");
    assert!(home_from_lunch_plans > 0, "nobody at lunch plans to go home from lunch");
    w.check_sim_invariants().unwrap();
    assert!(breaks.len() >= 3, "lunch breaks: {}", breaks.len());
    assert!(outings.len() >= 3, "out for lunch: {}", outings.len());
    assert!(
        back.len() * 2 >= breaks.len(),
        "{} went back of {}",
        back.len(),
        breaks.len()
    );
    // Everyone on a break whose shift goes on is working again, or on the
    // way back (or still at lunch).
    for &id in &breaks {
        let Some(c) = w.citizens.get(id) else { continue };
        if day::on_shift(&w, id).is_none() {
            continue;
        }
        let ok = match c.location {
            Location::In(b) => {
                (Some(b) == c.workplace() && c.activity == Activity::Working) || c.activity == Activity::Leisure
            }
            Location::Travelling(j) => j.purpose == TripPurpose::Leisure,
        };
        assert!(ok, "{id:?} on a break is {:?} at {:?}", c.activity, c.location);
    }
}

#[test]
fn every_destination_search_keeps_to_one_rule() {
    let mut w = town(41);
    let homes: Vec<BuildingId> = w.buildings.keys().filter(|&b| w.buildings[b].has_homes()).collect();
    let (keep, exclude) = (homes[0], homes[1]);
    // Refused by the cost or excluded:
    // never chosen.
    for _ in 0..200 {
        let got = day::destination(&mut w, day::Pool::Homes, 4, Some(exclude), f32::MIN, |_, b, _| {
            (b != keep).then_some(1.0)
        });
        assert!(got.is_some_and(|g| g != keep && g != exclude && w.buildings[g].has_homes()));
    }
    // The pool is the use asked for: shops are drawn from the shop floors.
    for _ in 0..50 {
        let got = day::destination(&mut w, day::Pool::Shops, 2, None, f32::MIN, |_, _, _| Some(0.0));
        assert!(got.is_some_and(|g| w.buildings[g].has_customers()));
    }
    // A search compares acceptable places: one free home among full ones is
    // found most of the time (draws over full homes do not use up the
    // search, as they did for every search but the newcomers').
    // (Not a house: a house with a household in it is nobody else's.)
    let free = *homes
        .iter()
        .find(|&&h| !w.buildings[h].one_household())
        .expect("a home not a house");
    for &h in &homes {
        let s = w.buildings[h].slot_mut(crate::Use::Homes).unwrap();
        s.capacity = s.occupied + u32::from(h == free);
    }
    let found = (0..100)
        .filter(|_| day::pick_home(&mut w, 1, None, f32::MIN, |_, _, _| Some(0.0)) == Some(free))
        .count();
    let n = homes.len() as f64;
    let draws = (balance::HOME_SEARCH_SAMPLES * balance::DESTINATION_DRAWS_PER_SAMPLE) as f64;
    let blind = 100.0 * (1.0 - (1.0 - 1.0 / n).powf(balance::HOME_SEARCH_SAMPLES as f64));
    let expected = 100.0 * (1.0 - (1.0 - 1.0 / n).powf(draws));
    assert!(
        found as f64 > blind && found as f64 >= 0.7 * expected,
        "found the one free home of {n} {found} times in 100 (expected {expected:.0}, blind draws {blind:.0})"
    );
    // A good-enough place ends the search: the first acceptable draw.
    let first = day::pick_home(&mut w, 0, None, 0.0, |_, _, _| Some(0.0));
    assert!(first.is_some());
}

#[test]
fn a_trip_off_the_map_arrives_by_one_rule() {
    let mut w = town(42);
    let (id, _, far) = driver_at_home(&mut w);
    let (a, b) = (centre(&w, w.households[w.citizens[id].household].home), centre(&w, far));
    w.traffic.delay_factor = 2.0;
    let now = w.time.tick;
    let whole = day::offmap_arrival(&w, id, TravelMode::Driving, Some(a), a, b, now) - now;
    // In today's traffic, whatever the trip is for.
    let free = day::free_s(TravelMode::Driving, a, b, 1.0);
    assert!((whole as f32 - free * 2.0 * crate::TICKS_PER_SECOND as f32).abs() <= 2.0);
    // From half way: the rest of the way.
    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let rest = day::offmap_arrival(&w, id, TravelMode::Driving, Some(mid), a, b, now) - now;
    assert!(rest < whole && rest * 2 >= whole - 4 * crate::TICKS_PER_SECOND as u64);
    // Where it is unknown: the whole way less the time already under way,
    // never before the next tick.
    let gone = whole / 3;
    let unknown = day::offmap_arrival(&w, id, TravelMode::Driving, None, a, b, now - gone) - now;
    assert_eq!(unknown, whole - gone);
    assert_eq!(day::offmap_arrival(&w, id, TravelMode::Driving, None, a, b, 0), now + 1);
    // Without a car it takes longer; on foot traffic does not matter.
    let nocar = day::offmap_arrival(&w, id, TravelMode::NoCar, Some(a), a, b, now) - now;
    assert!(nocar > whole);
    let pace = crate::walk::pace(&w, id);
    let walk = day::offmap_s(&w, TravelMode::Walking, day::free_s(TravelMode::Walking, a, b, pace));
    w.traffic.delay_factor = 6.0;
    let walk_jam = day::offmap_s(&w, TravelMode::Walking, day::free_s(TravelMode::Walking, a, b, pace));
    assert_eq!(walk, walk_jam);
}

#[test]
fn no_road_is_looked_for_far_off_the_map() {
    // A damaged save can hold such a position; the search must not overflow.
    let mut w = town(43);
    w.cache.ensure_roads(&w.roads, w.versions.roads);
    for p in [[1.0e30, 5.0], [5.0, -3.0e9], [f32::NAN, 0.0], [f32::INFINITY, 1.0]] {
        assert!(w.cache.access_near(&w.roads, p).is_none());
    }
    assert!(w.cache.access_near(&w.roads, [100.0, 1028.0]).is_some());
}

/// Someone on foot with a companion who has to go on off screen (their walk
/// lost its way): the companion walking beside them goes with them, not on
/// foot on the map without a walker (#113: the long fuzz found it).
#[test]
fn a_walk_that_goes_off_screen_takes_its_party_along() {
    // (A town whose walker nearest a shop lives with someone.)
    let (mut w, id, near, other) = (31..41)
        .find_map(|seed| {
            let mut w = town(seed);
            let (id, near, _) = driver_at_home_where(&mut w, true);
            let hid = w.citizens[id].household;
            let other = w.households[hid].citizens.iter().copied().find(|&m| m != id)?;
            Some((w, id, near, other))
        })
        .expect("a household of two or more");
    day::go(&mut w, id, near, TripPurpose::Shopping, &[other]);
    assert_eq!(journey(&w, id).mode, TravelMode::Walking);
    let j = journey(&w, other);
    assert_eq!((j.mode, j.driver), (TravelMode::Walking, Some(id)), "beside them");
    assert!(w.walking.walkers.get(&id).is_some_and(|wk| wk.party == vec![other]));
    // (As `walk::reroute` does when no way is left.)
    w.walking.walkers.remove(&id);
    day::continue_off_screen(&mut w, id);
    let (a, b) = (journey(&w, id), journey(&w, other));
    assert!(a.arrive_tick.is_some() && b.arrive_tick == a.arrive_tick, "{a:?} {b:?}");
    assert_eq!(b.driver, None);
    w.check_sim_invariants().unwrap();
}

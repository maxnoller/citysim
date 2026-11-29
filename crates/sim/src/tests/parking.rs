//! Parking rules, each in both directions: every car stands in one place and no two on one space; the car a driver
//! takes is the one they parked; bays only along streets, clear of corners and zebras; a full street sends drivers
//! further away and in the end out of sight (nobody circles); cars of a save from before parking are parked near
//! home; trips under way survive save and load in lockstep; the same town twice is the same.

use crate::citizens::{CitizenId, Location, TravelMode};
use crate::parking::{self, CarAt, CarStage, Leg, SpotKey};
use crate::scenarios::GridPlayer;
use crate::{Cell, Command, RoadKind, World, Zone, balance, geom, scenarios};

const DAY: u64 = balance::TICKS_PER_DAY as u64;
const HOUR: u64 = balance::TICKS_PER_HOUR as u64;

/// A growing street grid at `until` ticks.
fn grid_town(seed: u64, until: u64) -> World {
    let mut w = World::new(seed);
    let mut p = GridPlayer::new(&Zone::ALL);
    while w.time.tick < until {
        p.act(&mut w);
        w.step();
    }
    w
}

#[test]
fn every_car_stands_in_one_place_and_never_on_another() {
    let mut w = World::new(21);
    let mut p = GridPlayer::new(&Zone::ALL);
    let (mut checked, mut parked_max) = (0, 0);
    while w.time.tick < 2 * DAY + 10 * HOUR {
        p.act(&mut w);
        w.step();
        if w.time.tick.is_multiple_of(97) {
            parking::check(&w).unwrap_or_else(|e| panic!("tick {}: {e}", w.time.tick));
            checked += 1;
            parked_max = parked_max.max(w.parking.occ.len());
        }
    }
    w.check_sim_invariants().unwrap();
    // Every household owns its cars, each car once.
    let owned: u32 = w.households.values().map(|h| h.cars as u32).sum();
    assert_eq!(w.parking.cars.len() as u32, owned);
    assert!(
        checked > 100 && parked_max > 200,
        "{checked} looks, at most {parked_max} spaces taken"
    );
    // Cars on the road are household cars driving as their vehicle.
    let on_road = w
        .parking
        .cars
        .values()
        .filter(|c| matches!(c.at, CarAt::Road(_)))
        .count();
    assert!(on_road > 0, "some cars on the road");
}

#[test]
fn drivers_walk_to_their_car_and_from_it_to_the_door() {
    let mut w = grid_town(22, DAY + 7 * HOUR);
    let mut seen = [false; 4];
    for _ in 0..2 * HOUR {
        w.step();
        for &id in w.parking.trips.keys() {
            match parking::stage(&w, id) {
                Some(CarStage::WalkingToCar) => seen[0] = true,
                Some(CarStage::Driving) => seen[1] = true,
                Some(CarStage::LookingForParking) => seen[2] = true,
                Some(CarStage::WalkingFromCar) => seen[3] = true,
                None => {}
            }
            // On foot they are a walker on the pavements.
            if matches!(
                parking::stage(&w, id),
                Some(CarStage::WalkingToCar | CarStage::WalkingFromCar)
            ) {
                assert!(w.walking.walkers.contains_key(&id), "{id:?} walks without a walker");
            }
        }
    }
    assert_eq!(
        seen, [true; 4],
        "walk to the car, drive, look for a space, walk to the door"
    );
    assert!(
        w.parking.stats.kerb > 50 && w.parking.stats.walked_m > 1000.0,
        "{:?}",
        w.parking.stats
    );
}

#[test]
fn the_car_a_driver_takes_is_the_one_they_parked() {
    let mut w = grid_town(23, DAY + 6 * HOUR);
    // Drivers who parked: their car, the space, and the tick (their next trip sets off after it).
    let mut parked: std::collections::BTreeMap<CitizenId, (parking::CarKey, SpotKey, u64)> = Default::default();
    let mut confirmed = 0;
    // (06:00 to 19:00: parked at work in the morning, home in the evening.)
    for _ in 0..13 * HOUR {
        let t0 = w.time.tick;
        let before: Vec<(CitizenId, parking::CarKey, Leg, Option<CarAt>)> = w
            .parking
            .trips
            .iter()
            .map(|(&c, t)| (c, t.car, t.leg, w.parking.cars.get(&t.car).map(|x| x.at)))
            .collect();
        // Where their cars stood before this tick (a car reached at once may pull out on the tick they set off).
        let stood: std::collections::BTreeMap<CitizenId, Option<CarAt>> = parked
            .iter()
            .map(|(&c, &(car, _, _))| (c, w.parking.cars.get(&car).map(|x| x.at)))
            .collect();
        w.step();
        for (c, car, leg, at) in before {
            // Parked this tick (walking on, or arrived): off the road onto a space. (A trip that ends while the car
            // still stands where it was, a departure not made in time, did not park.)
            if matches!(leg, Leg::Searching(_))
                && matches!(at, Some(CarAt::Road(_)))
                && !matches!(w.parking.trips.get(&c).map(|t| t.leg), Some(Leg::Searching(_)))
                && let Some(CarAt::Spot(s)) = w.parking.cars.get(&car).map(|x| x.at)
            {
                parked.insert(c, (car, s, t0));
            }
        }
        // The next trip they set off on.
        let set_off: Vec<(CitizenId, TravelMode, u64)> = parked
            .iter()
            .filter_map(|(&c, &(_, _, since))| match w.citizens.get(c).map(|x| x.location) {
                Some(Location::Travelling(j)) if j.departed_tick >= since => Some((c, j.mode, j.departed_tick)),
                _ => None,
            })
            .collect();
        for (c, mode, departed) in set_off {
            let (car, s, _) = parked[&c];
            match (mode, w.parking.trips.get(&c)) {
                // By car on the map: the same car, from that space (walking to it first, or reached at once).
                (TravelMode::Driving, Some(t)) => {
                    assert_eq!(t.car, car, "{c:?} takes their own car");
                    assert_eq!(stood[&c], Some(CarAt::Spot(s)), "where they left it");
                    if t.leg == Leg::ToCar {
                        assert_eq!(w.parking.cars[&car].at, CarAt::Spot(s), "where they left it");
                    }
                    assert_eq!(w.parking.cars[&car].holder, Some(c));
                    confirmed += 1;
                    parked.remove(&c);
                }
                // By car off the map: the car goes with them (`day::car::leave_offmap`), and stands near where they
                // arrive. Once a trip on the map is under way it may still finish off it (a departure not made in
                // time, a car taken off the road): that is the trip checked above.
                (TravelMode::Driving, None) => {
                    parked.remove(&c);
                }
                // On foot or riding along: the car stays; their next trip is checked.
                _ => {
                    parked.insert(c, (car, s, departed + 1));
                }
            }
        }
    }
    assert!(confirmed >= 3, "{confirmed} drivers went back to their car");
}

#[test]
fn bays_line_streets_only_clear_of_corners_and_zebras() {
    let mut w = World::new(24);
    scenarios::prebuilt(&mut w, |w| {
        w.apply(Command::BuildRoad {
            from: Cell::new(11, 128),
            to: Cell::new(80, 128),
            kind: RoadKind::Street,
        })
        .unwrap();
        w.apply(Command::BuildRoad {
            from: Cell::new(40, 100),
            to: Cell::new(40, 160),
            kind: RoadKind::Avenue,
        })
        .unwrap();
    });
    w.step();
    let mut bays = 0;
    for (s, seg) in w.roads.segments.iter() {
        let runs = parking::kerb_bays(&w, s);
        if seg.kind != RoadKind::Street {
            assert!(runs.iter().all(|r| r.is_empty()), "no bays on the {:?}", seg.kind);
            continue;
        }
        for (side, runs) in runs.iter().enumerate() {
            for &(a, b) in runs {
                bays += 1;
                assert!(a >= 0.0 && b <= seg.length && b - a >= balance::KERB_SPOT_M * 2.0);
                // Clear of the junction zebras by `KERB_CLEAR_M`.
                for (end, n) in [(0.0, seg.a), (seg.length, seg.b)] {
                    let z = crate::walk::zebra_line_at(&w, n, s) + balance::ZEBRA_WIDTH_M * 0.5;
                    let gap = if end == 0.0 { a - z } else { seg.length - z - b };
                    assert!(
                        gap >= balance::KERB_CLEAR_M - 0.01,
                        "side {side}: {gap} m from the corner"
                    );
                }
                for m in crate::walk::midblock_positions(&w, s) {
                    assert!(m + 1.0 < a || m - 1.0 > b, "a bay over a zebra");
                }
            }
        }
    }
    assert!(bays >= 2, "the street has bays");
    // Capacity from the length: one car per `KERB_SPOT_M`.
    let total: u32 = w.roads.segments.keys().map(|s| parking::segment_use(&w, s).1).sum();
    let len: f32 = w
        .roads
        .segments
        .keys()
        .flat_map(|s| {
            parking::kerb_bays(&w, s)
                .into_iter()
                .flatten()
                .map(|(a, b)| b - a)
                .collect::<Vec<_>>()
        })
        .sum();
    assert!(
        total > 0 && (total as f32) <= len / balance::KERB_SPOT_M,
        "{total} spaces in {len} m of bays"
    );
    assert!(
        total as f32 >= 0.8 * len / balance::KERB_SPOT_M - 4.0,
        "{total} spaces in {len} m of bays"
    );
}

#[test]
fn a_full_street_sends_drivers_further_and_then_out_of_sight() {
    let mut w = grid_town(25, DAY + 6 * HOUR);
    parking::ensure(&mut w);
    // A shop without its own car park, with kerb spaces both close by and
    // a little further.
    let band = |w: &World, p: [f32; 2], lo: f32, hi: f32| {
        w.parking
            .index
            .spots
            .iter()
            .any(|k| (lo..=hi).contains(&geom::dist(k.pos, p)) && !parking::taken(w, k.key))
    };
    let b = w
        .buildings
        .iter()
        .find(|(id, b)| {
            let d = crate::walk::door(b);
            b.has_customers()
                && parking::lot_use(&w, *id).1 == 0
                && band(&w, d, 0.0, balance::PARK_WALK_OK_M)
                && band(&w, d, balance::PARK_WALK_OK_M + 1.0, balance::PARK_WALK_MAX_M)
        })
        .map(|(id, _)| id)
        .expect("a shop without its own car park");
    let door = crate::walk::door(&w.buildings[b]);
    let (s0, far0) = parking::choose(&w, b, door).expect("a space near the shop");
    assert!(!far0);
    let near = |w: &World, s: SpotKey| parking::spot_pose(w, s).map_or(f32::MAX, |p| geom::dist(p.0, door));
    assert!(near(&w, s0) <= balance::PARK_WALK_OK_M);
    // Every space within the walk drivers accept taken (held for a pretend car).
    let fake = (w.households.keys().next().unwrap(), 9);
    let close: Vec<SpotKey> = w
        .parking
        .index
        .spots
        .iter()
        .filter(|k| geom::dist(k.pos, door) <= balance::PARK_WALK_OK_M)
        .map(|k| k.key)
        .collect();
    for &s in &close {
        if !parking::taken(&w, s) {
            parking::hold(&mut w, s, fake);
        }
    }
    match parking::choose(&w, b, door) {
        Some((s, far)) => {
            assert!(far, "further away");
            assert!(near(&w, s) > balance::PARK_WALK_OK_M && near(&w, s) <= balance::PARK_WALK_MAX_M);
        }
        None => panic!("a space further away"),
    }
    // Everything within reach taken: none (the car goes out of sight).
    let all: Vec<SpotKey> = w
        .parking
        .index
        .spots
        .iter()
        .filter(|k| geom::dist(k.pos, door) <= balance::PARK_WALK_MAX_M + 40.0)
        .map(|k| k.key)
        .collect();
    for &s in &all {
        if !parking::taken(&w, s) {
            parking::hold(&mut w, s, fake);
        }
    }
    assert!(parking::choose(&w, b, door).is_none());
}

#[test]
fn a_car_trip_drives_to_the_space_once_and_never_circles() {
    let mut w = grid_town(26, DAY + 7 * HOUR);
    // Each car trip's vehicle is sent to its space at most once after it set off.
    let mut redirected: std::collections::BTreeMap<crate::VehicleId, (crate::traffic::Place, u32)> = Default::default();
    for _ in 0..HOUR {
        w.step();
        for (v, t) in w.traffic.trips.iter() {
            let e = redirected.entry(v).or_insert((t.to, 0));
            if e.0 != t.to {
                e.0 = t.to;
                e.1 += 1;
            }
        }
    }
    let worst = redirected.values().map(|x| x.1).max().unwrap_or(0);
    // (A driver whose shop closed on the way turns back home: one more.)
    assert!(worst <= 2, "a car was sent on {worst} times");
}

#[test]
fn an_old_save_gets_its_cars_parked_near_home() {
    let w0 = grid_town(27, DAY + 3 * HOUR);
    let mut w = w0.clone();
    // As a save from before parking: no cars, no car trips.
    w.parking = Default::default();
    for _ in 0..balance::CAR_SWEEP_TICKS + 1 {
        w.step();
    }
    parking::check(&w).unwrap();
    let owned: u32 = w.households.values().map(|h| h.cars as u32).sum();
    assert_eq!(w.parking.cars.len() as u32, owned);
    // Cars at home stand near it.
    let (mut near, mut n) = (0, 0);
    for (&(hid, _), c) in &w.parking.cars {
        let (CarAt::Spot(s), None) = (c.at, c.holder) else {
            continue;
        };
        let Some(h) = w.households.get(hid) else { continue };
        let home = crate::walk::door(&w.buildings[h.home]);
        n += 1;
        if parking::spot_pose(&w, s).is_some_and(|p| geom::dist(p.0, home) <= balance::PARK_WALK_MAX_M) {
            near += 1;
        }
    }
    assert!(n > 50 && near as f32 >= 0.9 * n as f32, "{near} of {n} near home");
}

#[test]
fn car_trips_under_way_survive_save_and_load_in_lockstep() {
    let mut w = grid_town(28, DAY + 8 * HOUR + HOUR / 3);
    let legs = |w: &World| {
        let mut l = [0; 4];
        for t in w.parking.trips.values() {
            l[match t.leg {
                Leg::ToCar => 0,
                Leg::Searching(_) => 1,
                Leg::FromCar => 2,
                _ => 3,
            }] += 1;
        }
        l
    };
    let l = legs(&w);
    assert!(l[0] > 0 && l[1] > 0 && l[2] > 0, "trips in every leg: {l:?}");
    let mut loaded = World::load(&w.save()).unwrap();
    assert!(loaded == w);
    for _ in 0..HOUR / 2 {
        w.step();
        loaded.step();
    }
    assert!(loaded == w, "the loaded city went its own way");
    parking::check(&loaded).unwrap();
    // The same town grown twice is the same.
    let twice = grid_town(28, DAY + 8 * HOUR + HOUR / 3);
    let mut a = twice.clone();
    let mut b = twice;
    for _ in 0..HOUR / 4 {
        a.step();
        b.step();
    }
    assert_eq!(a.save(), b.save());
}

#[test]
fn a_household_moving_in_brings_its_car_and_parks_it() {
    let mut w = grid_town(29, DAY + 10 * HOUR);
    let mut seen = 0;
    for _ in 0..2 * HOUR {
        w.step();
        for (&(hid, _), c) in &w.parking.cars {
            let Some(h) = w.households.get(hid) else { continue };
            let moving = h.citizens.iter().any(|&m| {
                matches!(w.citizens[m].location, Location::Travelling(j) if j.purpose == crate::TripPurpose::MoveIn)
            });
            if moving && let CarAt::Spot(s) = c.at {
                // (Only once it has arrived would it stand at home.)
                let home = crate::walk::door(&w.buildings[h.home]);
                let d = parking::spot_pose(&w, s).map_or(0.0, |p| geom::dist(p.0, home));
                assert!(d <= balance::PARK_WALK_MAX_M + 1.0);
                seen += 1;
            }
        }
    }
    let _ = seen;
    parking::check(&w).unwrap();
}

/// Nobody walks to their car to drive somewhere about as far away as the car
/// (they walk there instead), unless walking is not for them today.
#[test]
fn nobody_walks_to_their_car_to_drive_round_the_corner() {
    let mut w = grid_town(30, DAY + 7 * HOUR);
    let (mut trips, mut near) = (0, 0);
    let mut seen: std::collections::BTreeSet<CitizenId> = Default::default();
    for _ in 0..8 * HOUR {
        w.step();
        for (&c, t) in &w.parking.trips {
            if t.leg != Leg::ToCar || !seen.insert(c) {
                continue;
            }
            let Some(x) = w.walking.walkers.get(&c) else { continue };
            let (Some(from), Some(to)) = (x.from.and_then(|b| w.buildings.get(b)), w.buildings.get(t.to)) else {
                continue;
            };
            let door = crate::walk::door(from);
            let Some(car) = parking::car_position(&w, c) else {
                continue;
            };
            trips += 1;
            if geom::dist(door, crate::walk::door(to)) <= geom::dist(door, car) + balance::CAR_AS_FAR_M {
                near += 1;
            }
        }
    }
    eprintln!("{near} of {trips}");
    assert!(trips > 15, "{trips} walks to a car");
    assert!(
        (near as f32) < 0.15 * trips as f32,
        "{near} of {trips} drove about as far as their car stood"
    );
}

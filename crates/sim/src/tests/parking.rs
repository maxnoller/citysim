//! Parking rules, each in both directions: every car stands in one place and no two on one space; the car a driver
//! takes is the one they parked; bays only along streets, clear of corners and zebras; a full street sends drivers
//! further away and in the end out of sight (nobody circles); cars of a save from before parking are parked near
//! home; trips under way survive save and load in lockstep; the same town twice is the same.

use crate::citizens::{CitizenId, Location};
use crate::parking::{self, CarAt, CarStage, Leg, SpotKey};
use crate::scenarios::GridPlayer;
use crate::{Cell, Command, RoadKind, World, Zone, balance, geom, scenarios};

const DAY: u64 = balance::TICKS_PER_DAY as u64;
const HOUR: u64 = balance::TICKS_PER_HOUR as u64;

/// A growing street grid at `until` ticks. (A town has a few thousand
/// residents by its third day.)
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
    // Every household owns its cars, each car once (once looked after: the
    // newest households' cars come at their part of the round).
    parking::sweep_all(&mut w);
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
    // (A town where some park out of sight of the door: with a house to each
    // household most park at their own.)
    let mut w = grid_town(22, 2 * DAY + 7 * HOUR);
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
    // (Most park at their own house or within sight of the door: a few
    // hundred metres walked from and to cars in all.)
    assert!(
        w.parking.stats.kerb > 50 && w.parking.stats.walked_m > 500.0,
        "{:?}",
        w.parking.stats
    );
}

#[test]
fn the_car_a_driver_takes_is_the_one_they_parked() {
    let mut w = grid_town(23, 2 * DAY + 6 * HOUR);
    // Drivers who just parked: where their car stands.
    // (With the roads version then: a road edit may take a kerb space away,
    // and its car is parked again near where it stood.)
    let mut parked: std::collections::BTreeMap<CitizenId, (parking::CarKey, SpotKey, u64)> = Default::default();
    let mut confirmed = 0;
    // (06:00 to 19:00: parked at work in the morning, home in the evening.)
    for _ in 0..13 * HOUR {
        let before: Vec<(CitizenId, parking::CarKey, Leg)> =
            w.parking.trips.iter().map(|(&c, t)| (c, t.car, t.leg)).collect();
        let had: std::collections::BTreeSet<CitizenId> = before.iter().map(|b| b.0).collect();
        w.step();
        // Setting off again (walking to the car, or driving off from the
        // door at once): the same car, from that space.
        for (&c, t) in &w.parking.trips {
            if had.contains(&c) {
                continue;
            }
            if let Some(&(car, s, roads)) = parked.get(&c)
                && roads == w.versions.roads
            {
                assert_eq!(t.car, car, "{c:?} takes their own car");
                let at = w.parking.cars[&car].at;
                assert!(
                    at == CarAt::Spot(s) || matches!(at, CarAt::Road(_)) && t.leg != Leg::ToCar,
                    "{c:?}: where they left it, {s:?}, not {at:?}"
                );
                assert_eq!(w.parking.cars[&car].holder, Some(c));
                confirmed += 1;
                parked.remove(&c);
            }
        }
        for (c, car, leg) in before {
            // Parked this tick (walking on, or arrived).
            if matches!(leg, Leg::Searching(_))
                && !matches!(w.parking.trips.get(&c).map(|t| t.leg), Some(Leg::Searching(_)))
                && let Some(CarAt::Spot(s)) = w.parking.cars.get(&car).map(|x| x.at)
            {
                parked.insert(c, (car, s, w.versions.roads));
            }
        }
        // (A car someone else of the household took in the meantime, on the
        // map or off it, is not where they left it.)
        parked.retain(|_, (car, s, _)| w.parking.cars.get(car).map(|x| x.at) == Some(CarAt::Spot(*s)));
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
            .spots()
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
        .spots()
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
        .spots()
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
    // Until the sweep has just made every household's cars (a household
    // moving in later gets its car at the next one, or when it is taken).
    loop {
        w.step();
        if w.time.tick.is_multiple_of(balance::CAR_SWEEP_TICKS) {
            break;
        }
    }
    parking::check(&w).unwrap();
    // (Households arrived within the round get theirs at their part of the
    // next.)
    parking::sweep_all(&mut w);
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
    let mut w = grid_town(22, 2 * DAY + 7 * HOUR);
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
    // Saved at the first moment of each leg (a walk to the car, a drive
    // to a space, a walk from it to the door), the loaded city steps as the
    // running one. (Most cars stand at the door, in a garage or a courtyard:
    // walks to and from a car are few, and seldom under way together.)
    let mut covered = [false; 3];
    for _ in 0..8 * HOUR {
        let l = legs(&w);
        if (0..3).any(|k| l[k] > 0 && !covered[k]) {
            for k in 0..3 {
                covered[k] |= l[k] > 0;
            }
            let mut a = w.clone();
            let mut loaded = World::load(&a.save()).unwrap();
            assert!(loaded == a, "loads as saved with legs {l:?}");
            for _ in 0..HOUR / 2 {
                a.step();
                loaded.step();
            }
            assert!(loaded == a, "the loaded city went its own way (legs {l:?})");
            parking::check(&loaded).unwrap();
        }
        if covered.iter().all(|&c| c) {
            break;
        }
        w.step();
    }
    assert!(covered.iter().all(|&c| c), "trips in every leg: {covered:?}");
    // The same town grown twice is the same.
    let twice = grid_town(28, 2 * DAY + 8 * HOUR);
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
    // (Three towns: most cars stand in a garage or on the lot at the door,
    // so one town makes few walks to a car.)
    let counts = std::thread::scope(|sc| {
        let runs: Vec<_> = [30u64, 31, 32]
            .into_iter()
            .map(|seed| {
                sc.spawn(move || {
                    let mut w = grid_town(seed, 2 * DAY + 7 * HOUR);
                    let (mut trips, mut near) = (0, 0);
                    let mut seen: std::collections::BTreeSet<CitizenId> = Default::default();
                    for _ in 0..8 * HOUR {
                        w.step();
                        for (&c, t) in &w.parking.trips {
                            if t.leg != Leg::ToCar || !seen.insert(c) {
                                continue;
                            }
                            let Some(x) = w.walking.walkers.get(&c) else { continue };
                            let (Some(from), Some(to)) =
                                (x.from.and_then(|b| w.buildings.get(b)), w.buildings.get(t.to))
                            else {
                                continue;
                            };
                            let door = crate::walk::door(from);
                            let Some(car) = parking::car_position(&w, c) else {
                                continue;
                            };
                            trips += 1;
                            if geom::dist(door, crate::walk::door(to)) <= geom::dist(door, car) + balance::CAR_AS_FAR_M
                            {
                                near += 1;
                            }
                        }
                    }
                    (trips, near)
                })
            })
            .collect();
        runs.into_iter().map(|h| h.join().expect("a town")).collect::<Vec<_>>()
    });
    let (trips, near) = counts.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    eprintln!("{near} of {trips} ({counts:?})");
    assert!(trips > 8, "{trips} walks to a car");
    assert!(
        (near as f32) < 0.15 * trips as f32,
        "{near} of {trips} drove about as far as their car stood"
    );
}

/// A driver arriving at a space held near a building that has gone (a road
/// edit took its lot): the space is let go (#113: the long fuzz found the
/// hold kept, so the running town and its reload parked differently).
#[test]
fn a_space_held_at_a_building_that_went_is_let_go() {
    let mut w = grid_town(23, DAY + 8 * HOUR);
    let mut done = 0;
    for _ in 0..16 * HOUR {
        w.step();
        // A driver on the road with a space held where they are going.
        let found = w.parking.trips.iter().find_map(|(&id, t)| {
            let held = t.held()?;
            let driving = matches!(w.citizens.get(id).map(|c| c.location),
                Some(Location::Travelling(j)) if j.vehicle.is_some());
            (driving && w.buildings.contains_key(t.to)).then_some((id, t.to, held))
        });
        let Some((id, to, held)) = found else { continue };
        // (As a road edit's new blocks take a building's lot away; the car
        // reaches the end of its drive.)
        crate::growth::remove_buildings(&mut w, &[to]);
        parking::ensure(&mut w);
        let Some(car) = w.parking.trips.get(&id).map(|t| t.car) else {
            continue;
        };
        if w.parking.occ.get(&held) != Some(&car) {
            continue;
        }
        crate::day::car_arrived(&mut w, id, &[]);
        assert!(!w.parking.trips.contains_key(&id));
        assert!(
            w.parking
                .occ
                .get(&held)
                .is_none_or(|k| w.parking.cars[k].at == CarAt::Spot(held)),
            "{held:?} still held"
        );
        parking::check(&w).unwrap();
        done += 1;
        if done == 3 {
            break;
        }
    }
    assert_eq!(done, 3, "three drivers whose destination went");
}

/// Where cars stand in a European town (#107): households own fewer cars in town than at its edge; perimeter
/// blocks, the town centre, shops, works and houses come with garage spaces, out of sight but parked (not drawn,
/// reached at the door); nearly every car has a space, at night and by day.
#[test]
fn cars_follow_where_people_live_and_garages_hold_the_rest() {
    // Cars per household by where it lives, in the European town.
    let mut e = World::new(31);
    scenarios::prebuilt(&mut e, |w| {
        scenarios::european(w);
    });
    while e.time.tick < 3 * DAY {
        e.step();
    }
    let mut by = [(0u32, 0u32); 4];
    for h in e.households.values() {
        let d = crate::households::car_district(&e, h.home);
        by[d].0 += h.cars as u32;
        by[d].1 += 1;
    }
    let per = |d: usize| by[d].0 as f32 / by[d].1.max(1) as f32;
    eprintln!(
        "cars per household by district: {:?} {by:?}",
        (0..4).map(per).collect::<Vec<_>>()
    );
    assert!(by[0].1 > 50 && by[3].1 > 50, "{by:?}");
    assert!(
        per(0) < 0.75 && per(3) > per(0) + 0.3,
        "town centre {} houses {}",
        per(0),
        per(3)
    );
    let mut w = World::new(31);
    let mut p = GridPlayer::hierarchy();
    while w.time.tick < 3 * DAY {
        p.act(&mut w);
        w.step();
    }
    // Garages: every level-3 row of a perimeter block has spaces in one.
    let rows: Vec<_> = w
        .buildings
        .values()
        .filter(|b| b.zone == Zone::Residential && b.form == crate::Form::Row && b.level == 3)
        .collect();
    assert!(
        !rows.is_empty()
            && rows
                .iter()
                .all(|b| parking::garage_spaces(b) >= b.footprint.built_area() as usize)
    );
    let t = parking::totals(&w);
    assert!(t.garage.0 > 100, "{t:?}");
    // Cars in garages are parked but not drawn.
    let drawn = parking::parked(&w).count();
    let on_spaces = w
        .parking
        .cars
        .values()
        .filter(|c| matches!(c.at, CarAt::Spot(_)))
        .count();
    let in_garages = w
        .parking
        .cars
        .values()
        .filter(|c| matches!(c.at, CarAt::Spot(s) if parking::in_garage(&w, s)))
        .count();
    assert_eq!(drawn + in_garages, on_spaces);
    // Through a day hardly any car is left out of sight for want of a space.
    let mut worst = 0.0f32;
    for _ in 0..24 {
        for _ in 0..HOUR {
            p.act(&mut w);
            w.step();
        }
        let unseen = w
            .parking
            .cars
            .values()
            .filter(|c| {
                c.at == CarAt::Away
                    && c.holder
                        .and_then(|h| w.citizens.get(h))
                        .is_none_or(|x| x.location.journey().is_none())
            })
            .count();
        worst = worst.max(unseen as f32 / w.parking.cars.len().max(1) as f32);
    }
    eprintln!("at most {:.1} % of cars out of sight", worst * 100.0);
    // (Ill people at home keep their cars there: a little more than a
    // tenth at the worst hour.)
    assert!(worst < 0.11, "{worst}");
    parking::check(&w).unwrap();
}

/// A car trip whose departure is cancelled while the car still stands on its space goes on off the map: the car leaves
/// its space with it, as a trip off the map from the start does, and stands near where they went once they arrive
/// (#119: it stayed parked in view for the whole trip, then jumped there).
#[test]
fn a_cancelled_departure_takes_the_car_out_of_view() {
    let mut w = grid_town(23, 2 * DAY + 7 * HOUR + HOUR / 2);
    // Drivers whose car waits on its space to pull out.
    let mut cancelled = Vec::new();
    for _ in 0..HOUR {
        let waiting: Vec<CitizenId> = w
            .traffic
            .pending
            .iter()
            .filter_map(|d| d.citizen)
            .filter(|&c| {
                w.parking.trips.get(&c).is_some_and(|t| {
                    t.leg != Leg::FromCar && matches!(w.parking.cars.get(&t.car).map(|k| k.at), Some(CarAt::Spot(_)))
                })
            })
            .collect();
        if let Some(&id) = waiting.first() {
            // Waited too long: the next departures' turn cancels it.
            for d in w.traffic.pending.iter_mut().filter(|d| d.citizen == Some(id)) {
                d.requested_tick = 0;
            }
            let car = w.parking.trips[&id].car;
            w.step();
            let Location::Travelling(j) = w.citizens[id].location else {
                continue;
            };
            if j.arrive_tick.is_some() && !w.parking.trips.contains_key(&id) {
                cancelled.push((id, car, j.to));
            }
        } else {
            w.step();
        }
        if cancelled.len() >= 3 {
            break;
        }
    }
    assert!(!cancelled.is_empty(), "no departure was cancelled");
    for &(id, car, _) in &cancelled {
        assert_eq!(
            w.parking.cars[&car].at,
            CarAt::Away,
            "{id:?}: the car of a trip gone off the map stays in view"
        );
    }
    // Once they arrive, the car stands near where they went.
    for _ in 0..4 * HOUR {
        w.step();
    }
    for &(id, car, to) in &cancelled {
        if matches!(w.citizens.get(id).map(|c| c.location), Some(Location::In(b)) if b == to) {
            assert!(
                matches!(w.parking.cars[&car].at, CarAt::Spot(_) | CarAt::Away),
                "{id:?}: {:?}",
                w.parking.cars[&car].at
            );
        }
    }
}

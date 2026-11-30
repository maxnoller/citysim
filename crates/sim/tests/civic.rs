//! Fire, police and health: stations that cover what their vehicles reach in
//! time, calls answered by real vehicles through traffic, what an answer too
//! late does, saves of runs under way, and the grace of older saves.

mod common;

use citysim_sim::services::{self, CallState, Facility, IncidentKind, RunStage, Service};
use citysim_sim::*;
use common::*;

/// Place `f` on the free road land nearest the town's middle.
fn place_mid(w: &mut World, f: Facility) -> BuildingId {
    w.economy.money += 1_000_000;
    let mid = {
        let homes: Vec<[f32; 2]> = w
            .buildings
            .values()
            .filter(|b| b.has_homes())
            .map(|b| b.center())
            .collect();
        let s = homes.iter().fold([0.0f32; 2], |a, p| [a[0] + p[0], a[1] + p[1]]);
        [s[0] / homes.len() as f32, s[1] / homes.len() as f32]
    };
    let before: Vec<BuildingId> = w.buildings.keys().collect();
    assert!(
        scenarios::place_near(w, f, mid, 600.0).unwrap(),
        "{f:?} placed near the middle"
    );
    w.buildings
        .keys()
        .find(|k| !before.contains(k))
        .expect("the new building")
}

/// A home far from `from`, with residents.
fn a_home(w: &World) -> BuildingId {
    w.buildings
        .iter()
        .filter(|(_, b)| b.has_homes() && b.residents() > 0)
        .map(|(id, _)| id)
        .next()
        .expect("a home")
}

#[test]
fn a_fire_station_answers_a_fire_and_its_engine_drives_there_and_back() {
    let mut w = town();
    let st = place_mid(&mut w, Facility::FireStation);
    let home = a_home(&w);
    for _ in 0..50 {
        w.step();
    }
    assert!(
        services::response_to(&w, Service::Fire, home).is_some(),
        "the station reaches it"
    );
    let call = services::incidents::raise(&mut w, IncidentKind::Fire, home).unwrap();
    assert_eq!(w.services.civic.incidents[&call].state, CallState::Coming);
    let run = w.services.civic.incidents[&call].run.unwrap();
    // The engine is a real vehicle on the road, lights on, a fire engine's
    // body.
    let mut seen_on_road = false;
    let mut worked = false;
    for _ in 0..(20 * 600) {
        w.step();
        match w.services.civic.runs.get(&run).map(|r| (r.stage, r.vehicle)) {
            Some((RunStage::Out, Some(v))) => {
                let car = &w.vehicles[v];
                assert_eq!(car.class, VehicleClass::FireEngine);
                assert!(car.siren);
                assert_eq!(w.traffic.trips.get(v).unwrap().purpose, TripPurpose::Service);
                assert_eq!(services::run_of(&w, v).unwrap().station, st);
                seen_on_road = true;
            }
            Some((RunStage::Working { .. }, _)) => worked = true,
            Some((RunStage::Back, Some(v))) => assert!(!w.vehicles[v].siren, "lights off on the way back"),
            None => break,
            _ => {}
        }
    }
    assert!(seen_on_road && worked, "on the road {seen_on_road}, at work {worked}");
    assert!(!w.services.civic.runs.contains_key(&run), "back at the station");
    assert!(!w.services.civic.incidents.contains_key(&call), "the fire is out");
    let log = w.services.civic.stations[&st];
    assert!(log.calls >= 1, "{}", log.calls);
    assert!(log.mean_response_s().unwrap() > 5.0);
    assert!(w.services.civic.today.calls[0] >= 1);
    assert!(w.services.civic.damaged.get(&home).is_none(), "in time: no damage");
    w.check_sim_invariants().unwrap();
}

#[test]
fn a_fire_nobody_reaches_damages_its_building_and_a_second_burns_it_out() {
    let mut w = town();
    w.services.civic.grace_until = 0;
    assert!(
        !w.buildings
            .values()
            .any(|b| b.placed.is_some_and(|p| p.facility.emergency().is_some()))
    );
    let home = a_home(&w);
    let fp = w.buildings[home].footprint;
    let people = w.citizens.len();
    services::incidents::raise(&mut w, IncidentKind::Fire, home).unwrap();
    for _ in 0..(20 * (balance::FIRE_REACH_S as usize + 10)) {
        w.step();
    }
    assert!(services::damaged(&w, home).is_some(), "damaged");
    assert!(
        w.services
            .civic
            .notices
            .iter()
            .any(|n| n.kind == services::NoticeKind::Damaged)
    );
    services::incidents::raise(&mut w, IncidentKind::Fire, home).unwrap();
    for _ in 0..(20 * (balance::FIRE_REACH_S as usize + 10)) {
        w.step();
    }
    assert!(!w.buildings.contains_key(home), "burnt out");
    assert!(
        w.services.civic.ruins.iter().any(|r| r.footprint == fp),
        "its ruin stands"
    );
    assert!(!w.households.values().any(|h| h.home == home), "its people left it");
    let _ = people;
    w.check_sim_invariants().unwrap();
}

#[test]
fn in_the_grace_period_a_fire_does_no_damage() {
    let mut w = town();
    assert!(w.services.civic.in_grace(w.time.tick));
    let home = a_home(&w);
    services::incidents::raise(&mut w, IncidentKind::Fire, home).unwrap();
    for _ in 0..(20 * (balance::FIRE_REACH_S as usize + 10)) {
        w.step();
    }
    assert!(services::damaged(&w, home).is_none());
}

#[test]
fn cover_is_by_road_time_and_shrinks_when_the_runs_are_slow() {
    let mut w = town();
    let st = place_mid(&mut w, Facility::FireStation);
    w.step();
    let homes: Vec<BuildingId> = w
        .buildings
        .iter()
        .filter(|(_, b)| b.has_homes())
        .map(|(id, _)| id)
        .collect();
    let covered = |w: &World| {
        homes
            .iter()
            .filter(|&&h| services::covered(w, Service::Fire, h))
            .count()
    };
    let before = covered(&w);
    assert!(before > homes.len() / 2, "{before} of {}", homes.len());
    // Nearer homes answer sooner.
    let pos = w.buildings[st].center();
    let mut by_dist: Vec<(f32, f32)> = homes
        .iter()
        .filter_map(|&h| {
            let t = services::response_to(&w, Service::Fire, h)?;
            Some((geom::dist(pos, w.buildings[h].center()), t))
        })
        .collect();
    by_dist.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = by_dist.len();
    let near: f32 = by_dist[..n / 4].iter().map(|x| x.1).sum::<f32>() / (n / 4) as f32;
    let far: f32 = by_dist[3 * n / 4..].iter().map(|x| x.1).sum::<f32>() / (n - 3 * n / 4) as f32;
    assert!(near < far, "near {near} s, far {far} s");
    // A station whose runs were measured slow (a jammed town) covers less.
    w.services.civic.stations.entry(st).or_default().slowdown = 3.5;
    assert!(covered(&w) < before, "{} vs {before}", covered(&w));
}

#[test]
fn a_road_edit_far_away_does_not_work_out_a_stations_reach_again() {
    let mut w = town();
    place_mid(&mut w, Facility::FireStation);
    w.step();
    let n = services::cover::computations(&w);
    // A street at the far south of the map.
    w.economy.money += 100_000;
    w.apply(Command::BuildRoad {
        from: c(200, 240),
        to: c(230, 240),
        kind: RoadKind::Street,
    })
    .unwrap();
    w.step();
    assert_eq!(services::cover::computations(&w), n, "untouched");
    // A street from a junction the station reaches: worked out again.
    let st = w
        .buildings
        .iter()
        .find(|(_, b)| b.placed.is_some_and(|p| p.facility == Facility::FireStation))
        .unwrap()
        .1
        .center();
    // A short street at right angles off the nearest road, away from it.
    let mut segs: Vec<(f32, SegmentId)> = w.roads.segments.iter().map(|(id, sg)| (sg.nearest(st).1, id)).collect();
    segs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut built = false;
    for &(_, sid) in segs.iter().skip(1).take(10) {
        let sg = &w.roads.segments[sid];
        let mid = sg.curve.pose_at(sg.length * 0.5, 0.0);
        let r = [-mid.dir[1], mid.dir[0]];
        for side in [1.0f32, -1.0] {
            let end = [mid.pos[0] + side * r[0] * 40.0, mid.pos[1] + side * r[1] * 40.0];
            let cmd = Command::Clearing(Box::new(Command::BuildCurve {
                curve: Curve::straight(mid.pos, end),
                kind: RoadKind::Street,
            }));
            let v = w.versions.roads;
            if w.apply(cmd).is_ok() && w.versions.roads != v {
                built = true;
                break;
            }
        }
        if built {
            break;
        }
    }
    assert!(built, "a street near the station");
    w.step();
    assert!(services::cover::computations(&w) > n);
}

#[test]
fn an_ambulance_takes_its_patient_to_a_bed_and_the_ill_miss_work() {
    let mut w = town();
    let clinic = place_mid(&mut w, Facility::Clinic);
    w.step();
    let worker = w
        .citizens
        .iter()
        .find(|(_, c)| c.job.is_some())
        .map(|(id, _)| id)
        .expect("a worker");
    let home = w.households[w.citizens[worker].household].home;
    let call = services::incidents::raise(&mut w, IncidentKind::Illness, home).unwrap();
    let patient = w.services.civic.incidents[&call].citizen.unwrap();
    let mut bed = false;
    for _ in 0..(20 * 900) {
        w.step();
        if w.services
            .civic
            .sick
            .get(&patient)
            .is_some_and(|s| s.bed == Some(clinic))
        {
            bed = true;
            break;
        }
    }
    assert!(bed, "in a bed of the clinic");
    assert_eq!(services::beds(&w, clinic).0, 1);
    assert!(services::is_sick(&w, patient));
    w.check_sim_invariants().unwrap();
}

#[test]
fn staff_work_at_placed_buildings_and_pay_no_business_tax() {
    let mut w = town();
    let st = place_mid(&mut w, Facility::FireStation);
    let staff = Facility::FireStation.spec().staff as u32;
    assert_eq!(w.buildings[st].uses.get(Use::Public).unwrap().capacity, staff);
    for _ in 0..(DAY / 2) {
        w.step();
    }
    assert!(w.buildings[st].uses.workers() > 0, "staff hired");
    assert!(w.stats.jobs >= w.stats.commercial_jobs + w.stats.industrial_jobs + staff);
    // Funding: fewer places, nobody let go.
    let workers = w.buildings[st].uses.workers();
    w.apply(Command::SetFunding {
        building: st,
        percent: 50,
    })
    .unwrap();
    let cap = w.buildings[st].uses.get(Use::Public).unwrap().capacity;
    assert!(cap >= workers && cap <= staff);
    w.check_sim_invariants().unwrap();
}

#[test]
fn runs_under_way_survive_a_save_in_lockstep() {
    let mut w = town();
    place_mid(&mut w, Facility::FireStation);
    place_mid(&mut w, Facility::PoliceStation);
    w.step();
    let home = a_home(&w);
    services::incidents::raise(&mut w, IncidentKind::Fire, home).unwrap();
    services::incidents::raise(&mut w, IncidentKind::Crime, home).unwrap();
    // Until a vehicle is on the road.
    for _ in 0..400 {
        w.step();
        if w.services.civic.runs.values().any(|r| r.vehicle.is_some()) {
            break;
        }
    }
    assert!(w.services.civic.runs.values().any(|r| r.vehicle.is_some()));
    let mut loaded = World::load(&w.save()).unwrap();
    assert!(loaded == w, "loads as saved");
    for v in w.vehicles.keys() {
        assert_eq!(loaded.vehicles[v].class, w.vehicles[v].class);
        assert_eq!(loaded.vehicles[v].siren, w.vehicles[v].siren);
    }
    for _ in 0..3000 {
        w.step();
        loaded.step();
    }
    assert!(loaded == w, "and steps alike");
}

#[test]
fn a_save_from_before_the_stations_loads_with_a_grace_period() {
    let mut w = town();
    for _ in 0..(3 * DAY) {
        w.step();
    }
    assert!(!w.services.civic.in_grace(w.time.tick));
    let old = save::save_with_extension(&w, 7, 17);
    let loaded = World::load(&old).unwrap();
    assert!(loaded.services.civic.in_grace(loaded.time.tick));
    assert!(loaded.services.civic.incidents.is_empty());
    assert_eq!(loaded.buildings.len(), w.buildings.len());
}

#[test]
fn a_damaged_civic_block_is_refused() {
    let mut w = town();
    place_mid(&mut w, Facility::FireStation);
    w.step();
    let home = a_home(&w);
    services::incidents::raise(&mut w, IncidentKind::Fire, home).unwrap();
    let st = w
        .buildings
        .iter()
        .find(|(_, b)| b.is_placed() && b.placed.unwrap().facility == Facility::FireStation)
        .unwrap()
        .0;
    w.services.civic.stations.entry(st).or_default().slowdown = f32::NAN;
    match World::load(&w.save()) {
        Err(save::LoadError::Corrupt(c)) => assert_eq!(c.kind, save::Damage::Services, "{c}"),
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn a_town_without_stations_has_damage_and_crime_a_served_one_less() {
    let run = |stations: bool| {
        let mut w = town();
        w.services.civic.grace_until = 0;
        if stations {
            place_mid(&mut w, Facility::FireStation);
            place_mid(&mut w, Facility::PoliceStation);
        }
        // Many calls at once, as in a long run.
        let homes: Vec<BuildingId> = w
            .buildings
            .iter()
            .filter(|(_, b)| b.has_homes())
            .map(|(id, _)| id)
            .step_by(7)
            .take(12)
            .collect();
        for (k, &h) in homes.iter().enumerate() {
            let kind = if k % 2 == 0 {
                IncidentKind::Fire
            } else {
                IncidentKind::Crime
            };
            services::incidents::raise(&mut w, kind, h);
            for _ in 0..200 {
                w.step();
            }
        }
        for _ in 0..(20 * 400) {
            w.step();
        }
        let crime: f32 = w.services.civic.crime.values().sum();
        (w.services.civic.damaged.len() + w.services.civic.ruins.len(), crime)
    };
    let ((bad_dmg, bad_crime), (ok_dmg, ok_crime)) = (run(false), run(true));
    eprintln!("without stations: {bad_dmg} damaged, crime {bad_crime}; with: {ok_dmg}, {ok_crime}");
    assert!(bad_dmg > ok_dmg && bad_crime > ok_crime);
}

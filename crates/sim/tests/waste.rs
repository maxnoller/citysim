//! Refuse: piles by use and time, rounds by real lorries from a depot, tips
//! that fill, refuse taken out of town without one, what piles do to the
//! land, saves of rounds under way.

mod common;

use citysim_sim::services::waste::{self, RoundStage};
use citysim_sim::services::{self, Facility};
use citysim_sim::*;
use common::*;

/// Place `f` on the free road land nearest the town's homes.
fn place_mid(w: &mut World, f: Facility) -> BuildingId {
    w.economy.money += 1_000_000;
    let homes: Vec<[f32; 2]> = w
        .buildings
        .values()
        .filter(|b| b.has_homes())
        .map(|b| b.center())
        .collect();
    let s = homes.iter().fold([0.0f32; 2], |a, p| [a[0] + p[0], a[1] + p[1]]);
    let mid = [s[0] / homes.len() as f32, s[1] / homes.len() as f32];
    let before: Vec<BuildingId> = w.buildings.keys().collect();
    assert!(scenarios::place_near(w, f, mid, 900.0).unwrap(), "{f:?} placed");
    w.buildings
        .keys()
        .find(|k| !before.contains(k))
        .expect("the new building")
}

fn total_pile(w: &World) -> f32 {
    w.buildings.keys().map(|b| waste::pile(w, b)).sum()
}

#[test]
fn refuse_piles_up_by_use_and_time() {
    let mut w = town();
    let home = w
        .buildings
        .iter()
        .find(|(_, b)| b.residents() > 2)
        .map(|(id, _)| id)
        .unwrap();
    let r = waste::rate(&w.buildings[home]);
    assert!(r > 0.0);
    let d0 = waste::days_waiting(&w, home);
    for _ in 0..(DAY / 2) {
        w.step();
    }
    let d1 = waste::days_waiting(&w, home);
    assert!(d1 > d0, "{d0} -> {d1} days");
    assert!(waste::pile(&w, home) > 0.0);
    assert!(waste::days_waiting(&w, home) <= balance::WASTE_PILE_CAP_DAYS);
}

#[test]
fn a_depot_sends_lorries_that_empty_streets_and_unload_at_the_landfill() {
    let mut w = town();
    // A day of refuse waiting.
    for _ in 0..DAY {
        w.step();
    }
    let landfill = place_mid(&mut w, Facility::Landfill);
    let depot = place_mid(&mut w, Facility::WasteDepot);
    let before = total_pile(&w);
    let mut seen_lorry = false;
    for _ in 0..(3 * DAY / 2) {
        if w.services.waste.filled.get(&landfill).copied().unwrap_or(0.0) > 0.0 && seen_lorry {
            break;
        }
        w.step();
        for r in w.services.waste.rounds.values() {
            assert_eq!(r.depot, depot);
            if let Some(v) = r.vehicle {
                assert_eq!(w.vehicles[v].class, VehicleClass::RefuseLorry);
                assert_eq!(w.traffic.trips.get(v).unwrap().purpose, TripPurpose::Service);
                assert!(!w.vehicles[v].siren);
                assert!(waste::round_of_vehicle(&w, v).is_some());
                seen_lorry = true;
            }
        }
    }
    assert!(seen_lorry, "a lorry on the road");
    let c = w.services.waste.today.collected + w.services.waste.yesterday.collected;
    assert!(c > 1.0, "collected {c} t");
    assert!(
        w.services.waste.filled.get(&landfill).copied().unwrap_or(0.0) > 0.0,
        "the landfill took refuse"
    );
    assert!(total_pile(&w) < before + c, "the piles went down by what was collected");
    assert!(waste::fill_share(&w, landfill) > 0.0);
    w.check_sim_invariants().unwrap();
}

#[test]
fn without_a_tip_the_refuse_leaves_town_at_a_price() {
    let mut w = town();
    for _ in 0..DAY {
        w.step();
    }
    place_mid(&mut w, Facility::WasteDepot);
    for _ in 0..DAY {
        w.step();
    }
    let d = w.services.waste.today;
    let y = w.services.waste.yesterday;
    assert!(d.exported + y.exported > 0.0, "{d:?} {y:?}");
    assert!(d.export_cost + y.export_cost > 0.0);
    // A budget line.
    assert!(economy::service_lines(&w).civic[3] > 0 || w.economy.last_day_costs.lines.civic[3] > 0);
}

#[test]
fn piles_nobody_collects_lower_the_land_around_them() {
    let mut w = town();
    for _ in 0..(4 * DAY) {
        w.step();
    }
    let homes: Vec<BuildingId> = w
        .buildings
        .iter()
        .filter(|(_, b)| b.has_homes())
        .map(|(id, _)| id)
        .collect();
    assert!(
        homes
            .iter()
            .any(|&h| waste::days_waiting(&w, h) > balance::WASTE_OVERDUE_DAYS)
    );
    assert!(!w.services.waste.grid.is_empty(), "overdue refuse is counted");
    let worst = homes
        .iter()
        .map(|&h| waste::waste_at(&w, land::spot_of(&w.buildings[h])))
        .fold(0.0f32, f32::max);
    assert!(worst > 0.2, "{worst}");
    let p = land::parts_at(&w, land::spot_of(&w.buildings[homes[0]]));
    assert!(p.hooks.waste >= 0.0);
}

#[test]
fn rounds_under_way_survive_a_save_in_lockstep() {
    let mut w = town();
    for _ in 0..DAY {
        w.step();
    }
    place_mid(&mut w, Facility::Landfill);
    place_mid(&mut w, Facility::WasteDepot);
    // (The depot's street can stand in the evening queue for a while: the
    // lorry pulls out when it moves.)
    for _ in 0..8000 {
        w.step();
        if w.services.waste.rounds.values().any(|r| r.vehicle.is_some()) {
            break;
        }
    }
    assert!(w.services.waste.rounds.values().any(|r| r.vehicle.is_some()));
    let mut l = World::load(&w.save()).unwrap();
    assert!(l == w, "loads as saved");
    for _ in 0..3000 {
        w.step();
        l.step();
    }
    assert!(l == w, "and steps alike");
}

#[test]
fn a_save_from_before_refuse_starts_its_bins_at_the_load() {
    let mut w = town();
    for _ in 0..(2 * DAY) {
        w.step();
    }
    let old = save::save_with_extension(&w, 7, 21);
    let l = World::load(&old).unwrap();
    assert_eq!(l.services.waste.epoch, l.time.tick);
    assert!(l.buildings.keys().all(|b| waste::days_waiting(&l, b) == 0.0));
}

#[test]
fn a_damaged_refuse_block_is_refused() {
    let mut w = town();
    place_mid(&mut w, Facility::Landfill);
    w.step();
    let lf = w
        .buildings
        .iter()
        .find(|(_, b)| b.placed.is_some_and(|p| p.facility == Facility::Landfill))
        .unwrap()
        .0;
    w.services.waste.filled.insert(lf, f32::NAN);
    match World::load(&w.save()) {
        Err(save::LoadError::Corrupt(c)) => assert_eq!(c.kind, save::Damage::Services, "{c}"),
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn an_incinerator_burns_what_it_is_brought_and_makes_power() {
    let mut w = town();
    w.stats.population = 10_000;
    let inc = place_mid(&mut w, Facility::Incinerator);
    w.services.waste.bunker.insert(inc, 20.0);
    for _ in 0..(2 * balance::TICKS_PER_HOUR) {
        w.step();
    }
    assert!(w.services.waste.bunker[&inc] < 20.0, "burnt some");
    let v = services::facility_view(&w, inc).unwrap();
    assert!(v.output.available > 0.0, "power while it burns: {:?}", v.output);
    let stage_ok = |s: RoundStage| !matches!(s, RoundStage::Away { .. });
    assert!(
        w.services
            .waste
            .rounds
            .values()
            .all(|r| stage_ok(r.stage) || r.load >= 0.0)
    );
}

#[test]
fn the_street_index_follows_growth_and_road_edits() {
    let mut w = town();
    assert!(waste::street_index_is_fresh(&mut w));
    let v0 = w.versions.buildings;
    for k in 0..(DAY / 2) {
        w.step();
        if k % 997 == 0 {
            assert!(waste::street_index_is_fresh(&mut w), "after step {k}");
        }
    }
    assert!(w.versions.buildings > v0, "the town grew");
    // A road taken away: its buildings find other streets, or none.
    let (seg, len) = w
        .roads
        .segments
        .iter()
        .map(|(id, s)| (id, s.length))
        .find(|x| x.1 > 30.0)
        .expect("a road");
    let _ = w.apply(Command::RemoveRoad {
        segment: seg,
        from_m: 0.0,
        to_m: len,
    });
    w.step();
    assert!(waste::street_index_is_fresh(&mut w));
}

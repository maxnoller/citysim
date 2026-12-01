//! Buildings the player places, and the services they provide: placing and
//! refusing, roads that do not go through them, the bulldozer, exact undo,
//! saves, and supply shared out along the roads.

mod common;

use citysim_sim::services::{self, Facility, PlaceProblem, Service};
use citysim_sim::*;
use common::*;

/// A street from the highway's end going north at cell x = 13, with zoned
/// land on both sides, and a street east along y = 128.
fn strip() -> World {
    let mut w = world();
    road(&mut w, (11, 128), (13, 128));
    road(&mut w, (13, 128), (13, 96));
    road(&mut w, (13, 128), (40, 128));
    zone(&mut w, (8, 97), (12, 127), Zone::Residential);
    zone(&mut w, (14, 97), (18, 127), Zone::Commercial);
    w
}

/// Place `f` where the tool would for the pointer at cell `(x, y)`.
fn place_at(w: &mut World, f: Facility, x: i32, y: i32) -> Result<Outcome, CommandError> {
    let (cell, facing) = services::snap(w, f, c(x, y).center(), 0).expect("a road side nearby");
    w.apply(Command::Place {
        facility: f,
        cell,
        facing,
    })
}

#[test]
fn a_car_park_is_placed_on_road_land_paid_for_and_holds_its_cells() {
    let mut w = strip();
    let money = w.economy.money;
    let (cell, facing) = services::snap(&w, Facility::CarPark, c(16, 110).center(), 0).unwrap();
    let cmd = Command::Place {
        facility: Facility::CarPark,
        cell,
        facing,
    };
    let p = w.preview(&cmd).unwrap();
    let o = w.apply(cmd).unwrap();
    assert_eq!(p, o, "preview is the outcome");
    assert_eq!(o.cost, Facility::CarPark.spec().price);
    assert_eq!(w.economy.money, money - o.cost);
    let fp = o.placed.unwrap();
    assert_eq!(fp.area(), 9);
    let (id, b) = w.buildings.iter().find(|(_, b)| b.is_placed()).unwrap();
    assert_eq!(b.placed.unwrap().facility, Facility::CarPark);
    assert!(!b.gives_way_to_roads());
    for c in b.cells() {
        assert_eq!(w.zoning.cell(c).unwrap().building, Some(id));
    }
    // Facing the road it was snapped to.
    assert!(lots::has_frontage(&w, &b.footprint, b.facing));
    w.check_invariants().unwrap();
    w.check_sim_invariants().unwrap();
    // Nothing grows on it, and it stands for days (no abandonment).
    for _ in 0..(3 * DAY) {
        w.step();
    }
    assert!(w.buildings.get(id).is_some_and(|b| b.is_placed()));
    w.check_sim_invariants().unwrap();
}

#[test]
fn placing_is_refused_with_its_reason() {
    let mut w = strip();
    w.stats.population = 0;
    // A garage needs a bigger town.
    let (cell, facing) = services::snap(&w, Facility::Garage, c(16, 110).center(), 0).unwrap();
    let e = w
        .preview(&Command::Place {
            facility: Facility::Garage,
            cell,
            facing,
        })
        .unwrap_err();
    assert!(
        matches!(e, CommandError::CannotPlace(PlaceProblem::Locked { needs: 3000 })),
        "{e:?}"
    );
    // A pumping station away from the river.
    let (cell, facing) = services::snap(&w, Facility::WaterPump, c(30, 126).center(), 0).unwrap();
    let e = w
        .apply(Command::Place {
            facility: Facility::WaterPump,
            cell,
            facing,
        })
        .unwrap_err();
    assert!(
        matches!(e, CommandError::CannotPlace(PlaceProblem::AwayFromRiver { .. })),
        "{e:?}"
    );
    assert!(e.to_string().contains("river"));
    // Two on one spot.
    place_at(&mut w, Facility::CarPark, 16, 110).unwrap();
    let e = place_at(&mut w, Facility::CarPark, 16, 110).unwrap_err();
    assert!(
        matches!(e, CommandError::CannotPlace(PlaceProblem::InTheWay { .. })),
        "{e:?}"
    );
    // Facing away from the road.
    let (cell, facing) = services::snap(&w, Facility::Well, c(9, 100).center(), 0).unwrap();
    let away = match facing {
        Facing::PlusX => Facing::MinusX,
        Facing::MinusX => Facing::PlusX,
        Facing::PlusY => Facing::MinusY,
        Facing::MinusY => Facing::PlusY,
    };
    let e = w
        .preview(&Command::Place {
            facility: Facility::Well,
            cell,
            facing: away,
        })
        .unwrap_err();
    assert!(
        matches!(e, CommandError::CannotPlace(PlaceProblem::NotFacingRoad { .. })),
        "{e:?}"
    );
    // Not enough money.
    w.economy.money = 100;
    let e = place_at(&mut w, Facility::Well, 9, 100).unwrap_err();
    assert!(matches!(e, CommandError::InsufficientFunds { .. }), "{e:?}");
}

#[test]
fn a_road_drawn_through_a_placed_building_is_refused_and_says_so() {
    let mut w = strip();
    place_at(&mut w, Facility::CarPark, 16, 110).unwrap();
    let (id, b) = w
        .buildings
        .iter()
        .find(|(_, b)| b.is_placed())
        .map(|(i, b)| (i, b.clone()))
        .unwrap();
    let mid = b.center();
    let road = Command::Clearing(Box::new(Command::BuildCurve {
        curve: Curve::straight([mid[0], mid[1] - 60.0], [mid[0] + 1.0, mid[1] + 60.0]),
        kind: RoadKind::Street,
    }));
    let e = w.preview(&road).unwrap_err();
    assert!(
        matches!(e, CommandError::BuildingInTheWay { building, .. } if building == id),
        "{e:?}"
    );
    assert!(w.apply(road).is_err());
    assert!(w.buildings.contains_key(id));
}

#[test]
fn placing_and_bulldozing_are_undone_exactly() {
    let mut w = strip();
    for _ in 0..(DAY / 2) {
        w.step();
    }
    // (On land beside the road no zone grows on, so nothing has grown there
    // by now, whatever the town's growth chose.)
    let before = w.clone();
    let fits = |x: i32, y: i32| {
        services::snap(&w, Facility::GasPlant, c(x, y).center(), 0).is_some_and(|(cell, facing)| {
            w.preview(&Command::Place {
                facility: Facility::GasPlant,
                cell,
                facing,
            })
            .is_ok()
        })
    };
    // (Or, where that is taken, the first spot on the strip's shops side
    // where one fits.)
    let (x, y) = std::iter::once((28, 132))
        .chain((100..=124).step_by(2).map(|y| (16, y)))
        .find(|&(x, y)| fits(x, y))
        .expect("room for a gas plant on the strip");
    let o = place_at(&mut w, Facility::GasPlant, x, y).unwrap();
    let rec = EditRecord::new(&before, &w, &before);
    assert!(!rec.is_empty());
    assert_eq!(rec.placed().count(), 1);
    w.apply(Command::Undo(Box::new(rec))).unwrap();
    assert_eq!(w.buildings, before.buildings, "the building ids are as they were");
    assert_eq!(w.zoning.lattices, before.zoning.lattices);
    assert_eq!(w.economy.money, before.economy.money);
    w.check_invariants().unwrap();
    // Placed, then bulldozed; the bulldozing taken back.
    let fp = place_at(&mut w, Facility::GasPlant, x, y).unwrap().placed.unwrap();
    assert_eq!(fp, o.placed.unwrap());
    let placed = w.clone();
    let c = fp.center;
    w.apply(Command::BulldozeArea {
        quad: [
            [c[0] - 2.0, c[1] - 2.0],
            [c[0] + 2.0, c[1] - 2.0],
            [c[0] + 2.0, c[1] + 2.0],
            [c[0] - 2.0, c[1] + 2.0],
        ],
    })
    .unwrap();
    assert!(!w.buildings.values().any(|b| b.is_placed()));
    let rec = EditRecord::new(&placed, &w, &placed);
    w.apply(Command::Undo(Box::new(rec))).unwrap();
    assert_eq!(w.buildings, placed.buildings);
    assert_eq!(w.economy.money, placed.economy.money);
    w.check_invariants().unwrap();
}

#[test]
fn placed_buildings_and_their_funding_survive_a_save() {
    let mut w = strip();
    place_at(&mut w, Facility::Well, 9, 104).unwrap();
    place_at(&mut w, Facility::CarPark, 16, 110).unwrap();
    let id = w.buildings.iter().find(|(_, b)| b.is_placed()).unwrap().0;
    w.apply(Command::SetFunding {
        building: id,
        percent: 130,
    })
    .unwrap();
    assert!(
        w.apply(Command::SetFunding {
            building: id,
            percent: 200
        })
        .is_err()
    );
    for _ in 0..(HOUR * 3) {
        w.step();
    }
    let loaded = World::load(&w.save()).unwrap();
    assert_eq!(loaded.buildings, w.buildings);
    assert_eq!(loaded.services, w.services);
    assert_eq!(loaded.economy.last_day_costs, w.economy.last_day_costs);
    assert_eq!(loaded.buildings[id].placed.unwrap().funding, 130);
    // An older block: the city as it was without them is not refused.
    for ext in [14, 13, 0] {
        let old = World::load(&save::save_with_extension(&w, 7, ext)).unwrap();
        assert!(!old.buildings.values().any(|b| b.is_placed()), "block {ext}");
    }
    // In lockstep after the load.
    let mut a = w.clone();
    let mut b = loaded;
    for _ in 0..(HOUR * 2) {
        a.step();
        b.step();
    }
    assert_eq!(a.save(), b.save());
}

#[test]
fn a_pump_runs_on_power_from_the_highway_and_the_furthest_go_without_first() {
    let mut w = strip();
    road(&mut w, (13, 96), (13, 30));
    zone(&mut w, (8, 31), (12, 95), Zone::Residential);
    // River sites: west of the street at x = 13.
    let mut ids = Vec::new();
    for y in (0..15).map(|k| 124 - 6 * k) {
        place_at(&mut w, Facility::WaterPump, 11, y).unwrap();
        let id = w
            .buildings
            .iter()
            .filter(|(_, b)| b.is_placed())
            .map(|(k, _)| k)
            .find(|k| !ids.contains(k))
            .unwrap();
        ids.push(id);
    }
    for _ in 0..services::ROUND_TICKS + 1 {
        w.step();
    }
    // Each needs 0.4 MW; the highway brings 5: the twelve nearest run.
    let lack: Vec<bool> = ids.iter().map(|&b| w.services.lack(b).has(Service::Power)).collect();
    let mut want = [false; 15];
    want[12..].fill(true);
    assert_eq!(lack, want, "nearest first");
    let p = services::totals(&w, Service::Power);
    assert!((p.import - 4.8).abs() < 1e-3, "{p:?}");
    assert!(p.connected);
    let v = services::facility_view(&w, ids[14]).unwrap();
    assert_eq!(v.output.available, 0.0, "a pump without power pumps nothing");
    let v = services::facility_view(&w, ids[0]).unwrap();
    assert!(v.output.available > 100.0);
    // A gas plant on the network: everyone runs, and nothing is imported.
    place_at(&mut w, Facility::GasPlant, 16, 104).unwrap();
    for _ in 0..services::ROUND_TICKS {
        w.step();
    }
    assert!(ids.iter().all(|&b| !w.services.lack(b).has(Service::Power)));
    let p = services::totals(&w, Service::Power);
    assert!(p.import < 0.1 && p.served > 5.9, "{p:?}");
    // Its running costs are budget lines.
    let costs = economy::running_costs(&w);
    assert!(costs.lines.upkeep[Service::Power.index()] >= 150);
    assert!(costs.lines.upkeep[Service::Water.index()] >= 15 * 260);
    assert!(costs.services() >= costs.services_per_resident() + costs.lines.costs());
}

#[test]
fn coverage_by_road_and_by_area() {
    let w = strip();
    let s = w.roads.segments.iter().find(|(_, s)| s.length > 200.0).unwrap();
    let from = [(s.0, 0.0)];
    let near = s.1.pose(30.0, 6.0).pos;
    let far = s.1.pose(s.1.length - 5.0, 6.0).pos;
    assert!(services::coverage_by_road(&w, &from, near, 100.0));
    assert!(!services::coverage_by_road(&w, &from, far, 100.0));
    assert!(services::coverage_by_area(&[near], far, 1000.0));
    assert!(!services::coverage_by_area(&[near], far, 10.0));
}

#[test]
fn homes_draw_most_power_in_the_evening_and_works_by_day() {
    use citysim_sim::Use;
    assert!(services::day_curve(Use::Homes, 19.5) > 2.0 * services::day_curve(Use::Homes, 3.0));
    assert!(services::day_curve(Use::Shops, 12.0) > 3.0 * services::day_curve(Use::Shops, 2.0));
    assert!(services::day_curve(Use::Industry, 12.0) > services::day_curve(Use::Industry, 2.0));
    let w = town();
    let (id, b) = w.buildings.iter().find(|(_, b)| b.residents() > 0).unwrap();
    let evening = services::need(&w, b, Service::Power, 19.5);
    let night = services::need(&w, b, Service::Power, 3.0);
    assert!(evening > 2.0 * night && night > 0.0, "{evening} {night}");
    // A level more draws more.
    let mut up = b.clone();
    up.level += 1;
    assert!(services::need(&w, &up, Service::Power, 19.5) > evening);
    assert!(services::consumes(&w, id, Service::Power));
    // (A prebuilt town has its power stations by the highway.)
    assert!(
        w.buildings
            .values()
            .any(|b| b.placed.is_some_and(|p| p.facility == Facility::GasPlant))
    );
    assert_eq!(services::totals(&w, Service::Power).short, 0);
}

#[test]
fn the_sun_sets_on_solar_fields_and_the_wind_varies() {
    let mut w = World::new(3);
    let mut sun = Vec::new();
    let mut wind = Vec::new();
    for _ in 0..(DAY / 200) {
        for _ in 0..200 {
            w.step();
        }
        sun.push((w.time.hour(), services::sun(&w)));
        wind.push(services::wind(&w));
    }
    assert!(sun.iter().all(|&(h, s)| (6.0..20.0).contains(&h) || s == 0.0));
    assert!(sun.iter().any(|&(_, s)| s > 0.8));
    let (lo, hi) = wind.iter().fold((1.0f32, 0.0f32), |a, &x| (a.0.min(x), a.1.max(x)));
    assert!(hi - lo > 0.2 && lo >= 0.05 && hi <= 1.0, "{lo}..{hi}");
}

/// A town that builds no power station outgrows the highway connection: buildings go without, furthest first,
/// and its figures show it.
#[test]
fn a_town_without_power_stations_goes_short() {
    let mut w = World::new(7);
    let mut p = scenarios::GridPlayer::new(&Zone::APART);
    p.no_services = true;
    let mut short_seen = 0;
    while w.time.tick < 5 * DAY {
        p.act(&mut w);
        w.step();
        if w.time.tick % 200 == 1 {
            short_seen = short_seen.max(services::totals(&w, Service::Power).short);
        }
    }
    assert!(!w.buildings.values().any(|b| b.is_placed()));
    let t = services::totals(&w, Service::Power);
    eprintln!(
        "pop {} short {short_seen} unmet {:?} import {}",
        w.stats.population, w.services.unmet, t.import
    );
    // (A town with no stations at all grows a little slower since fire,
    // police and health: its peak comes later.)
    assert!(short_seen > 12, "{short_seen}");
    assert!(t.import > 0.0, "{t:?}");
    // The power bought in is a budget line.
    assert!(w.economy.last_day_costs.lines.import[0] > 0);
}

#[test]
fn spare_power_is_sold_at_the_highway() {
    let mut w = strip();
    place_at(&mut w, Facility::WindTurbine, 16, 104).unwrap();
    place_at(&mut w, Facility::WindTurbine, 16, 116).unwrap();
    for _ in 0..(HOUR * 4) {
        w.step();
    }
    let p = services::totals(&w, Service::Power);
    assert!(p.export > 0.0, "{p:?}");
    assert!(w.services.today.export > 0.0);
    assert!(economy::running_costs(&w).lines.export > 0);
    assert!(economy::budget_now(&w).services_income > 0);
}

#[test]
fn homes_draw_water_at_breakfast_and_in_the_evening() {
    use citysim_sim::Use;
    assert!(services::water_curve(Use::Homes, 7.0) > 4.0 * services::water_curve(Use::Homes, 3.0));
    assert!(services::water_curve(Use::Homes, 19.5) > services::water_curve(Use::Homes, 13.0));
    let w = town();
    let (id, b) = w.buildings.iter().find(|(_, b)| b.residents() > 0).unwrap();
    assert!(services::need(&w, b, Service::Water, 7.0) > 0.0);
    assert!(services::consumes(&w, id, Service::Water) && services::consumes(&w, id, Service::Sewage));
    // The prebuilt town has its pumps and somewhere for its sewage.
    for s in [Service::Water, Service::Sewage] {
        assert_eq!(services::totals(&w, s).short, 0, "{s:?}");
        assert!(services::totals(&w, s).served > 0.0, "{s:?}");
    }
}

/// A pumping station drawing downstream (south) of an outfall gives dirty water; one upstream does not.
#[test]
fn a_pump_downstream_of_untreated_sewage_gives_dirty_water() {
    let run = |pump_y: i32, outfall_y: i32| {
        let mut w = strip();
        place_at(&mut w, Facility::Outfall, 11, outfall_y).unwrap();
        place_at(&mut w, Facility::WaterPump, 11, pump_y).unwrap();
        for _ in 0..(HOUR * 10) {
            w.step();
        }
        assert!(w.stats.population > 20);
        let dirty = w.buildings.keys().filter(|&b| w.services.lack(b).dirty_water()).count();
        (
            w.services.river.clone(),
            services::totals(&w, Service::Water).dirty,
            dirty,
        )
    };
    let (river, share, homes) = run(124, 100);
    assert!(
        !river.is_empty() && river[0].1 > 0.0,
        "untreated sewage into the river: {river:?}"
    );
    assert!(share > 0.0 && homes > 0, "downstream: {share} {homes}");
    let (_, share, homes) = run(100, 124);
    assert!(share == 0.0 && homes == 0, "upstream: {share} {homes}");
}

#[test]
fn sewage_works_clean_what_they_can_and_towers_fill_at_night() {
    let mut w = town();
    // (Big enough for treatment works.)
    while w.stats.population < Facility::TreatmentWorks.spec().unlock && w.time.tick < 3 * DAY {
        w.step();
    }
    w.economy.money = 1_000_000;
    assert!(
        w.stats.population >= Facility::TreatmentWorks.spec().unlock,
        "{}",
        w.stats.population
    );
    // Untreated now: the prebuilt town has an outfall only.
    for _ in 0..services::ROUND_TICKS {
        w.step();
    }
    assert!(w.services.river.iter().map(|r| r.1).sum::<f32>() > 0.0);
    assert!(scenarios::place_toward(&mut w, Facility::TreatmentWorks, 1.0).unwrap());
    assert!(scenarios::place_near_highway(&mut w, Facility::WaterTower).unwrap());
    let tower = w
        .buildings
        .iter()
        .find(|(_, b)| b.placed.is_some_and(|p| p.facility == Facility::WaterTower))
        .unwrap()
        .0;
    for _ in 0..(services::ROUND_TICKS * 2) {
        w.step();
    }
    // The works take it all: nothing untreated reaches the river.
    assert_eq!(
        w.services.river.iter().map(|r| r.1).sum::<f32>(),
        0.0,
        "{:?}",
        w.services.river
    );
    let v = services::facility_view(&w, tower).unwrap();
    while w.time.hour() < 23.0 || w.time.hour() > 23.9 {
        w.step();
    }
    let later = services::facility_view(&w, tower).unwrap();
    assert!(
        later.stored > v.stored && later.stored > 0.0,
        "{} -> {}",
        v.stored,
        later.stored
    );
}

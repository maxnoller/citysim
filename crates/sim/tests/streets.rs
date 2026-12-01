//! European streets: narrow residential streets, pedestrian streets (no
//! through traffic, only shops and the town centre front them) and squares.

mod common;

use citysim_sim::*;
use common::*;

fn street(w: &mut World, a: (i32, i32), b: (i32, i32), kind: RoadKind) {
    w.apply(Command::BuildRoad {
        from: c(a.0, a.1),
        to: c(b.0, b.1),
        kind,
    })
    .unwrap_or_else(|e| panic!("{a:?}-{b:?} {kind:?}: {e}"));
}

fn zone(w: &mut World, a: (i32, i32), b: (i32, i32), z: Zone) {
    w.apply(Command::SetZone {
        min: c(a.0, a.1),
        max: c(b.0, b.1),
        zone: Some(z),
    })
    .unwrap();
}

#[test]
fn the_new_kinds_cost_and_drive_as_described() {
    assert!(RoadKind::Narrow.cost_per_cell() < RoadKind::Street.cost_per_cell());
    assert!(RoadKind::Narrow.speed_limit() < RoadKind::Street.speed_limit());
    assert!((RoadKind::Narrow.speed_limit() * 3.6 - 30.0).abs() < 0.5);
    assert!(RoadKind::Pedestrian.speed_limit() < RoadKind::Narrow.speed_limit());
    for k in [RoadKind::Narrow, RoadKind::Pedestrian] {
        assert!(RoadKind::BUILDABLE.contains(&k));
        // The carriageway and the pavements fill the reserve on the side
        // without kerb bays.
        let outer = k.half_width_m() + walk::pavement_m(k);
        assert!((outer - k.reserve().left).abs() < 0.01, "{k:?} {outer}");
    }
    // Each kind keeps the land it really takes: narrow and pedestrian
    // streets less than a street, an avenue more.
    let w = |k: RoadKind| k.reserve().left + k.reserve().right;
    assert!(w(RoadKind::Pedestrian) < w(RoadKind::Narrow) && w(RoadKind::Narrow) < w(RoadKind::Street));
    assert!(w(RoadKind::Avenue) > w(RoadKind::Street) + 6.0);
    assert!(walk::pavement_m(RoadKind::Narrow) > walk::pavement_m(RoadKind::Street));
    assert!(RoadKind::Narrow.grows(Zone::Houses) && !RoadKind::Narrow.grows(Zone::Industrial));
    assert!(RoadKind::Pedestrian.grows(Zone::Mixed) && !RoadKind::Pedestrian.grows(Zone::Residential));
}

#[test]
fn through_traffic_goes_round_a_pedestrian_street_and_only_shops_grow_on_it() {
    let mut w = world();
    street(&mut w, (11, 128), (40, 128), RoadKind::Street);
    street(&mut w, (40, 128), (60, 128), RoadKind::Pedestrian);
    street(&mut w, (60, 128), (90, 128), RoadKind::Street);
    street(&mut w, (40, 128), (40, 118), RoadKind::Narrow);
    street(&mut w, (40, 118), (60, 118), RoadKind::Narrow);
    street(&mut w, (60, 118), (60, 128), RoadKind::Narrow);
    zone(&mut w, (12, 129), (38, 130), Zone::Residential);
    zone(&mut w, (62, 129), (88, 130), Zone::Residential);
    zone(&mut w, (41, 129), (59, 130), Zone::Residential);
    zone(&mut w, (41, 126), (59, 127), Zone::Mixed);
    for _ in 0..DAY {
        w.step();
    }
    w.check_invariants().unwrap();
    // Beside the pedestrian street: the town centre, no plain housing.
    let on = |b: &Building| {
        let p = b.center();
        (41.0 * 8.0..60.0 * 8.0).contains(&p[0]) && (126.0 * 8.0..131.0 * 8.0).contains(&p[1])
    };
    assert!(w.buildings.values().any(|b| on(b) && b.zone == Zone::Mixed));
    assert!(!w.buildings.values().any(|b| on(b) && b.zone == Zone::Residential));
    // Those fronting it (not the corner ones turned to the side streets)
    // face a plaza.
    for (id, b) in w
        .buildings
        .iter()
        .filter(|(_, b)| on(b) && matches!(b.facing, Facing::PlusY | Facing::MinusY))
    {
        assert!(inspect::faces_a_plaza(&w, id), "{b:?} is on the pedestrian street");
    }
    // A car from one end of town to the other goes round by the narrow
    // streets, never along the pedestrian street.
    let ends = |west: bool| {
        w.buildings
            .iter()
            .filter(|(_, b)| b.zone == Zone::Residential && (b.center()[0] < 38.0 * 8.0) == west && !on(b))
            .map(|(id, _)| id)
            .next()
            .unwrap()
    };
    let route = inspect::planned_route(&w, ends(true), ends(false)).expect("a route");
    let kinds: Vec<RoadKind> = route.segments.iter().map(|&s| w.roads.segments[s].kind).collect();
    assert!(!kinds.contains(&RoadKind::Pedestrian), "{kinds:?}");
    assert!(kinds.contains(&RoadKind::Narrow), "{kinds:?}");
}

#[test]
fn squares_stay_open_draw_custom_and_saves_keep_the_new_kinds() {
    let mut w = world();
    street(&mut w, (11, 128), (60, 128), RoadKind::Street);
    street(&mut w, (20, 128), (20, 120), RoadKind::Narrow);
    street(&mut w, (20, 120), (60, 120), RoadKind::Narrow);
    street(&mut w, (60, 120), (60, 128), RoadKind::Narrow);
    zone(&mut w, (30, 124), (40, 127), Zone::Square);
    zone(&mut w, (21, 124), (29, 127), Zone::Mixed);
    zone(&mut w, (41, 124), (59, 127), Zone::Mixed);
    zone(&mut w, (21, 121), (59, 123), Zone::Houses);
    for _ in 0..DAY {
        w.step();
    }
    w.check_invariants().unwrap();
    // Nothing is built on a square.
    for (cell, x) in w.zoning.cells() {
        if x.zone == Some(Zone::Square) {
            assert!(x.building.is_none(), "{cell:?}");
        }
    }
    // The shops beside it face it (a lot touching it: one at cell 42 is a
    // lot away).
    let beside = w
        .buildings
        .iter()
        .find(|(_, b)| b.zone == Zone::Mixed && (b.footprint.max[0] == 29 || b.footprint.min[0] == 41));
    if let Some((id, _)) = beside {
        assert!(inspect::faces_a_plaza(&w, id));
    }
    assert!(w.buildings.values().any(|b| b.zone == Zone::Houses));
    // Saved and loaded: the same; an older build reads streets and housing.
    let bytes = w.save();
    let loaded = World::load(&bytes).unwrap();
    assert!(loaded == w);
    assert!(loaded.roads.segments.values().any(|s| s.kind == RoadKind::Narrow));
    assert!(loaded.zoning.cells().any(|(_, x)| x.zone == Some(Zone::Square)));
}

/// At midday a pedestrian street is people (#114): a car drives along it
/// only to or from its household's home there, or moving in or out;
/// deliveries come in the morning window (`balance::DELIVERY_WINDOW_H`);
/// everyone else parks on the street at its end and walks.
#[test]
fn at_midday_only_residents_drive_on_a_pedestrian_street() {
    let mut w = world();
    // A pedestrian street long enough that its middle is beyond a walk
    // from any kerb space: without the rule its shops' visitors drive in.
    street(&mut w, (11, 128), (40, 128), RoadKind::Street);
    street(&mut w, (40, 128), (90, 128), RoadKind::Pedestrian);
    street(&mut w, (90, 128), (120, 128), RoadKind::Street);
    street(&mut w, (40, 128), (40, 108), RoadKind::Narrow);
    street(&mut w, (40, 108), (90, 108), RoadKind::Narrow);
    street(&mut w, (90, 108), (90, 128), RoadKind::Narrow);
    zone(&mut w, (12, 129), (38, 132), Zone::Residential);
    zone(&mut w, (92, 129), (118, 132), Zone::Residential);
    zone(&mut w, (41, 109), (89, 111), Zone::Residential);
    zone(&mut w, (41, 129), (89, 130), Zone::Mixed);
    zone(&mut w, (41, 126), (89, 127), Zone::Mixed);
    for _ in 0..2 * DAY {
        w.step();
    }
    let ped = |w: &World, s: SegmentId| w.roads.segments.get(s).is_some_and(|x| x.kind.pedestrian());
    let on_it = |w: &World, b: Option<BuildingId>| {
        b.and_then(|b| w.buildings.get(b)).is_some_and(|b| {
            let p = b.center();
            (41.0 * 8.0..90.0 * 8.0).contains(&p[0]) && (125.0 * 8.0..131.0 * 8.0).contains(&p[1])
        })
    };
    let (mut residents, mut parked_outside) = (0, 0);
    let minute = balance::TICKS_PER_HOUR as u64 / 60;
    while w.time.tick < 3 * DAY {
        w.step();
        let h = w.time.hour();
        if !(12.0..17.0).contains(&h) || !w.time.tick.is_multiple_of(minute) {
            continue;
        }
        for (id, v) in w.vehicles.iter() {
            let Some(t) = w.traffic.trips.get(id) else { continue };
            // Visitors' trips to its shops end beside it.
            if on_it(&w, t.to_building)
                && t.purpose != TripPurpose::Goods
                && t.dest.is_some_and(|d| !ped(&w, d.segment))
            {
                parked_outside += 1;
            }
            if !v.segment.is_some_and(|s| ped(&w, s)) {
                continue;
            }
            let home = v.household.and_then(|h| w.households.get(h)).map(|h| h.home);
            let resident = home.is_some() && (home == t.from_building || home == t.to_building);
            assert!(
                resident || matches!(t.purpose, TripPurpose::MoveIn | TripPurpose::MoveOut),
                "at {h:.2} a {:?} car on the pedestrian street",
                t.purpose
            );
            residents += 1;
        }
    }
    w.check_invariants().unwrap();
    assert!(parked_outside > 0, "no visitor came by car");
    eprintln!("{residents} resident car-minutes, {parked_outside} visitor car-minutes parked outside");
}

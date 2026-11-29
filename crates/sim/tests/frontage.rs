//! Lots with frontage: zoned blocks fill with lots that all front a road;
//! cells without a front lot stay empty.

mod common;

use citysim_sim::*;
use common::*;

/// Every building fronts a road with its facing side.
fn assert_frontage(w: &World) {
    for (id, b) in w.buildings.iter().filter(|(_, b)| !b.is_placed()) {
        assert!(
            growth::has_frontage(w, &b.footprint, b.facing),
            "{id:?} {:?} facing {:?} has no frontage",
            b.footprint.rect(),
            b.facing
        );
        // One or two lots wide, up to a block deep (the rows behind the
        // building are its yard).
        let (wd, h) = b.size();
        let ok = (1..=2).contains(&wd) && (1..=balance::BLOCK_DEPTH as i32).contains(&h);
        assert!(ok, "{id:?} footprint {wd}x{h}");
        assert!(wd == 1 || h >= 2, "{id:?} a wide lot is deep too");
        // `size` is width along the front, depth along the facing.
        let r = b.footprint.rect();
        let along_x = matches!(b.facing, Facing::PlusX | Facing::MinusX);
        let (across, deep) = if along_x {
            (r.height(), r.width())
        } else {
            (r.width(), r.height())
        };
        assert_eq!((across, deep), (wd, h), "{id:?} {r:?} {:?}", b.facing);
    }
}

#[test]
fn a_large_zoned_block_fills_with_lots_that_all_front_a_road() {
    let mut w = World::new(9);
    scenarios::prebuilt(&mut w, |w| {
        build(w, (11, 128), (70, 128), RoadKind::Street).unwrap();
        // A big block of four rows, two diagonal streets cutting a corner.
        build(w, (20, 128), (20, 108), RoadKind::Street).unwrap();
        build(w, (20, 108), (60, 108), RoadKind::Street).unwrap();
        build(w, (60, 108), (60, 128), RoadKind::Street).unwrap();
        build(w, (20, 118), (60, 118), RoadKind::Street).unwrap();
        build(w, (44, 128), (56, 116), RoadKind::Street).unwrap_or_default();
        build(w, (30, 108), (40, 118), RoadKind::Street).unwrap_or_default();
        scenarios::zone(w, (18, 106), (62, 127), Zone::Residential);
        // Jobs so the town keeps growing.
        build(w, (20, 128), (20, 140), RoadKind::Street).unwrap();
        build(w, (20, 140), (60, 140), RoadKind::Street).unwrap();
        build(w, (60, 128), (60, 140), RoadKind::Street).unwrap();
        build(w, (40, 128), (40, 140), RoadKind::Street).unwrap();
        scenarios::zone(w, (21, 129), (39, 139), Zone::Commercial);
        scenarios::zone(w, (41, 129), (59, 139), Zone::Industrial);
    });
    for _ in 0..4 * DAY {
        w.step();
    }
    assert!(w.buildings.len() > 150, "{}", w.buildings.len());
    assert_frontage(&w);
    let deep = w.buildings.values().filter(|b| b.size().0 * b.size().1 == 2).count();
    let wide = w.buildings.values().filter(|b| b.size().0 * b.size().1 == 4).count();
    assert!(deep > 40 && wide > 3, "deep {deep} wide {wide}");
    // Along the diagonals too: some lots stand on a diagonal road's own
    // lattice, turned to face it.
    let diag = w.buildings.values().any(|b| {
        let r = b.rotation().to_degrees().rem_euclid(90.0);
        b.footprint.lattice != LatticeId::WORLD && (r - 45.0).abs() < 1.0
    });
    assert!(diag, "no lot along a diagonal");
    // No building ever stands in a second row: every occupied cell is in a
    // lot whose front touches a road.
    w.check_invariants().unwrap();
}

#[test]
fn second_row_cells_without_a_front_lot_stay_empty() {
    let mut w = World::new(2);
    build(&mut w, (11, 128), (30, 128), RoadKind::Street).unwrap();
    // Only the second row is zoned: no building may appear there.
    scenarios::zone(&mut w, (12, 126), (29, 126), Zone::Residential);
    for _ in 0..DAY {
        w.step();
    }
    assert_eq!(w.buildings.len(), 0);
    // Zone the front row too: deep lots absorb the second row.
    scenarios::zone(&mut w, (12, 127), (29, 127), Zone::Residential);
    for _ in 0..DAY {
        w.step();
    }
    assert!(!w.buildings.is_empty());
    assert_frontage(&w);
    assert!(
        w.buildings
            .values()
            .any(|b| b.footprint.rect().height() == 2 && b.facing == Facing::PlusY)
    );
}

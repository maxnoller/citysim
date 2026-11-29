//! The change log (`World::changes_since`) names every place that changed.

mod common;

use std::collections::BTreeMap;

use citysim_sim::changes::{Area, ChangeCursor, Dirty};
use citysim_sim::*;
use common::*;

type Snapshot = (
    BTreeMap<BuildingId, (Area, u8)>,
    BTreeMap<SegmentId, Area>,
    BTreeMap<CellRef, (Option<Zone>, Option<BuildingId>, Area)>,
);

fn bbox(pts: &[[f32; 2]]) -> Area {
    let lo = pts
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = pts
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    (lo, hi)
}

fn snapshot(w: &World) -> Snapshot {
    let b = w
        .buildings
        .iter()
        .map(|(id, b)| (id, (bbox(&b.corners()), b.level)))
        .collect();
    let s = w.roads.segments.iter().map(|(id, s)| (id, s.curve.bounds())).collect();
    let c = w
        .zoning
        .cells()
        .filter_map(|(c, x)| {
            let l = w.zoning.lattice(c.lattice)?;
            Some((c, (x.zone, x.building, bbox(&l.cell_corners(c.i, c.j)))))
        })
        .collect();
    (b, s, c)
}

fn inside(a: &Area, areas: &[Area]) -> bool {
    let m = 0.05;
    areas.iter().any(|(lo, hi)| {
        a.0[0] >= lo[0] - m && a.0[1] >= lo[1] - m && a.1[0] <= hi[0] + m && a.1[1] <= hi[1] + m
            || (a.0[0] <= hi[0] + m && a.1[0] >= lo[0] - m && a.0[1] <= hi[1] + m && a.1[1] >= lo[1] - m)
    })
}

/// Checks that everything that changed between `before` and now meets one
/// of the reported areas of its kind; returns how many changes were seen.
fn check(w: &World, before: &Snapshot, dirty: &[Dirty; 3], what: &str) -> usize {
    let now = snapshot(w);
    let areas = |d: &Dirty| -> Option<Vec<Area>> {
        match d {
            Dirty::Clean => Some(Vec::new()),
            Dirty::Areas(a) => Some(a.clone()),
            Dirty::All => None,
        }
    };
    let [roads, grid, buildings] = dirty;
    let (Some(roads), Some(grid), Some(buildings)) = (areas(roads), areas(grid), areas(buildings)) else {
        panic!("{what}: the log could not say what changed: {dirty:?}");
    };
    let mut n = 0;
    for (id, x) in before.0.iter().chain(now.0.iter()) {
        if before.0.get(id) != now.0.get(id) {
            n += 1;
            assert!(
                inside(&x.0, &buildings),
                "{what}: building {id:?} changed outside {buildings:?}"
            );
        }
    }
    for (id, x) in before.1.iter().chain(now.1.iter()) {
        if before.1.get(id) != now.1.get(id) {
            n += 1;
            assert!(inside(x, &roads), "{what}: segment {id:?} changed outside the areas");
        }
    }
    for (c, x) in before.2.iter().chain(now.2.iter()) {
        if before.2.get(c).map(|v| (v.0, v.1)) != now.2.get(c).map(|v| (v.0, v.1)) {
            n += 1;
            assert!(inside(&x.2, &grid), "{what}: cell {c:?} changed outside the areas");
        }
    }
    n
}

#[test]
fn the_change_log_names_every_place_that_changed() {
    let mut w = World::new(9);
    let mut p = scenarios::GridPlayer::hierarchy();
    let mut cursor = ChangeCursor::default();
    w.changes_since(&mut cursor);
    let mut seen = 0;
    let mut rng = Rng::new(4);
    while w.time.day < 3 {
        let before = snapshot(&w);
        p.act(&mut w);
        for _ in 0..40 {
            w.step();
        }
        // Now and then an edit of the player's own: a street across a block
        // (clearing what is in the way), bulldozing a corner, zoning.
        if rng.below(6) == 0 && w.stats.population > 200 {
            let x = 25 + 10 * rng.below(4) as i32;
            let y = 118 + 5 * rng.below(3) as i32;
            let cmd = match rng.below(3) {
                0 => Command::Clearing(Box::new(Command::BuildRoad {
                    from: c(x, y),
                    to: c(x, y + 5),
                    kind: RoadKind::Street,
                })),
                1 => Command::Bulldoze {
                    min: c(x, y),
                    max: c(x + 3, y + 3),
                },
                _ => Command::SetZone {
                    min: c(x, y + 1),
                    max: c(x + 4, y + 2),
                    zone: Some(Zone::Commercial),
                },
            };
            let _ = w.apply(cmd);
        }
        let dirty = w.changes_since(&mut cursor);
        seen += check(&w, &before, &dirty, &format!("tick {}", w.time.tick));
    }
    assert!(seen > 500, "only {seen} changes seen");
}

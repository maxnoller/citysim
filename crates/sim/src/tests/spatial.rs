//! The spatial indices answer exactly as the scans they replaced.

use crate::scenarios::{self, GridPlayer};
use crate::{BuildingId, CellRef, Curve, LatticeId, Rng, RoadKind, World, Zone};

/// `Zoning::cell_at` as a scan of every lattice.
fn cell_at_scan(w: &World, pos: [f32; 2]) -> Option<CellRef> {
    let mut fallback = None;
    for (id, l) in w.zoning.lattices() {
        let (i, j) = l.cell_of(pos);
        if let Some(c) = l.cells.get(&(i, j)) {
            let r = CellRef::new(id, i, j);
            if c.usable() {
                return Some(r);
            }
            fallback = fallback.or(Some(r));
        }
    }
    fallback
}

fn building_at_scan(w: &World, pos: [f32; 2]) -> Option<BuildingId> {
    w.zoning
        .lattices()
        .find_map(|(_, l)| l.cells.get(&l.cell_of(pos)).and_then(|c| c.building))
}

fn grown(organic: bool) -> World {
    let mut w = World::new(5);
    let mut p = GridPlayer::new(&Zone::ALL);
    if organic {
        scenarios::prebuilt(&mut w, |w| {
            scenarios::organic(w);
        });
    }
    while w.stats.population < 2_000 && w.time.day < 6 {
        if !organic {
            p.act(&mut w);
        }
        w.step();
    }
    w
}

#[test]
fn zoning_lookups_and_buildings_near_roads_match_full_scans() {
    for organic in [false, true] {
        let w = grown(organic);
        let n = w.zoning.lattices().count();
        // The grid town is on the world grid; the organic town has strips and
        // block grids too.
        assert!(!organic || n > 10, "{n} lattices");
        let mut rng = Rng::new(3);
        let (mut cells, mut buildings) = (0, 0);
        for _ in 0..20_000 {
            let p = [rng.next_f32() * 1_200.0, 600.0 + rng.next_f32() * 900.0];
            let c = w.zoning.cell_at(p);
            assert_eq!(c, cell_at_scan(&w, p), "cell at {p:?}");
            let b = crate::zoning::building_at(&w, p);
            assert_eq!(b, building_at_scan(&w, p), "building at {p:?}");
            cells += usize::from(c.is_some());
            buildings += usize::from(b.is_some());
        }
        assert!(
            cells > 1_000 && buildings > 300,
            "{cells} cells, {buildings} buildings hit"
        );
        // Roads through the town: the buildings near each, as a scan of
        // every building would list them (same filter, in id order).
        for _ in 0..200 {
            let a = [rng.next_f32() * 1_000.0, 800.0 + rng.next_f32() * 600.0];
            let b = [
                a[0] + rng.next_f32() * 300.0 - 150.0,
                a[1] + rng.next_f32() * 300.0 - 150.0,
            ];
            let curve = Curve::straight(a, b);
            let reach = RoadKind::Street.reserve_half_width_m();
            let near = crate::build::buildings_near(&w, &curve, reach);
            let all: Vec<BuildingId> = w
                .buildings
                .iter()
                .filter(|(_, x)| {
                    let poly = x.corners();
                    let pts = curve.flatten(0.05);
                    let mut best = f32::INFINITY;
                    for s in pts.windows(2) {
                        for k in 0..4 {
                            best = best.min(crate::build::seg_seg_dist(s[0], s[1], poly[k], poly[(k + 1) % 4]));
                        }
                        best = best.min(crate::build::point_polygon_dist(s[0], &poly));
                    }
                    best < reach
                })
                .map(|(id, _)| id)
                .collect();
            assert_eq!(near.iter().map(|x| x.0).collect::<Vec<_>>(), all);
        }
    }
}

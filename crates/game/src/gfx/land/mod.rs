//! What the land next to the roads looks like to the renderers: where the
//! drawn roads are (centre-line polylines with their drawn half width, and
//! junction pavement outlines), and how a rectangle (a building lot, a
//! zoning cell) is fitted clear of them. Rebuilt once per roads version
//! (`RoadEdges` resource); buildings, lots, the zone overlay and the trees
//! all read it.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use bevy::prelude::*;
use citysim_sim::zoning::{Lattice, ZoneCell};
use citysim_sim::{CellRef, Facing, World, Zone};

use super::road_geom;
use crate::shared::{GameSet, SimWorld};

mod cells;
mod edges;
mod fit;
pub use edges::*;
pub use fit::*;
// Explicit, so it wins over the glob of `bevy::prelude::Inset`.
pub use cells::*;
pub use fit::Inset;

/// Runs before what reads the land (buildings, zones, lots, yards, trees).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LandUpdate;

pub struct LandPlugin;

impl Plugin for LandPlugin {
    fn build(&self, app: &mut App) {
        crate::gfx::follow::needed(app);
        app.init_resource::<RoadEdges>()
            .configure_sets(Update, LandUpdate.in_set(GameSet::Render))
            .init_resource::<FitCache>()
            .add_systems(Update, (update_edges, follow_fits).chain().in_set(LandUpdate))
            // Last of what follows an edit: the frame's budget goes to what
            // shows first.
            .add_systems(
                Update,
                warm_fits.after(LandUpdate).in_set(crate::gfx::follow::Rebuild::Fits),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges(lines: Vec<(Vec<Vec2>, f32)>) -> RoadEdges {
        RoadEdges::of_lines(lines)
    }

    #[test]
    fn only_buckets_whose_roads_changed_are_marked() {
        let mut w = World::new(1);
        w.economy.money = 1_000_000;
        let road = |w: &mut World, a: (i32, i32), b: (i32, i32)| {
            w.apply(citysim_sim::Command::BuildRoad {
                from: citysim_sim::Cell::new(a.0, a.1),
                to: citysim_sim::Cell::new(b.0, b.1),
                kind: citysim_sim::RoadKind::Street,
            })
            .expect("road");
        };
        road(&mut w, (20, 20), (40, 20));
        road(&mut w, (200, 200), (220, 200));
        let old = RoadEdges::new(&w);
        assert!(!old.unchanged_in(Vec2::ZERO, Vec2::ONE), "a first index knows nothing");
        road(&mut w, (200, 210), (220, 210));
        let mut new = RoadEdges::new(&w);
        new.diff(&old);
        // Far from the new road: unchanged; at it: changed.
        assert!(new.unchanged_in(Vec2::new(160.0, 160.0), Vec2::new(330.0, 165.0)));
        assert!(!new.unchanged_in(Vec2::new(1700.0, 1680.0), Vec2::new(1710.0, 1690.0)));
    }

    /// Every line, in the order a fresh index lists them, and the bucket
    /// hashes.
    type Snapshot = (Vec<(edges::LineKey, Vec<Vec2>, u32)>, Vec<(IVec2, u64)>);

    fn snapshot(e: &RoadEdges) -> Snapshot {
        let mut lines: Vec<(edges::LineKey, Vec<Vec2>, u32)> = e
            .lines
            .iter()
            .flatten()
            .map(|l| (l.2, l.0.clone(), l.1.to_bits()))
            .collect();
        lines.sort_by_key(|l| l.0);
        let mut hashes: Vec<(IVec2, u64)> = e.hashes.iter().map(|(b, h)| (*b, *h)).collect();
        hashes.sort_by_key(|(b, _)| (b.y, b.x));
        (lines, hashes)
    }

    #[test]
    fn road_edges_followed_edit_by_edit_are_a_fresh_index() {
        use citysim_sim::{Command, Curve, RoadKind};
        let mut w = World::new(5);
        w.economy.money = i64::MAX / 4;
        citysim_sim::scenarios::organic(&mut w);
        let mut live = road_geom::LiveLayout::default();
        live.update(&w);
        let mut e = RoadEdges::new(&w);
        let c = [1000.0f32, 1000.0];
        let mut cmds = vec![Command::BulldozeArea {
            quad: [
                [c[0] - 90.0, c[1] - 60.0],
                [c[0] + 90.0, c[1] - 60.0],
                [c[0] + 90.0, c[1] + 60.0],
                [c[0] - 90.0, c[1] + 60.0],
            ],
        }];
        for i in 0..4 {
            let x = c[0] - 80.0 + i as f32 * 40.0;
            cmds.push(Command::Clearing(Box::new(Command::BuildCurve {
                curve: Curve::straight([x, c[1] - 100.0], [x, c[1] + 100.0]),
                kind: RoadKind::Street,
            })));
        }
        for cmd in cmds {
            let _ = w.apply(cmd);
            let ch = live.update(&w);
            e.follow(&w, &ch);
            let fresh = RoadEdges::new(&w);
            assert!(snapshot(&e) == snapshot(&fresh), "the followed index is a fresh one");
            for p in [
                Vec2::new(c[0], c[1]),
                Vec2::new(c[0] + 40.0, c[1] - 20.0),
                Vec2::new(c[0] - 64.0, c[1] + 64.0),
            ] {
                assert_eq!(e.clearance(p).to_bits(), fresh.clearance(p).to_bits());
            }
        }
    }

    /// The cells of a few chunks made alone are those of a whole-map pass
    /// (the zone overlay and the lot markers redo only the chunks an edit
    /// reached).
    #[test]
    fn cells_of_some_chunks_are_those_of_the_whole_map() {
        use citysim_sim::{Command, Curve, RoadKind};
        for build in [
            citysim_sim::scenarios::european as fn(&mut World) -> _,
            citysim_sim::scenarios::organic,
        ] {
            let mut w = World::new(5);
            w.economy.money = i64::MAX / 4;
            build(&mut w);
            let _ = w.apply(Command::Clearing(Box::new(Command::BuildCurve {
                curve: Curve::new([900.0, 950.0], [960.0, 940.0], [1020.0, 1000.0], [1040.0, 1080.0]),
                kind: RoadKind::Street,
            })));
            for _ in 0..citysim_sim::balance::TICKS_PER_DAY {
                w.step();
            }
            let e = RoadEdges::new(&w);
            for (chunk, keep) in [
                (
                    256.0f32,
                    (|z: &citysim_sim::zoning::ZoneCell| z.zone.is_some()) as fn(&_) -> bool,
                ),
                (128.0, |z| z.zone.is_some() && z.building.is_none()),
            ] {
                let mut fits = FitCache::default();
                let all = cells_by_chunk(&w, &e, &mut fits, chunk, keep);
                assert!(!all.is_empty());
                let mut keys: Vec<IVec2> = all.keys().copied().collect();
                keys.sort_by_key(|c| (c.x, c.y));
                for pick in [keys.clone(), keys.iter().step_by(3).copied().collect()] {
                    let mut fits = FitCache::default();
                    let some = cells_by_chunk_in(&w, &e, &mut fits, chunk, keep, &pick);
                    for c in &pick {
                        let (a, b) = (&all[c], &some[c]);
                        assert_eq!(a.len(), b.len(), "chunk {c}: cells");
                        for (x, y) in a.iter().zip(b) {
                            assert_eq!(x, y, "chunk {c}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_lot_clear_of_roads_is_left_alone() {
        let e = edges(vec![(vec![Vec2::new(-50.0, 30.0), Vec2::new(50.0, 30.0)], 4.0)]);
        let lot = Lot {
            c: Vec2::ZERO,
            f: Vec2::Y,
            half: Vec2::new(8.0, 8.0),
        };
        assert_eq!(fit(lot, &e), Inset::NONE);
    }

    #[test]
    fn a_wide_road_in_front_pulls_the_front_back_only() {
        // Front faces +y; the road's drawn edge reaches 3 m into the lot.
        let e = edges(vec![(vec![Vec2::new(-50.0, 13.0), Vec2::new(50.0, 13.0)], 8.0)]);
        let lot = Lot {
            c: Vec2::ZERO,
            f: Vec2::Y,
            half: Vec2::new(8.0, 8.0),
        };
        let i = fit(lot, &e);
        let (lo, hi) = i.rect(&lot);
        assert!((lo.y + 8.0).abs() < 1e-3, "back stays: {lo}");
        assert!(
            hi.y <= 13.0 - 8.0 - ROAD_CLEARANCE + 1e-2 && hi.y > 4.0,
            "front pulled in: {hi}"
        );
        assert!((hi.x - 8.0).abs() < 1e-3 && (lo.x + 8.0).abs() < 1e-3, "width kept");
    }

    #[test]
    fn a_road_beside_the_lot_squeezes_that_side() {
        // A road along the lot's left side (local -x is sim +x for front +y).
        let lot = Lot {
            c: Vec2::ZERO,
            f: Vec2::Y,
            half: Vec2::new(8.0, 8.0),
        };
        let side = lot.world(Vec2::new(-12.0, 0.0));
        let along = lot.world(Vec2::new(-12.0, 1.0)) - side;
        let e = edges(vec![(vec![side - along * 50.0, side + along * 50.0], 6.0)]);
        let i = fit(lot, &e);
        let (lo, hi) = i.rect(&lot);
        assert!(lo.x >= -12.0 + 6.0 + ROAD_CLEARANCE - 1e-2, "{lo}");
        assert!((hi.x - 8.0).abs() < 1e-3 && (hi.y - 8.0).abs() < 1e-3, "{hi}");
    }
}

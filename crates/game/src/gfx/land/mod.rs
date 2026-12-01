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
            .add_systems(Update, update_edges.in_set(LandUpdate))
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
        let mut buckets: HashMap<IVec2, Vec<u32>> = HashMap::new();
        for i in 0..lines.len() {
            for y in -5..5 {
                for x in -5..5 {
                    buckets.entry(IVec2::new(x, y)).or_default().push(i as u32);
                }
            }
        }
        RoadEdges {
            key: None,
            fits: vec![true; lines.len()],
            lines,
            buckets,
            hashes: HashMap::new(),
            changed: None,
        }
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

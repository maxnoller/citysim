//! What a load makes of a save: `cargo run -p citysim_sim --example migrate -- SAVE...` prints, for each save,
//! a digest of its buildings (id, lot, zone, level) and of its zone cells (cell, zone, building, blocked), and their
//! counts. Run it with two builds on the same saves: equal digests mean the newer build loads the town as the older
//! one did (no building lost, no zone changed by the load itself).

use std::hash::{Hash, Hasher};

use citysim_sim::World;

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("save file");
        let w = World::load(&bytes).expect("loads");
        let mut hb = std::collections::hash_map::DefaultHasher::new();
        for (id, b) in w.buildings.iter() {
            (
                id,
                b.footprint.lattice,
                b.footprint.min,
                b.footprint.max,
                b.zone,
                b.level,
            )
                .hash(&mut hb);
        }
        let mut hc = std::collections::hash_map::DefaultHasher::new();
        let mut zoned = 0usize;
        let mut cells = 0usize;
        for (c, x) in w.zoning.cells() {
            cells += 1;
            zoned += usize::from(x.zone.is_some());
            (c, x.zone, x.building, x.blocked, x.covered).hash(&mut hc);
        }
        println!(
            "{path}: buildings {} digest {:016x}; cells {cells} zoned {zoned} digest {:016x}; residents {}",
            w.buildings.len(),
            hb.finish(),
            hc.finish(),
            w.stats.population
        );
    }
}

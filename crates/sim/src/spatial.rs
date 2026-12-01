//! Spatial indices for lookups that used to scan every building or segment
//! (previews, clearing, bulldozing). Derived, never saved.
//!
//! A [`TileIndex`] lists, for each 32 m tile, the slots of the items whose
//! bounding box touches it. A query returns every slot whose box may touch
//! the query box, **ascending and without repeats**, so a caller that
//! filters them with the test it always used visits them in the order a
//! scan of the whole map would: "first found" and "lowest slot wins a tie"
//! give the same answer.
//!
//! [`LazyIndex`] holds one behind a lock so code with only `&World` (a
//! preview) can build it on first use; it is rebuilt when its key (the
//! version and size of what it indexes) changes.

use std::sync::{Arc, Mutex};

const TILE: f32 = 32.0;
/// Tiles kept beyond each map edge (things near the edge reach off it).
const BORDER: i32 = 4;
/// Tiles a side, for the largest map: what lies further off any map lands
/// on the border tiles. Only tiles with something in them are kept, so a
/// smaller map pays for none of the rest; every query is followed by an
/// exact test, so how far the tiles reach changes no answer.
const TILES: i32 = (crate::MapSize::MAX_CELLS as f32 * crate::CELL_SIZE / TILE) as i32 + 2 * BORDER;

/// Slots by tile (see the module docs).
#[derive(Debug, Default)]
pub(crate) struct TileIndex {
    tiles: std::collections::HashMap<i32, Vec<u32>>,
}

fn tile_of(v: f32) -> i32 {
    // NaN and far-off values land on the border tiles.
    let t = (v / TILE).floor();
    if t.is_nan() {
        0
    } else {
        (t as i32 + BORDER).clamp(0, TILES - 1)
    }
}

impl TileIndex {
    /// An index of `(slot, lo, hi)` boxes; slots must come in ascending
    /// order.
    pub(crate) fn new(items: impl IntoIterator<Item = (u32, [f32; 2], [f32; 2])>) -> TileIndex {
        let mut tiles: std::collections::HashMap<i32, Vec<u32>> = Default::default();
        for (slot, lo, hi) in items {
            for ty in tile_of(lo[1])..=tile_of(hi[1]) {
                for tx in tile_of(lo[0])..=tile_of(hi[0]) {
                    tiles.entry(ty * TILES + tx).or_default().push(slot);
                }
            }
        }
        TileIndex { tiles }
    }

    /// Slots whose boxes may touch the box `lo..hi`, ascending, each once.
    pub(crate) fn query(&self, lo: [f32; 2], hi: [f32; 2], out: &mut Vec<u32>) {
        out.clear();
        for ty in tile_of(lo[1])..=tile_of(hi[1]) {
            for tx in tile_of(lo[0])..=tile_of(hi[0]) {
                if let Some(v) = self.tiles.get(&(ty * TILES + tx)) {
                    out.extend_from_slice(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// What an index was built for: a version counter and the map's length and
/// slot count.
pub(crate) type IndexKey = (u64, usize, usize);

/// A [`TileIndex`] built on first use for a key (see the module docs).
#[derive(Default)]
pub(crate) struct LazyIndex(Mutex<Option<(IndexKey, Arc<TileIndex>)>>);

impl LazyIndex {
    /// The index for `key`, built by `make` if the one held is for another.
    pub(crate) fn get(&self, key: IndexKey, make: impl FnOnce() -> TileIndex) -> Arc<TileIndex> {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match &*held {
            Some((k, ix)) if *k == key => ix.clone(),
            _ => {
                let ix = Arc::new(make());
                *held = Some((key, ix.clone()));
                ix
            }
        }
    }
}

impl LazyIndex {
    /// Forget the index (what it indexes changed in a way its key may not
    /// show, such as a footprint moved).
    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// A building's box (its corners').
fn building_box(b: &crate::Building) -> ([f32; 2], [f32; 2]) {
    let poly = b.corners();
    let lo = poly
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = poly
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    (lo, hi)
}

/// The buildings by their corners' boxes (slots are building slots), kept
/// slot by slot: whatever adds, removes or moves a building `touch`es its
/// slot, and the next query puts those slots right (the first query after a
/// load lists them all). Queries answer as a [`TileIndex`] of every building
/// made now would.
#[derive(Default)]
pub(crate) struct BuildingIndex(Mutex<BuildingTiles>);

#[derive(Debug, Clone, Default)]
struct BuildingTiles {
    made: bool,
    /// Each tile's slots, ascending (tiles with none are not kept).
    tiles: std::collections::HashMap<i32, Vec<u32>>,
    /// The tiles each slot is listed in.
    at: Vec<Option<(i32, i32, i32, i32)>>,
    /// Slots touched since.
    pending: Vec<u32>,
    /// Buildings listed, and the map's slot count when last up to date (a
    /// building added or taken away without a touch: made again).
    listed: usize,
    slots: usize,
    /// The longest side of a footprint listed so far, cells.
    largest: u8,
}

impl Clone for BuildingIndex {
    fn clone(&self) -> Self {
        let held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        BuildingIndex(Mutex::new(held.clone()))
    }
}

impl BuildingIndex {
    /// The building in slot `slot` was added, removed or moved.
    pub(crate) fn touch(&mut self, slot: usize) {
        let held = self.0.get_mut().unwrap_or_else(|e| e.into_inner());
        if held.made {
            held.pending.push(slot as u32);
        }
    }

    /// Make it again from nothing at the next query.
    pub(crate) fn clear(&mut self) {
        *self.0.get_mut().unwrap_or_else(|e| e.into_inner()) = BuildingTiles::default();
    }
}

impl BuildingTiles {
    fn list(&mut self, slot: u32, b: Option<&crate::Building>) {
        let k = slot as usize;
        if self.at.len() <= k {
            self.at.resize(k + 1, None);
        }
        if let Some((x0, y0, x1, y1)) = self.at[k].take() {
            self.listed -= 1;
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    let k = ty * TILES + tx;
                    if let Some(t) = self.tiles.get_mut(&k) {
                        if let Ok(i) = t.binary_search(&slot) {
                            t.remove(i);
                        }
                        if t.is_empty() {
                            self.tiles.remove(&k);
                        }
                    }
                }
            }
        }
        if let Some(b) = b {
            self.largest = self.largest.max(b.footprint.size[0].max(b.footprint.size[1]));
            let (lo, hi) = building_box(b);
            let r = (tile_of(lo[0]), tile_of(lo[1]), tile_of(hi[0]), tile_of(hi[1]));
            for ty in r.1..=r.3 {
                for tx in r.0..=r.2 {
                    let t = self.tiles.entry(ty * TILES + tx).or_default();
                    if let Err(i) = t.binary_search(&slot) {
                        t.insert(i, slot);
                    }
                }
            }
            self.at[k] = Some(r);
            self.listed += 1;
        }
    }

    /// Up to date for these buildings.
    fn ready(&mut self, b: &crate::IdMap<crate::BuildingId, crate::Building>) {
        if self.made && self.pending.is_empty() && self.listed == b.len() && self.slots == b.slot_count() {
            return;
        }
        if self.made {
            let mut pending = std::mem::take(&mut self.pending);
            pending.sort_unstable();
            pending.dedup();
            for slot in pending {
                let x = b.key_at(slot as usize).and_then(|id| b.get(id));
                self.list(slot, x);
            }
        }
        if !self.made || self.listed != b.len() {
            self.made = true;
            self.tiles = Default::default();
            self.at.clear();
            self.pending.clear();
            self.listed = 0;
            for (id, x) in b.iter() {
                self.list(crate::idmap::key_index(id) as u32, Some(x));
            }
        }
        self.slots = b.slot_count();
    }
}

/// The building slots whose boxes may touch the box `lo..hi`, ascending,
/// each once (as `TileIndex::query`).
pub(crate) fn buildings_near(world: &crate::World, lo: [f32; 2], hi: [f32; 2], out: &mut Vec<u32>) {
    let mut held = world.cache.buildings_ix.0.lock().unwrap_or_else(|e| e.into_inner());
    held.ready(&world.buildings);
    out.clear();
    for ty in tile_of(lo[1])..=tile_of(hi[1]) {
        for tx in tile_of(lo[0])..=tile_of(hi[0]) {
            if let Some(v) = held.tiles.get(&(ty * TILES + tx)) {
                out.extend_from_slice(v);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// The building slots whose boxes may touch any of these boxes, ascending,
/// each once.
pub(crate) fn buildings_in(world: &crate::World, boxes: &[([f32; 2], [f32; 2])], out: &mut Vec<u32>) {
    let mut held = world.cache.buildings_ix.0.lock().unwrap_or_else(|e| e.into_inner());
    held.ready(&world.buildings);
    out.clear();
    for &(lo, hi) in boxes {
        for ty in tile_of(lo[1])..=tile_of(hi[1]) {
            for tx in tile_of(lo[0])..=tile_of(hi[0]) {
                if let Some(v) = held.tiles.get(&(ty * TILES + tx)) {
                    out.extend_from_slice(v);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// The longest side of any building's footprint there is (or was), cells.
pub(crate) fn largest_lot(world: &crate::World) -> u8 {
    let mut held = world.cache.buildings_ix.0.lock().unwrap_or_else(|e| e.into_inner());
    held.ready(&world.buildings);
    held.largest
}

/// The index kept against one made now (tests: `World::check_derived`).
pub(crate) fn check_buildings(world: &crate::World) -> Result<(), String> {
    let mut held = world.cache.buildings_ix.0.lock().unwrap_or_else(|e| e.into_inner());
    if !held.made {
        return Ok(());
    }
    held.ready(&world.buildings);
    let fresh = TileIndex::new(world.buildings.iter().map(|(id, b)| {
        let (lo, hi) = building_box(b);
        (crate::idmap::key_index(id) as u32, lo, hi)
    }));
    if held.tiles != fresh.tiles {
        return Err("the buildings' spatial index differs from one made now".into());
    }
    Ok(())
}

/// A [`LazyIndex`] that compares equal and prints nothing (for fields of
/// saved state that derive `PartialEq` and `Debug`).
#[derive(Clone, Default)]
pub(crate) struct Quiet(pub(crate) LazyIndex);

impl PartialEq for Quiet {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for Quiet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("..")
    }
}

/// The lattices other than the world grid by the box their cells can be
/// found in (a straight lattice: the corners of the rows and columns that
/// hold cells; a strip: as far as `Strip::local` answers), so a lattice
/// not listed for a point has no cell there. Slots are lattice ids.
pub(crate) fn lattices(z: &crate::Zoning) -> Arc<TileIndex> {
    z.index.0.get((z.lattices.len() as u64, 0, 0), || {
        const MARGIN: f32 = 1.0;
        TileIndex::new(
            z.lattices()
                .filter(|(id, _)| *id != crate::LatticeId::WORLD)
                .filter_map(|(id, l)| {
                    let (lo, hi) = if let Some(st) = &l.strip {
                        let r = crate::zoning::STRIP_REACH;
                        ([st.lo[0] - r, st.lo[1] - r], [st.hi[0] + r, st.hi[1] + r])
                    } else {
                        let (mut i0, mut i1, mut j0, mut j1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
                        for &(i, j) in l.cells.keys() {
                            (i0, i1, j0, j1) = (i0.min(i), i1.max(i), j0.min(j), j1.max(j));
                        }
                        if i0 > i1 {
                            return None;
                        }
                        let corners = [
                            l.world_at(i0 as f32, j0 as f32),
                            l.world_at(i1 as f32 + 1.0, j0 as f32),
                            l.world_at(i1 as f32 + 1.0, j1 as f32 + 1.0),
                            l.world_at(i0 as f32, j1 as f32 + 1.0),
                        ];
                        let lo = corners
                            .iter()
                            .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
                        let hi = corners
                            .iter()
                            .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
                        (lo, hi)
                    };
                    Some((
                        id.0 as u32,
                        [lo[0] - MARGIN, lo[1] - MARGIN],
                        [hi[0] + MARGIN, hi[1] + MARGIN],
                    ))
                }),
        )
    })
}

impl Clone for LazyIndex {
    fn clone(&self) -> Self {
        let held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        LazyIndex(Mutex::new(held.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_return_every_touching_slot_once_in_order() {
        let items = vec![
            (0, [0.0, 0.0], [10.0, 10.0]),
            (3, [30.0, 30.0], [100.0, 40.0]),
            (5, [-50.0, -50.0], [-40.0, -40.0]),
            (9, [500.0, 500.0], [501.0, 501.0]),
        ];
        let ix = TileIndex::new(items);
        let mut out = Vec::new();
        ix.query([5.0, 5.0], [90.0, 35.0], &mut out);
        assert_eq!(out, vec![0, 3]);
        ix.query([-45.0, -45.0], [-44.0, -44.0], &mut out);
        assert_eq!(out, vec![5]);
        ix.query([f32::NAN, 0.0], [1.0, 1.0], &mut out);
        assert!(out.windows(2).all(|w| w[0] < w[1]));
    }
}

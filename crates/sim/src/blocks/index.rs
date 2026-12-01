//! The spatial index a sync works with: tiles of the map, road polygons, and masks of land under roads.

use super::*;

/// World bounds of a block.
pub(super) fn block_bounds(z: &Zoning, b: &Block) -> ([f32; 2], [f32; 2]) {
    let l = z.lattice(b.lattice).expect("block lattice exists");
    let (y0, y1) = (b.min[1] as f32, (b.max[1] + 1) as f32);
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    let mut add = |p: [f32; 2]| {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    };
    let (x0, x1) = (b.min[0], b.max[0] + 1);
    let step = if l.is_strip() { 1 } else { (x1 - x0).max(1) };
    let mut x = x0;
    loop {
        add(l.world_at(x as f32, y0));
        add(l.world_at(x as f32, y1));
        if x >= x1 {
            break;
        }
        x = (x + step).min(x1);
    }
    (lo, hi)
}

pub(super) fn bounds_of(c: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    let lo = c
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = c
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    (lo, hi)
}

/// Tiles a side of the indices on a map (with `BORDER` tiles beyond each
/// edge).
pub(super) fn tiles_of(map: crate::MapSize) -> usize {
    (map.size_m() / TILE) as usize + 2 * BORDER as usize
}

pub(super) fn tile_range(n: usize, lo: [f32; 2], hi: [f32; 2]) -> (usize, usize, usize, usize) {
    // (Clamped before the cast: a far or non-finite point lands in an edge tile.)
    let t = |x: f32| {
        (libm::floorf(x / TILE).clamp(-(BORDER as f32), n as f32) as i64 + BORDER).clamp(0, n as i64 - 1) as usize
    };
    (t(lo[0]), t(lo[1]), t(hi[0]), t(hi[1]))
}

/// Tile buckets of items by their bounds (only the tiles something is in
/// are kept).
pub(super) struct Tiles {
    n: usize,
    pub(super) items: std::collections::HashMap<usize, Vec<u32>>,
}

impl Tiles {
    pub(super) fn new(map: crate::MapSize) -> Tiles {
        Tiles {
            n: tiles_of(map),
            items: Default::default(),
        }
    }

    pub(super) fn add(&mut self, k: u32, lo: [f32; 2], hi: [f32; 2]) {
        let (x0, y0, x1, y1) = tile_range(self.n, lo, hi);
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.items.entry(y * self.n + x).or_default().push(k);
            }
        }
    }

    /// Items whose tiles touch the box (may repeat).
    pub(super) fn query(&self, lo: [f32; 2], hi: [f32; 2], out: &mut Vec<u32>) {
        out.clear();
        let (x0, y0, x1, y1) = tile_range(self.n, lo, hi);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if let Some(v) = self.items.get(&(y * self.n + x)) {
                    out.extend_from_slice(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// The roads that have blocks by the tiles their blocks' bounds touch,
/// kept from one sync to the next for the roads it redid (`at`: the
/// `zoning.roads_version` it is in step with; any other, and it is made
/// again from every block): what lies near an edit without bounding every
/// block (`Ctx::new`).
#[derive(Clone, Default)]
pub(crate) struct BlockIx {
    at: Option<u64>,
    n: usize,
    boxes: BTreeMap<SegmentId, ([f32; 2], [f32; 2])>,
    tiles: std::collections::HashMap<usize, Vec<SegmentId>>,
    /// The roads with blocks on each lattice, and each road's lattices.
    on: BTreeMap<LatticeId, BTreeSet<SegmentId>>,
    lats_of: BTreeMap<SegmentId, Vec<LatticeId>>,
    /// The face grids by strip (`GridIndex`).
    grids: Option<GridIndex>,
}

impl BlockIx {
    /// Forget it (blocks changed otherwise than by a sync).
    pub(crate) fn forget(&mut self) {
        self.at = None;
    }

    /// The face grids by strip, when in step.
    pub(super) fn grids(&self) -> Option<&GridIndex> {
        self.grids.as_ref()
    }

    /// The face grids by strip, to change in a sync (given back to
    /// `update`).
    pub(super) fn take_grids(&mut self) -> Option<GridIndex> {
        self.grids.take()
    }

    /// Grids that are no face lattices any more (after `update`).
    pub(super) fn grids_gone(&mut self, gone: &[LatticeId]) {
        if let Some(g) = &mut self.grids {
            for &id in gone {
                g.remove(id);
            }
        }
    }

    /// The roads with blocks on lattice `l`, in order.
    pub(super) fn segments_on(&self, l: LatticeId) -> impl Iterator<Item = SegmentId> + '_ {
        self.on.get(&l).into_iter().flatten().copied()
    }

    fn put_road(&mut self, z: &Zoning, s: SegmentId) {
        let blocks = z.blocks_of_sorted(s);
        if blocks.is_empty() {
            return;
        }
        let mut lats: Vec<LatticeId> = blocks.iter().map(|b| b.lattice).collect();
        lats.sort_unstable();
        lats.dedup();
        for &l in &lats {
            self.on.entry(l).or_default().insert(s);
        }
        self.lats_of.insert(s, lats);
        if let Some(b) = Self::bounds_of_road(z, s) {
            self.put(s, b);
        }
    }

    fn take_road(&mut self, s: SegmentId) {
        for l in self.lats_of.remove(&s).unwrap_or_default() {
            if let Some(v) = self.on.get_mut(&l) {
                v.remove(&s);
                if v.is_empty() {
                    self.on.remove(&l);
                }
            }
        }
        self.take(s);
    }

    fn put(&mut self, s: SegmentId, b: ([f32; 2], [f32; 2])) {
        let (x0, y0, x1, y1) = tile_range(self.n, b.0, b.1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.tiles.entry(y * self.n + x).or_default().push(s);
            }
        }
        self.boxes.insert(s, b);
    }

    fn take(&mut self, s: SegmentId) {
        let Some(b) = self.boxes.remove(&s) else { return };
        let (x0, y0, x1, y1) = tile_range(self.n, b.0, b.1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let k = y * self.n + x;
                if let Some(v) = self.tiles.get_mut(&k) {
                    v.retain(|&t| t != s);
                    if v.is_empty() {
                        self.tiles.remove(&k);
                    }
                }
            }
        }
    }

    /// The bounds of the blocks of `s` together (`None`: it has none).
    fn bounds_of_road(z: &Zoning, s: SegmentId) -> Option<([f32; 2], [f32; 2])> {
        z.blocks_of_sorted(s).iter().map(|b| block_bounds(z, b)).reduce(|a, b| {
            (
                [a.0[0].min(b.0[0]), a.0[1].min(b.0[1])],
                [a.1[0].max(b.1[0]), a.1[1].max(b.1[1])],
            )
        })
    }

    /// In step with the blocks (made again from all of them if not).
    pub(super) fn ensure(&mut self, z: &Zoning, map: crate::MapSize) {
        self.ensure_at(z, map, z.roads_version);
    }

    /// In step with the blocks as they are, taken for `version` (a sync
    /// that has moved the version on and not yet the blocks).
    pub(super) fn ensure_at(&mut self, z: &Zoning, map: crate::MapSize, version: u64) {
        if self.at == Some(version) && self.n == tiles_of(map) && self.grids.is_some() {
            return;
        }
        *self = BlockIx {
            at: Some(version),
            n: tiles_of(map),
            grids: Some(GridIndex::new(z)),
            ..Default::default()
        };
        let mut segs: Vec<SegmentId> = z.blocks.iter().map(|b| b.segment).collect();
        segs.dedup();
        for s in segs {
            self.put_road(z, s);
        }
    }

    /// After a sync from version `from` that redid the blocks of `redone`
    /// (only theirs changed), with the face grids as they are now.
    pub(super) fn update(
        &mut self,
        z: &Zoning,
        map: crate::MapSize,
        from: u64,
        redone: &BTreeSet<SegmentId>,
        grids: Option<GridIndex>,
    ) {
        if self.at != Some(from) || self.n != tiles_of(map) || grids.is_none() {
            *self = BlockIx::default();
            return;
        }
        for &s in redone {
            self.take_road(s);
        }
        for &s in redone {
            self.put_road(z, s);
        }
        self.grids = grids;
        self.at = Some(z.roads_version);
    }

    /// Is it as made afresh (tests)?
    pub(crate) fn check(&self, z: &Zoning, map: crate::MapSize) -> Result<(), String> {
        if self.at != Some(z.roads_version) {
            return Ok(());
        }
        let mut fresh = BlockIx::default();
        fresh.ensure(z, map);
        let sorted = |t: &std::collections::HashMap<usize, Vec<SegmentId>>| {
            let mut v: Vec<(usize, Vec<SegmentId>)> = t
                .iter()
                .map(|(&k, x)| {
                    let mut x = x.clone();
                    x.sort_unstable();
                    (k, x)
                })
                .collect();
            v.sort();
            v
        };
        let g = |x: &Option<GridIndex>| x.as_ref().map(|g| (g.0.clone(), g.1.clone()));
        if self.boxes != fresh.boxes
            || sorted(&self.tiles) != sorted(&fresh.tiles)
            || self.on != fresh.on
            || self.lats_of != fresh.lats_of
            || g(&self.grids) != g(&fresh.grids)
        {
            return Err("the blocks' index differs from one made afresh".into());
        }
        Ok(())
    }

    /// The roads with blocks touching these tiles, in order.
    pub(super) fn near(&self, tiles: &BTreeSet<usize>) -> Vec<SegmentId> {
        let mut out: Vec<SegmentId> = tiles
            .iter()
            .filter_map(|k| self.tiles.get(k))
            .flatten()
            .copied()
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// A road's centre line, reserve half width and bounds.
pub(super) type RoadPoly = (Vec<[f32; 2]>, f32, [f32; 2], [f32; 2]);

/// Spatial context for resolving cells.
pub(super) struct Ctx {
    pub(super) blocks: Tiles,
    /// The bounds of the blocks near (those in `blocks`), by index.
    pub(super) bbounds: BTreeMap<u32, ([f32; 2], [f32; 2])>,
    pub(super) roads: Tiles,
    /// Road polylines (centre line) and reserve, by index.
    pub(super) polys: Vec<RoadPoly>,
    /// The segment of each poly (`None`: a roundabout's ring) and its
    /// centre line (the polys hold the reserve's middle line).
    pub(super) owners: Vec<(Option<SegmentId>, Vec<[f32; 2]>)>,
    pub(super) buildings: Tiles,
    pub(super) bpolys: Vec<(BuildingId, LatticeId, [[f32; 2]; 4])>,
}

/// The tiles some box touches (in row order).
pub(super) struct Mask {
    n: usize,
    pub(super) on: std::collections::BTreeSet<usize>,
    pub(super) count: usize,
}

impl Mask {
    pub(super) fn new(map: crate::MapSize, boxes: &[([f32; 2], [f32; 2])]) -> Mask {
        let n = tiles_of(map);
        let mut on = std::collections::BTreeSet::new();
        for &(lo, hi) in boxes {
            let (x0, y0, x1, y1) = tile_range(n, lo, hi);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    on.insert(y * n + x);
                }
            }
        }
        let count = on.len();
        Mask { n, on, count }
    }

    /// Does the box `lo..hi`, grown by `m`, touch a marked tile?
    pub(super) fn touches(&self, lo: [f32; 2], hi: [f32; 2], m: f32) -> bool {
        let (x0, y0, x1, y1) = tile_range(self.n, [lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]);
        (y0..=y1).any(|y| (x0..=x1).any(|x| self.on.contains(&(y * self.n + x))))
    }

    pub(super) fn contains(&self, p: [f32; 2]) -> bool {
        let (x, y, _, _) = tile_range(self.n, p, p);
        self.on.contains(&(y * self.n + x))
    }

    /// The tiles within `d` tiles of a marked one, as boxes a hair inside
    /// each tile.
    pub(super) fn grown(&self, d: i64) -> Vec<([f32; 2], [f32; 2])> {
        self.grown_tiles(d)
            .into_iter()
            .map(|k| {
                let (x, y) = ((k % self.n) as f32 - BORDER as f32, (k / self.n) as f32 - BORDER as f32);
                (
                    [x * TILE + 0.01, y * TILE + 0.01],
                    [(x + 1.0) * TILE - 0.01, (y + 1.0) * TILE - 0.01],
                )
            })
            .collect()
    }

    /// The tiles of the map's index.
    pub(super) fn tiles_total(&self) -> usize {
        self.n * self.n
    }

    /// The tiles within `d` tiles of a marked one.
    pub(super) fn grown_tiles(&self, d: i64) -> std::collections::BTreeSet<usize> {
        let n = self.n as i64;
        let mut on = std::collections::BTreeSet::new();
        for &k in &self.on {
            let (x, y) = ((k % self.n) as i64, (k / self.n) as i64);
            for ty in (y - d).max(0)..=(y + d).min(n - 1) {
                for tx in (x - d).max(0)..=(x + d).min(n - 1) {
                    on.insert((ty * n + tx) as usize);
                }
            }
        }
        on
    }

    /// Marked tiles as boxes.
    pub(super) fn tiles(&self) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
        self.on.iter().map(|&k| {
            let (x, y) = ((k % self.n) as f32 - BORDER as f32, (k / self.n) as f32 - BORDER as f32);
            ([x * TILE, y * TILE], [(x + 1.0) * TILE, (y + 1.0) * TILE])
        })
    }
}

impl Ctx {
    /// Indices of what lies near the boxes.
    pub(super) fn new(world: &World, mask: &Mask) -> Ctx {
        let z = &world.zoning;
        let m = 3.0 * CELL_SIZE;
        let _p = crate::prof::span("ctx.blocks");
        let mut blocks = Tiles::new(world.map);
        let mut bbounds = BTreeMap::new();
        // The blocks of the roads the index lists near (within the margin of
        // a marked tile), those that pass the test a scan of every block
        // makes.
        let near = world.cache.block_ix.near(&mask.grown_tiles((m / TILE).ceil() as i64));
        for s in near {
            let at = z.blocks.partition_point(|b| b.segment < s);
            for (k, b) in z.blocks_of_sorted(s).iter().enumerate() {
                let (lo, hi) = block_bounds(z, b);
                if mask.touches(lo, hi, m) {
                    let k = (at + k) as u32;
                    blocks.add(k, lo, hi);
                    bbounds.insert(k, (lo, hi));
                }
            }
        }
        drop(_p);
        let _p = crate::prof::span("ctx.roads");
        let mut roads = Tiles::new(world.map);
        let mut polys = Vec::new();
        // Roads near: from the cell index of the roads (every 2 m of each
        // road listed in the cell it falls in), over the marked tiles grown by
        // more than the margin and a reserve; those that pass the test a scan
        // of every road makes, in slot order.
        let mut near: Vec<u32> = Vec::new();
        for (lo, hi) in mask.grown(((m + 2.0 * CELL_SIZE + 4.0) / TILE).ceil() as i64) {
            let (c0, c1) = (crate::Cell::from_pos(lo), crate::Cell::from_pos(hi));
            for y in c0.y..=c1.y {
                for x in c0.x..=c1.x {
                    near.extend(
                        world
                            .cache
                            .segments_in(crate::Cell::new(x, y))
                            .iter()
                            .map(|&s| crate::idmap::key_index(s) as u32),
                    );
                }
            }
        }
        near.sort_unstable();
        near.dedup();
        let mut owners = Vec::new();
        for (sid, seg) in near.into_iter().filter_map(|k| {
            let id = world.roads.segments.key_at(k as usize)?;
            Some((id, world.roads.segments.get(id)?))
        }) {
            let (lo, hi) = seg.curve.bounds();
            if !mask.touches(lo, hi, m) {
                continue;
            }
            let res = seg.reserve();
            let pts = res.band(&seg.curve).flatten(0.05);
            let r = res.half();
            let (lo, hi) = bounds_of(&pts);
            roads.add(polys.len() as u32, [lo[0] - r, lo[1] - r], [hi[0] + r, hi[1] + r]);
            let centre = if res.offset().abs() < 1e-4 {
                pts.clone()
            } else {
                seg.curve.flatten(0.05)
            };
            owners.push((Some(sid), centre));
            polys.push((pts, r, lo, hi));
        }
        // Roundabouts keep the land of their ring clear, as a road does.
        for (_, c, r) in crate::roundabout::reserves(world) {
            let (lo, hi) = ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r]);
            if !mask.touches(lo, hi, m) {
                continue;
            }
            let (pts, half) = ring_poly(c, r);
            roads.add(polys.len() as u32, lo, hi);
            owners.push((None, pts.clone()));
            polys.push((pts, half, lo, hi));
        }
        drop(_p);
        let _p = crate::prof::span("ctx.buildings");
        let mut buildings = Tiles::new(world.map);
        let mut bpolys = Vec::new();
        // Buildings near: from the buildings' index, over the marked tiles
        // grown by the margin and as far as a lot's circle reaches beyond its
        // corners; those that pass the tests a scan of every building makes,
        // in slot order.
        let reach = m + crate::spatial::largest_lot(world) as f32 * CELL_SIZE * 0.25 + 1.0;
        let mut near: Vec<u32> = Vec::new();
        crate::spatial::buildings_in(world, &mask.grown((reach / TILE).ceil() as i64), &mut near);
        for id in near.into_iter().filter_map(|k| world.buildings.key_at(k as usize)) {
            let b = &world.buildings[id];
            // Cheap test first: a circle round the lot.
            let r = (b.footprint.size[0].max(b.footprint.size[1]) as f32) * CELL_SIZE * 0.75;
            let p = b.footprint.center;
            if !mask.touches([p[0] - r, p[1] - r], [p[0] + r, p[1] + r], m) {
                continue;
            }
            let c = z.lot_quad(&b.footprint).unwrap_or_else(|| b.corners());
            let (lo, hi) = bounds_of(&c);
            if !mask.touches(lo, hi, m) {
                continue;
            }
            buildings.add(bpolys.len() as u32, lo, hi);
            bpolys.push((id, b.footprint.lattice, c));
        }
        Ctx {
            blocks,
            bbounds,
            roads,
            polys,
            owners,
            buildings,
            bpolys,
        }
    }
}

/// Cell square shrunk by `s` per side.
pub(super) fn square(l: &Lattice, i: i32, j: i32, s: f32) -> [[f32; 2]; 4] {
    let k = s / CELL_SIZE;
    let (x, y) = (i as f32, j as f32);
    [
        l.world_at(x + k, y + k),
        l.world_at(x + 1.0 - k, y + k),
        l.world_at(x + 1.0 - k, y + 1.0 - k),
        l.world_at(x + k, y + 1.0 - k),
    ]
}

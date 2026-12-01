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

/// A road's centre line, reserve half width and bounds.
pub(super) type RoadPoly = (Vec<[f32; 2]>, f32, [f32; 2], [f32; 2]);

/// Spatial context for resolving cells.
pub(super) struct Ctx {
    pub(super) blocks: Tiles,
    pub(super) bbounds: Vec<([f32; 2], [f32; 2])>,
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
        on.into_iter()
            .map(|k| {
                let (x, y) = ((k % self.n) as f32 - BORDER as f32, (k / self.n) as f32 - BORDER as f32);
                (
                    [x * TILE + 0.01, y * TILE + 0.01],
                    [(x + 1.0) * TILE - 0.01, (y + 1.0) * TILE - 0.01],
                )
            })
            .collect()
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
        let mut bbounds = Vec::with_capacity(z.blocks.len());
        for (k, b) in z.blocks.iter().enumerate() {
            let (lo, hi) = block_bounds(z, b);
            if mask.touches(lo, hi, m) {
                blocks.add(k as u32, lo, hi);
            }
            bbounds.push((lo, hi));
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

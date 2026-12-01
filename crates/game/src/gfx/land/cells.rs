//! Zone cells as drawn: their land fitted and cut where rows meet, cached (`FitCache`, filled in the background a
//! little each frame) and grouped by chunk for the zone overlay and lot markers.

use super::*;
use crate::gfx::budget::FrameBudget;

/// One zoning cell as the renderers draw it.
#[derive(Debug, Clone, PartialEq)]
pub struct CellView {
    pub cell: CellRef,
    pub zone: Option<Zone>,
    /// Usable and without a building.
    pub free: bool,
    /// The cell fitted clear of the roads (see [`corners`]).
    pub quad: [Vec2; 4],
    /// Lattice directions of `+i` and `+j`.
    pub u: Vec2,
    pub v: Vec2,
    /// Sides with a road in front (`ZoneCell::fronts`).
    pub fronts: u8,
    /// The neighbouring cells in the order of the quad's edges: `-j`
    /// (corners 0-1), `+i` (1-2), `+j` (2-3), `-i` (3-0); across the band
    /// boundary of a block's grid the next band's cell.
    pub nbrs: [CellRef; 4],
    /// The land drawn for it: `quad`, or where the rows of two roads meet
    /// at an angle the cell's land up to the line between them
    /// (`zoning::cell_shape`, fitted clear of the roads). Convex.
    pub poly: Vec<Vec2>,
    /// The cell across each edge of `poly` (edge `k` runs from `poly[k]`
    /// to `poly[k + 1]`), if any is drawn there.
    pub edge_nbrs: Vec<Option<CellRef>>,
}

impl CellView {
    /// Centre of the drawn land.
    pub fn poly_center(&self) -> Vec2 {
        self.poly.iter().copied().sum::<Vec2>() / self.poly.len().max(1) as f32
    }
}

/// Fitted cell quads and cell land shapes, valid for one roads version:
/// one cache shared by the zone overlay and the lot markers, filled
/// [`WARM_MS`] a frame while nothing needs it ([`warm_fits`]), so showing
/// zones the first time after a load or a road edit finds it ready (a
/// 10,000-resident city's cells take about 30 ms to fit and cut).
#[derive(Resource, Default)]
pub struct FitCache {
    pub(super) key: Option<(u64, u64)>,
    pub(super) quads: HashMap<CellRef, Option<[Vec2; 4]>>,
    pub(super) shapes: Option<citysim_sim::zoning::LandShapes>,
    pub(super) shape_of: HashMap<CellRef, Option<Vec<Vec2>>>,
    /// Cells still to fit for this key (`None`: not listed yet).
    pub(super) pending: Option<Vec<CellRef>>,
    /// The fitted cells by the road-edge buckets (`RoadEdges`) near them:
    /// what a change of those buckets drops.
    pub(super) by_bucket: HashMap<IVec2, Vec<CellRef>>,
    /// The cut cells by the buckets within a block's depth of them (where
    /// rows meet, a cell's land follows the other road's rows that far
    /// away): what a change of those buckets drops.
    pub(super) shape_by_bucket: HashMap<IVec2, Vec<CellRef>>,
    /// Each lattice's geometry when its cells were fitted: a lattice id
    /// freed by a road edit can be handed to a new lattice anywhere on the
    /// map, whose cells must not keep the old one's fits.
    pub(super) lattices: HashMap<citysim_sim::LatticeId, u64>,
}

/// A hash of a lattice's geometry (origin, axis, strip frames).
fn lattice_sig(l: &Lattice) -> u64 {
    let mut h = DefaultHasher::new();
    for x in [l.origin[0], l.origin[1], l.u[0], l.u[1]] {
        x.to_bits().hash(&mut h);
    }
    if let Some(st) = &l.strip {
        st.i0.hash(&mut h);
        for (p, d) in &st.frames {
            for x in [p[0], p[1], d[0], d[1]] {
                x.to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}

/// How far from a cell road edges can change its fit, metres.
const FIT_PAD_M: f32 = 12.0;

/// How far from a cell a road edit can change its cut land (the rows of a
/// block, six cells deep, and the kerb), metres.
const SHAPE_PAD_M: f32 = 60.0;

/// Time [`warm_fits`] may spend a frame, milliseconds.
pub(super) const WARM_MS: f64 = 1.5;

impl FitCache {
    /// Forget everything when the roads changed.
    pub(super) fn follow(&mut self, world: &World, edges: &RoadEdges) {
        if self.key != edges.key {
            self.key = edges.key;
            // A cell's fit changes only with the road edges near it (and
            // its lattice: a lattice made again for a changed road lies
            // there too): only the cells of changed buckets go.
            match &edges.changed {
                Some(changed) => {
                    for b in changed {
                        for c in self.by_bucket.remove(b).unwrap_or_default() {
                            self.quads.remove(&c);
                            self.shape_of.remove(&c);
                        }
                        for c in self.shape_by_bucket.remove(b).unwrap_or_default() {
                            self.shape_of.remove(&c);
                        }
                    }
                }
                None => {
                    self.quads.clear();
                    self.shape_of.clear();
                    self.by_bucket.clear();
                    self.shape_by_bucket.clear();
                }
            }
            // Cells of lattices made again elsewhere (an id reused).
            let now: HashMap<citysim_sim::LatticeId, u64> =
                world.zoning.lattices().map(|(id, l)| (id, lattice_sig(l))).collect();
            if now != self.lattices {
                // Land near a lattice made, moved or gone is cut anew: the
                // buckets round its cells (and round the cells it had).
                let mut near: std::collections::HashSet<IVec2> = std::collections::HashSet::new();
                let mut mark = |q: [Vec2; 4]| {
                    let pad = Vec2::splat(SHAPE_PAD_M);
                    let lo = q.iter().fold(Vec2::INFINITY, |a, p| a.min(*p)) - pad;
                    let hi = q.iter().fold(Vec2::NEG_INFINITY, |a, p| a.max(*p)) + pad;
                    let (b0, b1) = (super::edges::bucket(lo), super::edges::bucket(hi));
                    for y in b0.y..=b1.y {
                        for x in b0.x..=b1.x {
                            near.insert(IVec2::new(x, y));
                        }
                    }
                };
                for (id, l) in world.zoning.lattices() {
                    if self.lattices.get(&id) != now.get(&id) {
                        for &(i, j) in l.cells.keys() {
                            mark(l.cell_corners(i, j).map(Vec2::from));
                        }
                    }
                }
                for (c, q) in &self.quads {
                    if self.lattices.get(&c.lattice) != now.get(&c.lattice)
                        && let Some(q) = q
                    {
                        mark(*q);
                    }
                }
                for b in near {
                    for c in self.shape_by_bucket.remove(&b).unwrap_or_default() {
                        self.shape_of.remove(&c);
                    }
                }
                let same = |c: &CellRef| self.lattices.get(&c.lattice) == now.get(&c.lattice);
                let gone: Vec<CellRef> = self.quads.keys().filter(|c| !same(c)).copied().collect();
                for c in gone {
                    self.quads.remove(&c);
                }
                let gone: Vec<CellRef> = self.shape_of.keys().filter(|c| !same(c)).copied().collect();
                for c in gone {
                    self.shape_of.remove(&c);
                }
                self.lattices = now;
            }
            self.shapes = None;
            self.pending = None;
        }
        if self.shapes.is_none() && world.zoning.lattices().nth(1).is_some() {
            self.shapes = Some(citysim_sim::zoning::LandShapes::new(world));
        }
    }

    /// The cell's quad fitted clear of the roads (`None`: a road runs
    /// through it, or only a sliver is left).
    pub(super) fn quad(&mut self, l: &Lattice, cell: CellRef, edges: &RoadEdges) -> Option<[Vec2; 4]> {
        if !self.quads.contains_key(&cell) {
            let q = l.cell_corners(cell.i, cell.j).map(Vec2::from);
            let lo = q.iter().fold(Vec2::INFINITY, |a, p| a.min(*p)) - Vec2::splat(FIT_PAD_M);
            let hi = q.iter().fold(Vec2::NEG_INFINITY, |a, p| a.max(*p)) + Vec2::splat(FIT_PAD_M);
            let (b0, b1) = (super::edges::bucket(lo), super::edges::bucket(hi));
            for y in b0.y..=b1.y {
                for x in b0.x..=b1.x {
                    self.by_bucket.entry(IVec2::new(x, y)).or_default().push(cell);
                }
            }
        }
        *self.quads.entry(cell).or_insert_with(|| {
            let lot = cell_lot(l, cell.i, cell.j);
            let (inset, ok) = fit_checked(lot, edges);
            (ok && inset.scale.x * inset.scale.z > 0.3).then(|| {
                if l.is_strip() {
                    quad_corners(&lot, &inset, l.cell_corners(cell.i, cell.j).map(Vec2::from))
                } else {
                    corners(&lot, &inset)
                }
            })
        })
    }

    /// The cell's land where it differs from its quad (`zoning::cell_shape`).
    pub(super) fn shape(&mut self, world: &World, cell: CellRef) -> Option<Vec<Vec2>> {
        let ls = self.shapes.as_ref()?;
        if !self.shape_of.contains_key(&cell)
            && let Some(q) = world.zoning.cell_corners(cell)
        {
            let q = q.map(Vec2::from);
            let pad = Vec2::splat(SHAPE_PAD_M);
            let lo = q.iter().fold(Vec2::INFINITY, |a, p| a.min(*p)) - pad;
            let hi = q.iter().fold(Vec2::NEG_INFINITY, |a, p| a.max(*p)) + pad;
            let (b0, b1) = (super::edges::bucket(lo), super::edges::bucket(hi));
            for y in b0.y..=b1.y {
                for x in b0.x..=b1.x {
                    self.shape_by_bucket.entry(IVec2::new(x, y)).or_default().push(cell);
                }
            }
        }
        self.shape_of
            .entry(cell)
            .or_insert_with(|| ls.shape(world, cell).map(|p| p.into_iter().map(Vec2::from).collect()))
            .clone()
    }
}

/// Fill the [`FitCache`] for every usable cell, [`WARM_MS`] a frame.
pub(super) fn warm_fits(
    sim: Res<SimWorld>,
    edges: Res<RoadEdges>,
    mut cache: ResMut<FitCache>,
    rebuild: Res<crate::gfx::follow::RebuildBudget>,
) {
    let _t = crate::gfx::dev::systimes::time("cells::warm_fits");
    let world = &sim.world;
    if cache.key == edges.key && cache.pending.as_ref().is_some_and(Vec::is_empty) {
        return;
    }
    let budget = FrameBudget::start(WARM_MS);
    let c = cache.bypass_change_detection();
    c.follow(world, &edges);
    let cached = &c.quads;
    let listed = c.pending.take();
    let mut pending = listed.unwrap_or_else(|| {
        let mut v: Vec<CellRef> = world
            .zoning
            .lattices()
            .flat_map(|(id, l)| {
                l.cells
                    .iter()
                    .filter(|(_, z)| z.usable())
                    .map(move |(&(i, j), _)| CellRef::new(id, i, j))
            })
            .filter(|x| !cached.contains_key(x))
            .collect();
        v.sort_by_key(|c| std::cmp::Reverse((c.lattice, c.i, c.j)));
        v
    });
    // Its own share, and none of what the frame's edits need.
    let share = rebuild.share();
    let mut n = 0;
    while share.may_start(n) && (n == 0 || !budget.spent()) {
        n += 1;
        let Some(cell) = pending.pop() else { break };
        let Some(l) = world.zoning.lattice(cell.lattice) else {
            continue;
        };
        if c.quad(l, cell, &edges).is_some() {
            c.shape(world, cell);
        }
    }
    c.pending = Some(pending);
}

/// Clip a convex polygon to the side of the line `a -> b` that holds `inner`.
pub(super) fn clip_half(poly: &[Vec2], a: Vec2, b: Vec2, inner: Vec2) -> Vec<Vec2> {
    let d = b - a;
    let side = |p: Vec2| d.perp_dot(p - a);
    let s0 = side(inner).signum();
    let n = poly.len();
    let mut out = Vec::with_capacity(n + 2);
    for k in 0..n {
        let (p, q) = (poly[k], poly[(k + 1) % n]);
        let (sp, sq) = (side(p) * s0, side(q) * s0);
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            out.push(p + (q - p) * (sp / (sp - sq)));
        }
    }
    out
}

/// Is `p` on the line through `a`, `b` (within 5 cm)?
pub(super) fn on_line(p: Vec2, a: Vec2, b: Vec2) -> bool {
    let d = b - a;
    let l = d.length();
    l > 1e-4 && (d.perp_dot(p - a) / l).abs() < 0.05
}

/// Even-odd point in polygon.
pub(super) fn in_poly(poly: &[Vec2], p: Vec2) -> bool {
    let mut c = false;
    let n = poly.len();
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            c = !c;
        }
    }
    c
}

/// Usable zoning cells (`ZoneCell::usable`) that `keep` accepts, fitted
/// clear of the roads, bucketed into square chunks of `chunk` metres by
/// their centre.
pub fn cells_by_chunk(
    world: &World,
    edges: &RoadEdges,
    cache: &mut FitCache,
    chunk: f32,
    keep: impl Fn(&ZoneCell) -> bool,
) -> HashMap<IVec2, Vec<CellView>> {
    cells_by_chunk_where(world, edges, cache, chunk, keep, |_| true)
}

/// [`cells_by_chunk`] for the chunks `want` names only (a cell's edges
/// look across into the chunks round it, so those are worked out too and
/// then left out): the same cells as the whole map's, for a part of the
/// work.
pub fn cells_by_chunk_where(
    world: &World,
    edges: &RoadEdges,
    cache: &mut FitCache,
    chunk: f32,
    keep: impl Fn(&ZoneCell) -> bool,
    want: impl Fn(IVec2) -> bool,
) -> HashMap<IVec2, Vec<CellView>> {
    let near = |k: IVec2| (-1..=1).any(|dy| (-1..=1).any(|dx| want(k + IVec2::new(dx, dy))));
    cache.follow(world, edges);
    let mut out: HashMap<IVec2, Vec<CellView>> = HashMap::new();
    let mut shaped: Vec<(IVec2, usize)> = Vec::new();
    for (id, l) in world.zoning.lattices() {
        for (&(i, j), zc) in &l.cells {
            if !zc.usable() || !keep(zc) {
                continue;
            }
            let lot = cell_lot(l, i, j);
            if !near(road_geom::chunk_of(lot.c, chunk)) {
                continue;
            }
            let cell = CellRef::new(id, i, j);
            // Cells a road runs through, or that only a sliver of is left
            // of, are not drawn as land.
            let Some(quad) = cache.quad(l, cell, edges) else {
                continue;
            };
            let (u, v) = l.axes_at(i as f32 + 0.5);
            let nbrs = [Facing::MinusY, Facing::PlusX, Facing::PlusY, Facing::MinusX]
                .map(|f| world.zoning.cell_across(cell, f));
            // The cell's land where it differs from its quad, fitted clear
            // of the roads like the quad (on the edges the fit moved).
            let shape = cache.shape(world, cell);
            let raw = l.cell_corners(i, j).map(Vec2::from);
            let (poly, edge_nbrs) = match shape {
                None => (quad.to_vec(), nbrs.map(Some).to_vec()),
                Some(mut p) => {
                    let mid = (quad[0] + quad[2]) * 0.5;
                    for k in 0..4 {
                        let (a, b) = (quad[k], quad[(k + 1) % 4]);
                        if !(on_line(a, raw[k], raw[(k + 1) % 4]) && on_line(b, raw[k], raw[(k + 1) % 4])) {
                            p = clip_half(&p, a, b, mid);
                        }
                    }
                    if p.len() < 3 {
                        continue;
                    }
                    // Edges along the quad's own sides have its neighbours;
                    // the others are found below.
                    let e = (0..p.len())
                        .map(|k| {
                            let (a, b) = (p[k], p[(k + 1) % p.len()]);
                            (0..4)
                                .find(|&s| {
                                    let (c0, c1) = (quad[s], quad[(s + 1) % 4]);
                                    on_line(a, c0, c1) && on_line(b, c0, c1)
                                })
                                .map(|s| nbrs[s])
                        })
                        .collect();
                    (p, e)
                }
            };
            let key = road_geom::chunk_of(lot.c, chunk);
            let list = out.entry(key).or_default();
            if poly.len() != 4 || edge_nbrs.iter().any(Option::is_none) {
                shaped.push((key, list.len()));
            }
            list.push(CellView {
                cell,
                zone: zc.zone,
                free: zc.free(),
                quad,
                u: Vec2::from(u),
                v: Vec2::from(v),
                fronts: zc.fronts,
                nbrs,
                poly,
                edge_nbrs,
            });
        }
    }
    // Edges with no drawn cell of the same lattice beyond (cut land, or a
    // neighbour another road's rows took): the cell drawn just beyond.
    let drawn: std::collections::HashSet<CellRef> = out.values().flatten().map(|v| v.cell).collect();
    for (key, list) in &out {
        for (n, v) in list.iter().enumerate() {
            if v.edge_nbrs.iter().any(|e| e.is_none_or(|c| !drawn.contains(&c))) {
                shaped.push((*key, n));
            }
        }
    }
    shaped.sort_by_key(|(k, n)| (k.x, k.y, *n));
    shaped.dedup();
    if !shaped.is_empty() {
        let bucket = |p: Vec2| IVec2::new((p.x / 16.0).floor() as i32, (p.y / 16.0).floor() as i32);
        let mut index: HashMap<IVec2, Vec<(IVec2, usize)>> = HashMap::new();
        for (key, list) in &out {
            for (n, v) in list.iter().enumerate() {
                let lo = v.poly.iter().fold(Vec2::splat(f32::MAX), |a, p| a.min(*p));
                let hi = v.poly.iter().fold(Vec2::splat(f32::MIN), |a, p| a.max(*p));
                let (b0, b1) = (bucket(lo), bucket(hi));
                for y in b0.y..=b1.y {
                    for x in b0.x..=b1.x {
                        index.entry(IVec2::new(x, y)).or_default().push((*key, n));
                    }
                }
            }
        }
        for (key, n) in shaped {
            let Some(v) = out.get(&key).and_then(|l| l.get(n)) else {
                continue;
            };
            let (poly, cell) = (v.poly.clone(), v.cell);
            let ctr = poly.iter().copied().sum::<Vec2>() / poly.len() as f32;
            let mut found = Vec::new();
            for k in 0..poly.len() {
                if v.edge_nbrs[k].is_some_and(|c| drawn.contains(&c)) {
                    found.push(None);
                    continue;
                }
                let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                let mid = (a + b) * 0.5;
                let beyond = mid + (mid - ctr).normalize_or_zero() * 0.6;
                // (The lowest of the cells there: the index is filled in
                // hash-map order, and land of two lattices may overlap by
                // rounding.)
                let hit = index.get(&bucket(beyond)).and_then(|c| {
                    c.iter()
                        .map(|&(k2, n2)| &out[&k2][n2])
                        .filter(|o| o.cell != cell && in_poly(&o.poly, beyond))
                        .map(|o| o.cell)
                        .min()
                });
                found.push(Some(hit));
            }
            let v = out.get_mut(&key).expect("chunk").get_mut(n).expect("cell");
            for (k, f) in found.into_iter().enumerate() {
                if let Some(f) = f {
                    v.edge_nbrs[k] = f;
                }
            }
        }
    }
    out.retain(|k, _| want(*k));
    out
}

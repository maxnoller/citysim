//! The index of drawn road edges (kerbs and pavements) in 64 m buckets, rebuilt per roads version, with the buckets
//! that changed.

use super::*;

/// Bucket size of the spatial index, metres.
pub(super) const BUCKET: f32 = 64.0;

/// Clearance kept between a lot and a road's sidewalk edge, m.
pub const ROAD_CLEARANCE: f32 = 0.3;

/// Drawn road edges: polylines (sim metres) and the distance that must
/// stay clear of each (half the drawn road width incl. sidewalks, or 0 for
/// a junction's pavement outline). Roads keep the land of their drawn width
/// (`RoadKind::reserve`), so lots are fitted clear of the roads of older
/// saves only, laid out a row of cells wide (`RoadSegment::legacy_reserve`).
#[derive(Resource, Default)]
pub struct RoadEdges {
    /// Roads key it was built for.
    pub key: Option<(u64, u64)>,
    pub(super) lines: Vec<(Vec<Vec2>, f32)>,
    /// Whether lots are fitted clear of each line (`fit`): junction outlines
    /// and the roads of older saves; every line keeps trees away
    /// (`clearance`).
    pub(super) fits: Vec<bool>,
    pub(super) buckets: HashMap<IVec2, Vec<u32>>,
    /// Per bucket, a hash of the lines in it.
    pub(super) hashes: HashMap<IVec2, u64>,
    /// Buckets whose lines differ from the index before (`None`: all of
    /// them, the first index or a new world), so what was fitted against the
    /// old index elsewhere can stay.
    pub(super) changed: Option<std::collections::HashSet<IVec2>>,
}

pub(super) fn bucket(p: Vec2) -> IVec2 {
    IVec2::new((p.x / BUCKET).floor() as i32, (p.y / BUCKET).floor() as i32)
}

impl RoadEdges {
    pub fn new(world: &World) -> RoadEdges {
        let mut lines = Vec::new();
        let mut fits = Vec::new();
        for (sid, seg) in world.roads.segments.iter() {
            // A road keeps the land it is drawn on (its reserve is its real
            // width): lots beside it need no fitting (`fits`). Only a road
            // of an older save, laid out a row of cells wide, is drawn wider
            // than its land. (Trees keep clear of every road.)
            let fit = seg.legacy_reserve;
            let pts: Vec<Vec2> = seg.curve.flatten(0.25).into_iter().map(Vec2::from).collect();
            let outer = road_geom::style(seg.kind).outer();
            lines.push((pts, outer));
            fits.push(fit);
            // Kerb bays: the pavement stands further out along them.
            let bays = citysim_sim::parking::kerb_bays(world, sid);
            for &(a, b) in bays[0].iter().chain(bays[1].iter().filter(|r| !bays[0].contains(r))) {
                let pts: Vec<Vec2> = seg.curve.sub(a, b).flatten(0.25).into_iter().map(Vec2::from).collect();
                lines.push((pts, outer + citysim_sim::balance::KERB_BAY_W_M));
                fits.push(fit);
            }
        }
        for (n, node) in world.roads.nodes.iter() {
            let walk = node
                .segments
                .iter()
                .filter_map(|&s| world.roads.segments.get(s))
                .map(|s| road_geom::style(s.kind).side())
                .fold(0.0, f32::max);
            if let Some(shape) = citysim_sim::junction::junction_shape(world, n, walk) {
                let mut pts: Vec<Vec2> = shape.outline.iter().map(|p| Vec2::from(*p)).collect();
                if let Some(&first) = pts.first() {
                    pts.push(first);
                }
                lines.push((pts, 0.0));
                fits.push(true);
            } else if node.segments.len() == 1 {
                // Dead-end cap: a point with the road's half width.
                if let Some(s) = node.segments.first().and_then(|&s| world.roads.segments.get(s)) {
                    lines.push((vec![Vec2::from(node.pos)], road_geom::style(s.kind).outer()));
                    fits.push(s.legacy_reserve);
                }
            }
        }
        let mut buckets: HashMap<IVec2, Vec<u32>> = HashMap::new();
        for (i, (pts, keep)) in lines.iter().enumerate() {
            let pad = Vec2::splat(keep + ROAD_CLEARANCE);
            let lo = pts.iter().fold(Vec2::splat(f32::MAX), |a, p| a.min(*p)) - pad;
            let hi = pts.iter().fold(Vec2::splat(f32::MIN), |a, p| a.max(*p)) + pad;
            let (b0, b1) = (bucket(lo), bucket(hi));
            for y in b0.y..=b1.y {
                for x in b0.x..=b1.x {
                    buckets.entry(IVec2::new(x, y)).or_default().push(i as u32);
                }
            }
        }
        let line_hash: Vec<u64> = lines
            .iter()
            .zip(&fits)
            .map(|((pts, keep), fit)| {
                let mut h = DefaultHasher::new();
                keep.to_bits().hash(&mut h);
                fit.hash(&mut h);
                for p in pts {
                    p.x.to_bits().hash(&mut h);
                    p.y.to_bits().hash(&mut h);
                }
                h.finish()
            })
            .collect();
        let hashes = buckets
            .iter()
            .map(|(b, ids)| {
                let mut v: Vec<u64> = ids.iter().map(|&i| line_hash[i as usize]).collect();
                v.sort_unstable();
                let mut h = DefaultHasher::new();
                v.hash(&mut h);
                (*b, h.finish())
            })
            .collect();
        RoadEdges {
            key: None,
            lines,
            fits,
            buckets,
            hashes,
            changed: None,
        }
    }

    /// Mark the buckets that differ from `old` (same world).
    pub(super) fn diff(&mut self, old: &RoadEdges) {
        let mut changed = std::collections::HashSet::new();
        for (b, h) in &self.hashes {
            if old.hashes.get(b) != Some(h) {
                changed.insert(*b);
            }
        }
        for b in old.hashes.keys() {
            if !self.hashes.contains_key(b) {
                changed.insert(*b);
            }
        }
        self.changed = Some(changed);
    }

    /// Whether every line that could touch `lo..hi` is as in the index
    /// before (false after a new world or the first index).
    pub fn unchanged_in(&self, lo: Vec2, hi: Vec2) -> bool {
        let Some(changed) = &self.changed else { return false };
        let (b0, b1) = (bucket(lo), bucket(hi));
        (b0.y..=b1.y).all(|y| (b0.x..=b1.x).all(|x| !changed.contains(&IVec2::new(x, y))))
    }

    /// Indices of the lines whose padded bounds touch `lo..hi`.
    pub(super) fn near(&self, lo: Vec2, hi: Vec2) -> Vec<u32> {
        let (b0, b1) = (bucket(lo), bucket(hi));
        let mut out: Vec<u32> = Vec::new();
        for y in b0.y..=b1.y {
            for x in b0.x..=b1.x {
                if let Some(v) = self.buckets.get(&IVec2::new(x, y)) {
                    out.extend(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// How far `p` is outside every drawn road (negative inside one).
    pub fn clearance(&self, p: Vec2) -> f32 {
        let mut best = f32::MAX;
        for i in self.near(p, p) {
            let (pts, keep) = &self.lines[i as usize];
            let d = if pts.len() == 1 {
                p.distance(pts[0])
            } else {
                pts.windows(2)
                    .map(|w| point_seg(p, w[0], w[1]))
                    .fold(f32::MAX, f32::min)
            };
            best = best.min(d - keep);
        }
        best
    }

    /// Every line near the lot, in the lot's frame.
    pub(super) fn local_lines(&self, lot: &Lot) -> Vec<(Vec<Vec2>, f32)> {
        let r = Vec2::splat(lot.half.length() + 0.5);
        self.near(lot.c - r, lot.c + r)
            .into_iter()
            .filter(|&i| self.fits.get(i as usize).copied().unwrap_or(true))
            .map(|i| {
                let (pts, keep) = &self.lines[i as usize];
                (pts.iter().map(|p| lot.local(*p)).collect(), *keep)
            })
            .collect()
    }
}

/// Keep `RoadEdges` in step with the roads.
pub(super) fn update_edges(sim: Res<SimWorld>, mut edges: ResMut<RoadEdges>) {
    let _t = crate::gfx::dev::systimes::time("edges::update_edges");
    let key = sim.key(sim.world.versions.roads);
    if edges.key != Some(key) {
        let mut new = RoadEdges::new(&sim.world);
        // Same world (not a load or a new game): note what changed.
        if edges.key.is_some_and(|(g, _)| g == key.0) {
            new.diff(&edges);
        }
        new.key = Some(key);
        *edges = new;
    }
}

/// Distance from point `p` to segment `a..b`.
pub fn point_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Distance between segment `a..b` and the rectangle `min..max` (0 when
/// they intersect).
pub fn seg_rect(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> f32 {
    // Liang-Barsky clip: does the segment enter the rectangle?
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let mut inside = true;
    for (p, q) in [
        (-d.x, a.x - min.x),
        (d.x, max.x - a.x),
        (-d.y, a.y - min.y),
        (d.y, max.y - a.y),
    ] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                inside = false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    if inside && t0 <= t1 {
        return 0.0;
    }
    let corners = [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)];
    let to_rect = |p: Vec2| p.clamp(min, max).distance(p);
    corners
        .iter()
        .map(|&c| point_seg(c, a, b))
        .chain([to_rect(a), to_rect(b)])
        .fold(f32::MAX, f32::min)
}

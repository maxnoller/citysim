//! The index of drawn road edges (kerbs and pavements) in 64 m buckets, rebuilt per roads version, with the buckets
//! that changed.

use super::*;

/// Bucket size of the spatial index, metres.
pub(super) const BUCKET: f32 = 64.0;

/// Clearance kept between a lot and a road's sidewalk edge, m.
pub const ROAD_CLEARANCE: f32 = 0.3;

/// Which piece of road a line of [`RoadEdges`] belongs to. Ordered as a
/// fresh index lists them: segments in slot order (ids order by slot), each
/// its centre line then its kerb bays, then nodes in slot order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum LineKey {
    Seg(citysim_sim::SegmentId, u16),
    Node(citysim_sim::NodeId),
}

/// Drawn road edges: polylines (sim metres) and the distance that must
/// stay clear of each (half the drawn road width incl. sidewalks, or 0 for
/// a junction's pavement outline). After a road edit only the lines of the
/// segments and nodes the road layout redid are made again
/// (`roads::SharedLayout`), with the hashes of the buckets they touch.
/// Roads keep the land of their drawn width (`RoadKind::reserve`), so lots
/// are fitted clear of junction outlines and of the roads of older saves
/// only, laid out a row of cells wide (`RoadSegment::legacy_reserve`); every
/// line keeps trees away (`clearance`).
#[derive(Resource, Default)]
pub struct RoadEdges {
    /// Roads key it was built for.
    pub key: Option<(u64, u64)>,
    /// Lines by storage slot (`None`: free), with their piece and hash.
    pub(super) lines: Vec<Option<EdgeLine>>,
    free: Vec<u32>,
    /// Storage slots of each piece's lines.
    of: HashMap<LineKey, Vec<u32>>,
    pub(super) buckets: HashMap<IVec2, Vec<u32>>,
    /// Per bucket, a hash of the lines in it.
    pub(super) hashes: HashMap<IVec2, u64>,
    /// Buckets whose lines differ from the index before (`None`: all of
    /// them, the first index or a new world), so what was fitted against the
    /// old index elsewhere can stay.
    pub(super) changed: Option<std::collections::HashSet<IVec2>>,
    /// The road layout update it follows.
    serial: Option<u64>,
}

/// One stored line: its points, width, piece, hash, and whether lots are
/// fitted clear of it.
pub(super) type EdgeLine = (Vec<Vec2>, f32, LineKey, u64, bool);

/// A line as made: points, width, whether lots are fitted clear of it.
type Made = (Vec<Vec2>, f32, bool);

pub(super) fn bucket(p: Vec2) -> IVec2 {
    IVec2::new((p.x / BUCKET).floor() as i32, (p.y / BUCKET).floor() as i32)
}

fn line_buckets(pts: &[Vec2], keep: f32) -> impl Iterator<Item = IVec2> {
    let pad = Vec2::splat(keep + ROAD_CLEARANCE);
    let lo = pts.iter().fold(Vec2::splat(f32::MAX), |a, p| a.min(*p)) - pad;
    let hi = pts.iter().fold(Vec2::splat(f32::MIN), |a, p| a.max(*p)) + pad;
    let (b0, b1) = (bucket(lo), bucket(hi));
    (b0.y..=b1.y).flat_map(move |y| (b0.x..=b1.x).map(move |x| IVec2::new(x, y)))
}

fn line_hash(pts: &[Vec2], keep: f32, fit: bool) -> u64 {
    let mut h = DefaultHasher::new();
    keep.to_bits().hash(&mut h);
    fit.hash(&mut h);
    for p in pts {
        p.x.to_bits().hash(&mut h);
        p.y.to_bits().hash(&mut h);
    }
    h.finish()
}

/// A segment's lines: its centre line with the road's half width, and
/// its kerb bays (the pavement stands further out along them).
fn seg_lines(world: &World, sid: citysim_sim::SegmentId) -> Vec<Made> {
    let Some(seg) = world.roads.segments.get(sid) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let pts: Vec<Vec2> = seg.curve.flatten(0.25).into_iter().map(Vec2::from).collect();
    let outer = road_geom::style(seg.kind).outer();
    // A road keeps the land it is drawn on: lots beside it need no fitting,
    // unless it is a road of an older save laid out a row of cells wide.
    let fit = seg.legacy_reserve;
    lines.push((pts, outer, fit));
    let bays = citysim_sim::parking::kerb_bays(world, sid);
    for &(a, b) in bays[0].iter().chain(bays[1].iter().filter(|r| !bays[0].contains(r))) {
        let pts: Vec<Vec2> = seg.curve.sub(a, b).flatten(0.25).into_iter().map(Vec2::from).collect();
        lines.push((pts, outer + citysim_sim::balance::KERB_BAY_W_M, fit));
    }
    lines
}

/// A node's line: a junction's pavement outline, or a dead end's cap (a
/// point with the road's half width).
fn node_lines(world: &World, n: citysim_sim::NodeId) -> Vec<Made> {
    let Some(node) = world.roads.nodes.get(n) else {
        return Vec::new();
    };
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
        vec![(pts, 0.0, true)]
    } else if node.segments.len() == 1
        && let Some(s) = node.segments.first().and_then(|&s| world.roads.segments.get(s))
    {
        vec![(
            vec![Vec2::from(node.pos)],
            road_geom::style(s.kind).outer(),
            s.legacy_reserve,
        )]
    } else {
        Vec::new()
    }
}

impl RoadEdges {
    /// The index of every road of `world`.
    pub fn new(world: &World) -> RoadEdges {
        let mut e = RoadEdges::default();
        let mut touched = std::collections::HashSet::new();
        for sid in world.roads.segments.keys() {
            e.set(LineKey::Seg(sid, 0), seg_lines(world, sid), &mut touched);
        }
        for n in world.roads.nodes.keys() {
            e.set(LineKey::Node(n), node_lines(world, n), &mut touched);
        }
        for b in touched {
            e.rehash(b);
        }
        e
    }

    /// An index of these lines alone (tests).
    #[cfg(test)]
    pub(super) fn of_lines(lines: Vec<(Vec<Vec2>, f32)>) -> RoadEdges {
        let mut e = RoadEdges::default();
        let mut touched = std::collections::HashSet::new();
        for (k, l) in lines.into_iter().enumerate() {
            let n: citysim_sim::NodeId = slotmap::KeyData::from_ffi((1u64 << 32) | k as u64).into();
            e.set(LineKey::Node(n), vec![(l.0, l.1, true)], &mut touched);
        }
        for b in touched {
            e.rehash(b);
        }
        e
    }

    /// Make the lines of a piece (`LineKey::Seg(s, 0)` for all of segment
    /// `s`'s) these; note the buckets they leave or enter.
    fn set(&mut self, key: LineKey, lines: Vec<Made>, touched: &mut std::collections::HashSet<IVec2>) {
        for i in self.of.remove(&key).unwrap_or_default() {
            if let Some((pts, keep, _, _, _)) = self.lines[i as usize].take() {
                for b in line_buckets(&pts, keep) {
                    if let Some(v) = self.buckets.get_mut(&b) {
                        v.retain(|&k| k != i);
                        if v.is_empty() {
                            self.buckets.remove(&b);
                        }
                    }
                    touched.insert(b);
                }
            }
            self.free.push(i);
        }
        if lines.is_empty() {
            return;
        }
        let mut ids = Vec::with_capacity(lines.len());
        for (k, (pts, keep, fit)) in lines.into_iter().enumerate() {
            let lk = match key {
                LineKey::Seg(s, _) => LineKey::Seg(s, k as u16),
                n => n,
            };
            let h = line_hash(&pts, keep, fit);
            let i = match self.free.pop() {
                Some(i) => i,
                None => {
                    self.lines.push(None);
                    (self.lines.len() - 1) as u32
                }
            };
            for b in line_buckets(&pts, keep) {
                self.buckets.entry(b).or_default().push(i);
                touched.insert(b);
            }
            self.lines[i as usize] = Some((pts, keep, lk, h, fit));
            ids.push(i);
        }
        self.of.insert(key, ids);
    }

    /// A bucket's hash: of the multiset of its lines' hashes.
    fn rehash(&mut self, b: IVec2) {
        match self.buckets.get(&b) {
            Some(ids) => {
                let mut v: Vec<u64> = ids
                    .iter()
                    .filter_map(|&i| self.lines[i as usize].as_ref().map(|l| l.3))
                    .collect();
                v.sort_unstable();
                let mut h = DefaultHasher::new();
                v.hash(&mut h);
                self.hashes.insert(b, h.finish());
            }
            None => {
                self.hashes.remove(&b);
            }
        }
    }

    /// Bring the index up to date after a road layout update: the lines of
    /// the segments and nodes it redid; `changed` holds the buckets whose
    /// hash moved.
    pub(super) fn follow(&mut self, world: &World, change: &road_geom::LayoutChange) {
        let mut touched = std::collections::HashSet::new();
        for &s in &change.segs {
            self.set(LineKey::Seg(s, 0), seg_lines(world, s), &mut touched);
        }
        for &n in &change.nodes {
            self.set(LineKey::Node(n), node_lines(world, n), &mut touched);
        }
        let mut changed = std::collections::HashSet::new();
        for b in touched {
            let old = self.hashes.get(&b).copied();
            self.rehash(b);
            if self.hashes.get(&b).copied() != old {
                changed.insert(b);
            }
        }
        self.changed = Some(changed);
    }

    /// Mark the buckets that differ from `old` (same world).
    #[cfg(test)]
    pub(super) fn diff(&mut self, old: &RoadEdges) {
        self.diff_from(old);
    }

    fn diff_from(&mut self, old: &RoadEdges) {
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

    /// Storage slots of the lines whose padded bounds touch `lo..hi`, in
    /// the order a fresh index lists them.
    pub(super) fn near(&self, lo: Vec2, hi: Vec2) -> Vec<u32> {
        let (b0, b1) = (bucket(lo), bucket(hi));
        let mut out: Vec<(LineKey, u32)> = Vec::new();
        for y in b0.y..=b1.y {
            for x in b0.x..=b1.x {
                if let Some(v) = self.buckets.get(&IVec2::new(x, y)) {
                    out.extend(v.iter().filter_map(|&i| Some((self.lines[i as usize].as_ref()?.2, i))));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out.into_iter().map(|(_, i)| i).collect()
    }

    fn line(&self, i: u32) -> (&[Vec2], f32) {
        self.lines[i as usize]
            .as_ref()
            .map_or((&[][..], 0.0), |l| (l.0.as_slice(), l.1))
    }

    /// How far `p` is outside every drawn road (negative inside one).
    pub fn clearance(&self, p: Vec2) -> f32 {
        let mut best = f32::MAX;
        for i in self.near(p, p) {
            let (pts, keep) = self.line(i);
            if pts.is_empty() {
                continue;
            }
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
            .filter(|&i| self.lines[i as usize].as_ref().is_none_or(|l| l.4))
            .map(|i| {
                let (pts, keep) = self.line(i);
                (pts.iter().map(|p| lot.local(*p)).collect(), keep)
            })
            .collect()
    }
}

/// Keep `RoadEdges` in step with the roads: the pieces the road layout
/// redid (everything for a new world or a missed update).
pub(super) fn update_edges(
    sim: Res<SimWorld>,
    mut edges: ResMut<RoadEdges>,
    layout: Option<Res<crate::gfx::roads::SharedLayout>>,
) {
    let _t = crate::gfx::dev::systimes::time("edges::update_edges");
    let key = sim.key(sim.world.versions.roads);
    if edges.key == Some(key) {
        return;
    }
    let same_world = edges.key.is_some_and(|(g, _)| g == key.0);
    let layout = layout.filter(|l| l.key == Some(key));
    match layout
        .as_ref()
        .and_then(|l| l.change_since(edges.serial))
        .filter(|_| same_world)
    {
        Some(ch) => edges.follow(&sim.world, ch),
        None => {
            // A new world (or no road layout to follow): from nothing,
            // noting what changed when it is the same world.
            let mut new = RoadEdges::new(&sim.world);
            if same_world {
                new.diff_from(&edges);
            }
            *edges = new;
        }
    }
    edges.key = Some(key);
    edges.serial = layout.map(|l| l.serial);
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

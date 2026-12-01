//! The walking network: pavements along every road side, zebra crossings at junctions, mid-block and round rings,
//! doors; built from the roads (not saved) and searched for routes.

use super::*;

/// A zebra crossing's stable name: the segment it crosses and where (0: at
/// the `a` end, 1: at the `b` end, `2 + k`: the `k`-th mid-block one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CrossingKey {
    pub segment: SegmentId,
    pub at: u8,
}

/// A zebra crossing.
#[derive(Debug, Clone, PartialEq)]
pub struct Crossing {
    pub key: CrossingKey,
    /// The junction it belongs to (`None` mid-block).
    pub node: Option<NodeId>,
    /// Its arm at that junction (index into the node's segments).
    pub arm: Option<u8>,
    /// Centre-line point of the crossing, metres from the segment's `a`.
    pub from_a: f32,
    pub center: [f32; 2],
    /// Road direction (`a -> b`) at the crossing.
    pub dir: [f32; 2],
    pub kind: RoadKind,
    /// Carriageway half-width.
    pub half_width: f32,
    /// Pavement points it joins: left of `a -> b` (side 0), right (side 1).
    pub ends: [[f32; 2]; 2],
    /// Network points of `ends`.
    pub points: [u32; 2],
    /// A roundabout's arm zebra (one car length out from its give-way
    /// line; cars treat it as a mid-block zebra, people also watch the cars
    /// leaving the ring for it).
    pub ring: Option<NodeId>,
}

impl Crossing {
    /// Lateral position across the road of point `p`, metres to the right of
    /// `a -> b` (side 1 positive).
    pub fn lateral(&self, p: [f32; 2]) -> f32 {
        geom::dot(geom::sub(p, self.center), crate::junction::right_of(self.dir))
    }

    /// The zebra's outline (four corners), for renderers.
    pub fn outline(&self) -> [[f32; 2]; 4] {
        let r = crate::junction::right_of(self.dir);
        let (h, w) = (self.half_width, balance::ZEBRA_WIDTH_M * 0.5);
        let c = |a: f32, b: f32| {
            [
                self.center[0] + self.dir[0] * a + r[0] * b,
                self.center[1] + self.dir[1] * a + r[1] * b,
            ]
        };
        [c(-w, -h), c(w, -h), c(w, h), c(-w, h)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    /// Along a road side.
    Pavement,
    /// Round a kerb corner (or a dead end).
    Corner,
    /// Across the road (index into `crossings`).
    Crossing(u32),
    /// Across a square, onto it from a pavement, or across a pedestrian
    /// street onto it (`walk::squares`).
    Square,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub a: u32,
    pub b: u32,
    pub len: f32,
    pub kind: EdgeKind,
    /// Polyline from point `a` to point `b`.
    pub pts: Vec<[f32; 2]>,
}

/// The walking network (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct WalkNet {
    pub roads_version: u64,
    /// The cells of squares it was made for (`walk::squares`).
    pub squares: std::sync::Arc<Vec<crate::zoning::CellRef>>,
    pub points: Vec<[f32; 2]>,
    pub edges: Vec<Edge>,
    pub crossings: Vec<Crossing>,
    pub(super) adj_start: Vec<u32>,
    pub(super) adj: Vec<u32>,
    pub(super) by_key: BTreeMap<CrossingKey, u32>,
    /// Crossings per segment slot (ends and mid-block).
    pub(super) seg_cross: Vec<Vec<u32>>,
    /// Mid-block crossings per segment slot: (metres from `a`, crossing).
    pub(super) seg_mid: Vec<Vec<(f32, u32)>>,
    /// Junction crossings per node slot: (arm, crossing).
    pub(super) node_cross: Vec<Vec<(u8, u32)>>,
    /// Pavement edges per bucket.
    pub(super) grid: Vec<Vec<u32>>,
    /// Bounding box of each edge's polyline `[min x, min y, max x, max y]`
    /// (`snap` skips edges that cannot be nearer than the best so far).
    pub(super) bounds: Vec<[f32; 4]>,
    // Search scratch.
    pub(super) stamp: Vec<u32>,
    pub(super) cur: u32,
    pub(super) dist: Vec<f32>,
    pub(super) via: Vec<u32>,
}

impl WalkNet {
    pub fn crossing(&self, k: CrossingKey) -> Option<(u32, &Crossing)> {
        let i = *self.by_key.get(&k)?;
        Some((i, &self.crossings[i as usize]))
    }

    /// Crossings on segment `s` (at its ends and along it).
    pub fn on_segment(&self, s: SegmentId) -> &[u32] {
        self.seg_cross.get(key_index(s)).map_or(&[], |v| v.as_slice())
    }

    /// The crossing across arm `arm` of junction `n`.
    pub fn at_arm(&self, n: NodeId, arm: u8) -> Option<u32> {
        self.node_cross
            .get(key_index(n))?
            .iter()
            .find(|(a, _)| *a == arm)
            .map(|x| x.1)
    }

    pub(super) fn add_point(&mut self, p: [f32; 2]) -> u32 {
        self.points.push(p);
        (self.points.len() - 1) as u32
    }

    pub(super) fn add_edge(&mut self, a: u32, b: u32, kind: EdgeKind, pts: Vec<[f32; 2]>) {
        let len = poly_len(&pts);
        let mut bb = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for q in &pts {
            bb = [bb[0].min(q[0]), bb[1].min(q[1]), bb[2].max(q[0]), bb[3].max(q[1])];
        }
        self.bounds.push(bb);
        self.edges.push(Edge { a, b, len, kind, pts });
    }

    /// Nearest point on a pavement within `max` metres of `p`: (edge,
    /// metres along it, point).
    pub fn snap(&self, p: [f32; 2], max: f32) -> Option<(u32, f32, [f32; 2])> {
        let r = (max / BUCKET_M).ceil() as i32;
        let (bx, by) = bucket(p);
        let mut best: Option<(f32, u32, f32, [f32; 2])> = None;
        for y in (by - r).max(0)..=(by + r).min(BUCKETS - 1) {
            for x in (bx - r).max(0)..=(bx + r).min(BUCKETS - 1) {
                for &e in &self.grid[(y * BUCKETS + x) as usize] {
                    // A lower bound from the edge's box (less a margin for
                    // rounding): an edge that cannot reach `max`, or come
                    // as near as the best so far, cannot win.
                    let bb = self.bounds[e as usize];
                    let dx = (bb[0] - p[0]).max(p[0] - bb[2]).max(0.0);
                    let dy = (bb[1] - p[1]).max(p[1] - bb[3]).max(0.0);
                    let lb = (dx * dx + dy * dy).sqrt() - 0.01;
                    if lb > max || best.is_some_and(|b| lb > b.0) {
                        continue;
                    }
                    let (d, along, q) = poly_nearest(&self.edges[e as usize].pts, p);
                    if d <= max && best.is_none_or(|b| (d, e) < (b.0, b.1)) {
                        best = Some((d, e, along, q));
                    }
                }
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }

    /// A walk from `from` to `to` (points near pavements), at most `limit`
    /// metres long.
    pub fn route(&mut self, from: [f32; 2], to: [f32; 2], limit: f32) -> Option<Route> {
        let snap_m = 45.0;
        let (se, sa, sp) = self.snap(from, snap_m)?;
        let (te, ta, tp) = self.snap(to, snap_m)?;
        let lead = geom::dist(from, sp) + geom::dist(to, tp);
        let mut out = Route::default();
        out.push(from, None);
        out.push(sp, None);
        if se == te {
            let e = &self.edges[se as usize];
            if (ta - sa).abs() + lead <= limit {
                for q in poly_slice(&e.pts, sa, ta) {
                    out.push(q, None);
                }
                out.push(to, None);
                return Some(out.finish());
            }
        }
        // A* from both ends of the start edge to either end of the goal edge.
        let n = self.points.len();
        if self.stamp.len() < n {
            self.stamp.resize(n, 0);
            self.dist.resize(n, f32::INFINITY);
            self.via.resize(n, u32::MAX);
        }
        self.cur = self.cur.wrapping_add(1);
        if self.cur == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.cur = 1;
        }
        let cur = self.cur;
        let (s_edge, t_edge) = (&self.edges[se as usize], &self.edges[te as usize]);
        let starts = [(s_edge.a, sa), (s_edge.b, s_edge.len - sa)];
        let goals = [(t_edge.a, ta), (t_edge.b, t_edge.len - ta)];
        let h = |p: [f32; 2]| geom::dist(p, tp);
        let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u32, u32)>> = Default::default();
        for (p, c) in starts {
            let i = p as usize;
            if self.stamp[i] != cur || c < self.dist[i] {
                self.stamp[i] = cur;
                self.dist[i] = c;
                self.via[i] = u32::MAX;
                heap.push(std::cmp::Reverse((ord(c + h(self.points[i])), p)));
            }
        }
        let mut best: Option<(f32, u32)> = None;
        let mut expanded = 0u32;
        while let Some(std::cmp::Reverse((f, u))) = heap.pop() {
            let ui = u as usize;
            let g = self.dist[ui];
            if from_ord(f) > g + h(self.points[ui]) + 1e-3 {
                continue;
            }
            if best.is_some_and(|b| from_ord(f) >= b.0) || from_ord(f) + lead > limit {
                break;
            }
            expanded += 1;
            if expanded > 20_000 {
                break;
            }
            for (p, rest) in goals {
                if p == u && best.is_none_or(|b| g + rest < b.0) {
                    best = Some((g + rest, u));
                }
            }
            for k in self.adj_start[ui]..self.adj_start[ui + 1] {
                let ei = self.adj[k as usize];
                let e = &self.edges[ei as usize];
                let v = if e.a == u { e.b } else { e.a };
                let cost = e.len
                    + match e.kind {
                        EdgeKind::Crossing(_) => balance::WALK_CROSSING_COST_M,
                        _ => 0.0,
                    };
                let ng = g + cost;
                let vi = v as usize;
                if self.stamp[vi] != cur || ng < self.dist[vi] {
                    self.stamp[vi] = cur;
                    self.dist[vi] = ng;
                    self.via[vi] = ei;
                    heap.push(std::cmp::Reverse((ord(ng + h(self.points[vi])), v)));
                }
            }
        }
        let (total, end) = best?;
        if total + lead > limit {
            return None;
        }
        // Edges from the start to `end`, then on along the goal edge.
        let mut chain = Vec::new();
        let mut at = end;
        while self.via[at as usize] != u32::MAX {
            let ei = self.via[at as usize];
            chain.push(ei);
            let e = &self.edges[ei as usize];
            at = if e.a == at { e.b } else { e.a };
        }
        chain.reverse();
        // Along the start edge to the point the chain leaves from.
        let s_edge = &self.edges[se as usize];
        let first = at;
        let to_d = if first == s_edge.a { 0.0 } else { s_edge.len };
        for q in poly_slice(&s_edge.pts, sa, to_d) {
            out.push(q, None);
        }
        let mut at = first;
        for ei in chain {
            let e = &self.edges[ei as usize];
            let fwd = e.a == at;
            let mark = match e.kind {
                EdgeKind::Crossing(c) => Some(self.crossings[c as usize].key),
                _ => None,
            };
            let pts: Vec<[f32; 2]> = if fwd {
                e.pts.clone()
            } else {
                e.pts.iter().rev().copied().collect()
            };
            // The crossing leg starts at the kerb point.
            out.push(pts[0], None);
            for (i, &q) in pts.iter().enumerate().skip(1) {
                out.push(q, if i == 1 { mark } else { None });
            }
            at = if fwd { e.b } else { e.a };
        }
        let t_edge = &self.edges[te as usize];
        let from_d = if at == t_edge.a { 0.0 } else { t_edge.len };
        for q in poly_slice(&t_edge.pts, from_d, ta) {
            out.push(q, None);
        }
        out.push(to, None);
        Some(out.finish())
    }
}

/// Always equal: derived data.
impl PartialEq for WalkNet {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// A walk: points from door to door and the crossings on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub pts: Vec<[f32; 2]>,
    /// `(i, crossing)`: the leg from `pts[i]` to `pts[i + 1]` crosses it.
    pub marks: Vec<(u16, CrossingKey)>,
    /// Metres.
    pub len: f32,
}

impl Route {
    /// Add a point; `mark`: the leg ending at it is a crossing.
    pub(super) fn push(&mut self, p: [f32; 2], mark: Option<CrossingKey>) {
        if let Some(&last) = self.pts.last()
            && geom::dist(last, p) < 0.02
        {
            if let Some(k) = mark {
                // A zero-length leg cannot be a crossing: drop the mark.
                let _ = k;
            }
            return;
        }
        if let Some(k) = mark {
            self.marks.push(((self.pts.len() - 1) as u16, k));
        }
        self.pts.push(p);
    }

    /// The same walk starting at door `from` and ending at door `to` (each
    /// joined straight to the route's end on the lot's front edge).
    pub(crate) fn between_doors(self, from: Option<[f32; 2]>, to: Option<[f32; 2]>) -> Route {
        let mut out = Route::default();
        if let Some(d) = from {
            out.push(d, None);
        }
        for (i, &p) in self.pts.iter().enumerate() {
            let mark = (i > 0)
                .then(|| self.marks.iter().find(|m| m.0 as usize + 1 == i).map(|m| m.1))
                .flatten();
            out.push(p, mark);
        }
        if let Some(d) = to {
            out.push(d, None);
        }
        out.finish()
    }

    pub(super) fn finish(mut self) -> Route {
        self.len = poly_len(&self.pts);
        self
    }
}

pub(super) fn bucket(p: [f32; 2]) -> (i32, i32) {
    (
        ((p[0] / BUCKET_M) as i32).clamp(0, BUCKETS - 1),
        ((p[1] / BUCKET_M) as i32).clamp(0, BUCKETS - 1),
    )
}

/// Pavement width beside a road of this kind (0: none).
pub fn pavement_m(kind: RoadKind) -> f32 {
    match kind {
        RoadKind::Street => balance::STREET_PAVEMENT_M,
        RoadKind::Avenue => balance::AVENUE_PAVEMENT_M,
        RoadKind::Highway => 0.0,
        RoadKind::Narrow => balance::NARROW_PAVEMENT_M,
        RoadKind::Pedestrian => balance::PEDESTRIAN_PAVEMENT_M,
        RoadKind::Ramp => 0.0,
    }
}

/// Distance from the node of the line people cross an arm on (the middle
/// of the zebra), for an arm with stop line `setback`.
pub fn zebra_line(setback: f32) -> f32 {
    (setback - balance::ZEBRA_INSET_M - balance::ZEBRA_WIDTH_M * 0.5).max(0.0)
}

/// The line people cross arm `s` of node `n` on, metres from the node: a
/// junction's zebra just inside its stop line, a roundabout's one car length
/// out from its give-way line (`RING_ZEBRA_M`), else the stop line.
pub fn zebra_line_at(world: &World, n: NodeId, s: SegmentId) -> f32 {
    let sb = crate::junction::setback(world, n, s);
    if crate::roundabout::roundabout(world, n).is_some() {
        return sb + balance::RING_ZEBRA_M;
    }
    let deg = world.roads.nodes.get(n).map_or(0, |x| x.segments.len());
    if deg >= 3 { zebra_line(sb) } else { sb }
}

/// Where people step out of a building: its model's first door (see
/// [`doors`], [`door_for`]).
pub fn door(b: &crate::Building) -> [f32; 2] {
    doors(b)[0]
}

/// An arm of a node while building the network: (angle, segment, direction
/// away from the node, its pavements' end points `[left, right]` looking
/// away from the node).
pub(super) type ArmEnds = (f32, SegmentId, [f32; 2], Option<[u32; 2]>);

/// Where the mid-block zebras of segment `s` are, metres from its `a`
/// (empty for the highway and stretches shorter than `MIDBLOCK_MIN_M`
/// between the stop lines): renderers draw them here.
pub fn midblock_positions(world: &World, s: SegmentId) -> Vec<f32> {
    let Some(seg) = world.roads.segments.get(s) else {
        return Vec::new();
    };
    if pavement_m(seg.kind) <= 0.0 {
        return Vec::new();
    }
    let (sa, sb) = (
        crate::junction::setback(world, seg.a, s),
        crate::junction::setback(world, seg.b, s),
    );
    let stretch = seg.length - sa - sb;
    if stretch < balance::MIDBLOCK_MIN_M {
        return Vec::new();
    }
    let n = ((stretch / balance::MIDBLOCK_SPACING_M) as usize).max(1);
    (0..n).map(|k| sa + stretch * (k + 1) as f32 / (n + 1) as f32).collect()
}

/// Build the network for the current roads.
pub fn build(world: &World, squares: &[crate::zoning::CellRef]) -> WalkNet {
    let roads = &world.roads;
    let mut net = WalkNet {
        roads_version: world.versions.roads,
        ..Default::default()
    };
    let nseg = roads.segments.slot_count();
    net.seg_cross = vec![Vec::new(); nseg];
    net.node_cross = vec![Vec::new(); roads.nodes.slot_count()];
    // Pavement end points per segment slot: [at a, at b][side].
    let mut ends: Vec<Option<[[u32; 2]; 2]>> = vec![None; nseg];
    let end_d = |n: NodeId, s: SegmentId| -> f32 { zebra_line_at(world, n, s) };
    for (s, seg) in roads.segments.iter() {
        let wk = pavement_m(seg.kind);
        if wk <= 0.0 {
            continue;
        }
        let len = seg.length;
        let h = seg.kind.half_width_m();
        let off = h + wk * 0.5;
        let da = end_d(seg.a, s).min(len * 0.45);
        let db = len - end_d(seg.b, s).min(len * 0.45);
        // Mid-block crossings between the stop lines.
        let mut stations = vec![da];
        stations.extend(midblock_positions(world, s));
        stations.push(db.max(da));
        // Along kerb bays the pavement steps out round the parked cars
        // (`parking::bay_out`).
        let bays = crate::parking::kerb_bays(world, s);
        let flat: [Vec<(f32, [f32; 2])>; 2] = std::array::from_fn(|side| {
            let sign = if side == 1 { 1.0 } else { -1.0 };
            let base = seg.curve.flatten_offset(sign * off, 0.08);
            if bays[side].is_empty() {
                return base;
            }
            let r = balance::KERB_RAMP_M;
            let mut ds: Vec<f32> = base.iter().map(|x| x.0).collect();
            for &(a, b) in &bays[side] {
                ds.extend([a, a + r, b - r, b]);
                // Curved roads: enough points along the run.
                let mut d = a + r;
                while d < b - r {
                    ds.push(d);
                    d += 4.0;
                }
            }
            ds.sort_by(|x, y| x.total_cmp(y));
            ds.dedup_by(|x, y| (*x - *y).abs() < 0.01);
            ds.into_iter()
                .map(|d| {
                    (
                        d,
                        seg.pose(d, sign * (off + crate::parking::bay_out(&bays[side], d))).pos,
                    )
                })
                .collect()
        });
        let mut ids = [Vec::new(), Vec::new()];
        for side in 0..2 {
            let o = if side == 1 { off } else { -off };
            for &d in &stations {
                let p = seg.pose(d, o).pos;
                let id = net.add_point(p);
                ids[side].push(id);
            }
            for k in 0..stations.len() - 1 {
                let (d0, d1) = (stations[k], stations[k + 1]);
                let mut pts = vec![net.points[ids[side][k] as usize]];
                pts.extend(
                    flat[side]
                        .iter()
                        .filter(|(d, _)| *d > d0 + 0.05 && *d < d1 - 0.05)
                        .map(|x| x.1),
                );
                pts.push(net.points[ids[side][k + 1] as usize]);
                net.add_edge(ids[side][k], ids[side][k + 1], EdgeKind::Pavement, pts);
            }
        }
        for k in 1..stations.len() - 1 {
            let d = stations[k];
            let pose = seg.pose(d, 0.0);
            let key = CrossingKey {
                segment: s,
                at: (k + 1) as u8,
            };
            let ci = net.crossings.len() as u32;
            let (p0, p1) = (ids[0][k], ids[1][k]);
            net.crossings.push(Crossing {
                key,
                node: None,
                arm: None,
                from_a: d,
                center: pose.pos,
                dir: pose.dir,
                kind: seg.kind,
                half_width: h,
                ends: [net.points[p0 as usize], net.points[p1 as usize]],
                points: [p0, p1],
                ring: None,
            });
            net.add_edge(
                p0,
                p1,
                EdgeKind::Crossing(ci),
                vec![net.points[p0 as usize], net.points[p1 as usize]],
            );
            net.seg_cross[key_index(s)].push(ci);
        }
        let last = stations.len() - 1;
        ends[key_index(s)] = Some([[ids[0][0], ids[1][0]], [ids[0][last], ids[1][last]]]);
    }
    // Corners, dead ends and junction crossings.
    for (n, node) in roads.nodes.iter() {
        let deg = node.segments.len();
        // (angle, segment, dir away, [left point, right point] or none)
        let mut arms: Vec<ArmEnds> = node
            .segments
            .iter()
            .filter_map(|&s| {
                let seg = roads.segments.get(s)?;
                let dir = seg.dir_from(n);
                let pts = ends[key_index(s)].map(|e| {
                    let at_a = seg.a == n;
                    let [l, r] = if at_a { e[0] } else { e[1] };
                    // Looking away from the node: at `a` that is `a -> b`
                    // (side 1 on the right), at `b` the other way.
                    if at_a { [l, r] } else { [r, l] }
                });
                Some((libm::atan2f(dir[1], dir[0]), s, dir, pts))
            })
            .collect();
        arms.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        if deg == 1 {
            if let Some((_, s, dir, Some([l, r]))) = arms.first().copied() {
                let seg = &roads.segments[s];
                let off = seg.kind.half_width_m() + pavement_m(seg.kind) * 0.5;
                let c = node.pos;
                let right = crate::junction::right_of(dir);
                let mut pts = vec![net.points[r as usize]];
                for k in 1..6 {
                    let a = k as f32 / 6.0 * std::f32::consts::PI;
                    let (cs, sn) = (libm::cosf(a), libm::sinf(a));
                    pts.push([
                        c[0] + right[0] * off * cs - dir[0] * off * sn,
                        c[1] + right[1] * off * cs - dir[1] * off * sn,
                    ]);
                }
                pts.push(net.points[l as usize]);
                net.add_edge(r, l, EdgeKind::Corner, pts);
            }
            continue;
        }
        if let Some(ring) = world
            .traffic
            .junction_states
            .get(n)
            .and_then(|j| j.ring_geom.0.as_deref())
        {
            ring_walks(world, &mut net, n, ring, &arms);
            continue;
        }
        let k = arms.len();
        for i in 0..k {
            let (a, b) = (arms[i], arms[(i + 1) % k]);
            if k == 2 && i == 1 && a.1 == b.1 {
                continue;
            }
            let (Some(pa), Some(pb)) = (a.3, b.3) else { continue };
            let (p, q) = (net.points[pa[1] as usize], net.points[pb[0] as usize]);
            let mut pts = vec![p];
            if let Some(c) = corner_ctrl(p, a.2, q, b.2, node.pos) {
                for t in [0.25f32, 0.5, 0.75] {
                    let u = 1.0 - t;
                    pts.push([
                        u * u * p[0] + 2.0 * u * t * c[0] + t * t * q[0],
                        u * u * p[1] + 2.0 * u * t * c[1] + t * t * q[1],
                    ]);
                }
            }
            pts.push(q);
            net.add_edge(pa[1], pb[0], EdgeKind::Corner, pts);
        }
        if deg < 3 {
            continue;
        }
        // Zebras where they fit (as renderers draw them): not across the
        // highway, a stop line far enough out, not overlapping another.
        let Some(j) = world.traffic.junction_states.get(n) else {
            continue;
        };
        let zone = |s: SegmentId| -> Option<[[f32; 2]; 4]> {
            let seg = roads.segments.get(s)?;
            let arm = j.arm_of(s)?;
            let sb = j.arms[arm].setback;
            if seg.kind == RoadKind::Highway || sb < balance::ZEBRA_WIDTH_M + 1.0 {
                return None;
            }
            let fwd = seg.a == n;
            let h = seg.kind.half_width_m();
            let c = |d: f32, o: f32| seg.pose_dir(fwd, d, o).pos;
            let (d0, d1) = (
                sb - balance::ZEBRA_INSET_M,
                sb - balance::ZEBRA_INSET_M - balance::ZEBRA_WIDTH_M,
            );
            Some([c(d0, -h), c(d1, -h), c(d1, h), c(d0, h)])
        };
        let zones: Vec<Option<[[f32; 2]; 4]>> = arms.iter().map(|a| zone(a.1)).collect();
        for (i, arm) in arms.iter().enumerate() {
            let Some(zi) = zones[i] else { continue };
            let Some(pts) = arm.3 else { continue };
            if zones
                .iter()
                .enumerate()
                .any(|(o, z)| o != i && z.is_some_and(|z| quads_overlap(&zi, &z)))
            {
                continue;
            }
            let s = arm.1;
            let seg = &roads.segments[s];
            let Some(arm_ix) = j.arm_of(s) else { continue };
            let sb = j.arms[arm_ix].setback;
            let at_a = seg.a == n;
            let d = zebra_line(sb);
            let from_a = if at_a { d } else { seg.length - d };
            let pose = seg.pose(from_a, 0.0);
            // `pts` are [left, right] looking away from the node; the
            // crossing's ends are by side of `a -> b`.
            let (p0, p1) = if at_a { (pts[0], pts[1]) } else { (pts[1], pts[0]) };
            let key = CrossingKey {
                segment: s,
                at: if at_a { 0 } else { 1 },
            };
            let ci = net.crossings.len() as u32;
            net.crossings.push(Crossing {
                key,
                node: Some(n),
                arm: Some(arm_ix as u8),
                from_a,
                center: pose.pos,
                dir: pose.dir,
                kind: seg.kind,
                half_width: seg.kind.half_width_m(),
                ends: [net.points[p0 as usize], net.points[p1 as usize]],
                points: [p0, p1],
                ring: None,
            });
            net.add_edge(
                p0,
                p1,
                EdgeKind::Crossing(ci),
                vec![net.points[p0 as usize], net.points[p1 as usize]],
            );
            net.seg_cross[key_index(s)].push(ci);
            net.node_cross[key_index(n)].push((arm_ix as u8, ci));
        }
    }
    net.seg_mid = vec![Vec::new(); nseg];
    for (i, c) in net.crossings.iter().enumerate() {
        net.by_key.insert(c.key, i as u32);
        if c.node.is_none() {
            net.seg_mid[key_index(c.key.segment)].push((c.from_a, i as u32));
        }
    }
    // The pavement buckets (squares find their pavements by them), the
    // paths across squares, then the adjacency (CSR) and the buckets again
    // where pavements were split.
    index_pavements(&mut net);
    if !squares.is_empty() && super::squares::square_walks(world, &mut net, squares) {
        index_pavements(&mut net);
    }
    let np = net.points.len();
    let mut count = vec![0u32; np + 1];
    for e in &net.edges {
        count[e.a as usize] += 1;
        count[e.b as usize] += 1;
    }
    let mut start = vec![0u32; np + 1];
    for i in 0..np {
        start[i + 1] = start[i] + count[i];
    }
    let mut fill = start.clone();
    let mut adj = vec![0u32; start[np] as usize];
    for (ei, e) in net.edges.iter().enumerate() {
        for p in [e.a, e.b] {
            adj[fill[p as usize] as usize] = ei as u32;
            fill[p as usize] += 1;
        }
    }
    net.adj_start = start;
    net.adj = adj;
    net
}

/// The pavement edges by bucket (`WalkNet::snap`).
fn index_pavements(net: &mut WalkNet) {
    net.grid = vec![Vec::new(); (BUCKETS * BUCKETS) as usize];
    for (ei, e) in net.edges.iter().enumerate() {
        if e.kind != EdgeKind::Pavement {
            continue;
        }
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for &p in &e.pts {
            let b = bucket(p);
            lo = (lo.0.min(b.0), lo.1.min(b.1));
            hi = (hi.0.max(b.0), hi.1.max(b.1));
        }
        for y in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                net.grid[(y * BUCKETS + x) as usize].push(ei as u32);
            }
        }
    }
}

/// A roundabout's walks: the pavement round the outside of the ring (from
/// each arm's right-hand pavement in to the ring, round it, out along the
/// next arm's left-hand one) and a zebra across each arm one car length
/// out from its give-way line.
pub(super) fn ring_walks(
    world: &World,
    net: &mut WalkNet,
    n: NodeId,
    ring: &crate::roundabout::Ring,
    arms: &[ArmEnds],
) {
    let roads = &world.roads;
    let c = ring.center;
    let rp = ring.dims.pavement_r();
    let k = arms.len();
    // Where an arm's pavement on `side` (+1 right, -1 left, looking away
    // from the node) meets the ring's pavement.
    let inner = |s: SegmentId, dir: [f32; 2], side: f32| -> [f32; 2] {
        let seg = &roads.segments[s];
        let off = seg.kind.half_width_m() + pavement_m(seg.kind) * 0.5;
        let sb = crate::junction::setback(world, n, s);
        let p = seg.pose_dir(seg.a == n, sb, 0.0).pos;
        let r = crate::junction::right_of(dir);
        [p[0] + r[0] * off * side, p[1] + r[1] * off * side]
    };
    let ang = |p: [f32; 2]| libm::atan2f(p[1] - c[1], p[0] - c[0]);
    for i in 0..k {
        let (a, b) = (arms[i], arms[(i + 1) % k]);
        let (Some(pa), Some(pb)) = (a.3, b.3) else { continue };
        let (p, q) = (net.points[pa[1] as usize], net.points[pb[0] as usize]);
        let (ia, ib) = (inner(a.1, a.2, 1.0), inner(b.1, b.2, -1.0));
        let a0 = ang(ia);
        let mut a1 = ang(ib);
        while a1 <= a0 {
            a1 += std::f32::consts::TAU;
        }
        let steps = (((a1 - a0) * rp) / 2.0).ceil().max(1.0) as usize;
        let mut pts = vec![p, ia];
        for t in 0..=steps {
            let x = a0 + (a1 - a0) * t as f32 / steps as f32;
            pts.push([c[0] + rp * libm::cosf(x), c[1] + rp * libm::sinf(x)]);
        }
        pts.push(ib);
        pts.push(q);
        net.add_edge(pa[1], pb[0], EdgeKind::Corner, pts);
    }
    for arm in arms {
        let Some(pts) = arm.3 else { continue };
        let s = arm.1;
        let seg = &roads.segments[s];
        if seg.kind == RoadKind::Highway {
            continue;
        }
        let at_a = seg.a == n;
        let d = zebra_line_at(world, n, s);
        let from_a = if at_a { d } else { seg.length - d };
        let pose = seg.pose(from_a, 0.0);
        let (p0, p1) = if at_a { (pts[0], pts[1]) } else { (pts[1], pts[0]) };
        let key = CrossingKey {
            segment: s,
            at: if at_a { 0 } else { 1 },
        };
        let ci = net.crossings.len() as u32;
        net.crossings.push(Crossing {
            key,
            node: None,
            arm: None,
            from_a,
            center: pose.pos,
            dir: pose.dir,
            kind: seg.kind,
            half_width: seg.kind.half_width_m(),
            ends: [net.points[p0 as usize], net.points[p1 as usize]],
            points: [p0, p1],
            ring: Some(n),
        });
        net.add_edge(
            p0,
            p1,
            EdgeKind::Crossing(ci),
            vec![net.points[p0 as usize], net.points[p1 as usize]],
        );
        net.seg_cross[key_index(s)].push(ci);
    }
}

/// Control point of a kerb corner from `p` (arm direction `da`, away from
/// the node) to `q` (`db`): where the two pavement lines meet, if that is
/// near the node.
pub(super) fn corner_ctrl(p: [f32; 2], da: [f32; 2], q: [f32; 2], db: [f32; 2], node: [f32; 2]) -> Option<[f32; 2]> {
    let (t, _) = crate::curve::line_meet(p, da, q, db)?;
    let c = [p[0] + da[0] * t, p[1] + da[1] * t];
    let reach = geom::dist(p, node) + geom::dist(q, node);
    (geom::dist(c, node) < reach * 1.5 && geom::dist(c, p) > 0.05 && geom::dist(c, q) > 0.05).then_some(c)
}

/// Two convex quads overlap (separating axes).
pub(super) fn quads_overlap(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> bool {
    for q in [a, b] {
        for k in 0..4 {
            let e = geom::sub(q[(k + 1) % 4], q[k]);
            let axis = [-e[1], e[0]];
            let span = |p: &[[f32; 2]; 4]| {
                p.iter()
                    .map(|v| geom::dot(*v, axis))
                    .fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)))
            };
            let (a0, a1) = span(a);
            let (b0, b1) = span(b);
            if a1 <= b0 + 1e-4 || b1 <= a0 + 1e-4 {
                return false;
            }
        }
    }
    true
}

/// The network for renderers and the interface (`None` until the
/// simulation has built it for the current roads).
pub fn network(world: &World) -> Option<&WalkNet> {
    let n = &world.walking.net;
    (n.roads_version == world.versions.roads && !n.points.is_empty()).then_some(n)
}

/// A walking route between two buildings (door to door), if one exists
/// within `limit` metres.
pub(crate) fn route_between(
    world: &mut World,
    from: BuildingId,
    to: BuildingId,
    who: u64,
    limit: f32,
) -> Option<Route> {
    let (a, b) = (world.buildings.get(from)?, world.buildings.get(to)?);
    let (pa, pb) = (door_path(a, who), door_path(b, who));
    if geom::dist(pa[0], pb[0]) > limit {
        return None;
    }
    ensure_net(world);
    let lead = geom::dist(pa[0], pa[1]) + geom::dist(pb[0], pb[1]);
    let r = world.walking.net.route(pa[1], pb[1], limit - lead)?;
    Some(r.between_doors(Some(pa[0]), Some(pb[0])))
}

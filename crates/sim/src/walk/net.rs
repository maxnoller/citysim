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
///
/// Kept piece by piece: the points, edges and crossings of each road (its
/// pavements and mid-block crossings) and of each junction (corners and
/// zebras) are made together, and a road edit makes again only the roads and
/// junctions it touched (`changes::touched_since`); the rest keep their
/// slots. Every search breaks ties by the order a network made from nothing
/// would number things in (roads in slot order, then junctions in slot
/// order: `pkey`, `ekey`, `ckey`), never by slot, so the network an edit
/// leaves finds what one made afresh finds.
#[derive(Debug, Clone, Default)]
pub struct WalkNet {
    pub roads_version: u64,
    /// The cells of squares it was made for (`walk::squares`): their
    /// paths are made last, over the whole network (a network with
    /// squares is always made afresh).
    pub squares: std::sync::Arc<Vec<crate::zoning::CellRef>>,
    /// Points and edges the squares' paths made so far (their order).
    square_k: usize,
    /// Buckets a side of `grid` (`BUCKET_M`, the map's size).
    pub(crate) buckets: i32,
    /// By slot (free slots hold a point far away).
    pub(crate) points: Vec<[f32; 2]>,
    /// The order of each point slot (`u64::MAX`: free).
    pub(super) pkey: Vec<u64>,
    free_points: Vec<u32>,
    live_points: usize,
    pub(crate) edges: Vec<Edge>,
    /// The order of each edge slot (`u64::MAX`: free).
    pub(super) ekey: Vec<u64>,
    free_edges: Vec<u32>,
    pub(crate) crossings: Vec<Crossing>,
    /// The order of each crossing slot (`u64::MAX`: free).
    pub(super) ckey: Vec<u64>,
    free_crossings: Vec<u32>,
    /// Edges at each point slot, in edge order.
    pub(super) adj: Vec<Vec<u32>>,
    pub(super) by_key: BTreeMap<CrossingKey, u32>,
    /// Crossings per segment slot (ends and mid-block), in crossing order.
    pub(super) seg_cross: Vec<Vec<u32>>,
    /// Mid-block (and ring) crossings per segment slot: (metres from `a`,
    /// crossing), in crossing order.
    pub(super) seg_mid: Vec<Vec<(f32, u32)>>,
    /// Junction crossings per node slot: (arm, crossing).
    pub(super) node_cross: Vec<Vec<(u8, u32)>>,
    /// Pavement edges per bucket.
    pub(super) grid: Vec<Vec<u32>>,
    /// Bounding box of each edge's polyline `[min x, min y, max x, max y]`
    /// (`snap` skips edges that cannot be nearer than the best so far).
    pub(super) bounds: Vec<[f32; 4]>,
    /// What each road and junction made, by slot.
    seg_parts: Vec<Option<SegPart>>,
    node_parts: Vec<Option<NodePart>>,
    /// Made at all (else everything is made at the next look).
    built: bool,
    /// Where it is in what road edits touched.
    pub(super) touch: crate::changes::TouchCursor,
    // Search scratch.
    pub(super) stamp: Vec<u32>,
    pub(super) cur: u32,
    pub(super) dist: Vec<f32>,
    pub(super) via: Vec<u32>,
}

/// What one road made: its points, edges, crossings, the junctions at its
/// ends when it was made, and its pavements' end points `[at a, at b][side]`.
#[derive(Debug, Clone)]
struct SegPart {
    nodes: [NodeId; 2],
    points: Vec<u32>,
    edges: Vec<u32>,
    crossings: Vec<u32>,
    ends: Option<[[u32; 2]; 2]>,
}

/// What one junction made: its corner edges and zebras.
#[derive(Debug, Clone, Default)]
struct NodePart {
    edges: Vec<u32>,
    crossings: Vec<u32>,
}

/// Order keys: roads' parts first, then junctions', each by slot, then in
/// the order made.
const FREE: u64 = u64::MAX;
fn order(phase: u64, slot: usize, k: usize) -> u64 {
    phase << 62 | (slot as u64) << 24 | k as u64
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

    /// The crossings there are, in the order a network made afresh lists them.
    pub fn crossings(&self) -> impl Iterator<Item = (u32, &Crossing)> + '_ {
        let mut live: Vec<(u64, u32)> = self
            .ckey
            .iter()
            .enumerate()
            .filter(|(_, k)| **k != FREE)
            .map(|(i, &k)| (k, i as u32))
            .collect();
        live.sort_unstable();
        live.into_iter().map(|(_, i)| (i, &self.crossings[i as usize]))
    }

    /// The edges there are (by slot; tests and tools).
    pub fn edges(&self) -> impl Iterator<Item = &Edge> + '_ {
        self.edges
            .iter()
            .zip(&self.ekey)
            .filter(|(_, k)| **k != FREE)
            .map(|(e, _)| e)
    }

    /// Crossing slots (some free): timers and states are kept by slot.
    pub fn crossing_slots(&self) -> usize {
        self.crossings.len()
    }

    fn add_point(&mut self, p: [f32; 2], key: u64) -> u32 {
        self.live_points += 1;
        match self.free_points.pop() {
            Some(i) => {
                self.points[i as usize] = p;
                self.pkey[i as usize] = key;
                self.adj[i as usize].clear();
                i
            }
            None => {
                self.points.push(p);
                self.pkey.push(key);
                self.adj.push(Vec::new());
                (self.points.len() - 1) as u32
            }
        }
    }

    fn free_point(&mut self, i: u32) {
        self.live_points -= 1;
        self.points[i as usize] = [f32::MAX, f32::MAX];
        self.pkey[i as usize] = FREE;
        self.adj[i as usize].clear();
        self.free_points.push(i);
    }

    fn add_edge(&mut self, a: u32, b: u32, kind: EdgeKind, pts: Vec<[f32; 2]>, key: u64) -> u32 {
        let len = poly_len(&pts);
        let mut bb = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for q in &pts {
            bb = [bb[0].min(q[0]), bb[1].min(q[1]), bb[2].max(q[0]), bb[3].max(q[1])];
        }
        let edge = Edge { a, b, len, kind, pts };
        let e = match self.free_edges.pop() {
            Some(i) => {
                self.edges[i as usize] = edge;
                self.bounds[i as usize] = bb;
                self.ekey[i as usize] = key;
                i
            }
            None => {
                self.edges.push(edge);
                self.bounds.push(bb);
                self.ekey.push(key);
                (self.edges.len() - 1) as u32
            }
        };
        for p in [a, b] {
            let list = &mut self.adj[p as usize];
            let at = list.partition_point(|&x| self.ekey[x as usize] <= key);
            list.insert(at, e);
        }
        if kind == EdgeKind::Pavement {
            for k in self.edge_buckets(e) {
                self.grid[k].push(e);
            }
        }
        e
    }

    /// The buckets a pavement edge's points fall in.
    fn edge_buckets(&self, e: u32) -> Vec<usize> {
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for &p in &self.edges[e as usize].pts {
            let b = bucket(self.buckets, p);
            lo = (lo.0.min(b.0), lo.1.min(b.1));
            hi = (hi.0.max(b.0), hi.1.max(b.1));
        }
        let mut out = Vec::new();
        for y in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                out.push((y * self.buckets + x) as usize);
            }
        }
        out
    }

    fn free_edge(&mut self, e: u32) {
        let (a, b, kind) = {
            let x = &self.edges[e as usize];
            (x.a, x.b, x.kind)
        };
        if kind == EdgeKind::Pavement {
            for k in self.edge_buckets(e) {
                if let Some(at) = self.grid[k].iter().position(|&x| x == e) {
                    self.grid[k].swap_remove(at);
                }
            }
        }
        for p in [a, b] {
            if let Some(at) = self.adj[p as usize].iter().position(|&x| x == e) {
                self.adj[p as usize].remove(at);
            }
        }
        self.ekey[e as usize] = FREE;
        self.edges[e as usize].pts = Vec::new();
        self.free_edges.push(e);
    }

    fn add_crossing(&mut self, c: Crossing, key: u64) -> u32 {
        let ci = match self.free_crossings.pop() {
            Some(i) => {
                self.crossings[i as usize] = c;
                self.ckey[i as usize] = key;
                i
            }
            None => {
                self.crossings.push(c);
                self.ckey.push(key);
                (self.crossings.len() - 1) as u32
            }
        };
        let c = &self.crossings[ci as usize];
        let (k, s, node, arm, mid, from_a) = (c.key, c.key.segment, c.node, c.arm, c.node.is_none(), c.from_a);
        self.by_key.insert(k, ci);
        let ckey = &self.ckey;
        let list = &mut self.seg_cross[key_index(s)];
        let at = list.partition_point(|&x| ckey[x as usize] <= key);
        list.insert(at, ci);
        if mid {
            let list = &mut self.seg_mid[key_index(s)];
            let at = list.partition_point(|&(_, x)| ckey[x as usize] <= key);
            list.insert(at, (from_a, ci));
        }
        if let (Some(n), Some(arm)) = (node, arm) {
            self.node_cross[key_index(n)].push((arm, ci));
        }
        ci
    }

    fn free_crossing(&mut self, ci: u32) {
        let c = &self.crossings[ci as usize];
        let (k, s, node) = (c.key, c.key.segment, c.node);
        if self.by_key.get(&k) == Some(&ci) {
            self.by_key.remove(&k);
        }
        if let Some(l) = self.seg_cross.get_mut(key_index(s)) {
            l.retain(|&x| x != ci);
        }
        if let Some(l) = self.seg_mid.get_mut(key_index(s)) {
            l.retain(|&(_, x)| x != ci);
        }
        if let Some(n) = node
            && let Some(l) = self.node_cross.get_mut(key_index(n))
        {
            l.retain(|&(_, x)| x != ci);
        }
        self.ckey[ci as usize] = FREE;
        self.free_crossings.push(ci);
    }

    /// Nearest point on a pavement within `max` metres of `p`: (edge,
    /// metres along it, point).
    pub fn snap(&self, p: [f32; 2], max: f32) -> Option<(u32, f32, [f32; 2])> {
        let r = (max / BUCKET_M).ceil() as i32;
        let n = self.buckets;
        let (bx, by) = bucket(n, p);
        let mut best: Option<(f32, u32, f32, [f32; 2])> = None;
        for y in (by - r).max(0)..=(by + r).min(n - 1) {
            for x in (bx - r).max(0)..=(bx + r).min(n - 1) {
                for &e in &self.grid[(y * n + x) as usize] {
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
                    if d <= max && best.is_none_or(|b| (d, self.ekey[e as usize]) < (b.0, self.ekey[b.1 as usize])) {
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
        // (Ties go to the point a network made afresh numbers first.)
        let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u32, u64, u32)>> = Default::default();
        for (p, c) in starts {
            let i = p as usize;
            if self.stamp[i] != cur || c < self.dist[i] {
                self.stamp[i] = cur;
                self.dist[i] = c;
                self.via[i] = u32::MAX;
                heap.push(std::cmp::Reverse((ord(c + h(self.points[i])), self.pkey[i], p)));
            }
        }
        let mut best: Option<(f32, u32)> = None;
        let mut expanded = 0u32;
        while let Some(std::cmp::Reverse((f, _, u))) = heap.pop() {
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
            for k in 0..self.adj[ui].len() {
                let ei = self.adj[ui][k];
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
                    heap.push(std::cmp::Reverse((ord(ng + h(self.points[vi])), self.pkey[vi], v)));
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

pub(super) fn bucket(n: i32, p: [f32; 2]) -> (i32, i32) {
    (
        ((p[0] / BUCKET_M) as i32).clamp(0, n - 1),
        ((p[1] / BUCKET_M) as i32).clamp(0, n - 1),
    )
}

/// Buckets a side of the walking network's grid on a map.
pub(super) fn buckets_of(map: crate::MapSize) -> i32 {
    (map.size_m() / BUCKET_M) as i32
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
pub fn build(world: &World, squares: &std::sync::Arc<Vec<crate::zoning::CellRef>>) -> WalkNet {
    let mut net = WalkNet {
        roads_version: world.versions.roads,
        built: true,
        buckets: buckets_of(world.map),
        grid: vec![Vec::new(); (buckets_of(world.map) * buckets_of(world.map)) as usize],
        ..Default::default()
    };
    let roads = &world.roads;
    let segs: Vec<SegmentId> = roads.segments.keys().collect();
    let nodes: Vec<NodeId> = roads.nodes.keys().collect();
    net.make(world, &segs, &nodes);
    // The paths across squares, over everything else (pavements split
    // where they join them).
    net.squares = squares.clone();
    if !squares.is_empty() {
        super::squares::square_walks(world, &mut net, squares);
    }
    net
}

impl WalkNet {
    pub(crate) fn is_built(&self) -> bool {
        self.built
    }

    /// A point of a square's path (ordered after every road and junction).
    pub(super) fn square_point(&mut self, p: [f32; 2]) -> u32 {
        self.square_k += 1;
        self.add_point(p, order(2, 0, self.square_k))
    }

    /// An edge of a square's path, or a piece of a split pavement.
    pub(super) fn square_edge(&mut self, a: u32, b: u32, kind: EdgeKind, pts: Vec<[f32; 2]>) {
        self.square_k += 1;
        self.add_edge(a, b, kind, pts, order(2, 0, self.square_k));
    }

    /// Edge `e` cut short to end at point `b` along `pts` (it keeps its slot
    /// and its order).
    pub(super) fn shorten_edge(&mut self, e: u32, b: u32, pts: Vec<[f32; 2]>) {
        let (a, kind, key) = (
            self.edges[e as usize].a,
            self.edges[e as usize].kind,
            self.ekey[e as usize],
        );
        self.free_edge(e);
        let again = self.add_edge(a, b, kind, pts, key);
        debug_assert_eq!(again, e);
    }

    /// Make again the parts of these roads and junctions (and of the
    /// junctions at both ends of each road, before and after), the rest
    /// staying as they are; the crossings that went (by key, for their
    /// timers to follow).
    pub(crate) fn update(&mut self, world: &World, segs: &[SegmentId], nodes: &[NodeId]) -> Vec<(CrossingKey, u32)> {
        let roads = &world.roads;
        let mut seg_set: std::collections::BTreeSet<SegmentId> = segs.iter().copied().collect();
        let mut node_set: std::collections::BTreeSet<NodeId> = nodes.iter().copied().collect();
        // A junction made again: its roads too (their stop lines and zebras
        // follow it).
        for &n in nodes {
            if let Some(x) = roads.nodes.get(n) {
                seg_set.extend(x.segments.iter().copied());
            }
        }
        for &s in &seg_set {
            if let Some(part) = self.seg_parts.get(key_index(s)).and_then(|p| p.as_ref()) {
                node_set.extend(part.nodes);
            }
            if let Some(x) = roads.segments.get(s) {
                node_set.extend([x.a, x.b]);
            }
        }
        // (A slot whose road went and came back as another: the old part
        // goes with the slot.)
        let mut gone = Vec::new();
        for &n in &node_set {
            let k = key_index(n);
            if let Some(part) = self.node_parts.get_mut(k).and_then(|p| p.take()) {
                for ci in part.crossings {
                    gone.push((self.crossings[ci as usize].key, ci));
                    self.free_crossing(ci);
                }
                for e in part.edges {
                    self.free_edge(e);
                }
            }
        }
        for &s in &seg_set {
            let k = key_index(s);
            if let Some(part) = self.seg_parts.get_mut(k).and_then(|p| p.take()) {
                for ci in part.crossings {
                    gone.push((self.crossings[ci as usize].key, ci));
                    self.free_crossing(ci);
                }
                for e in part.edges {
                    self.free_edge(e);
                }
                for p in part.points {
                    self.free_point(p);
                }
            }
        }
        let segs: Vec<SegmentId> = seg_set
            .into_iter()
            .filter(|&s| roads.segments.contains_key(s))
            .collect();
        let nodes: Vec<NodeId> = node_set.into_iter().filter(|&n| roads.nodes.contains_key(n)).collect();
        self.make(world, &segs, &nodes);
        self.roads_version = world.versions.roads;
        gone
    }

    /// Make the parts of these roads, then of these junctions (whose roads'
    /// parts exist).
    fn make(&mut self, world: &World, segs: &[SegmentId], nodes: &[NodeId]) {
        let roads = &world.roads;
        let (ns, nn) = (roads.segments.slot_count(), roads.nodes.slot_count());
        if self.seg_cross.len() < ns {
            self.seg_cross.resize(ns, Vec::new());
        }
        if self.seg_mid.len() < ns {
            self.seg_mid.resize(ns, Vec::new());
        }
        if self.seg_parts.len() < ns {
            self.seg_parts.resize(ns, None);
        }
        if self.node_cross.len() < nn {
            self.node_cross.resize(nn, Vec::new());
        }
        if self.node_parts.len() < nn {
            self.node_parts.resize(nn, None);
        }
        for &s in segs {
            let part = make_segment(world, self, s);
            self.seg_parts[key_index(s)] = Some(part);
        }
        for &n in nodes {
            let part = make_node(world, self, n);
            self.node_parts[key_index(n)] = Some(part);
        }
    }

    /// The pavement end points of road `s` (`[at a, at b][side]`).
    fn ends(&self, s: SegmentId) -> Option<[[u32; 2]; 2]> {
        self.seg_parts.get(key_index(s))?.as_ref()?.ends
    }

    /// Everything as a network made afresh has it, in its order: points,
    /// edges and crossings, with the points they join renumbered (tests:
    /// `World::check_derived`).
    pub(crate) fn same_as(&self, o: &WalkNet) -> Result<(), String> {
        let order = |keys: &[u64]| -> Vec<u32> {
            let mut v: Vec<(u64, u32)> = keys
                .iter()
                .enumerate()
                .filter(|(_, k)| **k != FREE)
                .map(|(i, &k)| (k, i as u32))
                .collect();
            v.sort_unstable();
            v.into_iter().map(|x| x.1).collect()
        };
        let (pa, pb) = (order(&self.pkey), order(&o.pkey));
        let ka: Vec<u64> = pa.iter().map(|&i| self.pkey[i as usize]).collect();
        let kb: Vec<u64> = pb.iter().map(|&i| o.pkey[i as usize]).collect();
        if ka != kb {
            return Err(format!("walking network points: {} kept, {} made", ka.len(), kb.len()));
        }
        let bits = |p: [f32; 2]| [p[0].to_bits(), p[1].to_bits()];
        let mut rank_a = vec![u32::MAX; self.points.len()];
        let mut rank_b = vec![u32::MAX; o.points.len()];
        for (r, (&i, &j)) in pa.iter().zip(&pb).enumerate() {
            if bits(self.points[i as usize]) != bits(o.points[j as usize]) {
                return Err(format!("walking network point {} moved", self.pkey[i as usize]));
            }
            rank_a[i as usize] = r as u32;
            rank_b[j as usize] = r as u32;
        }
        let (ea, eb) = (order(&self.ekey), order(&o.ekey));
        if ea.len() != eb.len() {
            return Err(format!("walking network edges: {} kept, {} made", ea.len(), eb.len()));
        }
        let (ca, cb) = (order(&self.ckey), order(&o.ckey));
        let mut cr_a = vec![u32::MAX; self.crossings.len()];
        let mut cr_b = vec![u32::MAX; o.crossings.len()];
        for (r, (&i, &j)) in ca.iter().zip(&cb).enumerate() {
            cr_a[i as usize] = r as u32;
            cr_b[j as usize] = r as u32;
        }
        let kind = |k: EdgeKind, cr: &[u32]| match k {
            EdgeKind::Crossing(c) => EdgeKind::Crossing(cr[c as usize]),
            k => k,
        };
        for (&i, &j) in ea.iter().zip(&eb) {
            let (x, y) = (&self.edges[i as usize], &o.edges[j as usize]);
            if self.ekey[i as usize] != o.ekey[j as usize]
                || rank_a[x.a as usize] != rank_b[y.a as usize]
                || rank_a[x.b as usize] != rank_b[y.b as usize]
                || x.len.to_bits() != y.len.to_bits()
                || kind(x.kind, &cr_a) != kind(y.kind, &cr_b)
                || x.pts.iter().map(|&p| bits(p)).ne(y.pts.iter().map(|&p| bits(p)))
            {
                return Err(format!("walking network edge {} differs", self.ekey[i as usize]));
            }
        }
        if ca.len() != cb.len() {
            return Err(format!(
                "walking network crossings: {} kept, {} made",
                ca.len(),
                cb.len()
            ));
        }
        for (&i, &j) in ca.iter().zip(&cb) {
            let (x, y) = (&self.crossings[i as usize], &o.crossings[j as usize]);
            let mut x2 = x.clone();
            x2.points = [rank_a[x.points[0] as usize], rank_a[x.points[1] as usize]];
            let mut y2 = y.clone();
            y2.points = [rank_b[y.points[0] as usize], rank_b[y.points[1] as usize]];
            if x2 != y2 || self.ckey[i as usize] != o.ckey[j as usize] {
                return Err(format!("walking network crossing {:?} differs", x.key));
            }
        }
        // Adjacency in edge order, the lists by road and junction.
        for (&i, &j) in pa.iter().zip(&pb) {
            let ka: Vec<u64> = self.adj[i as usize].iter().map(|&e| self.ekey[e as usize]).collect();
            let kb: Vec<u64> = o.adj[j as usize].iter().map(|&e| o.ekey[e as usize]).collect();
            if ka != kb {
                return Err("walking network adjacency differs".into());
            }
        }
        type Lists = (Vec<Vec<u32>>, Vec<Vec<(u32, u32)>>, Vec<Vec<(u8, u32)>>);
        let lists = |n: &WalkNet, cr: &[u32]| -> Lists {
            (
                n.seg_cross
                    .iter()
                    .map(|l| l.iter().map(|&c| cr[c as usize]).collect())
                    .collect(),
                n.seg_mid
                    .iter()
                    .map(|l| l.iter().map(|&(d, c)| (d.to_bits(), cr[c as usize])).collect())
                    .collect(),
                n.node_cross
                    .iter()
                    .map(|l| {
                        let mut v: Vec<(u8, u32)> = l.iter().map(|&(a, c)| (a, cr[c as usize])).collect();
                        v.sort_unstable();
                        v
                    })
                    .collect(),
            )
        };
        let (mut la, mut lb) = (lists(self, &cr_a), lists(o, &cr_b));
        for l in [&mut la.0, &mut lb.0] {
            while l.last().is_some_and(|x| x.is_empty()) {
                l.pop();
            }
        }
        for l in [&mut la.1, &mut lb.1] {
            while l.last().is_some_and(|x| x.is_empty()) {
                l.pop();
            }
        }
        for l in [&mut la.2, &mut lb.2] {
            while l.last().is_some_and(|x| x.is_empty()) {
                l.pop();
            }
        }
        if la != lb {
            return Err("walking network crossings by road or junction differ".into());
        }
        let grid = |n: &WalkNet| -> Vec<Vec<u64>> {
            n.grid
                .iter()
                .map(|l| {
                    let mut v: Vec<u64> = l.iter().map(|&e| n.ekey[e as usize]).collect();
                    v.sort_unstable();
                    v
                })
                .collect()
        };
        if grid(self) != grid(o) {
            return Err("walking network buckets differ".into());
        }
        Ok(())
    }
}

/// The parts of road `s`: pavements along both sides (stepping out round
/// kerb bays) between the junctions' zebra lines, and mid-block crossings.
fn make_segment(world: &World, net: &mut WalkNet, s: SegmentId) -> SegPart {
    let roads = &world.roads;
    let seg = &roads.segments[s];
    let mut part = SegPart {
        nodes: [seg.a, seg.b],
        points: Vec::new(),
        edges: Vec::new(),
        crossings: Vec::new(),
        ends: None,
    };
    let slot = key_index(s);
    let (mut kp, mut ke, mut kc) = (0usize, 0usize, 0usize);
    let end_d = |n: NodeId, s: SegmentId| -> f32 { zebra_line_at(world, n, s) };
    let wk = pavement_m(seg.kind);
    if wk <= 0.0 {
        return part;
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
            let id = net.add_point(p, order(0, slot, kp));
            kp += 1;
            part.points.push(id);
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
            let e = net.add_edge(
                ids[side][k],
                ids[side][k + 1],
                EdgeKind::Pavement,
                pts,
                order(0, slot, ke),
            );
            ke += 1;
            part.edges.push(e);
        }
    }
    for k in 1..stations.len() - 1 {
        let d = stations[k];
        let pose = seg.pose(d, 0.0);
        let key = CrossingKey {
            segment: s,
            at: (k + 1) as u8,
        };
        let (p0, p1) = (ids[0][k], ids[1][k]);
        let ci = net.add_crossing(
            Crossing {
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
            },
            order(0, slot, kc),
        );
        kc += 1;
        part.crossings.push(ci);
        let e = net.add_edge(
            p0,
            p1,
            EdgeKind::Crossing(ci),
            vec![net.points[p0 as usize], net.points[p1 as usize]],
            order(0, slot, ke),
        );
        ke += 1;
        part.edges.push(e);
    }
    let last = stations.len() - 1;
    part.ends = Some([[ids[0][0], ids[1][0]], [ids[0][last], ids[1][last]]]);
    part
}

/// Adds edges and crossings of one junction, in the order made, to its part.
pub(super) struct NodeMaker<'a> {
    net: &'a mut WalkNet,
    slot: usize,
    ke: usize,
    kc: usize,
    part: NodePart,
}

impl NodeMaker<'_> {
    pub(super) fn points(&self) -> &[[f32; 2]] {
        &self.net.points
    }

    pub(super) fn edge(&mut self, a: u32, b: u32, kind: EdgeKind, pts: Vec<[f32; 2]>) {
        let e = self.net.add_edge(a, b, kind, pts, order(1, self.slot, self.ke));
        self.ke += 1;
        self.part.edges.push(e);
    }

    /// A crossing and its edge.
    pub(super) fn crossing(&mut self, c: Crossing) {
        let (p0, p1) = (c.points[0], c.points[1]);
        let ci = self.net.add_crossing(c, order(1, self.slot, self.kc));
        self.kc += 1;
        self.part.crossings.push(ci);
        let pts = vec![self.net.points[p0 as usize], self.net.points[p1 as usize]];
        self.edge(p0, p1, EdgeKind::Crossing(ci), pts);
    }
}

/// The parts of junction `n`: kerb corners (round a dead end, round a
/// ring) and zebras across its arms where they fit.
fn make_node(world: &World, net: &mut WalkNet, n: NodeId) -> NodePart {
    let roads = &world.roads;
    let node = &roads.nodes[n];
    let deg = node.segments.len();
    // (angle, segment, dir away, [left point, right point] or none)
    let mut arms: Vec<ArmEnds> = node
        .segments
        .iter()
        .filter_map(|&s| {
            let seg = roads.segments.get(s)?;
            let dir = seg.dir_from(n);
            let pts = net.ends(s).map(|e| {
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
    let mut m = NodeMaker {
        net,
        slot: key_index(n),
        ke: 0,
        kc: 0,
        part: NodePart::default(),
    };
    if deg == 1 {
        if let Some((_, s, dir, Some([l, r]))) = arms.first().copied() {
            let seg = &roads.segments[s];
            let off = seg.kind.half_width_m() + pavement_m(seg.kind) * 0.5;
            let c = node.pos;
            let right = crate::junction::right_of(dir);
            let mut pts = vec![m.points()[r as usize]];
            for k in 1..6 {
                let a = k as f32 / 6.0 * std::f32::consts::PI;
                let (cs, sn) = (libm::cosf(a), libm::sinf(a));
                pts.push([
                    c[0] + right[0] * off * cs - dir[0] * off * sn,
                    c[1] + right[1] * off * cs - dir[1] * off * sn,
                ]);
            }
            pts.push(m.points()[l as usize]);
            m.edge(r, l, EdgeKind::Corner, pts);
        }
        return m.part;
    }
    if let Some(ring) = world
        .traffic
        .junction_states
        .get(n)
        .and_then(|j| j.ring_geom.0.as_deref())
    {
        ring_walks(world, &mut m, n, ring, &arms);
        return m.part;
    }
    let k = arms.len();
    for i in 0..k {
        let (a, b) = (arms[i], arms[(i + 1) % k]);
        if k == 2 && i == 1 && a.1 == b.1 {
            continue;
        }
        let (Some(pa), Some(pb)) = (a.3, b.3) else { continue };
        let (p, q) = (m.points()[pa[1] as usize], m.points()[pb[0] as usize]);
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
        m.edge(pa[1], pb[0], EdgeKind::Corner, pts);
    }
    if deg < 3 {
        return m.part;
    }
    // Zebras where they fit (as renderers draw them): not across the
    // highway, a stop line far enough out, not overlapping another.
    let Some(j) = world.traffic.junction_states.get(n) else {
        return m.part;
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
        let ends = [m.points()[p0 as usize], m.points()[p1 as usize]];
        m.crossing(Crossing {
            key,
            node: Some(n),
            arm: Some(arm_ix as u8),
            from_a,
            center: pose.pos,
            dir: pose.dir,
            kind: seg.kind,
            half_width: seg.kind.half_width_m(),
            ends,
            points: [p0, p1],
            ring: None,
        });
    }
    m.part
}

/// A roundabout's walks: the pavement round the outside of the ring (from
/// each arm's right-hand pavement in to the ring, round it, out along the
/// next arm's left-hand one) and a zebra across each arm one car length
/// out from its give-way line.
pub(super) fn ring_walks(
    world: &World,
    net: &mut NodeMaker<'_>,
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
        let (p, q) = (net.points()[pa[1] as usize], net.points()[pb[0] as usize]);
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
        net.edge(pa[1], pb[0], EdgeKind::Corner, pts);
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
        let ends = [net.points()[p0 as usize], net.points()[p1 as usize]];
        net.crossing(Crossing {
            key,
            node: None,
            arm: None,
            from_a,
            center: pose.pos,
            dir: pose.dir,
            kind: seg.kind,
            half_width: seg.kind.half_width_m(),
            ends,
            points: [p0, p1],
            ring: Some(n),
        });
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
    (n.roads_version == world.versions.roads && n.live_points > 0).then_some(n)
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

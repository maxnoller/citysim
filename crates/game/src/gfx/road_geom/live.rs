//! The road layout kept up to date edit by edit ([`LiveLayout`]).
//!
//! [`layout`] lays out the whole network; a road edit changes a handful of
//! nodes and segments. [`LiveLayout::update`] compares what each node and
//! segment is made from (a segment's kind, curve and ends; a node's place,
//! roads, stop lines and roundabout) with what it was laid out from, and lays
//! out again only the nodes whose inputs changed and the segments that
//! changed or meet such a node. The comparison is a few numbers per piece;
//! the geometry (junction shapes, centre-line frames, kerb bays, drops) is
//! made only for what changed. The result is the same as [`layout`] of the
//! world, in the same order (nodes and segments in slot order, then the
//! highway beyond the map edge): `tests::the_live_layout_follows_edits_as_a_fresh_one_does`.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::*;
use citysim_sim::RoundaboutSize;

/// What a segment's layout is made from besides its end nodes.
#[derive(Debug, Clone, PartialEq)]
struct SegSig {
    id: SegmentId,
    kind: RoadKind,
    curve: Curve,
    a: NodeId,
    b: NodeId,
}

/// What a node's layout is made from besides its segments' own inputs.
#[derive(Debug, Clone, PartialEq)]
struct NodeSig {
    id: NodeId,
    pos: [f32; 2],
    /// Its segments with the stop line on each (the sim's junction state).
    arms: Vec<(SegmentId, f32)>,
    entry: bool,
    ring: Option<RoundaboutSize>,
}

#[derive(Debug, Clone)]
struct NodeEntry {
    sig: NodeSig,
    /// `None` for a node without segments (not drawn).
    layout: Option<NodeLayout>,
    /// Where each arm's surface is cut (a junction box), by segment.
    cuts: Vec<(SegmentId, f32)>,
    boxed: bool,
    /// The dropped kerbs this node gives the segments meeting it
    /// (`(from, to)` metres from the cut, away from the node).
    drops: Vec<(SegmentId, (f32, f32))>,
}

#[derive(Debug, Clone)]
struct SegEntry {
    sig: SegSig,
    layout: SegLayout,
}

/// What one [`LiveLayout::update`] changed.
#[derive(Debug, Clone, Default)]
pub struct LayoutChange {
    /// Everything was laid out again (a new world).
    pub all: bool,
    /// Nodes laid out again or gone.
    pub nodes: Vec<NodeId>,
    /// Segments laid out again or gone.
    pub segs: Vec<SegmentId>,
    /// Where those were drawn before and are drawn now: node positions,
    /// segment middles (the off-map highway: its map end), so a cache can
    /// find the chunks to redo.
    pub anchors: Vec<Vec2>,
    /// Their boxes before and after (segments: the centre line's box).
    pub boxes: Vec<(Vec2, Vec2)>,
}

/// The road layout of a world, kept up to date by [`LiveLayout::update`].
#[derive(Debug, Clone, Default)]
pub struct LiveLayout {
    nodes: Vec<Option<NodeEntry>>,
    segs: Vec<Option<SegEntry>>,
    /// The highway beyond the map edge, per entry node (in node slot order).
    extra: Vec<SegLayout>,
    node_slot: HashMap<NodeId, usize>,
    seg_slot: HashMap<SegmentId, usize>,
    entries: BTreeSet<usize>,
    /// Drawn nodes and segments by the [`LAYOUT_CHUNK_M`] square of their
    /// anchor (slots), and the off-map highway's chunks.
    by_chunk: HashMap<IVec2, (BTreeSet<usize>, BTreeSet<usize>)>,
    /// Segment slots by the [`BOX_BUCKET_M`] squares their centre line's box
    /// (grown by [`BOX_PAD_M`]) meets.
    by_box: HashMap<IVec2, Vec<usize>>,
}

/// Side of the chunks the layout files its pieces in (the road meshes'
/// chunks), metres.
pub const LAYOUT_CHUNK_M: f32 = 128.0;
/// Buckets of segment boxes, and how far beyond its centre line a segment's
/// drawing reaches (its widest cross-section and a little more), metres.
const BOX_BUCKET_M: f32 = 64.0;
pub const BOX_PAD_M: f32 = 16.0;

fn box_buckets((lo, hi): (Vec2, Vec2)) -> impl Iterator<Item = IVec2> {
    let (b0, b1) = (
        chunk_of(lo - BOX_PAD_M, BOX_BUCKET_M),
        chunk_of(hi + BOX_PAD_M, BOX_BUCKET_M),
    );
    (b0.y..=b1.y).flat_map(move |y| (b0.x..=b1.x).map(move |x| IVec2::new(x, y)))
}

/// Where a cache files a segment: its middle (the off-map highway: its map
/// end).
pub fn seg_anchor(s: &SegLayout) -> Vec2 {
    if s.id.is_none() { s.b() } else { s.mid() }
}

/// A segment's centre-line box.
pub fn seg_box(s: &SegLayout) -> (Vec2, Vec2) {
    s.frame
        .pts
        .iter()
        .fold((Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)), |(lo, hi), p| {
            (lo.min(p.1), hi.max(p.1))
        })
}

fn node_sig(world: &World, id: NodeId, node: &citysim_sim::RoadNode) -> NodeSig {
    NodeSig {
        id,
        pos: node.pos,
        arms: node
            .segments
            .iter()
            .map(|&s| (s, citysim_sim::junction::setback(world, id, s)))
            .collect(),
        entry: world.roads.entry == Some(id),
        ring: citysim_sim::roundabout::roundabout(world, id),
    }
}

/// Lay out one node (as [`layout`] does).
fn lay_out_node(world: &World, nid: NodeId, sig: NodeSig) -> NodeEntry {
    let roads = &world.roads;
    let node = &roads.nodes[nid];
    let pos = Vec2::from(node.pos);
    let degree = node.segments.len();
    let kind_of = |s: SegmentId| roads.segments.get(s).map_or(RoadKind::Street, |s| s.kind);
    if let Some(shape) = junction_shape(world, nid, 0.0) {
        let arms: Vec<Arm> = shape
            .arms
            .iter()
            .map(|a: &ArmCut| arm_of(a, kind_of(a.segment)))
            .collect();
        let cuts = arms.iter().map(|a| (a.seg, a.setback)).collect();
        let layout = NodeLayout {
            id: nid,
            pos,
            kind: NodeKind::Junction,
            arms,
            degree,
            ring: crate::gfx::ring_geom::RingDraw::of(world, nid),
        };
        let drops = node_drops(&layout);
        return NodeEntry {
            sig,
            layout: Some(layout),
            cuts,
            boxed: true,
            drops,
        };
    }
    let mut arms: Vec<Arm> = node
        .segments
        .iter()
        .filter_map(|&s| {
            let seg = roads.segments.get(s)?;
            Some(Arm {
                seg: s,
                dir: Vec2::from(seg.dir_from(nid)).normalize_or(Vec2::X),
                center: pos,
                kind: seg.kind,
                style: style(seg.kind),
                setback: 0.0,
                stop: 0.0,
            })
        })
        .collect();
    arms.sort_by(|a, b| angle(a.dir).total_cmp(&angle(b.dir)));
    let kind = match degree {
        0 => None,
        1 if roads.entry == Some(nid) => Some(NodeKind::Entry),
        1 => Some(NodeKind::End),
        _ => Some(NodeKind::Through),
    };
    NodeEntry {
        sig,
        layout: kind.map(|kind| NodeLayout {
            id: nid,
            pos,
            kind,
            arms,
            degree,
            ring: None,
        }),
        cuts: Vec::new(),
        boxed: false,
        drops: Vec::new(),
    }
}

impl LiveLayout {
    /// Bring the layout up to date with `world` and say what changed.
    #[allow(clippy::needless_range_loop)]
    pub fn update(&mut self, world: &World) -> LayoutChange {
        let roads = &world.roads;
        let mut ch = LayoutChange {
            all: self.nodes.is_empty() && self.segs.is_empty(),
            ..Default::default()
        };
        // Segments whose own inputs changed (or that came or went).
        let nseg = roads.segments.slot_count().max(self.segs.len());
        self.segs.resize_with(nseg, || None);
        let mut dirty_segs: BTreeSet<usize> = BTreeSet::new();
        let mut dirty_seg_ids: HashSet<SegmentId> = HashSet::new();
        for i in 0..nseg {
            let now = roads.segments.key_at(i).map(|id| {
                let s = &roads.segments[id];
                SegSig {
                    id,
                    kind: s.kind,
                    curve: s.curve,
                    a: s.a,
                    b: s.b,
                }
            });
            let same = match (&self.segs[i], &now) {
                (Some(e), Some(n)) => e.sig == *n,
                (None, None) => true,
                _ => false,
            };
            if same {
                continue;
            }
            dirty_segs.insert(i);
            if let Some(e) = &self.segs[i] {
                dirty_seg_ids.insert(e.sig.id);
            }
            if let Some(n) = &now {
                dirty_seg_ids.insert(n.id);
            }
        }
        // Nodes whose inputs changed, that meet a changed segment, or that
        // hold a roundabout (its drawing also follows its movements).
        let nnode = roads.nodes.slot_count().max(self.nodes.len());
        self.nodes.resize_with(nnode, || None);
        let mut dirty_nodes: Vec<usize> = Vec::new();
        for i in 0..nnode {
            let now = roads.nodes.key_at(i).map(|id| (id, &roads.nodes[id]));
            let dirty = match (&self.nodes[i], now) {
                (None, None) => false,
                (Some(e), Some((id, n))) => {
                    e.sig.ring.is_some()
                        || e.sig.id != id
                        || n.segments.iter().any(|s| dirty_seg_ids.contains(s))
                        || e.sig != node_sig(world, id, n)
                }
                _ => true,
            };
            if dirty {
                dirty_nodes.push(i);
            }
        }
        // Lay out the changed nodes again.
        let mut redo_segs: BTreeSet<usize> = dirty_segs;
        for &i in &dirty_nodes {
            if let Some(old) = self.nodes[i].take() {
                self.node_slot.remove(&old.sig.id);
                if old.layout.is_some()
                    && let Some(c) = self
                        .by_chunk
                        .get_mut(&chunk_of(Vec2::from(old.sig.pos), LAYOUT_CHUNK_M))
                {
                    c.0.remove(&i);
                }
                ch.nodes.push(old.sig.id);
                ch.anchors.push(Vec2::from(old.sig.pos));
                ch.boxes.push((Vec2::from(old.sig.pos), Vec2::from(old.sig.pos)));
                for (s, _) in &old.sig.arms {
                    if let Some(&k) = self.seg_slot.get(s) {
                        redo_segs.insert(k);
                    }
                }
            }
            self.entries.remove(&i);
            let Some(id) = roads.nodes.key_at(i) else { continue };
            let n = &roads.nodes[id];
            let e = lay_out_node(world, id, node_sig(world, id, n));
            if e.layout.as_ref().is_some_and(|l| l.kind == NodeKind::Entry) {
                self.entries.insert(i);
            }
            if !ch.nodes.contains(&id) {
                ch.nodes.push(id);
            }
            ch.anchors.push(Vec2::from(n.pos));
            ch.boxes.push((Vec2::from(n.pos), Vec2::from(n.pos)));
            for s in &n.segments {
                if let Some(&k) = self.seg_slot.get(s) {
                    redo_segs.insert(k);
                }
            }
            self.node_slot.insert(id, i);
            if e.layout.is_some() {
                self.by_chunk
                    .entry(chunk_of(Vec2::from(n.pos), LAYOUT_CHUNK_M))
                    .or_default()
                    .0
                    .insert(i);
            }
            self.nodes[i] = Some(e);
        }
        // New segments are not in `seg_slot` yet: by slot.
        for i in 0..nseg {
            if let Some(id) = roads.segments.key_at(i)
                && self.seg_slot.get(&id) != Some(&i)
            {
                redo_segs.insert(i);
            }
        }
        // Lay out the changed segments again.
        let degree = |n: NodeId| roads.nodes.get(n).map_or(0, |n| n.segments.len());
        for i in redo_segs {
            if let Some(old) = self.segs[i].take() {
                self.seg_slot.remove(&old.sig.id);
                if let Some(c) = self
                    .by_chunk
                    .get_mut(&chunk_of(seg_anchor(&old.layout), LAYOUT_CHUNK_M))
                {
                    c.1.remove(&i);
                }
                for b in box_buckets(seg_box(&old.layout)) {
                    if let Some(v) = self.by_box.get_mut(&b) {
                        v.retain(|&k| k != i);
                    }
                }
                ch.segs.push(old.sig.id);
                ch.anchors.push(seg_anchor(&old.layout));
                ch.boxes.push(seg_box(&old.layout));
            }
            let Some(sid) = roads.segments.key_at(i) else { continue };
            let seg = &roads.segments[sid];
            let node = |n: NodeId| self.node_slot.get(&n).and_then(|&k| self.nodes[k].as_ref());
            let cut = |n: NodeId| {
                node(n)
                    .and_then(|e| e.cuts.iter().find(|c| c.0 == sid))
                    .map_or(0.0, |c| c.1)
            };
            let boxed = |n: NodeId| node(n).is_some_and(|e| e.boxed);
            let mut layout = SegLayout {
                id: Some(sid),
                kind: seg.kind,
                style: style(seg.kind),
                frame: Frame::new(&seg.curve),
                s_a: cut(seg.a),
                s_b: cut(seg.b),
                deg_a: degree(seg.a),
                deg_b: degree(seg.b),
                box_a: boxed(seg.a),
                box_b: boxed(seg.b),
                avoid: Vec::new(),
                pockets: [true, false]
                    .map(|fwd| citysim_sim::junction::turn_pocket(world, sid, fwd).map(|p| p.from_a(seg.length))),
                zebras: citysim_sim::walk::midblock_positions(world, sid),
                bays: citysim_sim::parking::kerb_bays(world, sid),
                drops: Vec::new(),
            };
            let end_drop = |n: NodeId| node(n).and_then(|e| e.drops.iter().find(|d| d.0 == sid)).map(|d| d.1);
            seg_drops(&mut layout, end_drop(seg.a), end_drop(seg.b));
            if !ch.segs.contains(&sid) {
                ch.segs.push(sid);
            }
            ch.anchors.push(seg_anchor(&layout));
            ch.boxes.push(seg_box(&layout));
            self.seg_slot.insert(sid, i);
            self.by_chunk
                .entry(chunk_of(seg_anchor(&layout), LAYOUT_CHUNK_M))
                .or_default()
                .1
                .insert(i);
            for b in box_buckets(seg_box(&layout)) {
                self.by_box.entry(b).or_default().push(i);
            }
            self.segs[i] = Some(SegEntry {
                sig: SegSig {
                    id: sid,
                    kind: seg.kind,
                    curve: seg.curve,
                    a: seg.a,
                    b: seg.b,
                },
                layout,
            });
        }
        // The highway beyond the map edge follows its entry node.
        let extra: Vec<SegLayout> = self
            .entries
            .iter()
            .filter_map(|&i| self.nodes[i].as_ref()?.layout.as_ref())
            .filter_map(off_map_highway)
            .collect();
        if extra != self.extra {
            for s in self.extra.iter().chain(&extra) {
                ch.anchors.push(seg_anchor(s));
                ch.boxes.push(seg_box(s));
            }
            self.extra = extra;
        }
        ch
    }

    /// The drawn nodes, in slot order.
    pub fn nodes(&self) -> impl Iterator<Item = &NodeLayout> + '_ {
        self.nodes.iter().filter_map(|e| e.as_ref()?.layout.as_ref())
    }

    /// The segments, in slot order, then the highway beyond the map edge.
    pub fn segs(&self) -> impl Iterator<Item = &SegLayout> + '_ {
        self.segs
            .iter()
            .filter_map(|e| e.as_ref().map(|e| &e.layout))
            .chain(&self.extra)
    }

    /// Node `n`'s layout, if it is drawn.
    pub fn node(&self, n: NodeId) -> Option<&NodeLayout> {
        self.nodes[*self.node_slot.get(&n)?].as_ref()?.layout.as_ref()
    }

    /// The pieces filed in chunk `c` (of [`LAYOUT_CHUNK_M`]): its nodes and
    /// segments in slot order, then the off-map highway's ends there, as
    /// [`layout`] lists them.
    pub fn chunk(&self, c: IVec2) -> (Vec<&NodeLayout>, Vec<&SegLayout>) {
        let Some((n, s)) = self.by_chunk.get(&c) else {
            return (Vec::new(), self.extra_in(c).collect());
        };
        (
            n.iter()
                .filter_map(|&i| self.nodes[i].as_ref()?.layout.as_ref())
                .collect(),
            s.iter()
                .filter_map(|&i| self.segs[i].as_ref().map(|e| &e.layout))
                .chain(self.extra_in(c))
                .collect(),
        )
    }

    fn extra_in(&self, c: IVec2) -> impl Iterator<Item = &SegLayout> + '_ {
        self.extra
            .iter()
            .filter(move |s| chunk_of(seg_anchor(s), LAYOUT_CHUNK_M) == c)
    }

    /// Every chunk that holds a piece.
    pub fn chunks(&self) -> Vec<IVec2> {
        let mut v: Vec<IVec2> = self
            .by_chunk
            .iter()
            .filter(|(_, (n, s))| !n.is_empty() || !s.is_empty())
            .map(|(c, _)| *c)
            .chain(self.extra.iter().map(|s| chunk_of(seg_anchor(s), LAYOUT_CHUNK_M)))
            .collect();
        v.sort_by_key(|c| (c.y, c.x));
        v.dedup();
        v
    }

    /// The segments whose centre line's box, grown by [`BOX_PAD_M`], holds
    /// `p` (the map's own, not the off-map highway).
    pub fn segs_near(&self, p: Vec2) -> impl Iterator<Item = &SegLayout> + '_ {
        self.by_box
            .get(&chunk_of(p, BOX_BUCKET_M))
            .into_iter()
            .flatten()
            .filter_map(|&i| self.segs[i].as_ref().map(|e| &e.layout))
            .filter(move |s| {
                let (lo, hi) = seg_box(s);
                p.x >= lo.x - BOX_PAD_M && p.y >= lo.y - BOX_PAD_M && p.x <= hi.x + BOX_PAD_M && p.y <= hi.y + BOX_PAD_M
            })
    }

    /// The segments whose layout comes within `BOX_PAD_M` of any of
    /// `boxes` (each segment's box worked out once), sorted.
    pub fn segs_in_any(&self, boxes: &[(Vec2, Vec2)]) -> Vec<SegmentId> {
        let mut buckets: Vec<IVec2> = Vec::new();
        for &(lo, hi) in boxes {
            let (b0, b1) = (chunk_of(lo, BOX_BUCKET_M), chunk_of(hi, BOX_BUCKET_M));
            for y in b0.y..=b1.y {
                for x in b0.x..=b1.x {
                    buckets.push(IVec2::new(x, y));
                }
            }
        }
        buckets.sort_by_key(|b| (b.x, b.y));
        buckets.dedup();
        let mut cand: Vec<usize> = buckets
            .iter()
            .flat_map(|b| self.by_box.get(b).into_iter().flatten().copied())
            .collect();
        cand.sort_unstable();
        cand.dedup();
        let mut v: Vec<SegmentId> = cand
            .into_iter()
            .filter_map(|i| self.segs[i].as_ref())
            .filter(|e| {
                let (slo, shi) = seg_box(&e.layout);
                boxes.iter().any(|&(lo, hi)| {
                    slo.x - BOX_PAD_M <= hi.x
                        && shi.x + BOX_PAD_M >= lo.x
                        && slo.y - BOX_PAD_M <= hi.y
                        && shi.y + BOX_PAD_M >= lo.y
                })
            })
            .map(|e| e.sig.id)
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The whole layout at once (tests).
    #[cfg(test)]
    pub fn flatten(&self) -> RoadLayout {
        RoadLayout {
            nodes: self.nodes().cloned().collect(),
            segs: self.segs().cloned().collect(),
        }
    }
}

/// The highway's continuation off the map at an entry node.
pub(super) fn off_map_highway(node: &NodeLayout) -> Option<SegLayout> {
    if node.kind != NodeKind::Entry {
        return None;
    }
    let arm = &node.arms[0];
    Some(SegLayout {
        id: None,
        kind: RoadKind::Highway,
        style: arm.style,
        frame: Frame::line(node.pos - arm.dir * crate::gfx::scene::OUTSIDE, node.pos),
        s_a: 0.0,
        s_b: 0.0,
        deg_a: 2,
        deg_b: 2,
        box_a: false,
        box_b: false,
        avoid: Vec::new(),
        pockets: [None; 2],
        zebras: Vec::new(),
        bays: [Vec::new(), Vec::new()],
        drops: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::{Cell, Command};

    fn same(live: &LiveLayout, w: &World, what: &str) {
        let a = live.flatten();
        let b = layout(w);
        assert_eq!(a.nodes.len(), b.nodes.len(), "{what}: nodes");
        assert_eq!(a.segs.len(), b.segs.len(), "{what}: segments");
        for (x, y) in a.nodes.iter().zip(&b.nodes) {
            assert_eq!(x, y, "{what}: node");
        }
        for (x, y) in a.segs.iter().zip(&b.segs) {
            assert_eq!(x, y, "{what}: segment");
        }
    }

    #[test]
    fn the_live_layout_follows_edits_as_a_fresh_one_does() {
        let mut w = World::new(3);
        w.economy.money = 100_000_000;
        let mut live = LiveLayout::default();
        let ch = live.update(&w);
        assert!(ch.all);
        same(&live, &w, "start");
        let road = |a: (i32, i32), b: (i32, i32), kind: RoadKind| Command::BuildRoad {
            from: Cell::new(a.0, a.1),
            to: Cell::new(b.0, b.1),
            kind,
        };
        let edits = vec![
            road((11, 128), (60, 128), RoadKind::Avenue),
            road((30, 110), (30, 150), RoadKind::Street),
            road((45, 110), (45, 150), RoadKind::Street),
            road((20, 140), (60, 140), RoadKind::Narrow),
            Command::BuildCurve {
                curve: Curve::new([500.0, 900.0], [560.0, 900.0], [600.0, 960.0], [600.0, 1020.0]),
                kind: RoadKind::Street,
            },
            road((60, 110), (60, 150), RoadKind::Pedestrian),
        ];
        for (k, cmd) in edits.into_iter().enumerate() {
            w.apply(cmd).expect("edit applies");
            let ch = live.update(&w);
            assert!(!ch.all);
            assert!(!ch.segs.is_empty(), "edit {k} changed something");
            same(&live, &w, &format!("edit {k}"));
        }
        // A street made narrow (a kind changed, nothing moved), a ring, a
        // street taken away in the middle.
        let s = w
            .roads
            .segments
            .iter()
            .find(|(_, s)| s.kind == RoadKind::Street)
            .map(|(id, s)| (id, s.length))
            .expect("a street");
        w.apply(Command::SetRoadKind {
            segment: s.0,
            from_m: 0.0,
            to_m: s.1,
            kind: RoadKind::Narrow,
        })
        .expect("kind");
        live.update(&w);
        same(&live, &w, "kind");
        let junction = citysim_sim::junction::junction_nodes(&w).next().expect("a junction");
        if w.apply(Command::SetRoundabout {
            node: junction,
            size: Some(RoundaboutSize::ALL[0]),
        })
        .is_ok()
        {
            live.update(&w);
            same(&live, &w, "ring");
        }
        let s = w
            .roads
            .segments
            .iter()
            .find(|(_, s)| s.kind == RoadKind::Narrow)
            .map(|(id, s)| (id, s.length))
            .expect("a narrow street");
        w.apply(Command::RemoveRoad {
            segment: s.0,
            from_m: s.1 * 0.3,
            to_m: s.1 * 0.6,
        })
        .expect("remove");
        let ch = live.update(&w);
        assert!(!ch.anchors.is_empty());
        same(&live, &w, "remove");
        // Nothing changed: nothing laid out again.
        let ch = live.update(&w);
        assert!(ch.nodes.is_empty() && ch.segs.is_empty() && ch.anchors.is_empty());
    }

    /// The European town and the organic town (curves, rings, every kind)
    /// built piece by piece, then roundabouts, bulldozed districts and a
    /// grid, each step checked against a fresh layout.
    #[test]
    fn the_live_layout_follows_whole_towns_built_and_bulldozed() {
        for build in [
            citysim_sim::scenarios::european as fn(&mut World) -> _,
            citysim_sim::scenarios::organic,
        ] {
            let mut w = World::new(5);
            w.economy.money = i64::MAX / 4;
            let mut live = LiveLayout::default();
            live.update(&w);
            // Built in one go, then followed edit by edit from here.
            build(&mut w);
            live.update(&w);
            same(&live, &w, "built");
            citysim_sim::scenarios::add_roundabouts(&mut w, false, 0);
            live.update(&w);
            same(&live, &w, "rings");
            let (lo, hi) = w
                .roads
                .nodes
                .values()
                .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), n| {
                    (
                        [lo[0].min(n.pos[0]), lo[1].min(n.pos[1])],
                        [hi[0].max(n.pos[0]), hi[1].max(n.pos[1])],
                    )
                });
            let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
            for (k, d) in [[0.0f32, 0.0], [120.0, 60.0], [-150.0, -90.0]].into_iter().enumerate() {
                let (x, y) = (c[0] + d[0], c[1] + d[1]);
                let quad = [
                    [x - 70.0, y - 50.0],
                    [x + 70.0, y - 50.0],
                    [x + 70.0, y + 50.0],
                    [x - 70.0, y + 50.0],
                ];
                if w.apply(Command::BulldozeArea { quad }).is_ok() {
                    live.update(&w);
                    same(&live, &w, &format!("bulldozed {k}"));
                }
            }
            // A grid through what is left, street by street.
            for i in 0..6 {
                let x = c[0] - 100.0 + i as f32 * 40.0;
                let _ = w.apply(Command::Clearing(Box::new(Command::BuildCurve {
                    curve: Curve::straight([x, c[1] - 120.0], [x, c[1] + 120.0]),
                    kind: RoadKind::Street,
                })));
                let _ = w.apply(Command::Clearing(Box::new(Command::BuildCurve {
                    curve: Curve::straight(
                        [c[0] - 120.0, c[1] - 100.0 + i as f32 * 40.0],
                        [c[0] + 120.0, c[1] - 100.0 + i as f32 * 40.0],
                    ),
                    kind: RoadKind::Avenue,
                })));
                live.update(&w);
                same(&live, &w, &format!("grid {i}"));
            }
        }
    }
}

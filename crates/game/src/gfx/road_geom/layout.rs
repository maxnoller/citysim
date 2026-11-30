//! The road layout drawn from the sim's graph: each segment's frame between its arm cuts, each node's kind and
//! arms, hashed so chunks re-mesh only when what they draw changed.

use super::*;

/// One arm of a junction: where its road surface is cut.
#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub seg: SegmentId,
    /// Unit direction away from the node at the cut.
    pub dir: Vec2,
    /// Centre-line point of the cut.
    pub center: Vec2,
    pub kind: RoadKind,
    pub style: Style,
    /// Metres from the node along the curve to the cut (the sim's stop
    /// line).
    pub setback: f32,
    /// Same as `setback` (kept for the furniture code: where the sim's
    /// stop line is).
    pub stop: f32,
}

impl Arm {
    /// Point `along` metres further out from the cut (straight along the
    /// cut direction) and `o` to the right of `dir`.
    pub fn at(&self, along: f32, o: f32) -> Vec2 {
        self.center + self.dir * along + perp(self.dir) * o
    }
}

/// What a node needs drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    /// A junction surface (three or more arms, or a bend / merge box).
    Junction,
    /// A dead end: round cap beyond the node, towards `-dir` of its arm.
    End,
    /// A smooth continuation of two segments: nothing but a filler where
    /// the two ends meet at a slight angle.
    Through,
    /// The highway entry at the map edge: the road continues off the map.
    Entry,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeLayout {
    pub id: NodeId,
    pub pos: Vec2,
    pub kind: NodeKind,
    /// Arms in counter-clockwise order (sim axes).
    pub arms: Vec<Arm>,
    /// Number of segments meeting here.
    pub degree: usize,
    /// A roundabout: drawn by `ring_geom`.
    pub ring: Option<crate::gfx::ring_geom::RingDraw>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SegLayout {
    /// `None` for the decorative highway beyond the map edge.
    pub id: Option<SegmentId>,
    pub kind: RoadKind,
    pub style: Style,
    /// Centre line `a -> b`.
    pub frame: Frame,
    /// Where the road surface starts / ends (metres from `a` / `b`).
    pub s_a: f32,
    pub s_b: f32,
    /// Number of segments at each end node.
    pub deg_a: usize,
    pub deg_b: usize,
    /// The end has a junction box (markings stop at the cut; arrows).
    pub box_a: bool,
    pub box_b: bool,
    /// Points on the sidewalks to keep clear (driveway mouths): no
    /// furniture there, lamps step aside.
    pub avoid: Vec<Vec2>,
    /// Turn pockets cut into the median (`junction::turn_pocket`), as
    /// `(entry or stop line, stop line or entry)` metres from `a`, sorted:
    /// `[0]` for travel `a -> b` (at `b`), `[1]` for `b -> a` (at `a`).
    pub pockets: [Option<(f32, f32)>; 2],
    /// Mid-block zebra crossings, metres from `a`
    /// (`citysim_sim::walk::midblock_positions`).
    pub zebras: Vec<f32>,
    /// Kerb bays per side (0: left of `a -> b`), runs of metres from `a`
    /// (`citysim_sim::parking::kerb_bays`): the pavement steps out round them.
    pub bays: [Vec<(f32, f32)>; 2],
    /// Where the kerbs drop for people crossing (metres from `a`, both
    /// sides): mid-block zebras, junction zebras reaching up to the cut and
    /// a roundabout's zebras out on its arms. See `surface::pavement`.
    pub drops: Vec<(f32, f32)>,
}

impl SegLayout {
    /// A segment alone (no junctions): tool ghosts.
    pub fn bare(curve: &Curve, kind: RoadKind) -> SegLayout {
        SegLayout {
            id: None,
            kind,
            style: style(kind),
            frame: Frame::new(curve),
            s_a: 0.0,
            s_b: 0.0,
            deg_a: 1,
            deg_b: 1,
            box_a: false,
            box_b: false,
            avoid: Vec::new(),
            pockets: [None; 2],
            zebras: Vec::new(),
            bays: [Vec::new(), Vec::new()],
            drops: Vec::new(),
        }
    }

    /// Where the planted median runs: the drawn span, ended short of the
    /// turn pockets cut into it.
    pub fn median_span(&self) -> (f32, f32) {
        let (mut t0, mut t1) = self.span();
        if let Some((lo, _)) = self.pockets[0] {
            t1 = t1.min(lo - 0.3);
        }
        if let Some((_, hi)) = self.pockets[1] {
            t0 = t0.max(hi + 0.3);
        }
        (t0, t1)
    }

    pub fn len(&self) -> f32 {
        self.frame.len()
    }

    /// Start point of the centre line.
    pub fn a(&self) -> Vec2 {
        self.frame.pts.first().map_or(Vec2::ZERO, |p| p.1)
    }

    /// End point of the centre line.
    pub fn b(&self) -> Vec2 {
        self.frame.pts.last().map_or(Vec2::ZERO, |p| p.1)
    }

    pub fn mid(&self) -> Vec2 {
        self.frame.pose(self.len() * 0.5).0
    }

    /// Drawn part: from `t0` to `t1` along the centre line.
    pub fn span(&self) -> (f32, f32) {
        (self.s_a, self.len() - self.s_b)
    }
}

#[derive(Debug, Clone, Default)]
pub struct RoadLayout {
    pub nodes: Vec<NodeLayout>,
    pub segs: Vec<SegLayout>,
}

/// Lay out junctions and segment pieces for the whole network.
pub fn layout(world: &World) -> RoadLayout {
    let roads = &world.roads;
    let mut out = RoadLayout::default();
    let mut cut: std::collections::HashMap<(SegmentId, NodeId), f32> = std::collections::HashMap::new();
    let mut boxed: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    for (nid, node) in roads.nodes.iter() {
        let pos = Vec2::from(node.pos);
        let degree = node.segments.len();
        let kind_of = |s: SegmentId| roads.segments.get(s).map_or(RoadKind::Street, |s| s.kind);
        if let Some(shape) = junction_shape(world, nid, 0.0) {
            let arms: Vec<Arm> = shape
                .arms
                .iter()
                .map(|a: &ArmCut| arm_of(a, kind_of(a.segment)))
                .collect();
            for a in &arms {
                cut.insert((a.seg, nid), a.setback);
            }
            boxed.insert(nid);
            out.nodes.push(NodeLayout {
                id: nid,
                pos,
                kind: NodeKind::Junction,
                arms,
                degree,
                ring: crate::gfx::ring_geom::RingDraw::of(world, nid),
            });
            continue;
        }
        // No box: dead end, entry or smooth continuation. Arms at the node.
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
            0 => continue,
            1 if roads.entry == Some(nid) => NodeKind::Entry,
            1 => NodeKind::End,
            _ => NodeKind::Through,
        };
        out.nodes.push(NodeLayout {
            id: nid,
            pos,
            kind,
            arms,
            degree,
            ring: None,
        });
    }
    let degree = |n: NodeId| roads.nodes.get(n).map_or(0, |n| n.segments.len());
    for (sid, seg) in roads.segments.iter() {
        out.segs.push(SegLayout {
            id: Some(sid),
            kind: seg.kind,
            style: style(seg.kind),
            frame: Frame::new(&seg.curve),
            s_a: cut.get(&(sid, seg.a)).copied().unwrap_or(0.0),
            s_b: cut.get(&(sid, seg.b)).copied().unwrap_or(0.0),
            deg_a: degree(seg.a),
            deg_b: degree(seg.b),
            box_a: boxed.contains(&seg.a),
            box_b: boxed.contains(&seg.b),
            avoid: Vec::new(),
            pockets: [true, false]
                .map(|fwd| citysim_sim::junction::turn_pocket(world, sid, fwd).map(|p| p.from_a(seg.length))),
            zebras: citysim_sim::walk::midblock_positions(world, sid),
            bays: citysim_sim::parking::kerb_bays(world, sid),
            drops: Vec::new(),
        });
    }
    add_drops(&mut out, |s| roads.segments.get(s).map(|seg| (seg.a, seg.b)));
    // The highway continues off the map into the fog.
    for node in &out.nodes {
        if node.kind == NodeKind::Entry {
            let arm = &node.arms[0];
            out.segs.push(SegLayout {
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
            });
        }
    }
    out
}

/// Each segment's dropped kerbs: at its mid-block zebras, where a junction
/// zebra just inside the cut meets its pavement (the ramp starts on the
/// segment), and at a roundabout's zebra out on the arm.
fn add_drops(out: &mut RoadLayout, ends: impl Fn(SegmentId) -> Option<(NodeId, NodeId)>) {
    let half = citysim_sim::balance::ZEBRA_WIDTH_M * 0.5 + 0.15;
    let span = junction_zebra_span();
    // Per (segment, node): the drop as metres from the cut away from the
    // node, `(from, to)`.
    let mut at_end: std::collections::HashMap<(SegmentId, NodeId), (f32, f32)> = std::collections::HashMap::new();
    for n in &out.nodes {
        if n.kind != NodeKind::Junction {
            continue;
        }
        if n.ring.is_some() {
            for a in n.arms.iter().filter(|a| !a.style.highway) {
                let (z0, z1) = crate::gfx::ring_geom::ZEBRA_SPAN;
                at_end.insert((a.seg, n.id), (z0 - 0.15, z1 + 0.15));
            }
        } else {
            for (a, z) in n.arms.iter().zip(zebra_arms(n)) {
                if z {
                    // The zebra lies inside the box; the segment carries
                    // the ramp's end up to the cut.
                    at_end.insert((a.seg, n.id), (-(span.1 + 0.15), -(span.0 - 0.15)));
                }
            }
        }
    }
    for s in &mut out.segs {
        let Some(id) = s.id else { continue };
        let len = s.len();
        s.drops = s.zebras.iter().map(|&z| (z - half, z + half)).collect();
        let Some((a, b)) = ends(id) else { continue };
        if let Some(&(lo, hi)) = at_end.get(&(id, a)) {
            s.drops.push((s.s_a + lo, s.s_a + hi));
        }
        if let Some(&(lo, hi)) = at_end.get(&(id, b)) {
            s.drops.push((len - s.s_b - hi, len - s.s_b - lo));
        }
    }
}

pub(super) fn arm_of(a: &ArmCut, kind: RoadKind) -> Arm {
    Arm {
        seg: a.segment,
        dir: Vec2::from(a.dir).normalize_or(Vec2::X),
        center: Vec2::from(a.center),
        kind,
        style: style(kind),
        setback: a.setback,
        stop: a.setback,
    }
}

pub(super) fn angle(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}

/// Hasher input for floats.
pub(super) fn hf<H: Hasher>(h: &mut H, v: f32) {
    v.to_bits().hash(h);
}

pub fn hash_node<H: Hasher>(n: &NodeLayout, h: &mut H) {
    hf(h, n.pos.x);
    hf(h, n.pos.y);
    (n.degree, n.kind == NodeKind::Junction, n.kind == NodeKind::Entry).hash(h);
    n.ring.as_ref().map(|r| (r.size, r.seed)).hash(h);
    for a in &n.arms {
        for v in [a.dir.x, a.dir.y, a.center.x, a.center.y, a.setback] {
            hf(h, v);
        }
        a.kind.hash(h);
        hash_style(&a.style, h);
    }
}

/// Every field of a cross-section.
fn hash_style<H: Hasher>(st: &Style, h: &mut H) {
    for v in [st.h, st.walk, st.median, st.cycle] {
        hf(h, v);
    }
    (st.highway, st.lanes, st.paved, st.centre_line).hash(h);
}

pub fn hash_seg<H: Hasher>(s: &SegLayout, h: &mut H) {
    for (d, p, _) in &s.frame.pts {
        for v in [*d, p.x, p.y] {
            hf(h, v);
        }
    }
    for v in [s.s_a, s.s_b] {
        hf(h, v);
    }
    (s.deg_a, s.deg_b, s.box_a, s.box_b, s.kind).hash(h);
    hash_style(&s.style, h);
    // What is drawn along the road besides its geometry: a kind changed
    // without moving the cuts (a street made narrow between avenues) still
    // changes the kerb bays and pockets (#108).
    for side in &s.bays {
        side.len().hash(h);
        for &(a, b) in side {
            hf(h, a);
            hf(h, b);
        }
    }
    for p in &s.pockets {
        p.is_some().hash(h);
        if let Some((a, b)) = p {
            hf(h, *a);
            hf(h, *b);
        }
    }
    for p in &s.avoid {
        hf(h, p.x);
        hf(h, p.y);
    }
    for &(a, b) in &s.drops {
        hf(h, a);
        hf(h, b);
    }
    for &z in &s.zebras {
        hf(h, z);
    }
}

/// Bucket key for spatial chunks of `size` metres.
pub fn chunk_of(p: Vec2, size: f32) -> IVec2 {
    IVec2::new((p.x / size).floor() as i32, (p.y / size).floor() as i32)
}

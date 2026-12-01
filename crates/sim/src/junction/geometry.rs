//! A junction's geometry: its arms, the movements between them (paths, lanes, turns), which movements conflict and
//! how long each needs to clear.

use super::*;

/// One arm of a junction: an attached segment seen from the node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Arm {
    pub segment: SegmentId,
    /// Unit direction from the node along the segment.
    pub dir: [f32; 2],
    pub kind: RoadKind,
    /// Stop line distance from the node, metres (the box edge).
    pub setback: f32,
    /// Lanes towards the node / away from it.
    pub lanes_in: u8,
    pub lanes_out: u8,
    /// True on the major road of a priority junction (and on every arm of
    /// nodes with fewer than three arms).
    pub major: bool,
    /// Index of the arm straight across, if any.
    pub opposite: Option<u8>,
}

/// A path through a junction box.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Movement {
    /// Arm indices (into the node's `segments`).
    pub from_arm: u8,
    pub to_arm: u8,
    pub from_lane: u8,
    pub to_lane: u8,
    pub turn: Turn,
    /// Made from the lane drivers should use for this turn (the kerb lane
    /// for right turns, the inner lane for left turns, any lane straight
    /// on). The others exist so a car that could not reach that lane in
    /// time turns from where it is.
    pub preferred: bool,
    /// The path, from the stop line on the in-lane to the box edge on the
    /// out-lane, sim metres (lane offsets included).
    pub curve: Curve,
    /// Curve length, metres.
    pub length: f32,
    #[serde(skip)]
    pub(super) arc: ArcTable,
    /// At a roundabout: the way round the ring (`curve` then only joins
    /// its ends; use `pose_at`).
    #[serde(skip)]
    pub(super) ring: Option<std::sync::Arc<crate::roundabout::RingPath>>,
}

impl PartialEq for Movement {
    fn eq(&self, o: &Self) -> bool {
        (
            self.from_arm,
            self.to_arm,
            self.from_lane,
            self.to_lane,
            self.turn,
            self.preferred,
        ) == (o.from_arm, o.to_arm, o.from_lane, o.to_lane, o.turn, o.preferred)
            && self.curve == o.curve
            && self.length == o.length
    }
}

impl Movement {
    /// A movement along `curve`.
    pub(crate) fn cubic(from_arm: u8, to_arm: u8, from_lane: u8, to_lane: u8, turn: Turn, curve: Curve) -> Movement {
        let arc = curve.arc_table();
        let length = curve.length_with(&arc).max(0.5);
        Movement {
            from_arm,
            to_arm,
            from_lane,
            to_lane,
            turn,
            preferred: true,
            curve,
            length,
            arc,
            ring: None,
        }
    }

    /// A movement along the quadratic `p0`, `p1`, `p2` (as a cubic).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn quadratic(
        from_arm: u8,
        to_arm: u8,
        from_lane: u8,
        to_lane: u8,
        turn: Turn,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
    ) -> Movement {
        let curve = Curve::new(
            p0,
            [
                p0[0] + (p1[0] - p0[0]) * (2.0 / 3.0),
                p0[1] + (p1[1] - p0[1]) * (2.0 / 3.0),
            ],
            [
                p2[0] + (p1[0] - p2[0]) * (2.0 / 3.0),
                p2[1] + (p1[1] - p2[1]) * (2.0 / 3.0),
            ],
            p2,
        );
        let arc = curve.arc_table();
        let length = curve.length_with(&arc).max(0.5);
        Movement {
            from_arm,
            to_arm,
            from_lane,
            to_lane,
            turn,
            preferred: true,
            curve,
            length,
            arc,
            ring: None,
        }
    }

    /// A movement round a roundabout along `path`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ring(
        from_arm: u8,
        to_arm: u8,
        from_lane: u8,
        to_lane: u8,
        turn: Turn,
        preferred: bool,
        path: std::sync::Arc<crate::roundabout::RingPath>,
    ) -> Movement {
        let (p0, d0) = path.pose_at(0.0);
        let (p3, d3) = path.pose_at(path.total);
        let h = geom::dist(p0, p3) * 0.4;
        let curve = Curve::new(p0, geom_add(p0, scale(d0, h)), geom_add(p3, scale(d3, -h)), p3);
        Movement {
            from_arm,
            to_arm,
            from_lane,
            to_lane,
            turn,
            preferred,
            curve,
            length: path.total,
            arc: ArcTable::default(),
            ring: Some(path),
        }
    }

    /// The arc table of the curve, if it is not there (a loaded state).
    pub(super) fn restore_arc(&mut self) {
        if self.ring.is_none() && self.arc.cum.is_empty() && !self.curve.is_straight() {
            self.arc = self.curve.arc_table();
        }
    }

    /// Point and unit direction `d` metres along the path (clamped).
    pub fn pose_at(&self, d: f32) -> ([f32; 2], [f32; 2]) {
        if let Some(r) = &self.ring {
            return r.pose_at(d);
        }
        let p = self.curve.pose_at_with(&self.arc, d, 0.0);
        (p.pos, p.dir)
    }

    /// The point `s` metres along the path, continuing straight on beyond
    /// either end (a body reaching out of the box).
    pub fn point_ext(&self, s: f32) -> [f32; 2] {
        if s < 0.0 {
            let (p, d) = self.pose_at(0.0);
            return [p[0] + d[0] * s, p[1] + d[1] * s];
        }
        if s > self.length {
            let (p, d) = self.pose_at(self.length);
            let o = s - self.length;
            return [p[0] + d[0] * o, p[1] + d[1] * o];
        }
        self.pose_at(s).0
    }

    /// The body of a vehicle `half` metres long each way from its
    /// reference point `s` along the path: centre and unit direction of the
    /// chord between its front and its rear, both on the path.
    pub fn chord_at(&self, s: f32, half: f32) -> ([f32; 2], [f32; 2]) {
        let f = self.point_ext(s + half);
        let r = self.point_ext(s - half);
        // (`geom::unit_or`, the fallback worked out only when it is needed.)
        let d = geom::sub(f, r);
        let dir = if geom::dot(d, d) < 1e-8 {
            self.pose_at(s.clamp(0.0, self.length)).1
        } else {
            geom::unit_or(d, [0.0, 0.0])
        };
        ([(f[0] + r[0]) * 0.5, (f[1] + r[1]) * 0.5], dir)
    }

    /// The way round a roundabout (`None` at other junctions).
    pub fn ring_path(&self) -> Option<&crate::roundabout::RingPath> {
        self.ring.as_deref()
    }

    /// Points along the path every `step` metres, its end included
    /// (renderers: a ring movement is not one curve).
    pub fn points(&self, step: f32) -> Vec<[f32; 2]> {
        let mut out = Vec::new();
        let mut d = 0.0;
        while d < self.length {
            out.push(self.pose_at(d).0);
            d += step.max(0.1);
        }
        out.push(self.pose_at(self.length).0);
        out
    }
}

/// Unit direction from `n` along segment `s`.
pub(crate) fn arm_dir(roads: &RoadNetwork, n: NodeId, s: SegmentId) -> [f32; 2] {
    roads.segments[s].dir_from(n)
}

/// Pose `d` metres from node `n` along segment `s`, direction away from
/// the node.
pub(super) fn arm_pose(roads: &RoadNetwork, n: NodeId, s: SegmentId, d: f32) -> crate::curve::Pose {
    let seg = &roads.segments[s];
    seg.pose_dir(seg.a == n, d, 0.0)
}

/// Right of travel direction `d`.
pub fn right_of(d: [f32; 2]) -> [f32; 2] {
    [-d[1], d[0]]
}

/// Monotone stand-in for the angle of `v` (0..4 around the circle), using
/// only exact arithmetic.
pub(super) fn pseudo_angle(v: [f32; 2]) -> f32 {
    let (x, y) = (v[0], v[1]);
    let s = x.abs() + y.abs();
    if s == 0.0 {
        return 0.0;
    }
    if y >= 0.0 {
        if x >= 0.0 { y / s } else { 1.0 - x / s }
    } else if x < 0.0 {
        2.0 - y / s
    } else {
        3.0 + x / s
    }
}

pub(crate) fn classify_turn(din: [f32; 2], dout: [f32; 2]) -> Turn {
    classify(din, dout)
}

pub(super) fn classify(din: [f32; 2], dout: [f32; 2]) -> Turn {
    let dt = geom::dot(din, dout);
    if dt > 0.75 {
        Turn::Straight
    } else if geom::cross(din, dout) > 0.0 {
        Turn::Right
    } else {
        Turn::Left
    }
}

/// Where two lines `p + t d` and `q + s e` meet, if not parallel.
pub(super) fn intersect(p: [f32; 2], d: [f32; 2], q: [f32; 2], e: [f32; 2]) -> Option<[f32; 2]> {
    let den = geom::cross(d, e);
    if den.abs() < 1e-4 {
        return None;
    }
    let t = geom::cross(geom::sub(q, p), e) / den;
    Some([p[0] + d[0] * t, p[1] + d[1] * t])
}

/// Build arms and movements of node `n` (any degree).
pub(crate) fn build_geometry(roads: &RoadNetwork, n: NodeId) -> (Vec<Arm>, Vec<Movement>) {
    let node = &roads.nodes[n];
    let deg = node.segments.len();
    let mut arms: Vec<Arm> = node
        .segments
        .iter()
        .map(|&s| {
            let seg = &roads.segments[s];
            Arm {
                segment: s,
                dir: arm_dir(roads, n, s),
                kind: seg.kind,
                setback: 0.0,
                lanes_in: seg.lane_count(),
                lanes_out: seg.lane_count(),
                major: true,
                opposite: None,
            }
        })
        .collect();
    // Opposite pairs, greedily by straightness.
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for i in 0..deg {
        for j in i + 1..deg {
            let d = geom::dot(arms[i].dir, arms[j].dir);
            if d < -0.85 {
                pairs.push((d, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (_, i, j) in pairs {
        if arms[i].opposite.is_none() && arms[j].opposite.is_none() {
            arms[i].opposite = Some(j as u8);
            arms[j].opposite = Some(i as u8);
        }
    }
    // Setbacks: clear the carriageways of the other arms.
    for i in 0..deg {
        let mut sb: f32 = 0.0;
        for j in 0..deg {
            if i == j || arms[i].opposite == Some(j as u8) {
                continue;
            }
            let (di, dj) = (arms[i].dir, arms[j].dir);
            let sin = geom::cross(di, dj).abs().max(0.3);
            let cos = geom::dot(di, dj).abs();
            let need = (arms[j].kind.half_width_m() + arms[i].kind.half_width_m() * cos) / sin;
            // Junctions leave room for a pedestrian crossing; a bend only
            // needs its kerb radius.
            let margin = if deg >= 3 {
                balance::JUNCTION_MARGIN_M
            } else {
                balance::BEND_MARGIN_M
            };
            sb = sb.max(need + margin);
        }
        let len = roads.segments[arms[i].segment].length;
        let cap = 3.0 * arms.iter().map(|a| a.kind.half_width_m()).fold(0.0, f32::max) + 2.0;
        arms[i].setback = sb.min(cap).min(len * 0.4);
    }
    // Curved arms: the formula above uses the directions at the node. Push
    // each stop line out until it clears the other arms' carriageways
    // along their real curves.
    if deg >= 2 && node.segments.iter().any(|&s| !roads.segments[s].curve.is_straight()) {
        for i in 0..deg {
            let len = roads.segments[arms[i].segment].length;
            let cap = (len * 0.4).max(arms[i].setback);
            let hw = arms[i].kind.half_width_m();
            let clear = |sb: f32| {
                let p = arm_pose(roads, n, arms[i].segment, sb);
                let r = right_of(p.dir);
                let probes = [
                    p.pos,
                    [p.pos[0] + r[0] * hw, p.pos[1] + r[1] * hw],
                    [p.pos[0] - r[0] * hw, p.pos[1] - r[1] * hw],
                ];
                (0..deg).all(|j| {
                    if j == i || arms[i].opposite == Some(j as u8) {
                        return true;
                    }
                    let seg = &roads.segments[arms[j].segment];
                    let need = arms[j].kind.half_width_m() + 0.3;
                    probes.iter().all(|&q| seg.nearest(q).1 >= need)
                })
            };
            let mut sb = arms[i].setback;
            while sb < cap && !clear(sb) {
                sb = (sb + 0.5).min(cap);
            }
            arms[i].setback = sb;
        }
    }
    // A slight kink between two pieces of road (curves joined at an angle):
    // a bend box long enough for cars side by side to turn on concentric
    // curves (twice the half-width times the tangent of half the kink),
    // instead of swinging round at the node.
    if deg == 2 {
        let (d0, d1) = (arms[0].dir, arms[1].dir);
        let cos = -geom::dot(d0, d1);
        if cos > 0.0 && cos < balance::BEND_KINK_COS {
            let half_tan = geom::cross(d0, d1).abs() / (1.0 + cos);
            let hw = arms[0].kind.half_width_m().max(arms[1].kind.half_width_m());
            let need = 2.0 * hw * half_tan + balance::BEND_MARGIN_M;
            for a in arms.iter_mut() {
                let len = roads.segments[a.segment].length;
                a.setback = a.setback.max(need.min(len * 0.4));
            }
        }
    }
    // A road that changes width or kind without a junction (a lane ends,
    // or the lanes move sideways: the highway becoming an avenue, an avenue
    // continuing as a street): a short merge box, so
    // cars waiting to merge stop clear of the stream they join and the
    // merge runs along a curve instead of a sideways jump.
    if deg == 2 && (arms[0].lanes_in != arms[1].lanes_in || arms[0].kind != arms[1].kind) {
        for a in arms.iter_mut() {
            let len = roads.segments[a.segment].length;
            a.setback = (balance::LANE_MERGE_TAPER_M * 0.5).min(len * 0.4);
        }
    }
    // Turn pockets: an avenue approach into a junction with a left turn
    // gets a pocket lane (lane `lanes_in`, in the median) for its left
    // turns and U-turns. Whether the block is long enough for one is
    // decided with both ends' stop lines known (`pocket_lengths`); without
    // room the pocket's movements are simply never used.
    let pocket: Vec<bool> = (0..deg)
        .map(|i| {
            deg >= 3
                && arms[i].kind.pocket_lane().is_some()
                && arms[i].lanes_in >= 2
                && (0..deg).any(|j| j != i && classify([-arms[i].dir[0], -arms[i].dir[1]], arms[j].dir) == Turn::Left)
        })
        .collect();
    // Movements.
    let mut movements = Vec::new();
    let on_highway = arms.iter().any(|a| a.kind == RoadKind::Highway) && arms.iter().any(|a| a.kind.is_ramp());
    for i in 0..deg {
        for j in 0..deg {
            let (a, b) = (&arms[i], &arms[j]);
            let din = [-a.dir[0], -a.dir[1]];
            let dout = b.dir;
            let turn = if i == j { Turn::UTurn } else { classify(din, dout) };
            // Where a ramp meets the highway (#115): off the highway onto a
            // ramp on its right (diverge, from the kerb lane), from a ramp
            // into the direction that has it on the right (merge, into the
            // kerb lane), straight on along the highway. With no bridges, a
            // ramp's traffic may also cross to the far carriageway and the
            // far carriageway turn onto it, giving way like any minor road;
            // nothing turns back and no ramp leads into another.
            let ramp = |k: &Arm| k.kind.is_ramp();
            let hw = |k: &Arm| k.kind == RoadKind::Highway;
            if on_highway && (i == j || (ramp(a) && ramp(b))) {
                continue;
            }
            let merge = on_highway && ramp(a) && hw(b) && geom::cross(dout, a.dir) > 0.0;
            let diverge = on_highway && hw(a) && ramp(b) && geom::cross(din, b.dir) > 0.0;
            let (ni, no) = (a.lanes_in, b.lanes_out);
            // (from lane, to lane, preferred)
            // Turning lanes keep their order (a double turn: kerb lane to
            // kerb lane, inner to inner), so neighbouring lanes turning
            // together do not cut across each other; lefts line up from
            // the inner side, rights from the kerb.
            let mut lanes: Vec<(u8, u8, bool)> = match turn {
                Turn::Right => (0..ni).map(|l| (l, l.min(no - 1), l == 0)).collect(),
                Turn::Left => (0..ni)
                    .map(|l| (l, (l + no).saturating_sub(ni).min(no - 1), l == ni - 1))
                    .collect(),
                Turn::UTurn => (0..ni).map(|l| (l, no - 1, l == ni - 1)).collect(),
                Turn::Straight => (0..ni).map(|l| (l, l.min(no - 1), true)).collect(),
            };
            // From the pocket: left turns into the inner out-lane, U-turns.
            if pocket[i] && matches!(turn, Turn::Left | Turn::UTurn) {
                lanes.push((ni, no - 1, true));
            }
            // A merge joins the highway's kerb lane, a diverge leaves from it.
            if merge {
                lanes = (0..ni).map(|l| (l, 0, true)).collect();
            } else if diverge {
                lanes = vec![(0, 0, true)];
            }
            // Stop line and box edge on the arms' centre lines, and the
            // travel directions there (the arms may be curved).
            let line_a = arm_pose(roads, n, a.segment, a.setback);
            let line_b = arm_pose(roads, n, b.segment, b.setback);
            let din = [-line_a.dir[0], -line_a.dir[1]];
            let dout = line_b.dir;
            for (fl, tl, preferred) in lanes {
                let mut p0 = geom_add(line_a.pos, scale(right_of(din), a.kind.lane_offset_m(fl)));
                let mut p2 = geom_add(line_b.pos, scale(right_of(dout), b.kind.lane_offset_m(tl)));
                // A smooth join without a box: a short straight hop along
                // the road (a path of no length has no direction to draw a
                // car by).
                if turn != Turn::UTurn && geom::dist(p0, p2) < 0.05 {
                    p0 = geom_add(p0, scale(din, -0.25));
                    p2 = geom_add(p2, scale(dout, 0.25));
                }
                let span = geom::dist(p0, p2);
                let meet =
                    intersect(p0, din, p2, dout).filter(|q| geom::dist(*q, p0) <= span && geom::dist(*q, p2) <= span);
                let mut m = match (turn, meet) {
                    (Turn::UTurn, _) => {
                        // Loop around the node.
                        let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
                        let p1 = geom_add(mid, scale(din, a.kind.half_width_m() + 2.0));
                        Movement::quadratic(i as u8, j as u8, fl, tl, turn, p0, p1, p2)
                    }
                    // The quadratic through the lane lines' meeting point.
                    (_, Some(p1)) => Movement::quadratic(i as u8, j as u8, fl, tl, turn, p0, p1, p2),
                    // Lanes side by side (a merge box, a lane shift): an S
                    // leaving and joining each lane along it.
                    (_, None) => Movement::cubic(
                        i as u8,
                        j as u8,
                        fl,
                        tl,
                        turn,
                        Curve::new(
                            p0,
                            geom_add(p0, scale(din, span / 3.0)),
                            geom_add(p2, scale(dout, -span / 3.0)),
                            p2,
                        ),
                    ),
                };
                m.preferred = preferred;
                movements.push(m);
            }
        }
    }
    (arms, movements)
}

pub(super) fn geom_add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

pub(super) fn scale(a: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] * k, a[1] * k]
}

/// Where the body of a vehicle on a movement is as it crosses the box: its
/// chord poses every [`SWEEP_STEP_M`] from its point at the stop line to
/// its rear leaving the box, and the box round all of them.
pub(crate) struct Sweep {
    /// (metres along, centre, unit direction).
    pub poses: Vec<(f32, [f32; 2], [f32; 2])>,
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// The poses in runs of [`CHUNK`]: the box round the centres of each,
    /// so a search skips runs no body can reach (the answers are the same).
    chunks: Vec<([f32; 2], [f32; 2])>,
    /// The box round all the centres.
    centres: ([f32; 2], [f32; 2]),
    /// The body the poses are of, and per run of [`CHUNK`] poses a box
    /// along the run round every body in it (`Obb`).
    body: crate::drive::Body,
    obbs: Vec<Obb>,
}

/// A box round the bodies of a run of poses, along the direction of its
/// middle pose: `u`, its normal `n`, and the bodies' extent along each
/// (`[min, max]` of the corners' projections).
#[derive(Debug, Clone, Copy)]
struct Obb {
    u: [f32; 2],
    n: [f32; 2],
    along: [f32; 2],
    across: [f32; 2],
}

/// How far apart a body and a run's box must be along an axis before the
/// run is skipped: far beyond rounding, so every pair in it would test as
/// apart too (two rectangles a gap `g` apart are at least `g / sqrt(2)`
/// apart along one of their own sides' normals, which the pair test tries).
const OBB_GAP_M: f32 = 0.05;

impl Obb {
    fn of(poses: &[(f32, [f32; 2], [f32; 2])], body: crate::drive::Body) -> Obb {
        let mid = poses[poses.len() / 2].2;
        let u = geom::unit_or(mid, [1.0, 0.0]);
        let n = [-u[1], u[0]];
        let mut along = [f32::INFINITY, f32::NEG_INFINITY];
        let mut across = [f32::INFINITY, f32::NEG_INFINITY];
        for &(_, c, d) in poses {
            let r = [-d[1], d[0]];
            for (a, b) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let p = [
                    c[0] + d[0] * body.half_len * a + r[0] * body.half_w * b,
                    c[1] + d[1] * body.half_len * a + r[1] * body.half_w * b,
                ];
                let (x, y) = (geom::dot(p, u), geom::dot(p, n));
                along = [along[0].min(x), along[1].max(x)];
                across = [across[0].min(y), across[1].max(y)];
            }
        }
        Obb { u, n, along, across }
    }

    /// Is the box `(c, d, hl, hw)` clearly apart from this one?
    fn apart(&self, c: [f32; 2], d: [f32; 2], hl: f32, hw: f32) -> bool {
        let r = [-d[1], d[0]];
        for axis in [d, r, self.u, self.n] {
            let mid = geom::dot(c, axis);
            let ext = hl * geom::dot(d, axis).abs() + hw * geom::dot(r, axis).abs();
            let (pu, pn) = (geom::dot(self.u, axis), geom::dot(self.n, axis));
            let xs = [self.along[0] * pu, self.along[1] * pu];
            let ys = [self.across[0] * pn, self.across[1] * pn];
            let lo = xs[0].min(xs[1]) + ys[0].min(ys[1]);
            let hi = xs[0].max(xs[1]) + ys[0].max(ys[1]);
            if mid - ext > hi + OBB_GAP_M || mid + ext < lo - OBB_GAP_M {
                return true;
            }
        }
        false
    }
}

/// Poses per run of [`Sweep::chunks`].
const CHUNK: usize = 8;

/// Squared distance from `c` to the box `(lo, hi)` (0 inside).
fn box_d2(c: [f32; 2], (lo, hi): ([f32; 2], [f32; 2])) -> f32 {
    let dx = (lo[0] - c[0]).max(c[0] - hi[0]).max(0.0);
    let dy = (lo[1] - c[1]).max(c[1] - hi[1]).max(0.0);
    dx * dx + dy * dy
}

/// The box round some centres.
fn centre_box(p: &[(f32, [f32; 2], [f32; 2])]) -> ([f32; 2], [f32; 2]) {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for (_, c, _) in p {
        for k in 0..2 {
            lo[k] = lo[k].min(c[k]);
            hi[k] = hi[k].max(c[k]);
        }
    }
    (lo, hi)
}

/// Spacing of a [`Sweep`]'s poses, metres.
pub(crate) const SWEEP_STEP_M: f32 = 0.5;

/// Room kept between bodies in the junction tables beyond their real size
/// (lengthwise: half a sweep step; sideways), metres each.
pub(crate) const SWEEP_MARGIN_LEN_M: f32 = 0.35;
pub(crate) const SWEEP_MARGIN_W_M: f32 = 0.15;

impl Sweep {
    pub(crate) fn of(m: &Movement, body: crate::drive::Body) -> Sweep {
        Sweep::of_range(m, body, m.length + body.half_len)
    }

    /// The poses up to `end` metres along.
    pub(crate) fn of_range(m: &Movement, body: crate::drive::Body, end: f32) -> Sweep {
        // (A movement of no sane length, as a damaged save may hold: no
        // poses.)
        let end = if end.is_finite() { end.clamp(0.0, 1_000.0) } else { 0.0 };
        let n = (end / SWEEP_STEP_M).ceil().max(1.0) as usize;
        let poses: Vec<(f32, [f32; 2], [f32; 2])> = (0..=n)
            .map(|k| {
                let s = (k as f32 * SWEEP_STEP_M).min(end);
                let (c, d) = m.chord_at(s, body.half_len);
                (s, c, d)
            })
            .collect();
        let r = (body.half_len * body.half_len + body.half_w * body.half_w).sqrt();
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for (_, c, _) in &poses {
            for k in 0..2 {
                min[k] = min[k].min(c[k] - r);
                max[k] = max[k].max(c[k] + r);
            }
        }
        let chunks = poses.chunks(CHUNK).map(centre_box).collect();
        let centres = centre_box(&poses);
        let finite = poses
            .iter()
            .all(|(s, c, d)| s.is_finite() && c.iter().chain(d).all(|v| v.is_finite()));
        let obbs = if finite {
            poses.chunks(CHUNK).map(|p| Obb::of(p, body)).collect()
        } else {
            Vec::new()
        };
        Sweep {
            poses,
            min,
            max,
            chunks,
            centres,
            body,
            obbs,
        }
    }

    /// The last of this sweep's poses (index) for which `meets(k, j)` holds
    /// for some pose `j` of `o` that is `behind` metres or more further
    /// back along `o` than pose `k` here (infinite: any), where `meets` can
    /// only hold for centres closer than the square root of `reach2`. Runs
    /// of `o`'s poses no such centre reaches, or all too far along, are
    /// skipped: the answer is that of trying every pair.
    /// `me`: the body at this sweep's poses (a run of `o`'s whose box
    /// is clearly apart from it is skipped, when `o`'s boxes are of the
    /// body `meets` tries there: `them`).
    fn last_where(
        &self,
        o: &Sweep,
        behind: f32,
        reach2: f32,
        (me, them): (crate::drive::Body, crate::drive::Body),
        meets: impl Fn((f32, [f32; 2], [f32; 2]), (f32, [f32; 2], [f32; 2])) -> bool,
    ) -> Option<usize> {
        let obbs = (o.body == them && o.obbs.len() == o.chunks.len()).then_some(&o.obbs);
        // Skipped only clearly beyond the reach: rounding in the distance
        // of a pair (computed as the pair test does) cannot bring it back.
        let skip = reach2 * 1.001 + 1e-3;
        (0..self.poses.len()).rev().find(|&k| {
            let p = self.poses[k];
            let (s, c, _) = p;
            if box_d2(c, o.centres) > skip {
                return false;
            }
            for (ci, &b) in o.chunks.iter().enumerate() {
                let start = ci * CHUNK;
                // Poses are in order along the way: this run and every
                // later one start beyond `s - behind`.
                if behind.is_finite() && o.poses[start].0 > s - behind {
                    return false;
                }
                if box_d2(c, b) > skip {
                    continue;
                }
                if let Some(obbs) = obbs
                    && obbs[ci].apart(c, p.2, me.half_len, me.half_w)
                {
                    continue;
                }
                let end = (start + CHUNK).min(o.poses.len());
                if o.poses[start..end].iter().any(|&q| meets(p, q)) {
                    return true;
                }
            }
            false
        })
    }

    fn apart(&self, o: &Sweep) -> bool {
        self.max[0] < o.min[0] || o.max[0] < self.min[0] || self.max[1] < o.min[1] || o.max[1] < self.min[1]
    }

    /// The last of this sweep's poses (index) whose body touches any of
    /// `o`'s, both bodies `body`.
    pub(crate) fn last_meeting(&self, o: &Sweep, body: crate::drive::Body) -> Option<usize> {
        self.last_meeting_behind(o, body, f32::INFINITY)
    }

    /// The last of this sweep's poses (index) where a body `me` touches
    /// body `them` at any of `o`'s poses at least `behind` metres further
    /// back along its own path than this one (infinite: anywhere).
    pub(crate) fn last_meeting_with(
        &self,
        me: crate::drive::Body,
        o: &Sweep,
        them: crate::drive::Body,
        behind: f32,
    ) -> Option<usize> {
        if self.apart(o) {
            return None;
        }
        let reach = {
            let r = (me.half_len * me.half_len + me.half_w * me.half_w).sqrt()
                + (them.half_len * them.half_len + them.half_w * them.half_w).sqrt();
            r * r
        };
        self.last_where(o, behind, reach, (me, them), |(s, c, d), (so, q, e)| {
            let t = geom::sub(q, c);
            (behind.is_infinite() || so <= s - behind)
                && geom::dot(t, t) < reach
                && geom::boxes_overlap((c, d, me.half_len, me.half_w), (q, e, them.half_len, them.half_w))
        })
    }

    /// [`Sweep::last_meeting`] with `o`'s car at least `behind` metres
    /// further back along its own path than this one (a car from the same
    /// lane following onto another movement).
    pub(crate) fn last_meeting_behind(&self, o: &Sweep, body: crate::drive::Body, behind: f32) -> Option<usize> {
        if self.apart(o) {
            return None;
        }
        let (hl, hw) = (body.half_len, body.half_w);
        let reach = 4.0 * (hl * hl + hw * hw);
        self.last_where(o, behind, reach, (body, body), |(s, c, d), (so, q, e)| {
            let t = geom::sub(q, c);
            (behind.is_infinite() || so <= s - behind)
                && geom::dot(t, t) < reach
                && geom::boxes_overlap((c, d, hl, hw), (q, e, hl, hw))
        })
    }

    /// [`Sweep::last_meeting_with`] trying every pair of poses (the
    /// reference the pruned search is checked against).
    #[cfg(test)]
    pub(crate) fn last_meeting_with_all(
        &self,
        me: crate::drive::Body,
        o: &Sweep,
        them: crate::drive::Body,
        behind: f32,
    ) -> Option<usize> {
        if self.apart(o) {
            return None;
        }
        let reach = {
            let r = (me.half_len * me.half_len + me.half_w * me.half_w).sqrt()
                + (them.half_len * them.half_len + them.half_w * them.half_w).sqrt();
            r * r
        };
        (0..self.poses.len()).rev().find(|&k| {
            let (s, c, d) = self.poses[k];
            o.poses.iter().any(|&(so, q, e)| {
                let t = geom::sub(q, c);
                (behind.is_infinite() || so <= s - behind)
                    && geom::dot(t, t) < reach
                    && geom::boxes_overlap((c, d, me.half_len, me.half_w), (q, e, them.half_len, them.half_w))
            })
        })
    }
}

/// The body the tables of `long` vehicles are laid out for, margins
/// included.
pub(crate) fn table_body(tier: u8) -> crate::drive::Body {
    let b = match tier {
        0 => crate::drive::Body::CAR_TABLE,
        1 => crate::drive::Body::VAN_TABLE,
        _ => crate::drive::Body::LONG_TABLE,
    };
    b.grown(SWEEP_MARGIN_LEN_M, SWEEP_MARGIN_W_M)
}

/// Conflict bit sets for `movements` around `node_pos`, and the
/// [`JunctionState::clear_after`] table, for vehicles of `body`. Two
/// movements conflict when cars on them could touch: their paths cross,
/// they merge into one lane, one is a U-turn (one at a time even on the
/// same U-turn), or the bodies swept along them meet anywhere in the box (a
/// turn sweeping past a neighbouring lane, opposite left turns in a small
/// box, side by side round a tight bend). Movements from one lane share its
/// queue and do not conflict. Only products, sums and square roots: the
/// same on every machine.
///
/// `ways[arm]`: the arm is a pedestrian street's one way (#114). A car
/// leaving it and one turning into it pass side by side on its 4 m as they
/// do on the street itself: between those two the bodies are taken at their
/// real size, without the table's margins.
#[cfg(test)]
pub(crate) fn build_tables(movements: &[Movement], ways: &[bool]) -> Vec<(Vec<u128>, Vec<f32>)> {
    let mut out: Vec<Option<(Vec<u128>, Vec<f32>)>> = (0..9).map(|_| None).collect();
    for ta in 0..3u8 {
        for tb in ta..3u8 {
            let (x, y) = tier_tables(movements, ways, ta, tb);
            out[(tb * 3 + ta) as usize] = Some(y);
            out[(ta * 3 + tb) as usize] = Some(x);
        }
    }
    out.into_iter().map(|t| t.expect("every pair of tiers")).collect()
}

/// One table of [`build_tables`]: conflict bits and clear distances.
pub(crate) type TierTable = (Vec<u128>, Vec<f32>);

/// The tables of [`build_tables`] for vehicles of tiers `ta` and `tb`
/// (`ta * 3 + tb`, then `tb * 3 + ta`: the same one twice when the tiers
/// are equal), worked out alone: each is what the whole build gives it.
pub(crate) fn tier_tables(movements: &[Movement], ways: &[bool], ta: u8, tb: u8) -> (TierTable, TierTable) {
    let n = movements.len().min(128);
    let bodies = [table_body(0), table_body(1), table_body(2)];
    let tiers: Vec<usize> = if ta == tb {
        vec![ta as usize]
    } else {
        vec![ta as usize, tb as usize]
    };
    let mut sweeps: [Vec<Sweep>; 3] = Default::default();
    for &t in &tiers {
        sweeps[t] = movements.iter().take(n).map(|m| Sweep::of(m, bodies[t])).collect();
    }
    // Bodies at their real size where cars pass in and out of a pedestrian
    // street's way (`ways`).
    let raw_bodies = [
        crate::drive::Body::CAR_TABLE,
        crate::drive::Body::VAN_TABLE,
        crate::drive::Body::LONG_TABLE,
    ];
    let any_way = ways.iter().any(|&w| w);
    let mut raw: [Vec<Sweep>; 3] = Default::default();
    if any_way {
        for &t in &tiers {
            raw[t] = movements.iter().take(n).map(|m| Sweep::of(m, raw_bodies[t])).collect();
        }
    }
    let way = |arm: u8| ways.get(arm as usize).copied().unwrap_or(false);
    let fresh = || -> TierTable { (vec![0u128; n], vec![f32::INFINITY; n * n]) };
    // Index 0: tiers (ta, tb); 1: (tb, ta).
    let mut tables = [fresh(), fresh()];
    let slot = |x: usize, y: usize| -> usize { if x == ta as usize && y == tb as usize { 0 } else { 1 } };
    let pairs: Vec<(usize, usize)> = if ta == tb {
        vec![(ta as usize, ta as usize)]
    } else {
        vec![(ta as usize, tb as usize), (tb as usize, ta as usize)]
    };
    for i in 0..n {
        let a = &movements[i];
        if a.turn == Turn::UTurn {
            for t in tables.iter_mut() {
                t.0[i] |= 1 << i;
            }
        }
        for j in i + 1..n {
            let b = &movements[j];
            let same_in = a.from_arm == b.from_arm && a.from_lane == b.from_lane;
            let uturn = a.turn == Turn::UTurn || b.turn == Turn::UTurn;
            let same_out = a.to_arm == b.to_arm && a.to_lane == b.to_lane;
            // In and out of one pedestrian street's way.
            let mouth = any_way
                && !uturn
                && ((a.to_arm == b.from_arm && way(a.to_arm)) || (a.from_arm == b.to_arm && way(a.from_arm)));
            for &(ti, tj) in &pairs {
                let (si, sj, bi, bj) = if mouth {
                    (&raw[ti][i], &raw[tj][j], raw_bodies[ti], raw_bodies[tj])
                } else {
                    (&sweeps[ti][i], &sweeps[tj][j], bodies[ti], bodies[tj])
                };
                let (meet_ij, meet_ji, c) = meeting(si, bi, sj, bj, same_in, uturn, same_out, Sweep::last_meeting_with);
                if !c {
                    continue;
                }
                let (x, y) = (slot(ti, tj), slot(tj, ti));
                tables[x].0[i] |= 1 << j;
                tables[y].0[j] |= 1 << i;
                if same_in && !uturn {
                    tables[x].1[i * n + j] = 0.0;
                    tables[y].1[j * n + i] = 0.0;
                } else {
                    tables[x].1[i * n + j] = clear_at(si, meet_ij, same_out);
                    tables[y].1[j * n + i] = clear_at(sj, meet_ji, same_out);
                }
            }
        }
    }
    let [x, y] = tables;
    if ta == tb { (x.clone(), x) } else { (x, y) }
}

type MeetFn = fn(&Sweep, crate::drive::Body, &Sweep, crate::drive::Body, f32) -> Option<usize>;

/// Where two movements' sweeps meet (see [`build_tables`]): the last pose
/// of each that touches the other, and whether they conflict.
#[allow(clippy::too_many_arguments)]
fn meeting(
    si: &Sweep,
    bi: crate::drive::Body,
    sj: &Sweep,
    bj: crate::drive::Body,
    same_in: bool,
    uturn: bool,
    same_out: bool,
    meet: MeetFn,
) -> (Option<usize>, Option<usize>, bool) {
    if same_in && !uturn {
        // One queue: they meet if a car following onto the other movement
        // a body length behind could touch the one ahead.
        let gap = bi.half_len + bj.half_len;
        let ij = meet(si, bi, sj, bj, gap);
        let ji = meet(sj, bj, si, bi, gap);
        (ij, ji, ij.is_some() || ji.is_some())
    } else {
        let ij = meet(si, bi, sj, bj, f32::INFINITY);
        let c = same_out || uturn || ij.is_some();
        let ji = if c { meet(sj, bj, si, bi, f32::INFINITY) } else { None };
        (ij, ji, c)
    }
}

/// The tables as they were built before they were split by tiers, trying
/// every pair of poses (the reference [`build_tables`] is checked against).
#[cfg(test)]
pub(crate) fn build_tables_all(movements: &[Movement], ways: &[bool]) -> Vec<(Vec<u128>, Vec<f32>)> {
    let n = movements.len().min(128);
    let bodies = [table_body(0), table_body(1), table_body(2)];
    let sweeps: Vec<[Sweep; 3]> = movements
        .iter()
        .take(n)
        .map(|m| bodies.map(|b| Sweep::of(m, b)))
        .collect();
    let raw_bodies = [
        crate::drive::Body::CAR_TABLE,
        crate::drive::Body::VAN_TABLE,
        crate::drive::Body::LONG_TABLE,
    ];
    let raw: Option<Vec<[Sweep; 3]>> = ways.iter().any(|&w| w).then(|| {
        movements
            .iter()
            .take(n)
            .map(|m| raw_bodies.map(|b| Sweep::of(m, b)))
            .collect()
    });
    let way = |arm: u8| ways.get(arm as usize).copied().unwrap_or(false);
    let mut tables: Vec<(Vec<u128>, Vec<f32>)> = (0..9).map(|_| (vec![0u128; n], vec![f32::INFINITY; n * n])).collect();
    for i in 0..n {
        let a = &movements[i];
        if a.turn == Turn::UTurn {
            for t in tables.iter_mut() {
                t.0[i] |= 1 << i;
            }
        }
        for j in i + 1..n {
            let b = &movements[j];
            let same_in = a.from_arm == b.from_arm && a.from_lane == b.from_lane;
            let uturn = a.turn == Turn::UTurn || b.turn == Turn::UTurn;
            let same_out = a.to_arm == b.to_arm && a.to_lane == b.to_lane;
            // In and out of one pedestrian street's way.
            let mouth =
                !uturn && ((a.to_arm == b.from_arm && way(a.to_arm)) || (a.from_arm == b.to_arm && way(a.from_arm)));
            for ta in 0..3 {
                for tb in 0..3 {
                    let (si, sj, bi, bj) = match &raw {
                        Some(r) if mouth => (&r[i][ta], &r[j][tb], raw_bodies[ta], raw_bodies[tb]),
                        _ => (&sweeps[i][ta], &sweeps[j][tb], bodies[ta], bodies[tb]),
                    };
                    let (meet_ij, meet_ji, c) =
                        meeting(si, bi, sj, bj, same_in, uturn, same_out, Sweep::last_meeting_with_all);
                    if !c {
                        continue;
                    }
                    let (x, y) = (ta * 3 + tb, tb * 3 + ta);
                    tables[x].0[i] |= 1 << j;
                    tables[y].0[j] |= 1 << i;
                    if same_in && !uturn {
                        tables[x].1[i * n + j] = 0.0;
                        tables[y].1[j * n + i] = 0.0;
                    } else {
                        tables[x].1[i * n + j] = clear_at(si, meet_ij, same_out);
                        tables[y].1[j * n + i] = clear_at(sj, meet_ji, same_out);
                    }
                }
            }
        }
    }
    tables
}

/// An in-lane's waiting spot: arm, lane, point, direction, taken from a
/// U-turn (`build_wait_limits`).
type WaitSpot = (u8, u8, [f32; 2], [f32; 2], bool);

/// The in-lanes of a junction (arm, lane) as its movements start from
/// them, and for each movement and in-lane how far behind its stop line a
/// waiting vehicle's front must stay while a long vehicle on that movement
/// is in the box (0: no further than usual): `limits[m * lanes.len() + l]`.
/// A lorry turning sweeps further across than a car; cars waiting at other
/// arms keep out of its way. Also which movements long vehicles make
/// (`lanes_in`: in-lanes by arm, a turn pocket beyond them): the preferred
/// ones (any, between arms with none preferred), never from a pocket, and
/// left from the inner lane where the arm has a pocket (as
/// `drive::rules::next_turn` chooses); the set-back stop lines are laid out
/// for those (`lane_holds`), the rest (a lorry that could not reach its
/// lane) wait for the lanes they sweep (`JunctionState::sweep_hold`).
/// Long vehicles make no movement to or from a pedestrian street (deliveries
/// there come by van: `traffic::class`).
pub(crate) fn build_wait_limits(movements: &[Movement], arms: &[Arm]) -> (Vec<(u8, u8)>, Vec<f32>, Vec<bool>) {
    let lanes_of = |arm: u8| arms.get(arm as usize).map_or(u8::MAX, |a| a.lanes_in);
    let lorries = |arm: u8| arms.get(arm as usize).is_none_or(|a| !a.kind.pedestrian());
    let pocket = |arm: u8| {
        movements
            .iter()
            .any(|m| m.from_arm == arm && m.from_lane >= lanes_of(arm))
    };
    let long_makes = |m: &Movement| {
        let n = lanes_of(m.from_arm);
        if m.from_lane >= n || !lorries(m.from_arm) || !lorries(m.to_arm) {
            return false;
        }
        let any_preferred = movements
            .iter()
            .any(|o| o.from_arm == m.from_arm && o.to_arm == m.to_arm && o.preferred && o.from_lane < 8);
        m.preferred || !any_preferred || (m.turn == Turn::Left && m.from_lane + 1 == n && pocket(m.from_arm))
    };
    // Where a vehicle waits in each in-lane: at the start of a movement from
    // it, facing along the lane (a U-turn starts turned already: one only
    // where the lane has no other movement).
    let mut lanes: Vec<WaitSpot> = Vec::new();
    for m in movements {
        if m.ring_path().is_some() {
            continue;
        }
        let uturn = m.turn == Turn::UTurn;
        let (p, d) = m.pose_at(0.0);
        match lanes.iter_mut().find(|l| (l.0, l.1) == (m.from_arm, m.from_lane)) {
            Some(l) if l.4 && !uturn => *l = (m.from_arm, m.from_lane, p, d, false),
            Some(_) => {}
            None => lanes.push((m.from_arm, m.from_lane, p, d, uturn)),
        }
    }
    // The long vehicle at its real width (the margin is lengthwise only: a
    // lorry passing a car waiting in a neighbouring turn pocket clears it
    // by a hand's breadth, as on real roads), and a waiting vehicle's front
    // part as wide as a van (the rest is further from the box); 10 cm wider
    // for a movement long vehicles do not make (the vehicle that drives one
    // after all waits for the lanes it sweeps, `JunctionState::sweep_hold`,
    // and its sweep is sampled along the way).
    let body = crate::drive::Body::LONG_TABLE.grown(SWEEP_MARGIN_LEN_M, 0.0);
    let makes: Vec<bool> = movements
        .iter()
        .map(|m| m.ring_path().is_none() && long_makes(m))
        .collect();
    let wl = 3.0;
    let mut limits = vec![0.0f32; movements.len() * lanes.len()];
    for (mi, m) in movements.iter().enumerate() {
        if m.ring_path().is_some() {
            continue;
        }
        let sweep = Sweep::of(m, body);
        let ww = if makes[mi] { 1.0 } else { 1.1 };
        for (li, &(arm, lane, p, d, _)) in lanes.iter().enumerate() {
            if (arm, lane) == (m.from_arm, m.from_lane) || arm == m.from_arm && m.turn == Turn::UTurn {
                continue;
            }
            // The waiting body anywhere from the line to 12 m back: clear of
            // the whole sweep's box, nothing to check.
            let (far, near) = ([p[0] - d[0] * (12.0 + 2.0 * wl), p[1] - d[1] * (12.0 + 2.0 * wl)], p);
            let r = wl + ww;
            if far[0].max(near[0]) + r < sweep.min[0]
                || far[0].min(near[0]) - r > sweep.max[0]
                || far[1].max(near[1]) + r < sweep.min[1]
                || far[1].min(near[1]) - r > sweep.max[1]
            {
                continue;
            }
            let meets = |x: f32| {
                let c = [p[0] - d[0] * (x + wl), p[1] - d[1] * (x + wl)];
                let reach = (body.half_len + wl) * (body.half_len + wl) + 16.0;
                sweep.poses.iter().any(|&(_, q, e)| {
                    let t = geom::sub(q, c);
                    geom::dot(t, t) < reach && geom::boxes_overlap((c, d, wl, ww), (q, e, body.half_len, body.half_w))
                })
            };
            if !meets(balance::STOP_LINE_M) {
                continue;
            }
            let mut x = balance::STOP_LINE_M;
            while x < 12.0 && meets(x) {
                x += 0.5;
            }
            limits[mi * lanes.len() + li] = x;
        }
    }
    (lanes.iter().map(|l| (l.0, l.1)).collect(), limits, makes)
}

/// How far along a car must be before it no longer blocks a conflicting
/// movement: a step past the last pose where it could touch a car on it
/// (infinite when that is where its rear leaves the box, or when they
/// merge into one lane: it blocks until it is out).
fn clear_at(sweep: &Sweep, last: Option<usize>, merging: bool) -> f32 {
    match last {
        Some(k) if !merging && k + 1 < sweep.poses.len() => sweep.poses[k].0 + SWEEP_STEP_M,
        Some(_) => f32::INFINITY,
        // Crossing paths whose bodies never meet (sampling): until it is
        // half way.
        None if merging => f32::INFINITY,
        None => sweep.poses.last().map_or(f32::INFINITY, |p| p.0 * 0.5),
    }
}

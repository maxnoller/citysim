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

/// Is `a` strictly inside the counter-clockwise arc from `from` to `to`?
pub(super) fn on_arc(from: f32, to: f32, a: f32) -> bool {
    let span = (to - from).rem_euclid(4.0);
    let off = (a - from).rem_euclid(4.0);
    off > 0.0 && off < span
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
    for i in 0..deg {
        for j in 0..deg {
            let (a, b) = (&arms[i], &arms[j]);
            let din = [-a.dir[0], -a.dir[1]];
            let dout = b.dir;
            let turn = if i == j { Turn::UTurn } else { classify(din, dout) };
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
                let p1 = match turn {
                    Turn::UTurn => {
                        // Loop around the node.
                        let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
                        geom_add(mid, scale(din, a.kind.half_width_m() + 2.0))
                    }
                    _ => intersect(p0, din, p2, dout).unwrap_or([(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5]),
                };
                // The quadratic through the lane lines' meeting point.
                let mut m = Movement::quadratic(i as u8, j as u8, fl, tl, turn, p0, p1, p2);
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

/// Conflict bit sets for `movements` around `node_pos`.
pub(crate) fn build_conflicts(node_pos: [f32; 2], movements: &[Movement]) -> Vec<u128> {
    let n = movements.len().min(128);
    let ang = |p: [f32; 2]| pseudo_angle(geom::sub(p, node_pos));
    let ends: Vec<(f32, f32)> = movements
        .iter()
        .take(n)
        .map(|m| (ang(m.curve.start()), ang(m.curve.end())))
        .collect();
    let mut out = vec![0u128; n];
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (&movements[i], &movements[j]);
            let same_in = a.from_arm == b.from_arm && a.from_lane == b.from_lane;
            let same_out = a.to_arm == b.to_arm && a.to_lane == b.to_lane;
            // Side by side from one arm to another in their own lanes, in
            // the same order (two lanes going straight on, a double turn):
            // neighbours, as on the road itself, however close the lanes.
            let parallel = a.from_arm == b.from_arm
                && a.to_arm == b.to_arm
                && a.from_lane != b.from_lane
                && a.to_lane != b.to_lane
                && (a.from_lane < b.from_lane) == (a.to_lane < b.to_lane)
                && a.turn != Turn::UTurn;
            let c = if same_in || parallel {
                false
            } else if same_out || a.turn == Turn::UTurn || b.turn == Turn::UTurn {
                true
            } else {
                let (a0, a1) = ends[i];
                let (b0, b1) = ends[j];
                // Neighbouring lanes of one approach start side by side, as
                // close as the lanes are: they only conflict when they come
                // closer than that (a pocket's left turn beside the inner
                // lane going straight on). Not a turn from the wrong lane
                // (it swings across its neighbour).
                let clearance = if a.from_arm == b.from_arm && a.preferred && b.preferred {
                    balance::NEIGHBOUR_CLEARANCE_M
                } else {
                    balance::MOVEMENT_CLEARANCE_M
                };
                on_arc(a0, a1, b0) != on_arc(a0, a1, b1) || paths_brush(a, b, clearance)
            };
            if c {
                out[i] |= 1 << j;
                out[j] |= 1 << i;
            }
        }
    }
    out
}

/// [`JunctionState::clear_after`] for `movements` with `conflicts`: per
/// ordered conflicting pair `(i, j)` the distance along `i` beyond which
/// the rear of a car (half the longest body plus a sample step and a
/// metre) has left the stretch of `i` that comes within
/// `MOVEMENT_CLEARANCE_M` of `j`'s path. Infinite when that stretch runs to
/// the end (merging into the same lane: the car blocks until it is out).
pub(crate) fn build_clear(movements: &[Movement], conflicts: &[u128]) -> Vec<f32> {
    const K: usize = 16;
    let n = movements.len().min(128);
    let pts: Vec<[[f32; 2]; K + 1]> = movements
        .iter()
        .take(n)
        .map(|m| {
            let mut out = [[0.0; 2]; K + 1];
            for (k, p) in out.iter_mut().enumerate() {
                *p = m.pose_at(m.length * k as f32 / K as f32).0;
            }
            out
        })
        .collect();
    let clear2 = balance::MOVEMENT_CLEARANCE_M * balance::MOVEMENT_CLEARANCE_M;
    let half = balance::TRUCK_BODY_M[0] * 0.5;
    // Each path's box grown by the clearance (and a margin for rounding):
    // a point outside it is not within the clearance of any of its points.
    let reach = balance::MOVEMENT_CLEARANCE_M + 0.01;
    let boxes: Vec<([f32; 2], [f32; 2])> = pts
        .iter()
        .map(|p| {
            let lo = p
                .iter()
                .fold([f32::INFINITY; 2], |a, q| [a[0].min(q[0]), a[1].min(q[1])]);
            let hi = p
                .iter()
                .fold([f32::NEG_INFINITY; 2], |a, q| [a[0].max(q[0]), a[1].max(q[1])]);
            ([lo[0] - reach, lo[1] - reach], [hi[0] + reach, hi[1] + reach])
        })
        .collect();
    let mut out = vec![f32::INFINITY; n * n];
    for i in 0..n {
        let c = conflicts.get(i).copied().unwrap_or(0);
        for j in 0..n {
            if i == j || c >> j & 1 == 0 {
                continue;
            }
            let (lo, hi) = boxes[j];
            let last = (0..=K).rev().find(|&k| {
                let p = pts[i][k];
                if p[0] < lo[0] || p[0] > hi[0] || p[1] < lo[1] || p[1] > hi[1] {
                    return false;
                }
                pts[j].iter().any(|q| {
                    let d = geom::sub(pts[i][k], *q);
                    geom::dot(d, d) < clear2
                })
            });
            let len = movements[i].length;
            let step = len / K as f32;
            out[i * n + j] = match last {
                Some(k) if k < K => {
                    let d = len * k as f32 / K as f32 + step + half + 1.0;
                    if d < len { d } else { f32::INFINITY }
                }
                _ => f32::INFINITY,
            };
        }
    }
    out
}

/// Do the paths of two movements come closer than a car's width (plus a
/// margin) anywhere, so two cars on them would touch? Catches movements
/// that do not cross topologically but pass side by side in a small box
/// (opposite left turns, a turn sweeping past a neighbouring lane). Only
/// products and sums of the curve points: the same on every machine.
pub(super) fn paths_brush(a: &Movement, b: &Movement, clearance: f32) -> bool {
    const SAMPLES: usize = 16;
    let clear2 = clearance * clearance;
    let pts = |m: &Movement| -> [[f32; 2]; SAMPLES + 1] {
        let mut out = [[0.0; 2]; SAMPLES + 1];
        for (k, p) in out.iter_mut().enumerate() {
            *p = m.curve.point_t(k as f32 / SAMPLES as f32);
        }
        out
    };
    let (pa, pb) = (pts(a), pts(b));
    pa.iter().any(|p| {
        pb.iter().any(|q| {
            let d = geom::sub(*p, *q);
            geom::dot(d, d) < clear2
        })
    })
}

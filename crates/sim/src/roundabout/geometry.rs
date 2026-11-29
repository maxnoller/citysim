//! A ring's geometry: arms, entry and exit paths round the circle, lane plans, where paths conflict, the outline
//! renderers draw.

use super::*;

/// Circulation direction at angle `a` round the centre (unit tangent; the
/// island on the left).
pub(super) fn tangent(a: f32) -> [f32; 2] {
    [libm::sinf(a), -libm::cosf(a)]
}

pub(super) fn on_circle(c: [f32; 2], r: f32, a: f32) -> [f32; 2] {
    [c[0] + r * libm::cosf(a), c[1] + r * libm::sinf(a)]
}

pub(super) fn angle_of(c: [f32; 2], p: [f32; 2]) -> f32 {
    libm::atan2f(p[1] - c[1], p[0] - c[0])
}

pub(super) fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

pub(super) fn scale(a: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] * k, a[1] * k]
}

/// Circulating sweep from angle `from` to angle `to` (decreasing), in
/// `[0, 2π)`.
pub(super) fn sweep(from: f32, to: f32) -> f32 {
    (from - to).rem_euclid(std::f32::consts::TAU)
}

/// How far onto the ring the entries of one arm's lanes are compared for
/// crossing each other, metres.
const RING_ENTRY_SWEEP_M: f32 = 8.0;

/// Spacing of [`RingPath`] samples, metres.
pub(crate) const SAMPLE_M: f32 = 0.5;

/// The way of one movement through a roundabout: entry curve, arc of a
/// ring lane, exit curve. Distances are metres from the give-way line.
#[derive(Debug, Clone)]
pub struct RingPath {
    /// Ring lane (0 outer).
    pub ring_lane: u8,
    pub entry: Curve,
    pub(super) entry_arc: ArcTable,
    pub entry_len: f32,
    pub center: [f32; 2],
    /// Radius of the ring lane and the angle where the entry joins it.
    pub radius: f32,
    pub start_angle: f32,
    /// Radians round the ring (circulating).
    pub sweep: f32,
    pub arc_len: f32,
    pub exit: Curve,
    pub(super) exit_arc: ArcTable,
    pub exit_len: f32,
    pub total: f32,
    /// Points every `SAMPLE_M` from 0 to `total` (the last at `total`).
    pub(crate) samples: Vec<[f32; 2]>,
    /// Unit directions at the samples.
    pub(crate) dirs: Vec<[f32; 2]>,
}

impl RingPath {
    /// Point and unit direction `d` metres along (clamped).
    pub fn pose_at(&self, d: f32) -> ([f32; 2], [f32; 2]) {
        let d = d.clamp(0.0, self.total);
        if d < self.entry_len {
            let p = self.entry.pose_at_with(&self.entry_arc, d, 0.0);
            return (p.pos, p.dir);
        }
        let on = d - self.entry_len;
        if on < self.arc_len {
            let a = self.start_angle - on / self.radius;
            return (on_circle(self.center, self.radius, a), tangent(a));
        }
        let p = self
            .exit
            .pose_at_with(&self.exit_arc, (on - self.arc_len).min(self.exit_len), 0.0);
        (p.pos, p.dir)
    }

    /// Sample index nearest to `d` metres along.
    pub(crate) fn sample_at(&self, d: f32) -> usize {
        ((d / SAMPLE_M).round().max(0.0) as usize).min(self.samples.len().saturating_sub(1))
    }

    /// Points along the path every `step` metres (renderers).
    pub fn points(&self, step: f32) -> Vec<[f32; 2]> {
        let mut out = Vec::new();
        let mut d = 0.0;
        while d < self.total {
            out.push(self.pose_at(d).0);
            d += step.max(0.1);
        }
        out.push(self.pose_at(self.total).0);
        out
    }

    pub(super) fn new(
        center: [f32; 2],
        entry: Curve,
        lane: u8,
        radius: f32,
        start: f32,
        sw: f32,
        exit: Curve,
    ) -> RingPath {
        let entry_arc = entry.arc_table();
        let exit_arc = exit.arc_table();
        let entry_len = entry.length_with(&entry_arc).max(0.1);
        let exit_len = exit.length_with(&exit_arc).max(0.1);
        let arc_len = sw * radius;
        let mut p = RingPath {
            ring_lane: lane,
            entry,
            entry_arc,
            entry_len,
            center,
            radius,
            start_angle: start,
            sweep: sw,
            arc_len,
            exit,
            exit_arc,
            exit_len,
            total: entry_len + arc_len + exit_len,
            samples: Vec::new(),
            dirs: Vec::new(),
        };
        let n = (p.total / SAMPLE_M).ceil() as usize;
        let poses: Vec<([f32; 2], [f32; 2])> = (0..=n).map(|k| p.pose_at((k as f32 * SAMPLE_M).min(p.total))).collect();
        p.samples = poses.iter().map(|x| x.0).collect();
        p.dirs = poses.iter().map(|x| x.1).collect();
        p
    }
}

/// One arm as the ring sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingArm {
    pub segment: SegmentId,
    pub kind: RoadKind,
    /// Give-way line distance from the node along the arm.
    pub setback: f32,
    /// Angle round the centre of the arm's centre line at the give-way line.
    pub angle: f32,
    /// Room for a splitter island between the lanes in and out.
    pub splitter: bool,
}

/// A point where a movement's path enters the band of a ring lane: entering
/// cars give way there, a car leaving across the outer lane waits for a gap
/// there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ConflictPoint {
    /// Metres along the path.
    pub s: f32,
    /// Before the path is on the ring (an entry), or on the way out.
    pub entry: bool,
}

/// Where the arm along `s` reaches radius `r` from the node `n` (metres
/// along from the node), if it does.
pub(super) fn reach_radius(roads: &RoadNetwork, n: NodeId, s: SegmentId, r: f32) -> Option<f32> {
    let seg = &roads.segments[s];
    let c = roads.nodes[n].pos;
    let forward = seg.a == n;
    let len = seg.length;
    let dist = |d: f32| geom::dist(seg.pose_dir(forward, d, 0.0).pos, c);
    let step = 0.5;
    let mut d0 = 0.0;
    while d0 < len {
        let d1 = (d0 + step).min(len);
        if dist(d1) >= r {
            let (mut lo, mut hi) = (d0, d1);
            for _ in 0..20 {
                let m = 0.5 * (lo + hi);
                if dist(m) >= r {
                    hi = m;
                } else {
                    lo = m;
                }
            }
            return Some(hi);
        }
        d0 = d1;
    }
    None
}

/// The road on the arm in the order of circulation: index of each arm in
/// the order a car meets them going round from arm `i` (1 = first exit; `i`
/// itself last).
pub(super) fn exit_number(angles: &[f32], i: usize, j: usize) -> usize {
    if i == j {
        return angles.len();
    }
    let sw = |k: usize| sweep(angles[i], angles[k]);
    let mine = sw(j);
    1 + (0..angles.len()).filter(|&k| k != i && k != j && sw(k) < mine).count()
}

/// Radius of the give-way line's lane point of `lane` (in or out) on arm
/// `a`: the stop line is across the road, so lanes off the centre line sit a
/// little further out.
pub(super) fn lane_point_r(dims: &RingDims, a: &RingArm, lane: u8) -> f32 {
    let off = a.kind.lane_offset_m(lane);
    let r = dims.give_way_r();
    (r * r + off * off).sqrt()
}

/// Angle from an arm's centre line to where its in-lane `lane` joins ring
/// lane `ring_lane` (downstream).
pub(super) fn entry_angle(dims: &RingDims, a: &RingArm, lane: u8, ring_lane: u8) -> f32 {
    let r = lane_point_r(dims, a, lane);
    let rl = dims.lane_radius(ring_lane);
    let lateral = libm::atan2f(a.kind.lane_offset_m(lane), r);
    lateral + libm::atan2f((r - rl).max(0.5), rl)
}

/// Angle from an arm's centre line to where ring lane `ring_lane` leaves for
/// its out-lane `lane` (upstream).
pub(super) fn exit_angle(dims: &RingDims, a: &RingArm, lane: u8, ring_lane: u8) -> f32 {
    let r = lane_point_r(dims, a, lane);
    let rl = dims.lane_radius(ring_lane);
    let lateral = libm::atan2f(a.kind.lane_offset_m(lane), r);
    lateral + libm::atan2f((r - rl).max(0.5), rl) * balance::RING_EXIT_SPREAD
}

/// Lanes of a movement round the ring: `(in-lane, ring lane, to lane,
/// preferred)` for each in-lane of arm `i` going to arm `j` (exit `k`).
/// Lane by exit, turbo style (each ring lane leads to its exits, nobody
/// changes lanes on the ring): the first exit from the outer lane, later
/// exits from the inner lanes where the road in has two lanes (straight on
/// from both; on a three-lane ring the middle lane for the second exit, the
/// innermost for later ones), and only from the outer lane into a road with
/// one lane out (nobody crosses the outer lane where it can be helped); an
/// avenue's exit takes two ring lanes side by side. With slip lanes
/// (`slip`), the first exit from the kerb lane takes the slip lane (ring
/// lane `lanes`) past the ring.
pub(super) fn lane_plan(
    lanes: u8,
    slip: bool,
    arms: &[Arm],
    i: usize,
    j: usize,
    k: usize,
    turn: Turn,
) -> Vec<(u8, u8, u8, bool)> {
    let (ni, no) = (arms[i].lanes_in, arms[j].lanes_out);
    let inner = lanes.saturating_sub(1);
    let mut out = Vec::new();
    for l in 0..ni {
        if slip && k == 1 && l == 0 {
            out.push((0, lanes, 0, true));
            continue;
        }
        let (ring, pref) = if lanes == 1 {
            let pref = ni == 1
                || match turn {
                    Turn::Right => l == 0,
                    Turn::Straight => true,
                    Turn::Left | Turn::UTurn => l + 1 == ni,
                };
            (0u8, pref)
        } else if ni == 1 {
            let in_far = matches!(turn, Turn::Left | Turn::UTurn) && no >= 2 && k >= 2;
            (if in_far { inner } else { 0 }, true)
        } else if l == 0 {
            // Kerb lane: the outer ring lane; right turns, and straight on.
            (0, (k == 1 && !slip) || turn == Turn::Right || (turn == Turn::Straight))
        } else {
            // Inner lane: an inner ring lane, for anything past the first
            // exit (straight on only where the exit has two lanes).
            let pref = k >= 2
                && turn != Turn::Right
                && (turn != Turn::Straight || no >= 2)
                && (matches!(turn, Turn::Left | Turn::UTurn) || no >= 2);
            (if k == 2 { 1 } else { inner }, pref)
        };
        // The first exit, and any road with one lane out, from the outer
        // lane: nobody crosses the outer lane to squeeze into one lane.
        let ring = if k == 1 || no < 2 { 0 } else { ring };
        let to = if ring >= 1 { 1 } else { 0 };
        out.push((l, ring, to, pref));
    }
    // Every turn has a preferred lane.
    if !out.iter().any(|x| x.3) {
        let l = if matches!(turn, Turn::Left | Turn::UTurn) {
            ni - 1
        } else {
            0
        };
        if let Some(x) = out.iter_mut().find(|x| x.0 == l) {
            x.3 = true;
        }
    }
    out
}

/// Movements and ring geometry of node `n` as a roundabout of `size` (the
/// arms as `junction::build_geometry` made them, setbacks replaced).
pub(crate) fn build(
    roads: &RoadNetwork,
    n: NodeId,
    size: RoundaboutSize,
    ring_arms: Vec<RingArm>,
    arms: &mut [Arm],
    old: Option<&Arc<Ring>>,
    tables: bool,
) -> (Arc<Ring>, Vec<Movement>) {
    let dims = size.dims();
    let c = roads.nodes[n].pos;
    let deg = arms.len();
    for (a, r) in arms.iter_mut().zip(&ring_arms) {
        a.setback = r.setback;
        a.major = false;
    }
    let sig: Vec<(SegmentId, Curve, RoadKind)> = ring_arms
        .iter()
        .map(|a| (a.segment, roads.segments[a.segment].curve, a.kind))
        .collect();
    // Nothing changed: the same paths and tables.
    if let Some(o) = old.filter(|o| o.size == size && o.sig == sig && (!tables || !o.passes.is_empty())) {
        return (Arc::clone(o), o.movements.clone());
    }
    let angles: Vec<f32> = ring_arms.iter().map(|a| a.angle).collect();
    let mut movements = Vec::new();
    for i in 0..deg {
        for j in 0..deg {
            let (a, b) = (&arms[i], &arms[j]);
            let turn = if i == j {
                Turn::UTurn
            } else {
                crate::junction::classify_turn([-a.dir[0], -a.dir[1]], b.dir)
            };
            let k = exit_number(&angles, i, j);
            let pa = roads.segments[a.segment].pose_dir(roads.segments[a.segment].a == n, a.setback, 0.0);
            let pb = roads.segments[b.segment].pose_dir(roads.segments[b.segment].a == n, b.setback, 0.0);
            let din = [-pa.dir[0], -pa.dir[1]];
            let dout = pb.dir;
            for (fl, ring, tl, preferred) in lane_plan(dims.lanes, dims.slip_r.is_some(), arms, i, j, k, turn) {
                let rl = dims.lane_radius(ring);
                let p0 = add(pa.pos, scale(crate::junction::right_of(din), a.kind.lane_offset_m(fl)));
                let p3 = add(pb.pos, scale(crate::junction::right_of(dout), b.kind.lane_offset_m(tl)));
                let ea = ring_arms[i].angle - entry_angle(&dims, &ring_arms[i], fl, ring);
                let xa = ring_arms[j].angle + exit_angle(&dims, &ring_arms[j], tl, ring);
                let q_in = on_circle(c, rl, ea);
                let q_out = on_circle(c, rl, xa);
                let h_in = 0.55 * geom::dist(p0, q_in);
                let h_out = 0.55 * geom::dist(q_out, p3);
                let entry = Curve::new(
                    p0,
                    add(p0, scale(din, h_in)),
                    add(q_in, scale(tangent(ea), -h_in)),
                    q_in,
                );
                let exit = Curve::new(
                    q_out,
                    add(q_out, scale(tangent(xa), h_out)),
                    add(p3, scale(dout, -h_out)),
                    p3,
                );
                let mut sw = sweep(ea, xa);
                if sw < balance::RING_MIN_SWEEP * 0.5 {
                    sw += std::f32::consts::TAU;
                }
                let path = RingPath::new(c, entry, ring, rl, ea, sw, exit);
                movements.push(Movement::ring(
                    i as u8,
                    j as u8,
                    fl,
                    tl,
                    turn,
                    preferred,
                    Arc::new(path),
                ));
            }
        }
    }
    let mut points: Vec<Vec<ConflictPoint>> = movements.iter().map(|m| conflict_points(&dims, c, m)).collect();
    // A slip lane's one conflict: where it joins the exit, merging with
    // those leaving the ring for the same lane (it gives way to them there).
    for (mx, m) in movements.iter().enumerate() {
        let Some(px) = m.ring_path().filter(|p| dims.is_slip(p.ring_lane)) else {
            continue;
        };
        let w2 = balance::RING_CONFLICT_M * balance::RING_CONFLICT_M;
        let merge = px.samples.iter().position(|q| {
            movements.iter().any(|o| {
                o.to_arm == m.to_arm
                    && o.to_lane == m.to_lane
                    && o.ring_path().is_some_and(|po| {
                        !dims.is_slip(po.ring_lane)
                            && po.samples.iter().any(|p| {
                                let d = geom::sub(*p, *q);
                                geom::dot(d, d) < w2
                            })
                    })
            })
        });
        points[mx] = vec![ConflictPoint {
            s: merge.map_or(px.total, |k| k as f32 * SAMPLE_M),
            entry: true,
        }];
    }
    let nm = movements.len();
    let mut passes = vec![f32::INFINITY; if tables { nm * MAX_POINTS * nm } else { 0 }];
    let w2 = balance::RING_CONFLICT_M * balance::RING_CONFLICT_M;
    for (mx, pts) in points.iter().enumerate().filter(|_| tables) {
        let px = movements[mx].ring_path().expect("ring movement");
        for (ci, cp) in pts.iter().enumerate().take(MAX_POINTS) {
            let q = px.samples[px.sample_at(cp.s)];
            for (my, m) in movements.iter().enumerate() {
                if my == mx {
                    continue;
                }
                let py = m.ring_path().expect("ring movement");
                // Where it passes the point: the sample nearest to it (if it
                // comes near at all).
                let near = py
                    .samples
                    .iter()
                    .enumerate()
                    .map(|(k, p)| {
                        let d = geom::sub(*p, q);
                        (k, geom::dot(d, d))
                    })
                    .filter(|x| x.1 < w2)
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                    .map(|x| x.0);
                if let Some(k) = near {
                    // A car on the same way before the point follows (or
                    // leads): the same entry lane for a merge, the same ring
                    // lane to the same exit lane for a crossing on the way out.
                    let (a, b) = (&movements[mx], m);
                    let shared = if cp.entry {
                        (a.from_arm, a.from_lane) == (b.from_arm, b.from_lane)
                    } else {
                        (a.to_arm, a.to_lane) == (b.to_arm, b.to_lane) && py.ring_lane == px.ring_lane
                    };
                    if !shared {
                        passes[(mx * MAX_POINTS + ci) * nm + my] = k as f32 * SAMPLE_M;
                    }
                }
            }
        }
    }
    // Entries from neighbouring lanes of one arm: their bodies swept over
    // the way in (entry curve and a little of the ring).
    let mut arm_clear = vec![0.0f32; if tables { nm * nm } else { 0 }];
    if tables {
        let body = crate::junction::table_body(0);
        let sweeps: Vec<crate::junction::Sweep> = movements
            .iter()
            .map(|m| {
                let p = m.ring_path().expect("ring movement");
                crate::junction::Sweep::of_range(m, body, p.entry_len + RING_ENTRY_SWEEP_M)
            })
            .collect();
        for mx in 0..nm {
            for my in 0..nm {
                let (a, b) = (&movements[mx], &movements[my]);
                if mx == my || a.from_arm != b.from_arm || a.from_lane == b.from_lane {
                    continue;
                }
                if let Some(k) = sweeps[mx].last_meeting(&sweeps[my], body) {
                    arm_clear[mx * nm + my] = sweeps[mx].poses[k].0 + crate::junction::SWEEP_STEP_M;
                }
            }
        }
    }
    let ring = Ring {
        size,
        center: c,
        dims,
        arms: ring_arms,
        points,
        passes,
        arm_clear,
        n: nm,
        sig,
        movements: movements.clone(),
    };
    (Arc::new(ring), movements)
}

/// Where a path enters the band of each ring lane (entering cars give way
/// there; a car leaving across the outer lane waits for a gap there).
pub(super) fn conflict_points(dims: &RingDims, c: [f32; 2], m: &Movement) -> Vec<ConflictPoint> {
    let p = m.ring_path().expect("ring movement");
    let half = dims.lane_w * 0.5;
    let band = |q: [f32; 2]| -> Option<u8> {
        let r = geom::dist(q, c);
        (0..dims.lanes).find(|&l| (r - dims.lane_r[l as usize]).abs() < half)
    };
    let mut out = Vec::new();
    let mut prev: Option<u8> = None;
    for (k, &q) in p.samples.iter().enumerate() {
        let b = band(q);
        if b.is_some() && b != prev {
            let s = k as f32 * SAMPLE_M;
            // On the way in, the point is a little into the band (the
            // centre of the lane it merges with); on the way out, where the
            // car starts across.
            let entry = s < p.entry_len + 0.5;
            if out.len() < MAX_POINTS && (entry || b != Some(p.ring_lane)) {
                out.push(ConflictPoint {
                    s: if entry { (s + half).min(p.entry_len) } else { s },
                    entry,
                });
            }
        }
        prev = b;
    }
    if out.is_empty() {
        out.push(ConflictPoint {
            s: p.entry_len,
            entry: true,
        });
    }
    out
}

/// The surface outline of a roundabout for `junction_shape`: each arm's
/// cut, a kerb fillet onto the ring's outer kerb (`extra` metres out), the
/// kerb round to the next arm. Counter-clockwise (arms sorted so).
pub(crate) fn outline(ring: &Ring, arms: &[crate::junction::ArmCut], extra: f32) -> Vec<[f32; 2]> {
    let c = ring.center;
    let r = ring.dims.outer_r + extra;
    let k = arms.len();
    let mut out = Vec::new();
    let tau = std::f32::consts::TAU;
    for i in 0..k {
        let (a, b) = (&arms[i], &arms[(i + 1) % k]);
        out.push(a.left);
        out.push(a.right);
        // Fillet from the cut's right kerb onto the circle a little round.
        let fillet = (1.5 + extra).min(r * 0.3);
        let a0 = angle_of(c, a.right) + fillet / r;
        let mut a1 = angle_of(c, b.left) - fillet / r;
        let start = angle_of(c, a.right);
        let ctrl_a = on_circle(c, r, start);
        let p_a = on_circle(c, r, a0);
        for t in [0.33f32, 0.66] {
            let u = 1.0 - t;
            out.push([
                u * u * a.right[0] + 2.0 * u * t * ctrl_a[0] + t * t * p_a[0],
                u * u * a.right[1] + 2.0 * u * t * ctrl_a[1] + t * t * p_a[1],
            ]);
        }
        while a1 < a0 {
            a1 += tau;
        }
        let steps = ((a1 - a0) * r / 1.5).ceil().max(1.0) as usize;
        for s in 0..=steps {
            out.push(on_circle(c, r, a0 + (a1 - a0) * s as f32 / steps as f32));
        }
        let end = angle_of(c, b.left);
        let ctrl_b = on_circle(c, r, end);
        let p_b = on_circle(c, r, a1);
        for t in [0.33f32, 0.66] {
            let u = 1.0 - t;
            out.push([
                u * u * p_b[0] + 2.0 * u * t * ctrl_b[0] + t * t * b.left[0],
                u * u * p_b[1] + 2.0 * u * t * ctrl_b[1] + t * t * b.left[1],
            ]);
        }
    }
    out
}

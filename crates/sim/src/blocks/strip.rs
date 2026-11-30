//! Blocks along curved road sides: strip lattices bent along the curve, their frames and columns.

use super::*;

/// Narrowest and widest a strip cell's edge may be before the rows stop
/// (the inside of a bend narrows them, the outside widens them), metres.
pub(super) const STRIP_MIN_W: f32 = 4.5;

pub(super) const STRIP_MAX_W: f32 = 12.5;

/// Kerb line frames of one side of a curved segment: columns of about one
/// cell measured along the middle of the first row, fitted to the length
/// between `s0` and the end minus `s1` (metres of that middle line; negative
/// values extend the strip straight on past the end). `kerb`: centre line to
/// kerb line (where the first row starts) on this side, metres.
pub(super) fn strip_frames(curve: &Curve, side: Side, s0: f32, s1: f32, kerb: f32) -> Vec<([f32; 2], [f32; 2])> {
    let sgn = if side == Side::Right { 1.0 } else { -1.0 };
    let table = curve.arc_table();
    let len = curve.length_with(&table);
    let mid = curve.flatten_offset(sgn * (kerb + CELL_SIZE * 0.5), 0.05);
    let mut cum = vec![0.0f32];
    for w in mid.windows(2) {
        let l = cum.last().copied().unwrap_or(0.0) + geom::dist(w[0].1, w[1].1);
        cum.push(l);
    }
    let lref = *cum.last().unwrap_or(&0.0);
    let (a, b) = (s0, lref - s1);
    let n = (libm::roundf((b - a) / CELL_SIZE) as i32).max(1);
    let w = (b - a) / n as f32;
    let start = curve.pose_at_with(&table, 0.0, 0.0);
    let end = curve.pose_at_with(&table, len, 0.0);
    (0..=n)
        .map(|k| {
            let s = a + k as f32 * w;
            let (pos, dir) = if s <= 0.0 {
                (
                    [start.pos[0] + start.dir[0] * s, start.pos[1] + start.dir[1] * s],
                    start.dir,
                )
            } else if s >= lref {
                let e = s - lref;
                ([end.pos[0] + end.dir[0] * e, end.pos[1] + end.dir[1] * e], end.dir)
            } else {
                let q = cum.partition_point(|&c| c < s).clamp(1, cum.len() - 1);
                let (c0, c1) = (cum[q - 1], cum[q]);
                let f = if c1 > c0 {
                    ((s - c0) / (c1 - c0)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = mid[q - 1].0 + (mid[q].0 - mid[q - 1].0) * f;
                let p = curve.pose_at_with(&table, d, 0.0);
                (p.pos, p.dir)
            };
            let n = right_of(dir);
            let off = sgn * kerb;
            ([pos[0] + n[0] * off, pos[1] + n[1] * off], n)
        })
        .collect()
}

/// Rows a strip column can hold away from its kerb (`out` = +1 when the
/// cells lie along `+j`, -1 along `-j`), at most `max`: each row's back
/// edge stays between `STRIP_MIN_W` and `STRIP_MAX_W` long and the cell
/// does not fold over.
pub(super) fn column_depth(s: &Strip, k: usize, out: f32, max: i32) -> i32 {
    let (o0, d0) = s.frames[k];
    let (o1, d1) = s.frames[k + 1];
    let front = geom::sub(o1, o0);
    let fl = libm::sqrtf(geom::dot(front, front));
    if fl < STRIP_MIN_W * 0.5 {
        return 0;
    }
    for r in 0..max {
        let y = out * (r + 1) as f32 * CELL_SIZE;
        let p0 = [o0[0] + d0[0] * y, o0[1] + d0[1] * y];
        let p1 = [o1[0] + d1[0] * y, o1[1] + d1[1] * y];
        let e = geom::sub(p1, p0);
        let w = geom::dist(p0, p1);
        if !(STRIP_MIN_W..=STRIP_MAX_W).contains(&w) || geom::dot(e, front) <= 0.0 {
            return r;
        }
    }
    max
}

/// A block's cell rectangle and the side facing the road: `(min, max,
/// front)`.
pub(super) type Rect = ([i32; 2], [i32; 2], Facing);

/// Blocks of strip columns `c0..=c1` (lattice `i`), each as deep as its
/// columns allow (runs of equal depth share a block): `(min, max, front)`.
pub(super) fn strip_rects(st: &Strip, c0: i32, c1: i32, out: f32, max: i32) -> Vec<Rect> {
    let depth = |i: i32| column_depth(st, (i - st.i0) as usize, out, max);
    let mut rects = Vec::new();
    let mut k = c0;
    while k <= c1 {
        let d = depth(k);
        let mut e = k;
        while e < c1 && depth(e + 1) == d {
            e += 1;
        }
        if d > 0 {
            rects.push(if out > 0.0 {
                ([k, 0], [e, d - 1], Facing::MinusY)
            } else {
                ([k, -d], [e, -1], Facing::PlusY)
            });
        }
        k = e + 1;
    }
    rects
}

/// Sign of a side: +1 right of travel, -1 left.
pub(super) fn side_sign(side: Side) -> f32 {
    if side == Side::Right { 1.0 } else { -1.0 }
}

/// An existing strip whose kerb line is this side's kerb (the curve was
/// split or rebuilt in place): its lattice, the columns whose middles lie
/// along the curve, and which way from the kerb its cells lie (+1: `+j`).
pub(super) fn find_strip(z: &Zoning, curve: &Curve, side: Side, kerb: f32) -> Option<(LatticeId, i32, i32, f32)> {
    let sgn = side_sign(side);
    let table = curve.arc_table();
    let len = curve.length_with(&table);
    let samples: Vec<([f32; 2], [f32; 2])> = [0.0, 0.25, 0.5, 0.75, 1.0]
        .iter()
        .map(|f| {
            let p = curve.pose_at_with(&table, len * f, 0.0);
            let n = right_of(p.dir);
            (
                [p.pos[0] + n[0] * sgn * kerb, p.pos[1] + n[1] * sgn * kerb],
                [n[0] * sgn, n[1] * sgn],
            )
        })
        .collect();
    let (lo, hi) = curve.bounds();
    'lattices: for (id, l) in z.lattices() {
        let Some(st) = &l.strip else { continue };
        let r = kerb + 1.0;
        if st.hi[0] < lo[0] - r || st.lo[0] > hi[0] + r || st.hi[1] < lo[1] - r || st.lo[1] > hi[1] + r {
            continue;
        }
        let mut xs = Vec::new();
        let mut out = 0.0;
        for &(p, n) in &samples {
            let Some(loc) = st.local(p) else { continue 'lattices };
            if loc[1].abs() > 0.03 || loc[0] < st.i0 as f32 - 0.75 || loc[0] > (st.i0 + st.columns()) as f32 + 0.75 {
                continue 'lattices;
            }
            let (_, v) = st.axes(loc[0]);
            let d = geom::dot(v, n);
            if d.abs() < 0.995 || (out != 0.0 && d.signum() != out) {
                continue 'lattices;
            }
            out = d.signum();
            xs.push(loc[0]);
        }
        let (x0, x1) = (xs[0].min(xs[4]), xs[0].max(xs[4]));
        let c0 = (libm::ceilf(x0 - 0.5) as i32).max(st.i0);
        let c1 = (libm::floorf(x1 - 0.5) as i32).min(st.i0 + st.columns() - 1);
        return Some((id, c0, c1, out));
    }
    None
}

/// Where a strip must start (metres along it, positive into the curve)
/// so that its first column meets the end of the block of a straight road
/// continuing it smoothly through `node` on the same side; 0 when there is
/// none. `t_in` points from the node into the curve, `out` away from the
/// road on this side.
pub(super) fn joint_shift(
    z: &Zoning,
    roads: &RoadNetwork,
    s: SegmentId,
    node: crate::roads::NodeId,
    t_in: [f32; 2],
    out: [f32; 2],
) -> f32 {
    let Some(n) = roads.nodes.get(node) else { return 0.0 };
    if n.segments.len() != 2 {
        return 0.0;
    }
    let Some(&o) = n.segments.iter().find(|&&x| x != s) else {
        return 0.0;
    };
    let Some(other) = roads.segments.get(o) else { return 0.0 };
    if !other.curve.is_straight() || geom::dot(other.dir_from(node), t_in) > -0.999 {
        return 0.0;
    }
    for b in z.blocks_of(o) {
        let Some(c) = z.block_corners(b) else { continue };
        let mid = [(c[0][0] + c[2][0]) * 0.5, (c[0][1] + c[2][1]) * 0.5];
        if geom::dot(geom::sub(mid, n.pos), out) <= 0.0 {
            continue;
        }
        let e = c
            .iter()
            .map(|p| geom::dot(geom::sub(*p, n.pos), t_in))
            .fold(f32::NEG_INFINITY, f32::max);
        if e.abs() <= CELL_SIZE * 0.6 {
            return e;
        }
    }
    0.0
}

/// The strip lattice of one side of a curved segment (an existing one
/// when the segment lies along it, else a new one fitted to the segment)
/// and its blocks: `(lattice, [(min, max, front)])`.
pub(super) fn place_strip(
    z: &mut Zoning,
    roads: &RoadNetwork,
    s: SegmentId,
    side: Side,
    depth: i32,
) -> (LatticeId, Vec<Rect>) {
    let seg = &roads.segments[s];
    let curve = &seg.curve;
    let kerb = seg.reserve().side(side == Side::Right);
    if let Some((id, c0, c1, out)) = find_strip(z, curve, side, kerb) {
        let st = z.lattice(id).and_then(|l| l.strip.as_ref()).expect("strip");
        return (id, strip_rects(st, c0, c1, out, depth));
    }
    let sgn = side_sign(side);
    let sd = curve.start_dir();
    let ed = curve.end_dir();
    let n0 = right_of(sd);
    let n1 = right_of(ed);
    let s0 = joint_shift(z, roads, s, seg.a, sd, [n0[0] * sgn, n0[1] * sgn]);
    let s1 = joint_shift(z, roads, s, seg.b, [-ed[0], -ed[1]], [n1[0] * sgn, n1[1] * sgn]);
    let st = Strip::new(0, strip_frames(curve, side, s0, s1, kerb));
    let rects = strip_rects(&st, 0, st.columns() - 1, sgn, depth);
    let id = alloc(z, Lattice::bent(st));
    (id, rects)
}

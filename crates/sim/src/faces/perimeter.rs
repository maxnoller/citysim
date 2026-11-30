//! Rows along every side of a block that is no grid: a triangle, a wedge
//! where several streets meet at odd angles, a block with a curved side.
//!
//! As an old town builds such a block: along each of its sides, from corner
//! to corner. Each side gets one strip of rows parallel to its kerb, its
//! kerb divided into whole cells; at a corner the last column of one side and
//! the first of the next meet along the corner's mitre (the line halving
//! it), so the corner lots are turned to the mitre and the rows of the two
//! sides meet without a seam. Away from the corners the columns stand square
//! to the kerb; towards a corner they fan out to its mitre. Rows reach in as
//! far as the block's depth allows and stop where they come nearer another
//! side's kerb than their own, so the sides' rows meet along the lines where
//! they are equally deep; land no row reaches is the block's courtyard (a
//! leftover, drawn green).

use super::{Half, Plan, face_polygon, poly_area};
use crate::curve::{line_meet, right_of, unit};
use crate::geom;
use crate::roads::RoadNetwork;
use crate::zoning::{Side, Strip};
use crate::{CELL_SIZE, Facing};

/// Pieces meeting at a node that turn less than this are one side, degrees.
const SIDE_BEND_DEG: f32 = 8.0;
/// Faces wider than this keep per-road lattices, metres.
const MAX_SPAN_M: f32 = 720.0;
/// A side shorter than this between its corners gets no lots, metres.
const MIN_SIDE_M: f32 = 6.0;
/// Narrowest a cell may be (along its rows, and across its columns where
/// they lean), metres; widest along its rows.
const MIN_W: f32 = 3.5;
const MAX_W: f32 = 13.0;
/// How far a corner's columns may lean along a side per metre of depth:
/// square to the mitre of a right angle, no further at a sharper corner
/// (its tip is left to the mitre's cut).
const MAX_LEAN: f32 = 1.0;
/// Where the columns fan out to a corner's mitre, the inner edge of the rows
/// is at least this share of the kerb's length.
const FAN_SLOPE: f32 = 0.4;

/// One side of the face: consecutive pieces joined without a corner.
struct FaceSide {
    halves: Vec<Half>,
    /// Kerb line, in order of travel.
    pts: Vec<[f32; 2]>,
    /// Arc length at each point.
    cum: Vec<f32>,
    /// Arc length where each half after the first begins.
    joints: Vec<f32>,
    start_dir: [f32; 2],
    end_dir: [f32; 2],
    /// Kerb line's arc lengths at the corners (extended past the ends).
    t0: f32,
    t1: f32,
}

impl FaceSide {
    fn len(&self) -> f32 {
        *self.cum.last().unwrap_or(&0.0)
    }

    /// The kerb point `t` metres along (straight on beyond either end) and
    /// the direction there.
    fn at(&self, t: f32) -> ([f32; 2], [f32; 2]) {
        let n = self.pts.len();
        if t <= 0.0 || n < 2 {
            let p = self.pts[0];
            return (
                [p[0] + self.start_dir[0] * t, p[1] + self.start_dir[1] * t],
                self.start_dir,
            );
        }
        let l = self.len();
        if t >= l {
            let p = self.pts[n - 1];
            let e = t - l;
            return ([p[0] + self.end_dir[0] * e, p[1] + self.end_dir[1] * e], self.end_dir);
        }
        let k = self.cum.partition_point(|&c| c <= t).clamp(1, n - 1);
        let (c0, c1) = (self.cum[k - 1], self.cum[k]);
        let f = if c1 > c0 { (t - c0) / (c1 - c0) } else { 0.0 };
        let (a, b) = (self.pts[k - 1], self.pts[k]);
        (
            [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f],
            unit(geom::sub(b, a)),
        )
    }

    /// Arc length of the kerb point nearest `p` (negative before the start,
    /// beyond the length after the end).
    fn param(&self, p: [f32; 2]) -> f32 {
        let n = self.pts.len();
        let mut best = (f32::INFINITY, 0.0f32);
        let before = geom::dot(geom::sub(p, self.pts[0]), self.start_dir);
        if before < 0.0 {
            let q = [
                self.pts[0][0] + self.start_dir[0] * before,
                self.pts[0][1] + self.start_dir[1] * before,
            ];
            best = (geom::dist(p, q), before);
        }
        let after = geom::dot(geom::sub(p, self.pts[n - 1]), self.end_dir);
        if after > 0.0 {
            let q = [
                self.pts[n - 1][0] + self.end_dir[0] * after,
                self.pts[n - 1][1] + self.end_dir[1] * after,
            ];
            let d = geom::dist(p, q);
            if d < best.0 {
                best = (d, self.len() + after);
            }
        }
        for k in 1..n {
            let (a, b) = (self.pts[k - 1], self.pts[k]);
            let ab = geom::sub(b, a);
            let l2 = geom::dot(ab, ab);
            let f = if l2 > 0.0 {
                (geom::dot(geom::sub(p, a), ab) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = [a[0] + ab[0] * f, a[1] + ab[1] * f];
            let d = geom::dist(p, q);
            if d < best.0 {
                best = (d, self.cum[k - 1] + (self.cum[k] - self.cum[k - 1]) * f);
            }
        }
        best.1
    }

    /// The kerb line between its corners.
    fn trimmed(&self) -> Vec<[f32; 2]> {
        let mut out = vec![self.at(self.t0).0];
        for (k, &p) in self.pts.iter().enumerate() {
            if self.cum[k] > self.t0 + 0.01 && self.cum[k] < self.t1 - 0.01 {
                out.push(p);
            }
        }
        out.push(self.at(self.t1).0);
        out
    }
}

/// Travel direction at the start and end of a half-edge.
fn dirs(roads: &RoadNetwork, h: Half) -> Option<([f32; 2], [f32; 2])> {
    let c = &roads.segments.get(h.0)?.curve;
    Some(if h.1 {
        (c.start_dir(), c.end_dir())
    } else {
        let (s, e) = (c.end_dir(), c.start_dir());
        ([-s[0], -s[1]], [-e[0], -e[1]])
    })
}

fn dist_to(poly: &[[f32; 2]], p: [f32; 2]) -> f32 {
    poly.windows(2)
        .map(|w| crate::build::point_seg_dist(p, w[0], w[1]))
        .fold(f32::INFINITY, f32::min)
}

/// Rows along every side of `face` (see the module docs), or `None` when it
/// is no block for them: open land, a dead end into it, a loop with no
/// corner (a small ring keeps its roads' strips), wider than `MAX_SPAN_M`.
pub(super) fn plan(roads: &RoadNetwork, face: &[Half], depth: i32) -> Option<Plan> {
    if face.len() < 2 || depth < 1 {
        return None;
    }
    let mut segs: Vec<_> = face.iter().map(|h| h.0).collect();
    segs.sort();
    if segs.windows(2).any(|w| w[0] == w[1]) {
        return None;
    }
    let outline = face_polygon(roads, face)?;
    if poly_area(&outline) <= 0.0 {
        return None;
    }
    let (mut lo, mut hi) = (outline[0], outline[0]);
    for p in &outline {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if hi[0] - lo[0] > MAX_SPAN_M || hi[1] - lo[1] > MAX_SPAN_M {
        return None;
    }
    let n = face.len();
    let ds: Vec<([f32; 2], [f32; 2])> = face.iter().map(|&h| dirs(roads, h)).collect::<Option<_>>()?;
    let bend = SIDE_BEND_DEG.to_radians();
    let corner = |k: usize| crate::curve::angle_between(ds[(k + n - 1) % n].1, ds[k].0).abs() >= bend;
    let c0 = (0..n).find(|&k| corner(k))?;
    // Sides from corner to corner.
    let mut sides: Vec<FaceSide> = Vec::new();
    let mut k = c0;
    loop {
        let mut halves = vec![face[k]];
        let mut e = (k + 1) % n;
        while e != c0 && !corner(e) {
            halves.push(face[e]);
            e = (e + 1) % n;
        }
        // One kerb line along the side, at its widest reserve.
        let kerb = halves
            .iter()
            .filter_map(|h| Some(roads.segments.get(h.0)?.reserve().side(h.1)))
            .fold(0.0, f32::max);
        let mut pts: Vec<[f32; 2]> = Vec::new();
        let mut joints = Vec::new();
        let mut cum: Vec<f32> = Vec::new();
        for (j, &h) in halves.iter().enumerate() {
            let c = &roads.segments.get(h.0)?.curve;
            let mut q: Vec<[f32; 2]> = c
                .flatten_offset(if h.1 { kerb } else { -kerb }, 0.1)
                .into_iter()
                .map(|x| x.1)
                .collect();
            if !h.1 {
                q.reverse();
            }
            if j > 0 {
                joints.push(*cum.last().unwrap_or(&0.0));
            }
            for p in q {
                match pts.last() {
                    Some(&l) if geom::dist(l, p) < 1e-3 => {}
                    Some(&l) => {
                        let c = cum.last().copied().unwrap_or(0.0) + geom::dist(l, p);
                        pts.push(p);
                        cum.push(c);
                    }
                    None => {
                        pts.push(p);
                        cum.push(0.0);
                    }
                }
            }
        }
        if pts.len() < 2 {
            return None;
        }
        let start_dir = ds[k].0;
        let end_dir = ds[(e + n - 1) % n].1;
        sides.push(FaceSide {
            halves,
            pts,
            cum,
            joints,
            start_dir,
            end_dir,
            t0: 0.0,
            t1: 0.0,
        });
        k = e;
        if k == c0 {
            break;
        }
    }
    let m = sides.len();
    // Corners: where neighbouring kerb lines meet.
    let corners: Vec<[f32; 2]> = (0..m)
        .map(|i| {
            let a = &sides[(i + m - 1) % m];
            let b = &sides[i];
            let pa = *a.pts.last().expect("two points");
            let pb = b.pts[0];
            let mid = [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5];
            match line_meet(pa, a.end_dir, pb, b.start_dir) {
                Some((t, _)) => {
                    let p = [pa[0] + a.end_dir[0] * t, pa[1] + a.end_dir[1] * t];
                    if geom::dist(p, mid) < 60.0 { p } else { mid }
                }
                None => mid,
            }
        })
        .collect();
    for i in 0..m {
        let (a, b) = (corners[i], corners[(i + 1) % m]);
        let s = &mut sides[i];
        s.t0 = s.param(a);
        s.t1 = s.param(b);
    }
    // How far each corner's mitre leans along the side after it (`.0`, at
    // its start) and the side before it (`.1`, at its end), per metre of
    // depth; a corner turning the other way (into the block) stands square.
    let lean: Vec<(f32, f32)> = (0..m)
        .map(|i| {
            let a = &sides[(i + m - 1) % m];
            let b = &sides[i];
            let (na, nb) = (right_of(a.end_dir), right_of(b.start_dir));
            let s = [na[0] + nb[0], na[1] + nb[1]];
            if geom::dot(s, s) < 1e-6 {
                return (0.0, 0.0);
            }
            let mitre = unit(s);
            let into_b = geom::dot(mitre, b.start_dir) / geom::dot(mitre, nb).max(1e-3);
            let into_a = geom::dot(mitre, a.end_dir) / geom::dot(mitre, na).max(1e-3);
            (into_b.clamp(0.0, MAX_LEAN), into_a.clamp(-MAX_LEAN, 0.0))
        })
        .collect();
    let kerbs: Vec<Vec<[f32; 2]>> = sides.iter().map(FaceSide::trimmed).collect();
    let land: Vec<[f32; 2]> = kerbs.iter().flat_map(|k| k[..k.len() - 1].iter().copied()).collect();
    let mut bands = Vec::new();
    let mut rows = Vec::new();
    let mut blocks = Vec::new();
    for (i, s) in sides.iter().enumerate() {
        let len = s.t1 - s.t0;
        if len < MIN_SIDE_M {
            continue;
        }
        let (l0, l1) = (lean[i].0, -lean[(i + 1) % m].1);
        // As deep as the columns can fan out to the corners' mitres without
        // crossing (the inner edge keeps a quarter of the kerb, at least a
        // cell).
        let reach = (depth as f32 * CELL_SIZE).min(if l0 + l1 > 0.0 {
            (len - (len * 0.25).max(CELL_SIZE)) / (l0 + l1)
        } else {
            f32::INFINITY
        });
        let nr = ((reach / CELL_SIZE + 0.25) as i32).min(depth);
        if nr < 1 {
            continue;
        }
        let dm = nr as f32 * CELL_SIZE;
        let ncol = ((len / CELL_SIZE).round() as i32).max(1);
        // Where each column's line meets the inner edge (`dm` in), along the
        // kerb: on itself away from the corners, fanned out to the mitres
        // near them. Kerb and inner edge both in order, so columns never
        // cross.
        let (s0, s1) = (l0 * dm, l1 * dm);
        let (a, b) = (s0 / (1.0 - FAN_SLOPE), s1 / (1.0 - FAN_SLOPE));
        let inner = |x: f32| -> f32 {
            if a + b <= len {
                if x < a {
                    s0 + x * (a - s0) / a
                } else if x > len - b {
                    (len - s1) - (len - x) * (b - s1) / b
                } else {
                    x
                }
            } else {
                s0 + x * (len - s0 - s1) / len
            }
        };
        let frames: Vec<([f32; 2], [f32; 2])> = (0..=ncol)
            .map(|c| {
                let x = len * c as f32 / ncol as f32;
                let (p, t) = s.at(s.t0 + x);
                let nrm = right_of(t);
                let k = (inner(x) - x) / dm;
                (p, [nrm[0] + t[0] * k, nrm[1] + t[1] * k])
            })
            .collect();
        let st = Strip::spanning(0, frames, nr as f32);
        let others: Vec<&Vec<[f32; 2]>> = (0..m).filter(|&o| o != i).map(|o| &kerbs[o]).collect();
        // Rows each column holds: whole cells of sensible shape, inside the
        // block, no nearer another side's kerb than their own.
        let good = |c: i32, r: i32| -> bool {
            let q = [
                st.at(c as f32, r as f32),
                st.at((c + 1) as f32, r as f32),
                st.at((c + 1) as f32, (r + 1) as f32),
                st.at(c as f32, (r + 1) as f32),
            ];
            for e in 0..4 {
                let (p0, p1, p2) = (q[e], q[(e + 1) % 4], q[(e + 2) % 4]);
                if geom::cross(geom::sub(p1, p0), geom::sub(p2, p1)) <= 0.0 {
                    return false;
                }
            }
            let (front, back) = (geom::dist(q[0], q[1]), geom::dist(q[3], q[2]));
            if !(MIN_W..=MAX_W).contains(&front) || !(MIN_W..=MAX_W).contains(&back) {
                return false;
            }
            // Across leaning columns.
            let area = 0.5 * (geom::cross(geom::sub(q[2], q[0]), geom::sub(q[3], q[1]))).abs();
            let side = geom::dist(q[0], q[3]).max(geom::dist(q[1], q[2]));
            if area / side.max(1e-3) < MIN_W {
                return false;
            }
            let ctr = st.at(c as f32 + 0.5, r as f32 + 0.5);
            if !super::inside(&land, ctr) {
                return false;
            }
            let own = dist_to(&kerbs[i], ctr);
            others.iter().all(|o| dist_to(o, ctr) + 0.25 >= own)
        };
        let deep: Vec<i32> = (0..ncol)
            .map(|c| (0..nr).take_while(|&r| good(c, r)).count() as i32)
            .collect();
        // Each piece's columns: its stretch of the kerb, rounded to columns.
        let col_of = |t: f32| (((t - s.t0) / len * ncol as f32).round() as i32).clamp(0, ncol);
        let mut marks = vec![0];
        marks.extend(s.joints.iter().map(|&j| col_of(j)));
        marks.push(ncol);
        let band = bands.len();
        let mut any = false;
        for (h, w) in s.halves.iter().zip(marks.windows(2)) {
            let (c_a, c_b) = (w[0], w[1].max(w[0]));
            let side = if h.1 { Side::Right } else { Side::Left };
            let mut c = c_a;
            while c < c_b {
                let d = deep[c as usize];
                let mut e = c;
                while e + 1 < c_b && deep[(e + 1) as usize] == d {
                    e += 1;
                }
                if d > 0 {
                    blocks.push((h.0, side, band, ([c, 0], [e, d - 1], Facing::MinusY)));
                    any = true;
                }
                c = e + 1;
            }
        }
        if any {
            bands.push(st);
            rows.push(nr);
        }
    }
    if blocks.is_empty() {
        return None;
    }
    Some(Plan {
        bands,
        rows,
        blocks,
        linked: false,
    })
}

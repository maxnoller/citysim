//! Polylines in metres (length, nearest point, point at a distance, a slice) and floats as ordered integers for the
//! route search's heap.

use super::*;

pub(super) fn ord(x: f32) -> u32 {
    let b = x.to_bits();
    if b >> 31 == 1 { !b } else { b | 0x8000_0000 }
}

pub(super) fn from_ord(o: u32) -> f32 {
    let b = if o >> 31 == 1 { o & 0x7FFF_FFFF } else { !o };
    f32::from_bits(b)
}

pub fn poly_len(pts: &[[f32; 2]]) -> f32 {
    pts.windows(2).map(|w| geom::dist(w[0], w[1])).sum()
}

/// Nearest point of a polyline: (distance, metres along, point).
pub(super) fn poly_nearest(pts: &[[f32; 2]], p: [f32; 2]) -> (f32, f32, [f32; 2]) {
    let mut best = (f32::INFINITY, 0.0, pts[0]);
    let mut along = 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ab = geom::sub(b, a);
        let l2 = geom::dot(ab, ab);
        let t = if l2 > 1e-9 {
            (geom::dot(geom::sub(p, a), ab) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
        let d = geom::dist(p, q);
        let l = l2.sqrt();
        if d < best.0 {
            best = (d, along + l * t, q);
        }
        along += l;
    }
    best
}

/// Point `d` metres along a polyline.
pub(super) fn poly_at(pts: &[[f32; 2]], d: f32) -> [f32; 2] {
    let mut left = d.max(0.0);
    for w in pts.windows(2) {
        let l = geom::dist(w[0], w[1]);
        if left <= l && l > 1e-9 {
            let t = left / l;
            return [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t];
        }
        left -= l;
    }
    *pts.last().expect("polyline")
}

/// The points of a polyline from `d0` to `d1` metres along it (either
/// direction), both ends included.
pub(super) fn poly_slice(pts: &[[f32; 2]], d0: f32, d1: f32) -> Vec<[f32; 2]> {
    let (lo, hi) = (d0.min(d1), d0.max(d1));
    let mut out = vec![poly_at(pts, lo)];
    let mut along = 0.0;
    for (i, w) in pts.windows(2).enumerate() {
        along += geom::dist(w[0], w[1]);
        if along > lo + 1e-3 && along < hi - 1e-3 && i + 1 < pts.len() {
            out.push(pts[i + 1]);
        }
    }
    out.push(poly_at(pts, hi));
    if d1 < d0 {
        out.reverse();
    }
    out
}

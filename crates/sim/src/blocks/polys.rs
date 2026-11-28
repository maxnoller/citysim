//! Polygon helpers for the land code: overlaps, distances, clipping, areas, rings.

use super::*;

/// Separating-axis overlap of two convex quads.
pub(crate) fn quads_overlap(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> bool {
    for poly in [a, b] {
        for k in 0..4 {
            let e = geom::sub(poly[(k + 1) % 4], poly[k]);
            let n = [-e[1], e[0]];
            let proj = |q: &[[f32; 2]; 4]| {
                q.iter()
                    .map(|p| geom::dot(*p, n))
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)))
            };
            let (alo, ahi) = proj(a);
            let (blo, bhi) = proj(b);
            if ahi <= blo || bhi <= alo {
                return false;
            }
        }
    }
    true
}

/// Distance from a polyline to a convex quad (0 when they touch).
pub(super) fn poly_quad_dist(pts: &[[f32; 2]], q: &[[f32; 2]; 4]) -> f32 {
    let mut best = f32::INFINITY;
    for w in pts.windows(2) {
        if in_quad_strict(q, w[0]) {
            return 0.0;
        }
        for k in 0..4 {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            if curve::segments_meet(w[0], w[1], a, b).is_some() {
                return 0.0;
            }
            best = best
                .min(crate::build::point_seg_dist(w[0], a, b))
                .min(crate::build::point_seg_dist(w[1], a, b))
                .min(crate::build::point_seg_dist(a, w[0], w[1]));
        }
    }
    if pts.len() == 1 {
        best = best.min(q.iter().map(|&c| geom::dist(c, pts[0])).fold(f32::INFINITY, f32::min));
    }
    best
}

pub(super) fn in_quad_strict(q: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    crate::zoning::in_quad(q, p)
}

/// The land of a ring of radius `r` round `c` as a road reserve: a circle
/// of half the radius and a reserve of half the radius cover the disc.
pub(super) fn ring_poly(c: [f32; 2], r: f32) -> (Vec<[f32; 2]>, f32) {
    let half = r * 0.5;
    let pts = (0..=48)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 48.0;
            [c[0] + half * libm::cosf(a), c[1] + half * libm::sinf(a)]
        })
        .collect();
    (pts, half)
}

/// Zone cells a ring of radius `r` round `c` would cover (measured as the
/// reserve of a road is: their square shrunk by `ROAD_SHRINK`).
pub(crate) fn cells_under_ring(world: &World, c: [f32; 2], r: f32) -> Vec<CellRef> {
    let e = r + CELL_SIZE;
    let quad = [
        [c[0] - e, c[1] - e],
        [c[0] + e, c[1] - e],
        [c[0] + e, c[1] + e],
        [c[0] - e, c[1] + e],
    ];
    let (pts, half) = ring_poly(c, r);
    crate::zoning::cells_in_quad(world, &quad)
        .into_iter()
        .filter(|cr| {
            world
                .zoning
                .lattice(cr.lattice)
                .is_some_and(|l| poly_quad_dist(&pts, &square(l, cr.i, cr.j, ROAD_SHRINK)) < half)
        })
        .collect()
}

/// Clip a convex polygon to where `g <= 0` (`g` linear along each edge).
pub(super) fn clip_poly(poly: &[[f32; 2]], g: &dyn Fn([f32; 2]) -> f32) -> Vec<[f32; 2]> {
    let n = poly.len();
    let vals: Vec<f32> = poly.iter().map(|&p| g(p)).collect();
    let mut out = Vec::with_capacity(n + 2);
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        let (ga, gb) = (vals[k], vals[(k + 1) % n]);
        if ga <= 0.0 {
            out.push(a);
        }
        if (ga <= 0.0) != (gb <= 0.0) {
            // Where g changes sign along the edge (refined: on a strip g is
            // not quite linear).
            let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            let mut t = (ga / (ga - gb)).clamp(0.0, 1.0);
            for _ in 0..8 {
                let v = g(at(t));
                if (v <= 0.0) == (ga <= 0.0) {
                    lo = t;
                } else {
                    hi = t;
                }
                t = (lo + hi) * 0.5;
            }
            out.push(at(t));
        }
    }
    out
}

pub(super) fn poly_area_abs(p: &[[f32; 2]]) -> f32 {
    let n = p.len();
    ((0..n).map(|k| geom::cross(p[k], p[(k + 1) % n])).sum::<f32>() * 0.5).abs()
}

/// Do a convex polygon (lattice coordinates) and the rectangle `[x0, y0,
/// x1, y1]` overlap (separating axes)?
pub(super) fn poly_meets_rect(p: &[[f32; 2]], r: [f32; 4]) -> bool {
    if p.len() < 3 {
        return false;
    }
    let (lo, hi) = bounds_of(p);
    if hi[0] <= r[0] || lo[0] >= r[2] || hi[1] <= r[1] || lo[1] >= r[3] {
        return false;
    }
    let rect = [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
    let n = p.len();
    for k in 0..n {
        let e = geom::sub(p[(k + 1) % n], p[k]);
        let ax = [-e[1], e[0]];
        let proj = |q: &[[f32; 2]]| {
            q.iter()
                .map(|v| geom::dot(*v, ax))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)))
        };
        let (a0, a1) = proj(p);
        let (b0, b1) = proj(&rect);
        if a1 <= b0 + 1e-4 || b1 <= a0 + 1e-4 {
            return false;
        }
    }
    true
}

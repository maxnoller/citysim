//! Fitting land clear of the drawn roads: a lot or cell quad shrunk in its own frame until it is clear.

use super::*;

/// A lot is never shrunk below this share of its depth / width.
pub const MIN_INSET_SCALE: f32 = 0.45;

/// A rectangle in its own frame: centre `c`, front `f` (unit, sim axes),
/// `half` = (half width, half depth). Its local x runs along the model's
/// x (to the left of the front direction seen from outside), local y
/// towards the front (the model's +z).
#[derive(Debug, Clone, Copy)]
pub struct Lot {
    pub c: Vec2,
    pub f: Vec2,
    pub half: Vec2,
}

impl Lot {
    /// Sim point -> lot frame.
    pub fn local(&self, p: Vec2) -> Vec2 {
        let d = p - self.c;
        Vec2::new(d.x * self.f.y - d.y * self.f.x, d.dot(self.f))
    }

    /// Lot frame -> sim point.
    pub fn world(&self, l: Vec2) -> Vec2 {
        self.c + Vec2::new(self.f.y, -self.f.x) * l.x + self.f * l.y
    }
}

/// How a rectangle is fitted clear of the roads, in its own frame: squeezed
/// (`scale.x` width, `scale.z` depth) and its centre moved by `shift`
/// (local x, y = model x, z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inset {
    pub scale: Vec3,
    pub shift: Vec2,
}

impl Inset {
    pub const NONE: Inset = Inset {
        scale: Vec3::ONE,
        shift: Vec2::ZERO,
    };

    /// The fitted rectangle's corners in the lot frame `(min, max)`.
    pub fn rect(&self, lot: &Lot) -> (Vec2, Vec2) {
        let half = lot.half * Vec2::new(self.scale.x, self.scale.z);
        (self.shift - half, self.shift + half)
    }
}

/// Fit a rectangle clear of the roads: pull in its front, then its sides,
/// then its back, each only as far as needed (never below
/// `MIN_INSET_SCALE` of the size).
pub fn fit(lot: Lot, edges: &RoadEdges) -> Inset {
    fit_checked(lot, edges).0
}

/// `fit`, and whether the fitted rectangle really is clear (it may not be
/// when a road runs through the middle of it).
pub fn fit_checked(lot: Lot, edges: &RoadEdges) -> (Inset, bool) {
    let near = edges.local_lines(&lot);
    if near.is_empty() {
        return (Inset::NONE, true);
    }
    let clear = |min: Vec2, max: Vec2| {
        near.iter().all(|(pts, keep)| {
            if pts.len() == 1 {
                return pts[0].clamp(min, max).distance(pts[0]) >= keep + ROAD_CLEARANCE;
            }
            pts.windows(2)
                .all(|w| seg_rect(w[0], w[1], min, max) >= keep + ROAD_CLEARANCE)
        })
    };
    let (lo, hi) = (-lot.half, lot.half);
    if clear(lo, hi) {
        return (Inset::NONE, true);
    }
    // Largest share `s` (down to MIN_INSET_SCALE) for which `ok(s)` holds,
    // or None when not even the smallest is clear.
    let largest = |ok: &dyn Fn(f32) -> bool| {
        if !ok(MIN_INSET_SCALE) {
            return None;
        }
        let (mut a, mut b) = (MIN_INSET_SCALE, 1.0f32);
        for _ in 0..12 {
            let mid = (a + b) * 0.5;
            if ok(mid) {
                a = mid;
            } else {
                b = mid;
            }
        }
        Some(a)
    };
    let size = hi - lo;
    // Squeezing one side in: front (+y, the usual case: a wide road in
    // front), either side, the back. Each keeps the opposite side.
    let squeezes: [&dyn Fn(f32) -> (Vec2, Vec2); 4] = [
        &|s| (lo, Vec2::new(hi.x, lo.y + size.y * s)),
        &|s| (lo, Vec2::new(lo.x + size.x * s, hi.y)),
        &|s| (Vec2::new(hi.x - size.x * s, lo.y), hi),
        &|s| (Vec2::new(lo.x, hi.y - size.y * s), hi),
    ];
    let mut best: Option<(f32, Vec2, Vec2)> = None;
    for f in squeezes {
        if let Some(s) = largest(&|s| {
            let (a, b) = f(s);
            clear(a, b)
        }) && best.is_none_or(|b| s > b.0 + 1e-3)
        {
            let (a, b) = f(s);
            best = Some((s, a, b));
        }
    }
    let (rlo, rhi, ok) = match best {
        Some((_, a, b)) => (a, b, true),
        None => {
            // Roads on more than one side: shrink evenly towards the point
            // of the lot farthest from them.
            let pts = [
                lo,
                hi,
                Vec2::new(lo.x, hi.y),
                Vec2::new(hi.x, lo.y),
                Vec2::new(0.0, lo.y),
                Vec2::new(0.0, hi.y),
                Vec2::new(lo.x, 0.0),
                Vec2::new(hi.x, 0.0),
                Vec2::ZERO,
            ];
            let room = |p: Vec2| {
                near.iter()
                    .map(|(pts, keep)| {
                        let d = if pts.len() == 1 {
                            p.distance(pts[0])
                        } else {
                            pts.windows(2)
                                .map(|w| point_seg(p, w[0], w[1]))
                                .fold(f32::MAX, f32::min)
                        };
                        d - keep
                    })
                    .fold(f32::MAX, f32::min)
            };
            let anchor = pts
                .into_iter()
                .max_by(|a, b| room(*a).total_cmp(&room(*b)))
                .unwrap_or(Vec2::ZERO);
            let at = |s: f32| (anchor + (lo - anchor) * s, anchor + (hi - anchor) * s);
            match largest(&|s| {
                let (a, b) = at(s);
                clear(a, b)
            }) {
                Some(s) => {
                    let (a, b) = at(s);
                    (a, b, true)
                }
                None => {
                    let (a, b) = at(MIN_INSET_SCALE);
                    (a, b, false)
                }
            }
        }
    };
    (
        Inset {
            scale: Vec3::new((rhi.x - rlo.x) / size.x, 1.0, (rhi.y - rlo.y) / size.y),
            shift: (rlo + rhi) * 0.5,
        },
        ok,
    )
}

/// The lot frame of zoning cell `(i, j)` of `l`: local x along the
/// lattice's `+i`, local y along `+j` (a strip cell: the rectangle of its
/// mean width, turned to its middle).
pub fn cell_lot(l: &Lattice, i: i32, j: i32) -> Lot {
    let (_, v) = l.axes_at(i as f32 + 0.5);
    let half = if l.is_strip() {
        let q = l.cell_corners(i, j).map(Vec2::from);
        Vec2::new(
            (q[0].distance(q[1]) + q[3].distance(q[2])) * 0.25,
            citysim_sim::CELL_SIZE * 0.5,
        )
    } else {
        Vec2::splat(citysim_sim::CELL_SIZE * 0.5)
    };
    Lot {
        c: Vec2::from(l.cell_center(i, j)),
        f: Vec2::from(v),
        half,
    }
}

/// A fitted rectangle (`inset` of `lot`) laid onto the quadrilateral `q`
/// the lot stands for (corners in lattice order, as
/// `Lattice::cell_corners`): the same shares of its width and depth.
pub fn quad_corners(lot: &Lot, inset: &Inset, q: [Vec2; 4]) -> [Vec2; 4] {
    let (lo, hi) = inset.rect(lot);
    let at = |p: Vec2| {
        let s = (p.x / lot.half.x + 1.0) * 0.5;
        let t = (p.y / lot.half.y + 1.0) * 0.5;
        q[0] * (1.0 - s) * (1.0 - t) + q[1] * s * (1.0 - t) + q[2] * s * t + q[3] * (1.0 - s) * t
    };
    [at(lo), at(Vec2::new(hi.x, lo.y)), at(hi), at(Vec2::new(lo.x, hi.y))]
}

/// Fit a building's lot clear of the roads and inside the quadrilateral
/// `quad` of its cells (front-left, front-right, back-right, back-left;
/// on a curve the lot narrows or widens towards the back), keeping
/// `gap` metres from the quad's sides so neighbours never touch.
pub fn fit_in_quad(lot: Lot, quad: [Vec2; 4], gap: f32, edges: &RoadEdges) -> Inset {
    // Lot frame: x to the left of the front seen from outside, y to the
    // front. Allowed x range at the lot's front and back edges.
    let l = quad.map(|p| lot.local(p));
    // Left side: back-left (3) -> front-left (0); right: 2 -> 1.
    let x_at = |a: Vec2, b: Vec2, y: f32| {
        if (b.y - a.y).abs() < 1e-4 {
            a.x
        } else {
            a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y))
        }
    };
    let (yf, yb) = (lot.half.y, -lot.half.y);
    let (l0, l1) = (x_at(l[3], l[0], yf), x_at(l[3], l[0], yb));
    let (r0, r1) = (x_at(l[2], l[1], yf), x_at(l[2], l[1], yb));
    // The quad's two sides bound the narrower of the front and back.
    let (left, right) = if l0 < r0 {
        (l0.max(l1), r0.min(r1))
    } else {
        (r0.max(r1), l0.min(l1))
    };
    let room = ((right - left) * 0.5 - gap).max(lot.half.x * MIN_INSET_SCALE);
    let half_x = lot.half.x.min(room);
    let mid = if half_x < lot.half.x { (left + right) * 0.5 } else { 0.0 };
    let narrowed = Lot {
        c: lot.world(Vec2::new(mid, 0.0)),
        f: lot.f,
        half: Vec2::new(half_x, lot.half.y),
    };
    let i = fit(narrowed, edges);
    let k = half_x / lot.half.x;
    Inset {
        scale: Vec3::new(i.scale.x * k, i.scale.y, i.scale.z),
        shift: Vec2::new(mid + i.shift.x, i.shift.y),
    }
}

/// Corners of a fitted rectangle in sim metres, counter-clockwise in the
/// lot frame: (lo, lo), (hi, lo), (hi, hi), (lo, hi) — for a zoning cell
/// that is `(i, j)`, `(i+1, j)`, `(i+1, j+1)`, `(i, j+1)` like
/// `Lattice::cell_corners`.
pub fn corners(lot: &Lot, inset: &Inset) -> [Vec2; 4] {
    let (lo, hi) = inset.rect(lot);
    [
        lot.world(lo),
        lot.world(Vec2::new(hi.x, lo.y)),
        lot.world(hi),
        lot.world(Vec2::new(lo.x, hi.y)),
    ]
}

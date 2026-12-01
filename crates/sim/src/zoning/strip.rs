//! Strips: lattices bent along a curved road side (frames along the curve, columns across it).

use super::*;

/// A lattice bent along a curved kerb. Column boundary `i0 + k` is the
/// half-line from `frames[k].0` (on the line `j = 0`, the kerb) along the
/// unit direction `frames[k].1` (`+j`); cell `(i, j)` is the quadrilateral
/// between boundaries `i` and `i + 1`, from `j` to `j + 1` cell sizes
/// along them. Neighbouring cells share their edges exactly, so a row of
/// cells follows the kerb without gaps or overlaps (narrower on the inside
/// of a bend, wider outside).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strip {
    /// Lattice `i` of the first boundary.
    pub i0: i32,
    pub frames: Vec<([f32; 2], [f32; 2])>,
    /// Bounds of the frame points.
    pub lo: [f32; 2],
    pub hi: [f32; 2],
}

/// How far from its kerb line a strip's cells can reach (and its inverse
/// mapping is trusted), metres.
pub(crate) const STRIP_REACH: f32 = (crate::balance::MAX_BLOCK_DEPTH as f32 + 1.5) * CELL_SIZE;

impl Strip {
    /// `self == o`, the cheap differences looked at first (finding a strip
    /// among many).
    pub(crate) fn same_as(&self, o: &Strip) -> bool {
        self.i0 == o.i0
            && self.frames.len() == o.frames.len()
            && self.frames.first() == o.frames.first()
            && self.frames.last() == o.frames.last()
            && self == o
    }

    pub fn new(i0: i32, frames: Vec<([f32; 2], [f32; 2])>) -> Strip {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for (p, _) in &frames {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        Strip { i0, frames, lo, hi }
    }

    /// A strip whose cells reach `rows` rows out from its kerb line (a
    /// block-wide strip, see `faces`): its bounds hold the far side too.
    pub fn spanning(i0: i32, frames: Vec<([f32; 2], [f32; 2])>, rows: f32) -> Strip {
        let mut st = Strip::new(i0, frames);
        let reach = rows * CELL_SIZE;
        for (p, d) in &st.frames {
            let q = [p[0] + d[0] * reach, p[1] + d[1] * reach];
            st.lo = [st.lo[0].min(q[0]), st.lo[1].min(q[1])];
            st.hi = [st.hi[0].max(q[0]), st.hi[1].max(q[1])];
        }
        st
    }

    /// Number of columns.
    pub fn columns(&self) -> i32 {
        self.frames.len() as i32 - 1
    }

    pub(super) fn column(&self, x: f32) -> usize {
        (libm::floorf(x) as i32 - self.i0).clamp(0, self.columns() - 1) as usize
    }

    pub fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let k = self.column(x);
        let t = x - (self.i0 + k as i32) as f32;
        let (o0, d0) = self.frames[k];
        let (o1, d1) = self.frames[k + 1];
        let s = y * CELL_SIZE;
        let p0 = [o0[0] + d0[0] * s, o0[1] + d0[1] * s];
        let p1 = [o1[0] + d1[0] * s, o1[1] + d1[1] * s];
        [p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t]
    }

    /// `(t, y)` of `p` in column `k` (t = 0..1 across it), solving the
    /// bilinear map.
    pub(super) fn solve(&self, k: usize, p: [f32; 2]) -> (f32, f32) {
        let (o0, d0) = self.frames[k];
        let (o1, d1) = self.frames[k + 1];
        let a = geom::sub(o1, o0);
        let b = [d0[0] * CELL_SIZE, d0[1] * CELL_SIZE];
        let c = [(d1[0] - d0[0]) * CELL_SIZE, (d1[1] - d0[1]) * CELL_SIZE];
        let q = geom::sub(p, o0);
        let a2 = -geom::cross(a, c);
        let a1 = geom::cross(q, c) - geom::cross(a, b);
        let a0 = geom::cross(q, b);
        let t = if a2.abs() < 1e-6 * (a1.abs() + 1.0) {
            if a1.abs() < 1e-9 { 0.5 } else { -a0 / a1 }
        } else {
            let disc = (a1 * a1 - 4.0 * a2 * a0).max(0.0);
            let r = libm::sqrtf(disc);
            let t1 = (-a1 + r) / (2.0 * a2);
            let t2 = (-a1 - r) / (2.0 * a2);
            if (t1 - 0.5).abs() <= (t2 - 0.5).abs() { t1 } else { t2 }
        };
        let d = [b[0] + c[0] * t, b[1] + c[1] * t];
        let e = [q[0] - a[0] * t, q[1] - a[1] * t];
        let y = geom::dot(e, d) / geom::dot(d, d).max(1e-9);
        (t, y)
    }

    /// Lattice coordinates of a world point, or `None` far from the strip.
    pub fn local(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        let r = STRIP_REACH;
        if p[0] < self.lo[0] - r || p[0] > self.hi[0] + r || p[1] < self.lo[1] - r || p[1] > self.hi[1] + r {
            return None;
        }
        // Nearest boundary start, then the column around it that holds p.
        let mut best = (f32::INFINITY, 0usize);
        for (k, (o, _)) in self.frames.iter().enumerate() {
            let d = geom::dist(*o, p);
            if d < best.0 {
                best = (d, k);
            }
        }
        let n = self.columns() as usize;
        let k0 = best.1.min(n - 1);
        let mut pick: Option<(f32, usize, f32, f32)> = None;
        let try_column = |pick: &mut Option<(f32, usize, f32, f32)>, k: usize| {
            let (t, y) = self.solve(k, p);
            // How far outside the column (0 inside).
            let out = (-t).max(t - 1.0).max(0.0);
            if pick.is_none_or(|b| out < b.0) {
                *pick = Some((out, k, t, y));
            }
        };
        for k in k0.saturating_sub(2)..(k0 + 2).min(n) {
            try_column(&mut pick, k);
        }
        // Deep in a block-wide strip (`faces`) whose columns lean, the
        // column holding the point can be far from the nearest kerb
        // point: look at every column.
        let inside = p[0] >= self.lo[0] && p[0] <= self.hi[0] && p[1] >= self.lo[1] && p[1] <= self.hi[1];
        if inside && pick.is_some_and(|b| b.0 > 0.0) {
            for k in 0..n {
                try_column(&mut pick, k);
            }
        }
        let (_, k, t, y) = pick?;
        // How far the strip reaches beyond its kerb line (a block-wide
        // strip's bounds hold its far side too).
        let span = (self.hi[0] - self.lo[0]).max(self.hi[1] - self.lo[1]);
        if y.abs() * CELL_SIZE > r + span {
            return None;
        }
        Some([(self.i0 + k as i32) as f32 + t, y])
    }

    /// Directions of `+i` (along the kerb chord) and `+j` in column `x`.
    pub fn axes(&self, x: f32) -> ([f32; 2], [f32; 2]) {
        let k = self.column(x);
        let (o0, d0) = self.frames[k];
        let (o1, d1) = self.frames[k + 1];
        (unit(geom::sub(o1, o0)), unit([d0[0] + d1[0], d0[1] + d1[1]]))
    }
}

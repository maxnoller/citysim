//! Cells, rectangles and small geometry helpers.

use serde::{Deserialize, Serialize};

use crate::{CELL_SIZE, MAP_CELLS};

/// The map's size: a square of `cells` x `cells` cells of [`CELL_SIZE`]
/// metres, `(0, 0)` at the sim-space origin. A property of the world
/// (`World::map`, saved in extension block 20; [`MapSize::STANDARD`] for
/// every save before it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MapSize {
    cells: i32,
}

impl Default for MapSize {
    fn default() -> Self {
        MapSize::STANDARD
    }
}

impl MapSize {
    /// Today's map: 256 cells, 2,048 m a side.
    pub const STANDARD: MapSize = MapSize { cells: MAP_CELLS };
    /// The sizes a new game offers, cells a side (2, 4, 6, 8 and 12 km).
    pub const CHOICES: [i32; 5] = [256, 512, 768, 1024, 1536];
    /// The largest map, cells a side (12.3 km).
    pub const MAX_CELLS: i32 = 1536;

    /// A map of `cells` a side: a multiple of 64 (whole 512 m pieces) from
    /// 256 to [`MapSize::MAX_CELLS`].
    pub fn new(cells: i32) -> Option<MapSize> {
        ((MAP_CELLS..=MapSize::MAX_CELLS).contains(&cells) && cells % 64 == 0).then_some(MapSize { cells })
    }

    /// Cells a side.
    pub fn cells(self) -> i32 {
        self.cells
    }

    /// Metres a side.
    pub fn size_m(self) -> f32 {
        self.cells as f32 * CELL_SIZE
    }

    /// Is cell `c` on the map?
    pub fn contains(self, c: Cell) -> bool {
        (0..self.cells).contains(&c.x) && (0..self.cells).contains(&c.y)
    }

    /// Is point `p` (sim metres) on the map?
    pub fn contains_pos(self, p: [f32; 2]) -> bool {
        let m = self.size_m();
        (0.0..m).contains(&p[0]) && (0.0..m).contains(&p[1])
    }

    /// The cell where the highway enters: the middle of the west edge.
    pub fn highway_entry_cell(self) -> Cell {
        Cell::new(0, self.cells / 2)
    }
}

/// A map cell. `(0, 0)` is the cell at the sim-space origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
}

impl Cell {
    pub const fn new(x: i32, y: i32) -> Cell {
        Cell { x, y }
    }

    /// Centre of the cell in sim metres.
    pub fn center(self) -> [f32; 2] {
        [(self.x as f32 + 0.5) * CELL_SIZE, (self.y as f32 + 0.5) * CELL_SIZE]
    }

    /// The cell containing a point in sim metres (may be out of bounds).
    pub fn from_pos(pos: [f32; 2]) -> Cell {
        Cell {
            x: (pos[0] / CELL_SIZE).floor() as i32,
            y: (pos[1] / CELL_SIZE).floor() as i32,
        }
    }

    /// On a map of this size.
    pub fn in_map(self, map: MapSize) -> bool {
        map.contains(self)
    }

    pub fn offset(self, dx: i32, dy: i32) -> Cell {
        Cell::new(self.x + dx, self.y + dy)
    }

    /// Cells on the straight line from `self` to `to`, inclusive, if the line
    /// is horizontal, vertical or exactly 45 degrees. `None` otherwise.
    /// A zero-length line yields just `[self]`.
    pub fn straight_line_to(self, to: Cell) -> Option<Vec<Cell>> {
        let dx = to.x - self.x;
        let dy = to.y - self.y;
        if dx != 0 && dy != 0 && dx.abs() != dy.abs() {
            return None;
        }
        let n = dx.abs().max(dy.abs());
        let (sx, sy) = (dx.signum(), dy.signum());
        Some((0..=n).map(|k| self.offset(sx * k, sy * k)).collect())
    }
}

/// An inclusive rectangle of cells. Constructed normalised (`min <= max`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellRect {
    pub min: Cell,
    pub max: Cell,
}

impl CellRect {
    /// Rectangle spanned by two corners in any order.
    pub fn from_corners(a: Cell, b: Cell) -> CellRect {
        CellRect {
            min: Cell::new(a.x.min(b.x), a.y.min(b.y)),
            max: Cell::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }

    pub fn single(c: Cell) -> CellRect {
        CellRect { min: c, max: c }
    }

    pub fn contains(&self, c: Cell) -> bool {
        (self.min.x..=self.max.x).contains(&c.x) && (self.min.y..=self.max.y).contains(&c.y)
    }

    pub fn intersects(&self, other: &CellRect) -> bool {
        self.min.x <= other.max.x && other.min.x <= self.max.x && self.min.y <= other.max.y && other.min.y <= self.max.y
    }

    /// Intersection with a map of this size, or `None` if entirely outside.
    pub fn clamp_to(&self, map: MapSize) -> Option<CellRect> {
        let n = map.cells();
        let min = Cell::new(self.min.x.max(0), self.min.y.max(0));
        let max = Cell::new(self.max.x.min(n - 1), self.max.y.min(n - 1));
        (min.x <= max.x && min.y <= max.y).then_some(CellRect { min, max })
    }

    /// All cells, row by row (y outer, x inner).
    pub fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        (self.min.y..=self.max.y).flat_map(move |y| (self.min.x..=self.max.x).map(move |x| Cell::new(x, y)))
    }

    pub fn width(&self) -> i32 {
        self.max.x - self.min.x + 1
    }

    pub fn height(&self) -> i32 {
        self.max.y - self.min.y + 1
    }
}

/// Tolerance for comparing positions in metres (near the origin; see
/// [`pos_eps`]).
pub const POS_EPS: f32 = 1e-3;

/// Tolerance for comparing positions near `p`: [`POS_EPS`], or three units
/// in the last place of `p`'s larger coordinate where that is more. `f32`
/// positions are 0.24 mm apart at 2 km and 0.98 mm at 8-12 km; the
/// tolerance stays 1 mm up to 2,796 m (the whole standard map: nothing
/// there compares otherwise) and grows to 4.4 mm at the far side of the
/// largest map, so two positions a step or two apart still match there.
/// (`examples/precision.rs` lays the same road work at 0.06 to 11.3 km.)
pub fn pos_eps(p: [f32; 2]) -> f32 {
    let m = p[0].abs().max(p[1].abs());
    POS_EPS.max(3.0 * f32::EPSILON * m)
}

pub fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn cross(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

pub fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

pub fn same_pos(a: [f32; 2], b: [f32; 2]) -> bool {
    let eps = pos_eps(a).max(pos_eps(b));
    (a[0] - b[0]).abs() < eps && (a[1] - b[1]).abs() < eps
}

/// Is `p` on the closed segment `a`-`b`?
pub fn on_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    let eps = pos_eps(p).max(pos_eps(a)).max(pos_eps(b));
    let ab = sub(b, a);
    let ap = sub(p, a);
    let len2 = dot(ab, ab);
    if len2 < eps * eps {
        return same_pos(p, a);
    }
    let len = len2.sqrt();
    if (cross(ab, ap) / len).abs() > eps {
        return false;
    }
    let t = dot(ap, ab) / len;
    t >= -eps && t <= len + eps
}

pub fn add2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn scale2(a: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] * k, a[1] * k]
}

/// Do two oriented rectangles `(centre, unit dir, half length, half width)`
/// overlap? (Separating axes: only products and sums.)
pub fn boxes_overlap(a: ([f32; 2], [f32; 2], f32, f32), b: ([f32; 2], [f32; 2], f32, f32)) -> bool {
    let t = sub(b.0, a.0);
    for &axis in &[a.1, [-a.1[1], a.1[0]], b.1, [-b.1[1], b.1[0]]] {
        let proj = |bx: &([f32; 2], [f32; 2], f32, f32)| {
            let r = [-bx.1[1], bx.1[0]];
            bx.2 * dot(bx.1, axis).abs() + bx.3 * dot(r, axis).abs()
        };
        if dot(t, axis).abs() > proj(&a) + proj(&b) {
            return false;
        }
    }
    true
}

/// The unit vector along `d` (`fallback` when `d` is about zero).
pub fn unit_or(d: [f32; 2], fallback: [f32; 2]) -> [f32; 2] {
    let l2 = dot(d, d);
    if l2 < 1e-8 {
        return fallback;
    }
    let l = l2.sqrt();
    [d[0] / l, d[1] / l]
}

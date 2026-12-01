//! Zoning queries for tools and growth: cells in an area, the cell at a point, the land to fill from a click.

use super::*;

/// Is `p` inside the convex quad `q` (either winding)?
pub fn in_quad(q: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    let mut sign = 0.0f32;
    for k in 0..4 {
        let (a, b) = (q[k], q[(k + 1) % 4]);
        let c = geom::cross(geom::sub(b, a), geom::sub(p, a));
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

/// Existing cells whose centre lies inside the convex quad, in
/// [`Zoning::cells`] order.
pub fn cells_in_quad(world: &World, quad: &[[f32; 2]; 4]) -> Vec<CellRef> {
    let mut out = Vec::new();
    // Only the lattices that may have a cell in the quad's box (through the
    // lattices' index), in id order as `Zoning::lattices` gives them.
    let blo = quad
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let bhi = quad
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let mut ids = Vec::new();
    if blo.iter().chain(&bhi).all(|v| v.is_finite()) {
        crate::spatial::lattices(&world.zoning).query(blo, bhi, &mut ids);
    } else {
        ids.extend(world.zoning.lattices().map(|(id, _)| id.0 as u32));
    }
    ids.push(crate::LatticeId::WORLD.0 as u32);
    ids.sort_unstable();
    ids.dedup();
    let near = ids.into_iter().filter_map(|k| {
        let id = crate::LatticeId(k as u16);
        world.zoning.lattice(id).map(|l| (id, l))
    });
    for (id, l) in near {
        // Bounds of the quad in lattice coordinates.
        let loc: Vec<[f32; 2]> = quad.iter().map(|&p| l.local(p)).collect();
        let lo = loc
            .iter()
            .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
        let hi = loc
            .iter()
            .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
        let (i0, i1) = (libm::floorf(lo[0]) as i32, libm::ceilf(hi[0]) as i32);
        let (j0, j1) = (libm::floorf(lo[1]) as i32, libm::ceilf(hi[1]) as i32);
        let area = (i1 as i64 - i0 as i64 + 1) * (j1 as i64 - j0 as i64 + 1);
        if l.is_strip() || area > l.cells.len() as i64 * 4 {
            for &(i, j) in l.cells.keys() {
                if in_quad(quad, l.cell_center(i, j)) {
                    out.push(CellRef::new(id, i, j));
                }
            }
        } else {
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if l.cells.contains_key(&(i, j)) && in_quad(quad, l.cell_center(i, j)) {
                        out.push(CellRef::new(id, i, j));
                    }
                }
            }
        }
    }
    out
}

/// The cell under a world position (see [`Zoning::cell_at`]).
pub fn cell_at(world: &World, pos: [f32; 2]) -> Option<CellRef> {
    world.zoning.cell_at(pos)
}

/// A cell and its corners.
pub(super) type CellQuad = (CellRef, [[f32; 2]; 4]);

/// How far from a click on bare land [`fill_area`] looks for the land
/// around it, metres.
pub(super) const FILL_REACH_M: f32 = 48.0;

/// The usable cell nearest to `pos` within `FILL_REACH_M` that no road
/// separates from it (the middle of a ring, beyond the deepest row).
pub(super) fn nearest_land(world: &World, pos: [f32; 2]) -> Option<CellRef> {
    let r = FILL_REACH_M;
    let q = [
        [pos[0] - r, pos[1] - r],
        [pos[0] + r, pos[1] - r],
        [pos[0] + r, pos[1] + r],
        [pos[0] - r, pos[1] + r],
    ];
    let mut best: Option<(f32, CellRef)> = None;
    for c in cells_in_quad(world, &q) {
        if !world.zoning.cell(c).is_some_and(|x| x.usable()) {
            continue;
        }
        let Some(p) = world.zoning.cell_center(c) else { continue };
        let d = geom::dist(p, pos);
        if d > r || best.is_some_and(|b| d >= b.0) {
            continue;
        }
        let line = crate::Curve::straight(pos, p);
        let crosses = world.roads.segments.values().any(|s| {
            let (lo, hi) = s.curve.bounds();
            let (a, b) = (pos[0].min(p[0]), pos[0].max(p[0]));
            let (e, f) = (pos[1].min(p[1]), pos[1].max(p[1]));
            hi[0] + 4.0 >= a
                && lo[0] - 4.0 <= b
                && hi[1] + 4.0 >= e
                && lo[1] - 4.0 <= f
                && (!line.intersections(&s.curve).is_empty() || s.curve.nearest(pos).1 < 4.0)
        });
        if !crosses {
            best = Some((d, c));
        }
    }
    best.map(|b| b.1)
}

/// The connected area of usable cells around `pos` (for a fill tool):
/// cells reachable from the cell under `pos` through usable cells of the
/// same lattice sharing a side, or of another lattice whose outline comes
/// within a metre (rows of different roads meeting); at most `limit`
/// cells, nearest first in breadth-first order. A road between two cells
/// separates them, so this is the land enclosed by roads. Clicked on bare
/// land (the unzoned middle of a ring), it starts from the nearest land
/// within `FILL_REACH_M` that no road separates from the click. Empty when
/// there is none.
pub fn fill_area(world: &World, pos: [f32; 2], limit: usize) -> Vec<CellRef> {
    let z = &world.zoning;
    let usable = |c: CellRef| z.cell(c).is_some_and(|c| c.usable());
    let Some(start) = z
        .cell_at(pos)
        .filter(|&c| usable(c))
        .or_else(|| nearest_land(world, pos))
    else {
        return Vec::new();
    };
    // Usable cells of lattices other than the start's by 16 m buckets.
    const B: f32 = 16.0;
    let key = |p: [f32; 2]| (libm::floorf(p[0] / B) as i32, libm::floorf(p[1] / B) as i32);
    let mut index: std::collections::HashMap<(i32, i32), Vec<CellQuad>> = std::collections::HashMap::new();
    let multi = z.lattices().nth(1).is_some();
    if multi {
        for (c, x) in z.cells() {
            if x.usable()
                && let Some(q) = z.cell_corners(c)
            {
                let ctr = [(q[0][0] + q[2][0]) * 0.5, (q[0][1] + q[2][1]) * 0.5];
                index.entry(key(ctr)).or_default().push((c, q));
            }
        }
    }
    let grow = |q: [[f32; 2]; 4], m: f32| {
        let ctr = [(q[0][0] + q[2][0]) * 0.5, (q[0][1] + q[2][1]) * 0.5];
        q.map(|p| {
            let d = geom::sub(p, ctr);
            let l = geom::dot(d, d).sqrt().max(1e-3);
            [p[0] + d[0] / l * m, p[1] + d[1] / l * m]
        })
    };
    let mut seen = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    let mut out = Vec::new();
    seen.insert(start);
    queue.push_back(start);
    while let Some(c) = queue.pop_front() {
        out.push(c);
        if out.len() >= limit {
            break;
        }
        let mut next: Vec<CellRef> = Facing::ALL.iter().map(|&f| c.step(f)).collect();
        if multi && let Some(q) = z.cell_corners(c) {
            let g = grow(q, 0.5);
            let (k0, k1) = (key(q[0]), key(q[2]));
            let (x0, x1) = (k0.0.min(k1.0) - 1, k0.0.max(k1.0) + 1);
            let (y0, y1) = (k0.1.min(k1.1) - 1, k0.1.max(k1.1) + 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    for (o, oq) in index.get(&(x, y)).map(|v| v.as_slice()).unwrap_or(&[]) {
                        if o.lattice != c.lattice && crate::blocks::quads_overlap(&g, &grow(*oq, 0.5)) {
                            next.push(*o);
                        }
                    }
                }
            }
        }
        for n in next {
            if z.cell(n).is_some_and(|x| x.usable()) && seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    out
}

/// The building standing at a world position, if any.
pub fn building_at(world: &World, pos: [f32; 2]) -> Option<BuildingId> {
    for (_, l) in world.zoning.lattices_at(pos) {
        let (i, j) = l.cell_of(pos);
        if let Some(b) = l.cells.get(&(i, j)).and_then(|c| c.building) {
            return Some(b);
        }
    }
    None
}

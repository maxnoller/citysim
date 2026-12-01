//! The land shapes of cells (cut where two roads' rows meet), for renderers and tools.

use super::*;

/// The land a usable cell holds, where it differs from its quadrilateral:
/// where the rows of two roads meet at an angle, each cell is cut along the
/// line where the two roads' rows are equally deep (instead of a staircase
/// of whole cells), and a cell whose neighbour behind it lost the place to
/// the other road's rows takes that neighbour's land up to the line. The
/// land of all usable cells then tiles the zoned area up to clean edges.
/// A convex polygon (empty when nothing is left); `None` when the cell is
/// exactly its quadrilateral. Renderers draw zones, lot markers and yards
/// with it. See [`cell_shapes`] for all at once.
pub fn cell_shape(world: &World, c: CellRef) -> Option<Vec<[f32; 2]>> {
    LandShapes::new(world).shape(world, c)
}

/// [`cell_shape`] for many cells: the blocks indexed once (valid while the
/// roads, and so the blocks, stay as they are).
pub struct LandShapes {
    pub(super) idx: crate::blocks::BlockIndex,
}

impl LandShapes {
    pub fn new(world: &World) -> LandShapes {
        LandShapes {
            idx: crate::blocks::BlockIndex::new(&world.zoning, world.map),
        }
    }

    pub fn shape(&self, world: &World, c: CellRef) -> Option<Vec<[f32; 2]>> {
        crate::blocks::cell_shape(&world.zoning, &self.idx, c, &mut Vec::new())
    }
}

/// [`cell_shape`] of every usable cell whose land differs from its
/// quadrilateral.
pub fn cell_shapes(world: &World) -> BTreeMap<CellRef, Vec<[f32; 2]>> {
    let z = &world.zoning;
    let mut out = BTreeMap::new();
    if z.lattices().nth(1).is_none() {
        return out;
    }
    let idx = crate::blocks::BlockIndex::new(z, world.map);
    let mut scratch = Vec::new();
    for (c, x) in z.cells() {
        if x.usable()
            && let Some(s) = crate::blocks::cell_shape(z, &idx, c, &mut scratch)
        {
            out.insert(c, s);
        }
    }
    out
}

/// The cells whose centre lies in the box `lo..hi` (sim metres), lattice by
/// lattice in id order and in `(i, j)` order within one: the order
/// [`Zoning::cells`] gives them in. Found through the lattices' spatial
/// index, so the cost follows the box, not the map (renderers redoing the
/// area an edit reached).
pub fn cells_in_box(world: &World, lo: [f32; 2], hi: [f32; 2]) -> Vec<CellRef> {
    let z = &world.zoning;
    let mut ids = Vec::new();
    crate::spatial::lattices(z).query(lo, hi, &mut ids);
    ids.push(LatticeId::WORLD.0 as u32);
    ids.sort_unstable();
    ids.dedup();
    let inside = |p: [f32; 2]| p[0] >= lo[0] && p[0] < hi[0] && p[1] >= lo[1] && p[1] < hi[1];
    let mut out = Vec::new();
    for k in ids {
        let id = LatticeId(k as u16);
        let Some(l) = z.lattice(id) else { continue };
        if l.is_strip() {
            for &(i, j) in l.cells.keys() {
                if inside(l.cell_center(i, j)) {
                    out.push(CellRef::new(id, i, j));
                }
            }
            continue;
        }
        let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]].map(|p| l.local(p));
        let (mut i0, mut i1, mut j0, mut j1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for q in corners {
            i0 = i0.min(libm::floorf(q[0]) as i32 - 1);
            i1 = i1.max(libm::ceilf(q[0]) as i32 + 1);
            j0 = j0.min(libm::floorf(q[1]) as i32 - 1);
            j1 = j1.max(libm::ceilf(q[1]) as i32 + 1);
        }
        for i in i0..=i1 {
            for (&(ci, cj), _) in l.cells.range((i, j0)..=(i, j1)) {
                if inside(l.cell_center(ci, cj)) {
                    out.push(CellRef::new(id, ci, cj));
                }
            }
        }
    }
    out
}

/// The buildings whose footprint's box may touch the box `lo..hi` (sim
/// metres), in id (slot) order, found through the buildings' spatial index
/// (renderers redoing the area an edit reached; filter by position for an
/// exact answer).
pub fn buildings_in_box(world: &World, lo: [f32; 2], hi: [f32; 2]) -> Vec<BuildingId> {
    let mut slots = Vec::new();
    crate::spatial::buildings_near(world, lo, hi, &mut slots);
    slots
        .into_iter()
        .filter_map(|k| world.buildings.key_at(k as usize))
        .collect()
}

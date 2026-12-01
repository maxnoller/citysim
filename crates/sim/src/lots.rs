//! Lots: the land a building stands on. A lot is a rectangle of cells of
//! one zoning lattice ([`Footprint`]) with a front ([`Facing`]) on a road
//! connected to the highway. This module is the one place that reads and
//! writes which cells a building holds:
//!
//! * [`plan`] finds the lot for a new building on a front-row cell (deep
//!   when the rows behind are free, two wide when asked and the neighbours
//!   allow), [`widen`] grows a lot on upgrade;
//! * [`take`] / [`release`] mark the cells held (and block other lattices'
//!   cells under the building), [`place_cells`] for hand-inserted buildings;
//! * [`has_frontage`], [`front_cells`], [`placed`] (a rectangle moved clear
//!   of every road's reserve), [`connected`];
//! * after the zoning is made again, [`reseat`] moves buildings onto the
//!   lots under them; [`convert_legacy_lots`] merges format-3 second-row
//!   buildings.
//!
//! Growth (`growth`) decides when and what to build and calls this; the
//! zoning code (`zoning`, `blocks`) makes the cells and never moves a
//! building itself.

use crate::blocks::opposite;
use crate::zoning::CellRef;
use crate::{BuildingId, Facing, Footprint, World, Zone, balance};

/// A lot planned for a new building: its cells and the side its front
/// faces (in lattice axes).
#[derive(Debug, Clone, PartialEq)]
pub struct Lot {
    pub facing: Facing,
    pub cells: Vec<CellRef>,
    pub footprint: Footprint,
}

fn free_for(world: &World, c: CellRef, z: Zone) -> bool {
    world.zoning.cell(c).is_some_and(|x| x.free() && x.zone == Some(z))
}

/// Is `c` in the front row of a block on side `f` whose road is connected
/// to the highway?
fn fronts(world: &World, c: CellRef, f: Facing) -> bool {
    world.cache.front_connected(c, f)
}

/// Does `c` have a road in front on any side?
fn touches_road(world: &World, c: CellRef) -> bool {
    world.zoning.cell(c).is_some_and(|x| x.fronts != 0)
}

/// A free second-row cell of zone `z`: zoned, empty, no road in front.
fn second_row(world: &World, c: CellRef, z: Zone) -> bool {
    free_for(world, c, z) && !touches_road(world, c)
}

fn behind(c: CellRef, f: Facing) -> CellRef {
    c.step(opposite(f))
}

/// The two sideways directions of a facing.
fn sideways(f: Facing) -> [Facing; 2] {
    match f {
        Facing::PlusX | Facing::MinusX => [Facing::PlusY, Facing::MinusY],
        Facing::PlusY | Facing::MinusY => [Facing::MinusX, Facing::PlusX],
    }
}

fn rect_of(cells: &[CellRef]) -> ([i32; 2], [i32; 2]) {
    let mut lo = [cells[0].i, cells[0].j];
    let mut hi = lo;
    for c in &cells[1..] {
        lo = [lo[0].min(c.i), lo[1].min(c.j)];
        hi = [hi[0].max(c.i), hi[1].max(c.j)];
    }
    (lo, hi)
}

/// Front-row cells of a footprint facing `f`.
pub fn front_cells(fp: &Footprint, f: Facing) -> Vec<CellRef> {
    fp.cells().filter(|&c| !fp.contains(c.step(f))).collect()
}

/// Does a building have road frontage on its `facing` side (every front
/// cell is in the front row of a block on that side)?
pub fn has_frontage(world: &World, fp: &Footprint, f: Facing) -> bool {
    front_cells(fp, f)
        .into_iter()
        .all(|c| world.zoning.cell(c).is_some_and(|x| x.fronts_on(f)))
}

fn footprint_of(world: &World, cells: &[CellRef], f: Facing) -> Footprint {
    let (lo, hi) = rect_of(cells);
    let l = world.zoning.lattice(cells[0].lattice).expect("cell lattice");
    placed(world, Footprint::new(cells[0].lattice, l, lo, hi, f))
}

/// A lot's rectangle moved clear of every road's reserve. Lots are chosen
/// by cell centres; on a curved road side the straight rectangle over
/// curved cells reaches a little into the reserve on the inside of a bend
/// (up to about a metre), which would make the very road beside it
/// impossible to build again (undo). Rectangles on straight lattices are
/// already clear and stay as they are; a lot that cannot be cleared by a
/// small move (squeezed between roads) keeps its least intruding place.
pub(crate) fn placed(world: &World, fp: Footprint) -> Footprint {
    let (mut into, mut away) = crate::build::reserve_intrusion(world, &fp.corners());
    let mut best = (into, fp);
    let mut cur = fp;
    for _ in 0..6 {
        if into <= 0.01 {
            break;
        }
        let step = into + 0.02;
        cur.center = [cur.center[0] + away[0] * step, cur.center[1] + away[1] * step];
        (into, away) = crate::build::reserve_intrusion(world, &cur.corners());
        if into < best.0 {
            best = (into, cur);
        }
    }
    best.1
}

/// Lot for a new building of zone `z` on front-row cell `c`: facing, then
/// the cells (deep when the cell behind is free second row; 2x2 when
/// `wide` and the neighbours allow; then as many whole rows of free yard
/// behind as the block has). Draws from `world.rng`.
pub(crate) fn plan(world: &mut World, c: CellRef, z: Zone, wide: bool) -> Option<Lot> {
    // Facings with a connected road in front; prefer one with a deep lot
    // behind, then the first in a per-cell rotation (corner lots vary).
    let start = world.rng.below(4) as usize;
    let mut best: Option<(u8, Facing)> = None;
    for k in 0..4 {
        let f = Facing::ALL[(start + k) % 4];
        if !fronts(world, c, f) || !world.cache.front_grows(c, f, z) {
            continue;
        }
        let score = u8::from(second_row(world, behind(c, f), z));
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, f));
        }
    }
    let (deep, f) = best?;
    let deep = deep == 1;
    let mut front = vec![c];
    if wide && deep {
        let side = sideways(f);
        let pick = world.rng.below(2) as usize;
        for k in 0..2 {
            let s = c.step(side[(pick + k) % 2]);
            if free_for(world, s, z) && fronts(world, s, f) && second_row(world, behind(s, f), z) {
                front.push(s);
                break;
            }
        }
    }
    let mut cells = front.clone();
    if deep {
        cells.extend(rows_behind(world, &front, f, z, 1));
    }
    let footprint = footprint_of(world, &cells, f);
    Some(Lot {
        facing: f,
        cells,
        footprint,
    })
}

/// Building `id` takes the cells of `lot` (other lattices' cells under it
/// are blocked).
pub(crate) fn take(world: &mut World, id: BuildingId, lot: Lot) {
    claim(world, lot.cells.into_iter(), Some(id));
    refresh_around(world, &[lot.footprint]);
}

/// Free the cells the (removed) buildings held: `held` is each one's id and
/// footprint. Other lattices' cells under them are free again.
pub(crate) fn release(world: &mut World, held: &[(BuildingId, Footprint)]) {
    for &(id, fp) in held {
        let cells: Vec<CellRef> = fp
            .cells()
            .filter(|&c| world.zoning.cell(c).is_some_and(|x| x.building == Some(id)))
            .collect();
        claim(world, cells.into_iter(), None);
    }
    let fps: Vec<Footprint> = held.iter().map(|h| h.1).collect();
    refresh_around(world, &fps);
}

/// Whole rows of free second-row cells of zone `z` behind a lot whose
/// front row is `front` (facing `f`), starting `have` rows back, while the
/// lot stays within `balance::BLOCK_DEPTH` rows.
fn rows_behind(world: &World, front: &[CellRef], f: Facing, z: Zone, have: usize) -> Vec<CellRef> {
    let mut out = Vec::new();
    let back = |c: CellRef, n: usize| (0..n).fold(c, |c, _| behind(c, f));
    for depth in have..balance::BLOCK_DEPTH as usize {
        let row: Vec<CellRef> = front.iter().map(|&c| back(c, depth)).collect();
        if !row
            .iter()
            .all(|&c| second_row(world, c, z) && !nearer_other_road(world, c, f, depth))
        {
            break;
        }
        out.extend(row);
    }
    out
}

/// Is cell `c`, `depth` rows behind a lot's front (facing `f`), nearer to
/// another road of its lattice (a road behind it or beside it) than to the
/// lot's own? Such land is left to the lots of that road.
fn nearer_other_road(world: &World, c: CellRef, f: Facing, depth: usize) -> bool {
    Facing::ALL.into_iter().filter(|&g| g != f).any(|g| {
        let mut x = c;
        (1..depth).any(|_| {
            x = x.step(g);
            world.zoning.cell(x).is_some_and(|y| y.fronts_on(g))
        })
    })
}

/// Mark cells as held by a building (or freed, with `None`).
pub(crate) fn claim(world: &mut World, cells: impl Iterator<Item = CellRef>, b: Option<BuildingId>) {
    if b.is_none() {
        world.cache.cells_freed += 1;
    }
    for c in cells {
        let Some(l) = world.zoning.lattice_mut(c.lattice) else {
            continue;
        };
        if !l.cells.contains_key(&(c.i, c.j)) {
            crate::spatial::cell_added(&world.zoning, c.lattice, c.i, c.j);
        }
        let Some(l) = world.zoning.lattice_mut(c.lattice) else {
            continue;
        };
        let e = l.cells.entry((c.i, c.j)).or_default();
        e.building = b;
        if b.is_none() && !e.covered && e.zone.is_none() {
            l.cells.remove(&(c.i, c.j));
        }
    }
}

/// Mark the cells of building `id` (for tests and tools that insert
/// buildings by hand), and block other lattices' cells under it.
pub fn place_cells(world: &mut World, id: BuildingId) {
    let Some(b) = world.buildings.get(id) else { return };
    let fp = b.footprint;
    claim(world, fp.cells(), Some(id));
    refresh_around(world, &[fp]);
}

/// Recompute the cells around footprints (other lattices' cells under a
/// building are blocked, and free again when it goes).
pub(crate) fn refresh_around(world: &mut World, fps: &[Footprint]) {
    let boxes: Vec<([f32; 2], [f32; 2])> = fps
        .iter()
        .map(|f| {
            let c = f.corners();
            let lo = c
                .iter()
                .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
            let hi = c
                .iter()
                .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
            (lo, hi)
        })
        .collect();
    if boxes.is_empty() {
        return;
    }
    // Only cells of other lattices can change; a building on lattice 0 next
    // to lattice-0 cells only needs the version bump.
    let multi = world.zoning.lattices().nth(1).is_some();
    if multi {
        // Nothing stands over a road; should a building be found there
        // (a damaged save), it goes as any building under a road does.
        let doomed = crate::blocks::refresh_boxes(world, &boxes);
        if !doomed.is_empty() {
            crate::growth::remove_buildings(world, &doomed);
        }
    } else {
        world.versions.grid += 1;
        crate::changes::note_all(world, crate::changes::Kind::Grid, &boxes);
    }
}

/// Grow a building's lot on upgrade: a shallow lot absorbs the free rows
/// behind it; a one-wide lot at level 2+ widens to two where the free
/// cells beside it allow (as deep as it is). Returns the new footprint, if
/// it changed.
pub(crate) fn widen(world: &mut World, id: BuildingId) -> Option<Footprint> {
    let b = &world.buildings[id];
    let (fp, f, z) = (b.footprint, b.facing, b.zone);
    let (breadth, depth) = (fp.size[0] as usize, fp.size[1] as usize);
    let front = front_cells(&fp, f);
    let mut add: Vec<CellRef> = Vec::new();
    if depth == 1 {
        add = rows_behind(world, &front, f, z, 1);
    } else if breadth == 1 && b.level >= 2 {
        let side = sideways(f);
        let pick = world.rng.below(2) as usize;
        for k in 0..2 {
            let s = front[0].step(side[(pick + k) % 2]);
            let col: Vec<CellRef> = (0..depth)
                .scan(s, |c, _| {
                    let here = *c;
                    *c = behind(here, f);
                    Some(here)
                })
                .collect();
            if free_for(world, s, z) && fronts(world, s, f) && col[1..].iter().all(|&c| second_row(world, c, z)) {
                add = col;
                break;
            }
        }
    }
    if add.is_empty() {
        return None;
    }
    let mut cells: Vec<CellRef> = fp.cells().collect();
    cells.extend(add.iter().copied());
    let nf = footprint_of(world, &cells, f);
    claim(world, add.into_iter(), Some(id));
    world.cache.buildings_ix.touch(crate::idmap::key_index(id));
    world.buildings[id].footprint = nf;
    refresh_around(world, &[nf]);
    Some(nf)
}

/// After zoning blocks were made again (an older save): buildings standing
/// on cells no block covers any more move onto the free lot of the new
/// cells under their front, as wide and up to as deep as they were (at
/// least the built rows), keeping their people. All of them are lifted
/// off the land first, so the new cells under them are blocked by none of
/// them (#121); then each, in id order, takes the lot right under its
/// front, or else the nearest free front-row lot within a cell or so along
/// its road. Those that fit nowhere are put back where they stood.
/// Returns how many moved and how many were put back.
pub(crate) fn reseat(world: &mut World) -> (u32, u32) {
    let lifted: Vec<(BuildingId, Footprint, Facing)> = world
        .buildings
        .iter()
        .filter(|(_, b)| {
            !b.footprint
                .cells()
                .all(|c| world.zoning.cell(c).is_some_and(|x| x.covered))
        })
        .map(|(id, b)| (id, b.footprint, b.facing))
        .collect();
    if lifted.is_empty() {
        return (0, 0);
    }
    // Off the land: the cells under them as they would be without them.
    let mut fps = Vec::with_capacity(lifted.len());
    for &(id, fp, _) in &lifted {
        claim(world, fp.cells(), None);
        world.buildings[id].footprint.center = LIFTED;
        fps.push(fp);
    }
    world.cache.buildings_ix.clear();
    refresh_around(world, &fps);
    let mut moved = 0;
    let mut areas: Vec<crate::changes::Area> = Vec::new();
    let mut stay = Vec::new();
    for (id, fp, facing) in lifted {
        let b = &world.buildings[id];
        let kind = b.zone;
        let fd = [libm::cosf(fp.rotation), libm::sinf(fp.rotation)];
        let seat = world.zoning.lot_quad(&fp).and_then(|q| {
            let mid = [(q[0][0] + q[1][0]) * 0.5, (q[0][1] + q[1][1]) * 0.5];
            seat_candidates(world, mid, fd, fp.lattice)
                .into_iter()
                .find_map(|c| seat_on(world, c, fd, fp.size, fp.center))
        });
        let Some((cells, f)) = seat else {
            stay.push((id, fp, facing));
            continue;
        };
        for &n in &cells {
            if let Some(x) = world.zoning.cell_mut(n) {
                x.zone = Some(kind);
            }
        }
        let nf = footprint_of(world, &cells, f);
        claim(world, cells.into_iter(), Some(id));
        world.cache.buildings_ix.clear();
        let b = &mut world.buildings[id];
        b.footprint = nf;
        b.facing = f;
        refresh_around(world, &[nf]);
        areas.extend([fp, nf].iter().map(crate::changes::footprint_area));
        moved += 1;
    }
    // Back where they stood.
    let left = stay.len() as u32;
    let mut back = Vec::with_capacity(stay.len());
    for (id, fp, facing) in stay {
        claim(world, fp.cells(), Some(id));
        let b = &mut world.buildings[id];
        b.footprint = fp;
        b.facing = facing;
        back.push(fp);
    }
    world.cache.buildings_ix.clear();
    refresh_around(world, &back);
    if moved > 0 {
        world.versions.buildings += 1;
        crate::changes::note_all(world, crate::changes::Kind::Buildings, &areas);
        world.zoning.zones_version += 1;
    }
    (moved, left)
}

/// Where a building being moved by [`reseat`] is while it is off the land:
/// far off the map, so no cell sees it.
const LIFTED: [f32; 2] = [-1.0e6, -1.0e6];

/// Front-row cells of other lattices than `own` near the front of a lot
/// whose front edge's middle is `mid`, facing `fd`: right under the front
/// first, then further along the road and deeper, nearest first.
fn seat_candidates(world: &World, mid: [f32; 2], fd: [f32; 2], own: crate::LatticeId) -> Vec<CellRef> {
    let along = [-fd[1], fd[0]];
    let mut out: Vec<CellRef> = Vec::new();
    for (back, side) in [
        (2.0, 0.0),
        (2.0, -5.0),
        (2.0, 5.0),
        (6.0, 0.0),
        (2.0, -9.0),
        (2.0, 9.0),
        (6.0, -5.0),
        (6.0, 5.0),
        (10.0, 0.0),
    ] {
        let p = [
            mid[0] - fd[0] * back + along[0] * side,
            mid[1] - fd[1] * back + along[1] * side,
        ];
        for (lid, l) in world.zoning.lattices_at(p) {
            if lid == own {
                continue;
            }
            let (i, j) = l.cell_of(p);
            let c = CellRef::new(lid, i, j);
            if world.zoning.cell(c).is_some_and(|x| x.free() && x.fronts != 0) && !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

/// The lot a building of `size` (columns, rows) facing about `fd` would
/// take with its front on cell `c`: its cells and facing, if they are free
/// (at least the built rows deep).
fn seat_on(world: &World, c: CellRef, fd: [f32; 2], size: [u8; 2], ctr: [f32; 2]) -> Option<(Vec<CellRef>, Facing)> {
    let cell = world.zoning.cell(c).copied()?;
    let l = world.zoning.lattice(c.lattice)?;
    let x = c.i as f32 + 0.5;
    let f = Facing::ALL
        .into_iter()
        .filter(|&f| cell.fronts_on(f))
        .max_by(|a, b| geom_dot(l.dir_at(x, *a), fd).total_cmp(&geom_dot(l.dir_at(x, *b), fd)))?;
    // Still facing its road, more or less.
    if geom_dot(l.dir_at(x, f), fd) < 0.3 {
        return None;
    }
    let usable_free = |c: CellRef| world.zoning.cell(c).is_some_and(|x| x.free());
    let mut front = vec![c];
    if size[0] >= 2 {
        let side = sideways(f)
            .into_iter()
            .map(|s| c.step(s))
            .filter(|&s| usable_free(s) && world.zoning.cell(s).is_some_and(|x| x.fronts_on(f)))
            .min_by(|a, b| {
                let da = world
                    .zoning
                    .cell_center(*a)
                    .map_or(f32::MAX, |p| crate::geom::dist(p, ctr));
                let db = world
                    .zoning
                    .cell_center(*b)
                    .map_or(f32::MAX, |p| crate::geom::dist(p, ctr));
                da.total_cmp(&db)
            })?;
        front.push(side);
    }
    let mut cells = front.clone();
    let want = size[1] as usize;
    for depth in 1..want {
        let row: Vec<CellRef> = front.iter().map(|&c| (0..depth).fold(c, |c, _| behind(c, f))).collect();
        if !row
            .iter()
            .all(|&c| usable_free(c) && world.zoning.cell(c).is_some_and(|x| x.fronts == 0))
        {
            break;
        }
        cells.extend(row);
    }
    let rows = cells.len() / front.len();
    (rows >= want.min(balance::BUILT_DEPTH as usize)).then_some((cells, f))
}

fn geom_dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// Format-3 saves may hold buildings in a second row (no road in front).
/// Merge each into the shallow lot of the same kind right in front of it
/// (that building's residents / jobs and the absorbed one's move together);
/// any that cannot be merged are kept as they are. Returns the number
/// merged.
pub(crate) fn convert_legacy_lots(world: &mut World) -> u32 {
    let mut merged = 0;
    let ids: Vec<BuildingId> = world.buildings.keys().collect();
    for back_id in ids {
        let Some(back) = world.buildings.get(back_id) else {
            continue;
        };
        let fp = back.footprint;
        if fp.cells().any(|c| touches_road(world, c)) || fp.area() != 1 {
            continue;
        }
        let c = fp.cells().next().expect("one cell");
        let kind = back.zone;
        let mut front: Option<BuildingId> = None;
        for f in Facing::ALL {
            let n = c.step(f);
            if let Some(fid) = world.zoning.cell(n).and_then(|x| x.building)
                && let Some(fb) = world.buildings.get(fid)
                && fb.zone == kind
                && fb.facing == f
                && fb.footprint.area() == 1
                && fb.footprint.contains(n)
                && has_frontage(world, &fb.footprint, f)
            {
                front = Some(fid);
                break;
            }
        }
        let Some(fid) = front else { continue };
        world.cache.buildings_ix.touch(crate::idmap::key_index(back_id));
        let back = world.buildings.remove(back_id).expect("exists");
        world.growth.meta.remove(back_id);
        let fcell = world.buildings[fid].footprint.cells().next().expect("one cell");
        let facing = world.buildings[fid].facing;
        let nf = footprint_of(world, &[fcell, c], facing);
        world.cache.buildings_ix.touch(crate::idmap::key_index(fid));
        let fb = &mut world.buildings[fid];
        fb.footprint = nf;
        // Same zone: the same uses, added together.
        for u in back.uses.iter() {
            if let Some(s) = fb.uses.get_mut(u.kind) {
                s.capacity += u.capacity;
                s.occupied += u.occupied;
            }
        }
        fb.level = fb.level.max(back.level);
        claim(world, std::iter::once(c), Some(fid));
        for h in world.households.values_mut() {
            if h.home == back_id {
                h.home = fid;
            }
            if h.job == Some(back_id) {
                h.job = Some(fid);
            }
        }
        merged += 1;
    }
    if merged > 0 {
        world.versions.buildings += 1;
        world.versions.grid += 1;
    }
    world.growth.legacy_lots_merged += merged;
    merged
}

/// Is there a road connected to the highway next to a footprint (its own
/// road, or any within reach)?
pub(crate) fn connected(world: &World, f: crate::Footprint) -> bool {
    f.cells().any(|c| world.cache.cell_connected(c))
}

//! Resolving each cell's state after a sync: blocked under a road, handed to the lattice nearer its own road,
//! lattices nobody uses collected.

use super::*;

/// Is cell `(i, j)` of `l` under a road's reserve?
pub(super) fn under_road(ctx: &Ctx, l: &Lattice, i: i32, j: i32, scratch: &mut Vec<u32>) -> bool {
    let sq = square(l, i, j, ROAD_SHRINK);
    let (lo, hi) = bounds_of(&sq);
    ctx.roads.query(lo, hi, scratch);
    scratch.iter().any(|&k| {
        let (pts, r, plo, phi) = &ctx.polys[k as usize];
        if plo[0] > hi[0] + r || phi[0] < lo[0] - r || plo[1] > hi[1] + r || phi[1] < lo[1] - r {
            return false;
        }
        poly_quad_dist(pts, &sq) < *r
    })
}

/// Does the way from `p` straight to its own road `own` (the nearest point
/// of its centre line) cross another road's centre line? A block's rows
/// never reach across another road: beyond it the land is that road's (or
/// its block's, #136).
pub(super) fn across_a_road(ctx: &Ctx, world: &World, own: SegmentId, p: [f32; 2], scratch: &mut Vec<u32>) -> bool {
    let Some(seg) = world.roads.segments.get(own) else {
        return false;
    };
    let foot = seg.nearest(p).2;
    // Stop short of the road (a cross street ends on it at a junction).
    let d = geom::sub(foot, p);
    let l = libm::sqrtf(geom::dot(d, d));
    if l < 1.0 {
        return false;
    }
    let q = [foot[0] - d[0] / l, foot[1] - d[1] / l];
    let (lo, hi) = ([p[0].min(q[0]), p[1].min(q[1])], [p[0].max(q[0]), p[1].max(q[1])]);
    ctx.roads.query(lo, hi, scratch);
    scratch.iter().any(|&k| {
        let (owner, pts) = &ctx.owners[k as usize];
        if *owner == Some(own) {
            return false;
        }
        let (_, _, plo, phi) = &ctx.polys[k as usize];
        if plo[0] > hi[0] || phi[0] < lo[0] || plo[1] > hi[1] || phi[1] < lo[1] {
            return false;
        }
        pts.windows(2).any(|w| segments_cross(p, q, w[0], w[1]))
    })
}

/// Do the segments `a0..a1` and `b0..b1` cross (properly)?
fn segments_cross(a0: [f32; 2], a1: [f32; 2], b0: [f32; 2], b1: [f32; 2]) -> bool {
    let d1 = geom::cross(geom::sub(a1, a0), geom::sub(b0, a0));
    let d2 = geom::cross(geom::sub(a1, a0), geom::sub(b1, a0));
    let d3 = geom::cross(geom::sub(b1, b0), geom::sub(a0, b0));
    let d4 = geom::cross(geom::sub(b1, b0), geom::sub(a1, b0));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0
}

/// Recompute every cell whose centre lies in one of the boxes (after
/// buildings changed there, for example).
pub(crate) fn refresh_boxes(world: &mut World, boxes: &[([f32; 2], [f32; 2])]) -> Vec<BuildingId> {
    let m = 2.0 * CELL_SIZE;
    let boxes: Vec<([f32; 2], [f32; 2])> = boxes
        .iter()
        .map(|&(lo, hi)| ([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]))
        .collect();
    let d = resolve(world, &boxes);
    world.versions.grid += 1;
    crate::changes::note_all(world, crate::changes::Kind::Grid, &boxes);
    d
}

/// Drop lattices nothing refers to (no blocks, no cells, no buildings).
/// Returns the face grids that are no face lattices any more.
pub(super) fn gc_lattices(z: &mut Zoning) -> Vec<LatticeId> {
    let mut gone = Vec::new();
    let mut used = vec![false; z.lattices.len()];
    if let Some(u) = used.first_mut() {
        *u = true;
    }
    for b in &z.blocks {
        used[b.lattice.0 as usize] = true;
    }
    for (k, l) in z.lattices.iter_mut().enumerate() {
        if let Some(lat) = l
            && !used[k]
            && lat.cells.is_empty()
        {
            *l = None;
            if z.face_lattices.remove(&LatticeId(k as u16)) {
                gone.push(LatticeId(k as u16));
            }
            z.band_links.remove(&LatticeId(k as u16));
        }
    }
    // A block grid no block is on any more (its cells kept their zones) is
    // a plain lattice, as a load finds it.
    z.face_lattices.retain(|id| {
        let keep = used.get(id.0 as usize).copied().unwrap_or(false);
        if !keep {
            gone.push(*id);
        }
        keep
    });
    z.band_links
        .retain(|id, _| used.get(id.0 as usize).copied().unwrap_or(false));
    while z.lattices.len() > 1 && z.lattices.last().is_some_and(|l| l.is_none()) {
        z.lattices.pop();
    }
    gone
}

/// Recompute the cells with centres in the boxes.
pub(super) fn resolve(world: &mut World, boxes: &[([f32; 2], [f32; 2])]) -> Vec<BuildingId> {
    let mask = Mask::new(world.map, boxes);
    // (The roads near are found through the road index.)
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    world.cache.block_ix.ensure(&world.zoning, world.map);
    let ctx = {
        let _p = crate::prof::span("resolve.ctx");
        Ctx::new(world, &mask)
    };
    let cand_span = crate::prof::span("resolve.cand");
    let z = &world.zoning;
    // Candidate cells: block cells and existing cells with their centre in
    // a marked tile.
    let mut cand: Vec<CellRef> = Vec::new();
    let mut scratch: Vec<u32> = Vec::new();
    for (&k, &(lo, hi)) in &ctx.bbounds {
        if !mask.touches(lo, hi, 0.0) {
            continue;
        }
        let b = &z.blocks[k as usize];
        let l = z.lattice(b.lattice).expect("block lattice");
        for c in b.cells() {
            if mask.contains(l.cell_center(c.i, c.j)) {
                cand.push(c);
            }
        }
    }
    // (Much of the map: every cell, else by tiles.)
    if mask.count * 8 > mask.tiles_total() {
        for (c, _) in z.cells() {
            let l = z.lattice(c.lattice).expect("lattice");
            if mask.contains(l.cell_center(c.i, c.j)) {
                cand.push(c);
            }
        }
    } else {
        // The lattices that may have cells in a marked tile (the lattices'
        // index, and the world grid): a strip's cells all (few, and no
        // straight bounds to search by), a straight one's by its coordinates
        // over the tile.
        let index = crate::spatial::lattices(z);
        let mut strips: BTreeSet<LatticeId> = BTreeSet::new();
        let mut ids: Vec<u32> = Vec::new();
        for (lo, hi) in mask.tiles() {
            index.query(lo, hi, &mut ids);
            let near = std::iter::once(LatticeId::WORLD).chain(ids.iter().map(|&k| LatticeId(k as u16)));
            for id in near {
                let Some(l) = z.lattice(id) else { continue };
                if l.is_strip() {
                    strips.insert(id);
                    continue;
                }
                let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
                let loc: Vec<[f32; 2]> = corners.iter().map(|&p| l.local(p)).collect();
                let (llo, lhi) = bounds_of(&loc);
                let (i0, i1) = (libm::floorf(llo[0]) as i32 - 1, libm::ceilf(lhi[0]) as i32 + 1);
                let (j0, j1) = (libm::floorf(llo[1]) as i32 - 1, libm::ceilf(lhi[1]) as i32 + 1);
                for i in i0..=i1 {
                    for (&(i, j), _) in l.cells.range((i, j0)..=(i, j1)) {
                        if mask.contains(l.cell_center(i, j)) {
                            cand.push(CellRef::new(id, i, j));
                        }
                    }
                }
            }
        }
        for id in strips {
            let Some(l) = z.lattice(id) else { continue };
            for &(i, j) in l.cells.keys() {
                if mask.contains(l.cell_center(i, j)) {
                    cand.push(CellRef::new(id, i, j));
                }
            }
        }
    }
    // Road cover of cells, memoised (also needed for contest partners).
    let mut road_memo: std::collections::HashMap<CellRef, bool> = std::collections::HashMap::new();
    let mut road_at = |c: CellRef, scratch: &mut Vec<u32>| -> bool {
        if let Some(&r) = road_memo.get(&c) {
            return r;
        }
        let l = z.lattice(c.lattice).expect("lattice");
        let r = under_road(&ctx, l, c.i, c.j, scratch);
        road_memo.insert(c, r);
        r
    };
    struct New {
        covered: bool,
        fronts: u8,
        blocked: Option<Blocked>,
    }
    let _sort = crate::prof::span("resolve.sort");
    // (By one integer key: the order of `CellRef`'s fields.)
    let key = |c: &CellRef| {
        (c.lattice.0 as u128) << 64 | ((c.i as u32 ^ 0x8000_0000) as u128) << 32 | (c.j as u32 ^ 0x8000_0000) as u128
    };
    cand.sort_unstable_by_key(key);
    cand.dedup();
    drop(_sort);
    drop(cand_span);
    let _cells = crate::prof::span("resolve.cells");
    let mut results: Vec<(CellRef, New)> = Vec::with_capacity(cand.len());
    let mut s2: Vec<u32> = Vec::new();
    let mut s3: Vec<u32> = Vec::new();
    for &c in &cand {
        let l = z.lattice(c.lattice).expect("lattice");
        let centre = l.cell_center(c.i, c.j);
        ctx.blocks.query(centre, centre, &mut scratch);
        let mut covered = false;
        let mut fronts = 0u8;
        // Whether any of its blocks' roads is reached without crossing
        // another road.
        let mut reached = false;
        // Who keeps a place where cells of two lattices overlap: the cell
        // nearer its own road (fewer rows from it), then the older road.
        let mut prio = (i32::MAX, u64::MAX, SegmentId::default(), u32::MAX);
        for &k in &scratch {
            let b = &z.blocks[k as usize];
            if b.contains(c) {
                covered = true;
                if !reached && !across_a_road(&ctx, world, b.segment, centre, &mut s2) {
                    reached = true;
                }
                prio = prio.min((b.depth_of(c), b.priority.0, b.segment, b.priority.1));
                if b.in_front_row(c) {
                    fronts |= facing_bit(b.front);
                }
            }
        }
        let existing = z.cell(c);
        let has_building = existing.is_some_and(|x| x.building.is_some());
        let mut blocked = None;
        if covered || has_building {
            if road_at(c, &mut s2) {
                blocked = Some(Blocked::Road);
            } else if covered && !reached && !has_building {
                // Beyond another road from its own: that road's land.
                blocked = Some(Blocked::Contested);
            } else if !has_building {
                let sq = square(l, c.i, c.j, SHRINK);
                let (lo, hi) = bounds_of(&sq);
                // Another lattice's building over it.
                ctx.buildings.query(lo, hi, &mut s2);
                if s2.iter().any(|&k| {
                    let (_, bl, poly) = &ctx.bpolys[k as usize];
                    *bl != c.lattice && quads_overlap(&sq, poly)
                }) {
                    blocked = Some(Blocked::Building);
                }
                // An older block's cell in another lattice.
                if blocked.is_none() {
                    let mut near: Vec<u32> = Vec::new();
                    ctx.blocks.query(lo, hi, &mut near);
                    'outer: for &k in &near {
                        let b = &z.blocks[k as usize];
                        if b.lattice == c.lattice || (0, b.priority.0, b.segment, b.priority.1) >= prio {
                            continue;
                        }
                        let (blo, bhi) = ctx.bbounds[&k];
                        if blo[0] > hi[0] || bhi[0] < lo[0] || blo[1] > hi[1] || bhi[1] < lo[1] {
                            continue;
                        }
                        let bl = z.lattice(b.lattice).expect("lattice");
                        // The block's cells that can overlap: on a straight
                        // lattice by its coordinates; on a strip (whose
                        // inverse is not trusted far from its kerb or where
                        // its columns lean) every cell, by its bounds.
                        let ((i0, i1), (j0, j1)) = if bl.is_strip() {
                            ((b.min[0], b.max[0]), (b.min[1], b.max[1]))
                        } else {
                            let loc: Vec<[f32; 2]> = sq.iter().map(|&p| bl.local(p)).collect();
                            let (llo, lhi) = bounds_of(&loc);
                            (
                                (
                                    (libm::floorf(llo[0]) as i32).max(b.min[0]),
                                    (libm::floorf(lhi[0]) as i32).min(b.max[0]),
                                ),
                                (
                                    (libm::floorf(llo[1]) as i32).max(b.min[1]),
                                    (libm::floorf(lhi[1]) as i32).min(b.max[1]),
                                ),
                            )
                        };
                        for j in j0..=j1 {
                            for i in i0..=i1 {
                                let oc = CellRef::new(b.lattice, i, j);
                                if (b.depth_of(oc), b.priority.0, b.segment, b.priority.1) >= prio {
                                    continue;
                                }
                                let other = square(bl, i, j, SHRINK);
                                let (olo, ohi) = bounds_of(&other);
                                if olo[0] > hi[0] || ohi[0] < lo[0] || olo[1] > hi[1] || ohi[1] < lo[1] {
                                    continue;
                                }
                                if quads_overlap(&sq, &other)
                                    && !road_at(oc, &mut s2)
                                    && !across_a_road(&ctx, world, b.segment, bl.cell_center(i, j), &mut s3)
                                {
                                    blocked = Some(Blocked::Contested);
                                    break 'outer;
                                }
                            }
                        }
                    }
                }
            }
        }
        results.push((
            c,
            New {
                covered,
                fronts,
                blocked,
            },
        ));
    }
    drop(_cells);
    let _apply = crate::prof::span("resolve.apply");
    // Apply.
    let mut doomed: Vec<BuildingId> = Vec::new();
    let mut created: Vec<CellRef> = Vec::new();
    let mut emptied: Vec<CellRef> = Vec::new();
    // (The cells worked out again, and those that hand a zone over, for
    // growth's candidates: `derived::note_zone_cells`.)
    let mut touched: Vec<CellRef> = results.iter().map(|r| r.0).collect();
    let zm = &mut world.zoning;
    let mut fresh: Vec<CellRef> = Vec::new();
    for (c, n) in results {
        let l = zm.lattice_mut(c.lattice).expect("lattice");
        let entry = l.cells.get(&(c.i, c.j)).copied();
        let mut cell = entry.unwrap_or_default();
        cell.covered = n.covered;
        cell.fronts = if n.covered { n.fronts } else { 0 };
        cell.blocked = n.blocked;
        if n.blocked == Some(Blocked::Road) {
            cell.zone = None;
            if let Some(b) = cell.building {
                doomed.push(b);
            }
        }
        if cell.covered || cell.zone.is_some() || cell.building.is_some() {
            // Land that just became usable here (a new cell, or one that
            // took the place from another lattice's cell).
            if entry.is_none_or(|e| !e.usable()) && cell.usable() {
                created.push(c);
            }
            if entry.is_none() {
                fresh.push(c);
            }
            l.cells.insert((c.i, c.j), cell);
        } else if entry.is_some() {
            l.cells.remove(&(c.i, c.j));
            emptied.push(c);
        }
    }
    // (Listed in the lattices' index, by lattice: the rows and columns
    // they span.)
    let mut spans: BTreeMap<LatticeId, (i32, i32, i32, i32)> = BTreeMap::new();
    for c in fresh {
        let e = spans.entry(c.lattice).or_insert((c.i, c.i, c.j, c.j));
        *e = (e.0.min(c.i), e.1.max(c.i), e.2.min(c.j), e.3.max(c.j));
    }
    for (id, (i0, i1, j0, j1)) in spans {
        crate::spatial::cells_added(zm, id, i0, i1, j0, j1);
    }
    // Land that became usable takes the zone of a cell of another lattice
    // at the same place that is not usable any more: an uncovered one (its
    // road went) hands it over; a contested one (a nearer road's rows took
    // the place) keeps it too, for when it is usable again. Zoning
    // survives road edits.
    drop(_apply);
    let _created = crate::prof::span("resolve.created");
    for c in created {
        let Some(p) = zm.cell_center(c) else { continue };
        if !zm.cell(c).is_some_and(|x| x.usable() && x.zone.is_none()) {
            continue;
        }
        let mut take: Option<(f32, CellRef, crate::Zone, bool)> = None;
        // (The world grid, then the lattices that may have a cell here, by
        // id: every lattice that has one is among them.)
        for (id, l) in zm.lattices_at(p) {
            if id == c.lattice {
                continue;
            }
            // The other lattice's cell under this one's middle.
            let (i, j) = l.cell_of(p);
            if let Some(x) = l.cells.get(&(i, j))
                && !x.usable()
                && x.building.is_none()
                && let Some(zone) = x.zone
            {
                let d = geom::dist(l.cell_center(i, j), p);
                if take.is_none_or(|t| d < t.0) {
                    take = Some((d, CellRef::new(id, i, j), zone, !x.covered));
                }
            }
        }
        if let Some((_, from, zone, hand_over)) = take {
            if let Some(x) = zm.cell_mut(c) {
                x.zone = Some(zone);
            }
            if hand_over && let Some(l) = zm.lattice_mut(from.lattice) {
                l.cells.remove(&(from.i, from.j));
            }
            touched.push(from);
        }
    }
    let _ = emptied;
    // Zones or usability may have changed: growth's lists follow.
    crate::derived::note_zone_cells(world, touched);
    world.zoning.zones_version += 1;
    doomed.sort();
    doomed.dedup();
    doomed
}

//! Invariants of the zoning (for tests and loads).

use super::*;

/// Zoning invariants (`World::check_invariants`): blocks made for the
/// current roads, cells pointing at buildings that stand on them, no zone
/// under a road, every covered cell inside a block, buildings holding all
/// their cells, and usable
/// cells of different lattices never overlapping.
pub(crate) fn check(world: &World) -> Result<(), String> {
    let z = &world.zoning;
    if z.lattice(LatticeId::WORLD).is_none() {
        return Err("world lattice missing".into());
    }
    if z.roads_version != world.versions.roads {
        return Err(format!(
            "blocks made for roads version {} but roads are at {}",
            z.roads_version, world.versions.roads
        ));
    }
    for (s, _) in world.roads.segments.iter() {
        if !z.built_for.contains_key(&s) {
            return Err(format!("{s:?} has no blocks"));
        }
    }
    for b in &z.blocks {
        if !world.roads.segments.contains_key(b.segment) {
            return Err(format!("block of missing {:?}", b.segment));
        }
        if z.lattice(b.lattice).is_none() {
            return Err(format!("block on missing {:?}", b.lattice));
        }
    }
    let mut in_blocks: std::collections::BTreeSet<CellRef> = std::collections::BTreeSet::new();
    for b in &z.blocks {
        in_blocks.extend(b.cells());
    }
    for (c, cell) in z.cells() {
        if let Some(b) = cell.building {
            match world.buildings.get(b) {
                Some(bb) if bb.footprint.contains(c) => {}
                _ => return Err(format!("{c:?} references bad building {b:?}")),
            }
        }
        if cell.blocked == Some(Blocked::Road) && cell.zone.is_some() {
            return Err(format!("{c:?} is under a road and zoned"));
        }
        let in_block = in_blocks.contains(&c);
        if cell.covered != in_block {
            return Err(format!("{c:?} covered {} but in a block: {in_block}", cell.covered));
        }
        if !cell.covered && cell.zone.is_none() && cell.building.is_none() {
            return Err(format!("{c:?} is an empty leftover"));
        }
    }
    for (id, b) in world.buildings.iter() {
        let fp = &b.footprint;
        for c in fp.cells() {
            if z.cell(c).and_then(|x| x.building) != Some(id) {
                return Err(format!("{id:?} does not hold {c:?}"));
            }
        }
    }
    // Usable cells of different lattices do not overlap.
    let usable: Vec<(CellRef, [[f32; 2]; 4])> = z
        .cells()
        .filter(|(_, x)| x.usable() || x.building.is_some())
        .map(|(c, _)| {
            let l = z.lattice(c.lattice).expect("lattice");
            let k = 0.5 / CELL_SIZE;
            let (x, y) = (c.i as f32, c.j as f32);
            (
                c,
                [
                    l.world_at(x + k, y + k),
                    l.world_at(x + 1.0 - k, y + k),
                    l.world_at(x + 1.0 - k, y + 1.0 - k),
                    l.world_at(x + k, y + 1.0 - k),
                ],
            )
        })
        .collect();
    if z.lattices().nth(1).is_some() {
        let mut tiles: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (k, (_, q)) in usable.iter().enumerate() {
            let t = Cell::from_pos(q[0]);
            tiles.entry((t.x, t.y)).or_default().push(k);
        }
        for (k, (c, q)) in usable.iter().enumerate() {
            let t = Cell::from_pos(q[0]);
            for dy in -2..=2 {
                for dx in -2..=2 {
                    for &o in tiles.get(&(t.x + dx, t.y + dy)).map(|v| v.as_slice()).unwrap_or(&[]) {
                        let (oc, oq) = &usable[o];
                        if o > k && oc.lattice != c.lattice && crate::blocks::quads_overlap(q, oq) {
                            return Err(format!("{c:?} overlaps {oc:?}"));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

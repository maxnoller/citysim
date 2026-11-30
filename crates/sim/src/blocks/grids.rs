//! One grid per enclosed block: the lattices planned from the road graph's faces, kept or made again when the roads
//! round them change.

use super::*;

/// The lattice of one band of a block's grid: the existing one with
/// exactly this strip, else a new one.
pub(super) fn face_lattice(z: &mut Zoning, st: &Strip) -> LatticeId {
    if let Some(&id) = z
        .face_lattices
        .iter()
        .find(|&&id| z.lattice(id).and_then(|l| l.strip.as_ref()) == Some(st))
    {
        return id;
    }
    let id = alloc(z, Lattice::bent(st.clone()));
    z.face_lattices.insert(id);
    id
}

/// Link the bands of a planned grid that exist (see `BandLink`).
pub(super) fn link_bands(z: &mut Zoning, plan: &Plan) {
    if !plan.linked {
        return;
    }
    let ids: Option<Vec<LatticeId>> = plan
        .bands
        .iter()
        .map(|st| {
            z.face_lattices
                .iter()
                .copied()
                .find(|&id| z.lattice(id).and_then(|l| l.strip.as_ref()) == Some(st))
        })
        .collect();
    let Some(ids) = ids else { return };
    for (k, &id) in ids.iter().enumerate() {
        z.band_links.insert(
            id,
            crate::zoning::BandLink {
                prev: k.checked_sub(1).map(|p| ids[p]),
                next: ids.get(k + 1).copied(),
                rows: plan.rows[k],
            },
        );
    }
}

/// The blocks of one side of a segment as they are: `(lattice, min, max,
/// front)`, sorted.
pub(super) fn side_blocks(z: &Zoning, s: SegmentId, side: Side) -> Vec<(LatticeId, [i32; 2], [i32; 2], u8)> {
    let mut v: Vec<_> = z
        .blocks_of(s)
        .filter(|b| b.side == side)
        .map(|b| (b.lattice, b.min, b.max, b.front as u8))
        .collect();
    v.sort();
    v
}

/// Does one side of a segment lie on its face's grid as planned (or, with
/// no plan, on no block grid at all)?
pub(super) fn side_as_planned(z: &Zoning, s: SegmentId, side: Side, plan: Option<&Plan>) -> bool {
    let have = side_blocks(z, s, side);
    planned(z, have, s, side, plan, |band| {
        z.face_lattices
            .iter()
            .find(|&&id| z.lattice(id).and_then(|l| l.strip.as_ref()) == Some(band))
            .copied()
    })
}

/// `side_as_planned` with the side's blocks given and the grid of a band
/// found by `grid_of` (the lowest face lattice id with that strip).
fn planned(
    z: &Zoning,
    have: Vec<(LatticeId, [i32; 2], [i32; 2], u8)>,
    s: SegmentId,
    side: Side,
    plan: Option<&Plan>,
    grid_of: impl Fn(&Strip) -> Option<LatticeId>,
) -> bool {
    let Some(plan) = plan else {
        return have.iter().all(|b| !z.face_lattices.contains(&b.0));
    };
    let mut want = Vec::new();
    for &(t, sd, band, (min, max, front)) in &plan.blocks {
        if t != s || sd != side {
            continue;
        }
        let Some(id) = grid_of(&plan.bands[band]) else {
            return false;
        };
        want.push((id, min, max, front as u8));
    }
    want.sort();
    want == have
}

/// A strip's key for finding equal strips: equal strips have equal keys.
fn strip_key(st: &Strip) -> (i32, usize, [u32; 4]) {
    // `+ 0.0` makes -0 and 0 (equal numbers) one key.
    let b = |x: f32| (x + 0.0).to_bits();
    (
        st.i0,
        st.frames.len(),
        [b(st.lo[0]), b(st.lo[1]), b(st.hi[0]), b(st.hi[1])],
    )
}

/// The blocks by segment and the face grids by strip, for asking
/// `side_as_planned` of every segment at once (a load).
struct Lookup {
    blocks: BTreeMap<SegmentId, Vec<usize>>,
    grids: BTreeMap<(i32, usize, [u32; 4]), Vec<LatticeId>>,
}

impl Lookup {
    fn new(z: &Zoning) -> Lookup {
        let mut blocks: BTreeMap<SegmentId, Vec<usize>> = BTreeMap::new();
        for (k, b) in z.blocks.iter().enumerate() {
            blocks.entry(b.segment).or_default().push(k);
        }
        let mut grids: BTreeMap<_, Vec<LatticeId>> = BTreeMap::new();
        // Ascending ids, so the first equal one is the lowest.
        for &id in &z.face_lattices {
            if let Some(st) = z.lattice(id).and_then(|l| l.strip.as_ref()) {
                grids.entry(strip_key(st)).or_default().push(id);
            }
        }
        Lookup { blocks, grids }
    }

    fn side_as_planned(&self, z: &Zoning, s: SegmentId, side: Side, plan: Option<&Plan>) -> bool {
        let mut have: Vec<_> = self
            .blocks
            .get(&s)
            .into_iter()
            .flatten()
            .map(|&k| &z.blocks[k])
            .filter(|b| b.side == side)
            .map(|b| (b.lattice, b.min, b.max, b.front as u8))
            .collect();
        have.sort();
        planned(z, have, s, side, plan, |band| {
            self.grids
                .get(&strip_key(band))?
                .iter()
                .find(|&&id| z.lattice(id).and_then(|l| l.strip.as_ref()) == Some(band))
                .copied()
        })
    }
}

/// Faces of the road graph met while regenerating blocks: each half-edge's
/// face and each face's plan.
#[derive(Default)]
pub(super) struct FacePlans {
    pub(super) face_of: BTreeMap<Half, Half>,
    pub(super) plans: BTreeMap<Half, (Vec<Half>, Option<Plan>)>,
}

impl FacePlans {
    /// Walk the face of `h` (once) and plan it; its key.
    pub(super) fn visit(&mut self, roads: &RoadNetwork, h: Half, depth: i32) -> Option<Half> {
        if let Some(&k) = self.face_of.get(&h) {
            return Some(k);
        }
        let mut face = faces::walk(roads, h)?;
        let k = faces::key(&face);
        // From its key, so its plan does not depend on where the walk began
        // (a block whose sides tie for the longest).
        if let Some(at) = face.iter().position(|&x| x == k) {
            face.rotate_left(at);
        }
        for &x in &face {
            self.face_of.insert(x, k);
        }
        let plan = faces::plan(roads, &face, depth);
        self.plans.insert(k, (face, plan));
        Some(k)
    }

    pub(super) fn plan_of(&self, h: Half) -> Option<&Plan> {
        self.plans.get(self.face_of.get(&h)?)?.1.as_ref()
    }
}

/// Grow the set of segments whose blocks are made again until every face
/// around them is consistent: a segment whose face got a new grid (or lost
/// its grid) is redone, and so is every segment on a grid that one of them
/// leaves.
pub(super) fn close_over_faces(
    z: &Zoning,
    roads: &RoadNetwork,
    changed: &mut BTreeSet<SegmentId>,
    depth: i32,
) -> FacePlans {
    let mut fp = FacePlans::default();
    let first: BTreeSet<SegmentId> = changed.clone();
    let mut todo: Vec<SegmentId> = changed.iter().copied().collect();
    // Nodes at the ends of the edited roads (before and after).
    let mut ends: Vec<[f32; 2]> = Vec::new();
    for s in &first {
        if let Some((c, _)) = z.built_for.get(s) {
            ends.extend([c.start(), c.end()]);
        }
        if let Some(seg) = roads.segments.get(*s) {
            ends.extend([seg.curve.start(), seg.curve.end()]);
        }
    }
    let mut around: Vec<SegmentId> = Vec::new();
    if !ends.is_empty() {
        for (_, n) in roads.nodes.iter() {
            if ends.iter().any(|&p| geom::same_pos(p, n.pos)) {
                around.extend(n.segments.iter().copied());
            }
        }
    }
    around.sort();
    around.dedup();
    let mut starts: Vec<Half> = around.iter().flat_map(|&s| [(s, true), (s, false)]).collect();
    while let Some(s) = todo.pop() {
        // Grids this segment's blocks are on now: all their roads redo.
        let lats: BTreeSet<LatticeId> = z
            .blocks_of(s)
            .filter(|b| z.face_lattices.contains(&b.lattice))
            .map(|b| b.lattice)
            .collect();
        if !lats.is_empty() {
            for b in &z.blocks {
                if lats.contains(&b.lattice) && changed.insert(b.segment) {
                    todo.push(b.segment);
                }
            }
        }
        if roads.segments.contains_key(s) {
            starts.extend([(s, true), (s, false)]);
        }
        for h in std::mem::take(&mut starts) {
            if fp.face_of.contains_key(&h) {
                continue;
            }
            let Some(k) = fp.visit(roads, h, depth) else { continue };
            let (face, plan) = &fp.plans[&k];
            for &x in face {
                if !changed.contains(&x.0) && !side_as_planned(z, x.0, faces::side_of(x), plan.as_ref()) {
                    changed.insert(x.0);
                    todo.push(x.0);
                }
            }
        }
    }
    fp
}

/// Make every block again (an older save's zoning): zones move onto the
/// new cells, buildings left on cells no block covers any more move onto
/// the new lots under them where those are free (`growth::reseat`).
pub(crate) fn renew_all(world: &mut World) {
    world.zoning.built_for.clear();
    world.zoning.roads_version = world.versions.roads.wrapping_add(1);
    let doomed = sync(world);
    world.cache.forget_zoning();
    crate::growth::remove_buildings(world, &doomed);
    crate::lots::reseat(world);
    world.cache.forget_zoning();
}

/// After loading a save: find the block grids again (strips under the
/// blocks of straight roads; not stored), then make the blocks of every
/// face whose grid is not as planned again (a save from before block
/// grids): zones move onto the new cells, buildings onto the new lots
/// under them where those are free. Returns how many segments were redone.
pub(crate) fn derive_faces(world: &mut World) -> usize {
    let z = &mut world.zoning;
    let marks: BTreeSet<LatticeId> = z
        .blocks
        .iter()
        .filter(|b| {
            z.lattice(b.lattice).is_some_and(|l| l.is_strip())
                && world
                    .roads
                    .segments
                    .get(b.segment)
                    .is_some_and(|s| s.curve.is_straight())
        })
        .map(|b| b.lattice)
        .collect();
    let depth = balance::BLOCK_DEPTH.min(balance::MAX_BLOCK_DEPTH) as i32;
    let mut fp = FacePlans::default();
    for (s, _) in world.roads.segments.iter() {
        for side in [Side::Right, Side::Left] {
            fp.visit(&world.roads, faces::half(s, side), depth);
        }
    }
    // And the strips of the plans (a block whose sides are all curved has
    // no straight road under its strips).
    let mut marks = marks;
    let mut strips: BTreeMap<(i32, usize, [u32; 4]), Vec<LatticeId>> = BTreeMap::new();
    for (id, l) in z.lattices() {
        if let Some(st) = &l.strip {
            strips.entry(strip_key(st)).or_default().push(id);
        }
    }
    for (_, plan) in fp.plans.values() {
        for band in plan.iter().flat_map(|p| p.bands.iter()) {
            for &id in strips.get(&strip_key(band)).into_iter().flatten() {
                if z.lattice(id).and_then(|l| l.strip.as_ref()) == Some(band) {
                    marks.insert(id);
                }
            }
        }
    }
    z.face_lattices = marks;
    let mut redo: BTreeSet<SegmentId> = BTreeSet::new();
    let lookup = Lookup::new(&world.zoning);
    // Faces whose grid was laid out from another of their sides (an older
    // build began a face's plan where its walk began): kept as they are.
    let mut settled: BTreeSet<Half> = BTreeSet::new();
    for (s, _) in world.roads.segments.iter() {
        for side in [Side::Right, Side::Left] {
            let h = faces::half(s, side);
            let Some(k) = fp.visit(&world.roads, h, depth) else {
                if !lookup.side_as_planned(&world.zoning, s, side, None) {
                    redo.insert(s);
                }
                continue;
            };
            if lookup.side_as_planned(&world.zoning, s, side, fp.plan_of(h)) {
                continue;
            }
            if settled.insert(k) {
                let face = fp.plans[&k].0.clone();
                let fits = |p: &Option<Plan>| {
                    face.iter()
                        .all(|&x| lookup.side_as_planned(&world.zoning, x.0, faces::side_of(x), p.as_ref()))
                };
                let alt = (1..face.len()).find_map(|r| {
                    let mut f = face.clone();
                    f.rotate_left(r);
                    let p = faces::plan(&world.roads, &f, depth);
                    (p.is_some() && fits(&p)).then_some(p)
                });
                if let Some(p) = alt
                    && let Some(e) = fp.plans.get_mut(&k)
                {
                    e.1 = p;
                    continue;
                }
            }
            if !lookup.side_as_planned(&world.zoning, s, side, fp.plan_of(h)) {
                redo.insert(s);
            }
        }
    }
    world.zoning.band_links.clear();
    for (_, plan) in fp.plans.values() {
        if let Some(plan) = plan {
            link_bands(&mut world.zoning, plan);
        }
    }
    if redo.is_empty() {
        return 0;
    }
    for s in &redo {
        world.zoning.built_for.remove(s);
    }
    world.zoning.roads_version = world.versions.roads.wrapping_add(1);
    let doomed = sync(world);
    world.cache.forget_zoning();
    crate::growth::remove_buildings(world, &doomed);
    crate::lots::reseat(world);
    world.cache.forget_zoning();
    redo.len()
}

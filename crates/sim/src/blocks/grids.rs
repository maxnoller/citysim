//! One grid per enclosed block: the lattices planned from the road graph's faces, kept or made again when the roads
//! round them change.

use super::*;

/// The face grids by their strip's cheap key (`strip_key`), each list in
/// ascending id: finding the lowest grid with a given strip without looking
/// at every grid (made once per regeneration of blocks).
#[derive(Clone, Default)]
pub(super) struct GridIndex(
    pub(super) BTreeMap<(i32, usize, [u32; 4]), Vec<LatticeId>>,
    /// Each grid's key (to take it out again).
    pub(super) BTreeMap<LatticeId, (i32, usize, [u32; 4])>,
);

impl GridIndex {
    pub(super) fn new(z: &Zoning) -> GridIndex {
        let mut ix = GridIndex::default();
        for &id in &z.face_lattices {
            if let Some(st) = z.lattice(id).and_then(|l| l.strip.as_ref()) {
                ix.0.entry(strip_key(st)).or_default().push(id);
                ix.1.insert(id, strip_key(st));
            }
        }
        ix
    }

    /// A grid that is no face lattice any more (`gc_lattices`).
    pub(super) fn remove(&mut self, id: LatticeId) {
        let Some(k) = self.1.remove(&id) else { return };
        if let Some(v) = self.0.get_mut(&k) {
            v.retain(|&x| x != id);
            if v.is_empty() {
                self.0.remove(&k);
            }
        }
    }

    /// The lowest face grid with exactly this strip.
    fn find(&self, z: &Zoning, st: &Strip) -> Option<LatticeId> {
        self.0
            .get(&strip_key(st))?
            .iter()
            .find(|&&id| {
                z.lattice(id)
                    .and_then(|l| l.strip.as_ref())
                    .is_some_and(|x| x.same_as(st))
            })
            .copied()
    }
}

/// The lattice of one band of a block's grid: the existing one with
/// exactly this strip (the lowest such), else a new one.
pub(super) fn face_lattice(z: &mut Zoning, ix: &mut GridIndex, st: &Strip) -> LatticeId {
    if let Some(id) = ix.find(z, st) {
        return id;
    }
    let id = alloc(z, Lattice::bent(st.clone()));
    z.face_lattices.insert(id);
    let v = ix.0.entry(strip_key(st)).or_default();
    let at = v.partition_point(|&x| x < id);
    v.insert(at, id);
    ix.1.insert(id, strip_key(st));
    id
}

/// Link the bands of a planned grid that exist (see `BandLink`).
/// (`was`: each link's value before its first write here.)
pub(super) fn link_bands(
    z: &mut Zoning,
    ix: &GridIndex,
    plan: &Plan,
    was: &mut BTreeMap<LatticeId, Option<crate::zoning::BandLink>>,
) {
    if !plan.linked {
        return;
    }
    let ids: Option<Vec<LatticeId>> = plan.bands.iter().map(|st| ix.find(z, st)).collect();
    let Some(ids) = ids else { return };
    for (k, &id) in ids.iter().enumerate() {
        was.entry(id).or_insert_with(|| z.band_links.get(&id).cloned());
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
/// (Between edits only: the blocks are in segment order.)
pub(super) fn side_blocks(z: &Zoning, s: SegmentId, side: Side) -> Vec<(LatticeId, [i32; 2], [i32; 2], u8)> {
    let mut v: Vec<_> = z
        .blocks_of_sorted(s)
        .iter()
        .filter(|b| b.side == side)
        .map(|b| (b.lattice, b.min, b.max, b.front as u8))
        .collect();
    v.sort();
    v
}

/// Does one side of a segment lie on its face's grid as planned (or, with
/// no plan, on no block grid at all)? With the side's blocks given and the grid of a band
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
        let _p = crate::prof::span("faces.plan");
        let plan = faces::plan(roads, &face, depth);
        self.plans.insert(k, (face, plan));
        Some(k)
    }

    pub(super) fn plan_of(&self, h: Half) -> Option<&Plan> {
        self.plans.get(self.face_of.get(&h)?)?.1.as_ref()
    }

    /// Is every side of face `k` as planned (`ok`)? A face laid out by an
    /// older build, which planned a face from wherever its walk began,
    /// may be on the plan from another of its pieces: when all its sides
    /// are on one such plan, that plan is kept for it and its blocks stay
    /// as they are (#118).
    pub(super) fn as_laid(
        &mut self,
        roads: &RoadNetwork,
        k: Half,
        depth: i32,
        ok: impl Fn(SegmentId, Side, Option<&Plan>) -> bool,
    ) -> bool {
        let Some((face, plan)) = self.plans.get(&k) else {
            return false;
        };
        if face.iter().all(|&h| ok(h.0, faces::side_of(h), plan.as_ref())) {
            return true;
        }
        if plan.is_none() {
            return false;
        }
        let face = face.clone();
        for alt in faces::plans_from_any_start(roads, &face, depth) {
            if self.plans[&k].1.as_ref() == Some(&alt) {
                continue;
            }
            if face.iter().all(|&h| ok(h.0, faces::side_of(h), Some(&alt))) {
                if let Some(e) = self.plans.get_mut(&k) {
                    e.1 = Some(alt);
                }
                return true;
            }
        }
        // A face an older build kept on its roads' own lattices (#136).
        if faces::kept_by_old_rule(roads, &face, depth) && face.iter().all(|&h| ok(h.0, faces::side_of(h), None)) {
            if let Some(e) = self.plans.get_mut(&k) {
                e.1 = None;
            }
            return true;
        }
        false
    }
}

/// Grow the set of segments whose blocks are made again until every face
/// around them is consistent: a segment whose face got a new grid (or lost
/// its grid) is redone, and so is every segment on a grid that one of them
/// leaves.
pub(super) fn close_over_faces(
    z: &Zoning,
    roads: &RoadNetwork,
    cache: &crate::derived::Derived,
    changed: &mut BTreeSet<SegmentId>,
    depth: i32,
) -> FacePlans {
    // (The blocks' index is in step with `z`, the road cell index with
    // `roads`.)
    let bix = &cache.block_ix;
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
    for &p in &ends {
        // (Through the road cell index; a scan of every node off the map.)
        match cache.nodes_at(roads, p) {
            Some(ns) => {
                for n in ns {
                    around.extend(roads.nodes[n].segments.iter().copied());
                }
            }
            None => {
                for (_, n) in roads.nodes.iter() {
                    if geom::same_pos(p, n.pos) {
                        around.extend(n.segments.iter().copied());
                    }
                }
            }
        }
    }
    around.sort();
    around.dedup();
    let mut starts: Vec<Half> = around.iter().flat_map(|&s| [(s, true), (s, false)]).collect();
    // (A side's grid found through the strips' index, as `side_as_planned`
    // finds it.)
    let ix = bix.grids().expect("the blocks' index is in step");
    let as_planned =
        |s: SegmentId, sd: Side, p: Option<&Plan>| planned(z, side_blocks(z, s, sd), s, sd, p, |band| ix.find(z, band));
    while let Some(s) = todo.pop() {
        if roads.segments.contains_key(s) {
            starts.extend([(s, true), (s, false)]);
        }
        for h in std::mem::take(&mut starts) {
            if fp.face_of.contains_key(&h) {
                continue;
            }
            let Some(k) = fp.visit(roads, h, depth) else {
                // (No face to plan, as `derive_faces` reads it: a side on a
                // face's grid comes off it.)
                if roads.segments.contains_key(h.0)
                    && !changed.contains(&h.0)
                    && !as_planned(h.0, faces::side_of(h), None)
                {
                    changed.insert(h.0);
                    todo.push(h.0);
                }
                continue;
            };
            let untouched = fp.plans[&k].0.iter().all(|x| !changed.contains(&x.0));
            // A face none of whose roads changed keeps its blocks when
            // they are on a plan of it (see `FacePlans::as_laid`).
            if untouched && fp.as_laid(roads, k, depth, as_planned) {
                continue;
            }
            let (face, plan) = &fp.plans[&k];
            for &x in face {
                if !changed.contains(&x.0) && !as_planned(x.0, faces::side_of(x), plan.as_ref()) {
                    changed.insert(x.0);
                    todo.push(x.0);
                }
            }
        }
        // Grids this road leaves (it went, or its side's face plans it
        // elsewhere now): all their roads redo, so a face that cannot be
        // walked any more (no plan) is found through them.
        let leaves =
            |side: Side| !roads.segments.contains_key(s) || !as_planned(s, side, fp.plan_of(faces::half(s, side)));
        let lats: BTreeSet<LatticeId> = z
            .blocks_of_sorted(s)
            .iter()
            .filter(|b| z.face_lattices.contains(&b.lattice) && leaves(b.side))
            .map(|b| b.lattice)
            .collect();
        let mut on: Vec<SegmentId> = lats.iter().flat_map(|&l| bix.segments_on(l)).collect();
        on.sort_unstable();
        on.dedup();
        for t in on {
            if changed.insert(t) {
                todo.push(t);
            }
        }
    }
    fp
}

/// What making an older save's blocks again did: how many roads got new
/// blocks, how many buildings moved onto the new lots, how many found no
/// lot and stand where they stood.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Remade {
    pub(crate) roads: usize,
    pub(crate) moved: u32,
    pub(crate) left: u32,
}

/// Make every block again (an older save's zoning): zones move onto the
/// new cells, buildings left on cells no block covers any more move onto
/// the new lots under them where those are free (`lots::reseat`).
pub(crate) fn renew_all(world: &mut World) -> Remade {
    world.zoning.built_for.clear();
    world.zoning.roads_version = world.versions.roads.wrapping_add(1);
    let doomed = sync(world);
    world.cache.forget_zoning();
    crate::growth::remove_buildings(world, &doomed);
    let (moved, left) = crate::lots::reseat(world);
    world.cache.forget_zoning();
    Remade {
        roads: world.roads.segments.len(),
        moved,
        left,
    }
}

/// After loading a save from before extension block 18: find the block
/// grids again (strips under the blocks of straight roads), then make the
/// blocks of every face that is not as laid out again (a save from before
/// block grids; a face an older build laid out from another of its pieces
/// is as laid, `FacePlans::as_laid`): zones move onto the new cells,
/// buildings onto the new lots under them where those are free.
pub(crate) fn derive_faces(world: &mut World) -> Remade {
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
    let z = &world.zoning;
    let ok = |s: SegmentId, side: Side, plan: Option<&Plan>| lookup.side_as_planned(z, s, side, plan);
    let mut seen: BTreeSet<Half> = BTreeSet::new();
    for (s, _) in world.roads.segments.iter() {
        for side in [Side::Right, Side::Left] {
            let h = faces::half(s, side);
            let Some(k) = fp.visit(&world.roads, h, depth) else {
                if !ok(s, side, None) {
                    redo.insert(s);
                }
                continue;
            };
            // Each face once: as laid, or the sides that are not as
            // planned are made again.
            if !seen.insert(k) || fp.as_laid(&world.roads, k, depth, ok) {
                continue;
            }
            for &x in &fp.plans[&k].0 {
                if !ok(x.0, faces::side_of(x), fp.plan_of(x)) {
                    redo.insert(x.0);
                }
            }
        }
    }
    world.zoning.band_links.clear();
    let ix = GridIndex::new(&world.zoning);
    for (_, plan) in fp.plans.values() {
        if let Some(plan) = plan {
            link_bands(&mut world.zoning, &ix, plan, &mut BTreeMap::new());
        }
    }
    if redo.is_empty() {
        return Remade::default();
    }
    for s in &redo {
        world.zoning.built_for.remove(s);
    }
    world.zoning.roads_version = world.versions.roads.wrapping_add(1);
    let doomed = sync(world);
    world.cache.forget_zoning();
    crate::growth::remove_buildings(world, &doomed);
    let (moved, left) = crate::lots::reseat(world);
    world.cache.forget_zoning();
    Remade {
        roads: redo.len(),
        moved,
        left,
    }
}

//! Buildings in a road's way: the reserve a road keeps clear, which grown buildings a new road takes down and what
//! that costs.

use super::*;

/// Every building whose footprint comes closer than `reach` to the curve,
/// in id order, with that distance and the curve point nearest to its
/// centre.
pub(crate) fn buildings_near(world: &World, c: &Curve, reach: f32) -> Vec<(BuildingId, f32, [f32; 2])> {
    let (lo, hi) = c.bounds();
    let pts = c.flatten(0.05);
    let mut out = Vec::new();
    // Only buildings whose corners' box comes within `reach` of the
    // curve's can pass the tests below; visited in id order.
    let mut slots = Vec::new();
    crate::spatial::buildings_near(
        world,
        [lo[0] - reach, lo[1] - reach],
        [hi[0] + reach, hi[1] + reach],
        &mut slots,
    );
    for id in slots.into_iter().filter_map(|k| world.buildings.key_at(k as usize)) {
        let b = &world.buildings[id];
        // Far from the curve's box by more than the building's
        // half-diagonal: its corners are too (no need to work them out).
        let fp = &b.footprint;
        let half = (fp.size[0].max(fp.size[1]) as f32) * crate::CELL_SIZE * 0.75 + 0.5;
        let cn = fp.center;
        if cn[0] - half > hi[0] + reach
            || cn[0] + half < lo[0] - reach
            || cn[1] - half > hi[1] + reach
            || cn[1] + half < lo[1] - reach
        {
            continue;
        }
        let poly = b.corners();
        let blo = poly
            .iter()
            .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
        let bhi = poly
            .iter()
            .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
        if blo[0] > hi[0] + reach || bhi[0] < lo[0] - reach || blo[1] > hi[1] + reach || bhi[1] < lo[1] - reach {
            continue;
        }
        let mut best = f32::INFINITY;
        for w in pts.windows(2) {
            let mut d = f32::INFINITY;
            for k in 0..4 {
                d = d.min(seg_seg_dist(w[0], w[1], poly[k], poly[(k + 1) % 4]));
            }
            best = best.min(d.min(point_polygon_dist(w[0], &poly)));
        }
        if best < reach {
            // The curve point nearest the building's centre.
            out.push((id, best, c.nearest(b.center()).2));
        }
    }
    out
}

impl World {
    /// The buildings standing in the reserve a road of `kind` would need
    /// along `curve` (measured as a road command measures what is in its
    /// way), in id order. Which of them give way:
    /// `Building::gives_way_to_roads`.
    pub fn buildings_in_reserve(&self, curve: &Curve, kind: RoadKind) -> Vec<BuildingId> {
        let r = self.roads.new_reserve(kind);
        buildings_near(self, &r.band(curve), reserve_reach(r))
            .into_iter()
            .map(|x| x.0)
            .collect()
    }
}

/// The nearest of `buildings_near`'s list (the first of equals), with the
/// curve point nearest to its centre.
pub(super) fn nearest_of(list: &[(BuildingId, f32, [f32; 2])]) -> Option<(BuildingId, [f32; 2])> {
    let mut best: Option<&(BuildingId, f32, [f32; 2])> = None;
    for x in list {
        if best.is_none_or(|b| x.1 < b.1) {
            best = Some(x);
        }
    }
    best.map(|b| (b.0, b.2))
}

/// How near a building may come to a road's centre line before it stands
/// in the road's reserve.
pub(super) fn reserve_reach(r: crate::Reserve) -> f32 {
    r.half() - 0.05
}

/// Buildings in the reserve a road of `kind` needs along `c`: added to
/// `clears` when the road clears its way (`clear`) and they give way to
/// roads; otherwise the nearest one that does not refuses the road.
pub(crate) fn clear_way(
    world: &World,
    c: &Curve,
    r: crate::Reserve,
    clear: bool,
    clears: &mut Vec<BuildingId>,
) -> Result<(), CommandError> {
    let near = buildings_near(world, &r.band(c), reserve_reach(r));
    let stays: Vec<(BuildingId, f32, [f32; 2])> = near
        .iter()
        .copied()
        .filter(|&(id, _, _)| !clear || !world.buildings[id].gives_way_to_roads())
        .collect();
    if let Some((building, at)) = nearest_of(&stays) {
        return Err(CommandError::BuildingInTheWay { at, building });
    }
    clears.extend(near.iter().map(|x| x.0));
    Ok(())
}

/// What taking these buildings down costs: the bulldozer's price by cell.
pub(crate) fn demolition_cost(world: &World, ids: &[BuildingId]) -> i64 {
    ids.iter()
        .filter_map(|&id| world.buildings.get(id))
        .map(|b| b.footprint.area() as i64)
        .sum::<i64>()
        * balance::BULLDOZE_COST_PER_CELL
}

/// [`demolition_cost`] (roundabouts).
pub(crate) fn demolition_price(world: &World, ids: &[BuildingId]) -> i64 {
    demolition_cost(world, ids)
}

/// How far the quadrilateral `poly` reaches into the reserve of any road
/// (metres; 0 or less: clear) and the unit direction away from the road it
/// reaches into deepest. Measured as `buildings_near` measures it, so a
/// building placed clear of every reserve never stands in the way of the
/// identical road being built again.
pub(crate) fn reserve_intrusion(world: &World, poly: &[[f32; 2]; 4]) -> (f32, [f32; 2]) {
    let centre = [
        poly.iter().map(|p| p[0]).sum::<f32>() / 4.0,
        poly.iter().map(|p| p[1]).sum::<f32>() / 4.0,
    ];
    let blo = poly
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let bhi = poly
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let mut worst = (f32::NEG_INFINITY, [0.0, 0.0]);
    for (_, seg) in world.roads.segments.iter() {
        let res = seg.reserve();
        let reach = res.half();
        let (lo, hi) = seg.curve.bounds();
        if blo[0] > hi[0] + reach || bhi[0] < lo[0] - reach || blo[1] > hi[1] + reach || bhi[1] < lo[1] - reach {
            continue;
        }
        let pts = res.band(&seg.curve).flatten(0.05);
        for w in pts.windows(2) {
            let mut d = point_polygon_dist(w[0], poly);
            for k in 0..4 {
                d = d.min(seg_seg_dist(w[0], w[1], poly[k], poly[(k + 1) % 4]));
            }
            if reach - d > worst.0 {
                let q = seg.curve.nearest(centre).2;
                let (dx, dy) = (centre[0] - q[0], centre[1] - q[1]);
                let n = libm::sqrtf(dx * dx + dy * dy).max(1e-6);
                worst = (reach - d, [dx / n, dy / n]);
            }
        }
    }
    // The land of roundabouts.
    for (_, c, r) in crate::roundabout::reserves(world) {
        let d = point_polygon_dist(c, poly);
        if r - d > worst.0 {
            let (dx, dy) = (centre[0] - c[0], centre[1] - c[1]);
            let n = libm::sqrtf(dx * dx + dy * dy).max(1e-6);
            worst = (r - d, [dx / n, dy / n]);
        }
    }
    worst
}

/// Is the quadrilateral `poly` clear of the reserve `reach` along `c`
/// (measured as [`buildings_near`] measures it)?
fn clear_of(c: &Curve, poly: &[[f32; 2]; 4], reach: f32) -> bool {
    let (lo, hi) = c.bounds();
    let blo = poly
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let bhi = poly
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    if blo[0] > hi[0] + reach || bhi[0] < lo[0] - reach || blo[1] > hi[1] + reach || bhi[1] < lo[1] - reach {
        return true;
    }
    let pts = c.flatten(0.05);
    for w in pts.windows(2) {
        let mut d = point_polygon_dist(w[0], poly);
        for k in 0..4 {
            d = d.min(seg_seg_dist(w[0], w[1], poly[k], poly[(k + 1) % 4]));
        }
        if d < reach {
            return false;
        }
    }
    true
}

/// The front `k` rows of a lot (towards its front).
fn front_rows(fp: &crate::Footprint, facing: crate::Facing, k: i32) -> ([i32; 2], [i32; 2]) {
    let (mut min, mut max) = (fp.min, fp.max);
    match facing {
        crate::Facing::PlusY => min[1] = max[1] - k + 1,
        crate::Facing::MinusY => max[1] = min[1] + k - 1,
        crate::Facing::PlusX => min[0] = max[0] - k + 1,
        crate::Facing::MinusX => max[0] = min[0] + k - 1,
    }
    (min, max)
}

/// The lot building `id` keeps when a road of `kind` along `curves` takes
/// the back of it: its front rows, as many as stay clear of the road's
/// reserve, at least the rows the building stands on
/// (`balance::BUILT_DEPTH`). `None` when the building itself is in the way
/// (or the lot is no deeper than the building).
pub(crate) fn shortened(world: &World, id: BuildingId, curves: &[Curve], kind: RoadKind) -> Option<crate::Footprint> {
    let b = world.buildings.get(id)?;
    let fp = b.footprint;
    let l = world.zoning.lattice(fp.lattice)?;
    let r = world.roads.new_reserve(kind);
    let reach = reserve_reach(r);
    let curves: Vec<Curve> = curves.iter().map(|c| r.band(c)).collect();
    let built = balance::BUILT_DEPTH as i32;
    for k in (built..fp.size[1] as i32).rev() {
        let (min, max) = front_rows(&fp, b.facing, k);
        let nf = crate::lots::placed(world, crate::Footprint::new(fp.lattice, l, min, max, b.facing));
        if curves.iter().all(|c| clear_of(c, &nf.corners(), reach)) {
            return Some(nf);
        }
    }
    None
}

/// Give building `id` the shorter lot `fp` (cells of its old lot outside
/// it are free again, their zone kept).
pub(crate) fn shorten(world: &mut World, id: BuildingId, fp: crate::Footprint) {
    let Some(b) = world.buildings.get(id) else { return };
    let old = b.footprint;
    let freed: Vec<crate::zoning::CellRef> = old.cells().filter(|&c| !fp.contains(c)).collect();
    crate::lots::claim(world, freed.into_iter(), None);
    world.buildings[id].footprint = fp;
    world.cache.buildings_ix.touch(crate::idmap::key_index(id));
    crate::lots::claim(world, fp.cells(), Some(id));
    crate::lots::refresh_around(world, &[old]);
    world.versions.buildings += 1;
    world.versions.grid += 1;
    // The old lot holds the new one: what changed lies inside it.
    let area = crate::changes::footprint_area(&old);
    crate::changes::note(world, crate::changes::Kind::Buildings, area);
    crate::changes::note(world, crate::changes::Kind::Grid, area);
}

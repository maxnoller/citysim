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
    crate::spatial::buildings(world).query(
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
        buildings_near(self, curve, reserve_reach(kind))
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
pub(super) fn reserve_reach(kind: RoadKind) -> f32 {
    kind.reserve_half_width_m() - 0.05
}

/// Buildings in the reserve a road of `kind` needs along `c`: added to
/// `clears` when the road clears its way (`clear`) and they give way to
/// roads; otherwise the nearest one that does not refuses the road.
pub(crate) fn clear_way(
    world: &World,
    c: &Curve,
    kind: RoadKind,
    clear: bool,
    clears: &mut Vec<BuildingId>,
) -> Result<(), CommandError> {
    let near = buildings_near(world, c, reserve_reach(kind));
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
        let reach = seg.kind.reserve_half_width_m();
        let (lo, hi) = seg.curve.bounds();
        if blo[0] > hi[0] + reach || bhi[0] < lo[0] - reach || blo[1] > hi[1] + reach || bhi[1] < lo[1] - reach {
            continue;
        }
        let pts = seg.curve.flatten(0.05);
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

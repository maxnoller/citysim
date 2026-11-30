//! Which sizes fit at a junction: room between neighbouring junctions and roads, the land a ring takes from zoning.

use super::*;

/// Does a roundabout of `size` fit at node `n`? The arms' give-way lines on
/// success.
pub(crate) fn fit(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, crate::junction::JunctionState>,
    n: NodeId,
    size: RoundaboutSize,
) -> Result<Vec<RingArm>, RingProblem> {
    fit_with(roads, states, n, size, true)
}

/// The arms of a ring a saved town holds (a load): its own arms decide, as
/// in [`fit`]; the room it leaves its neighbours, the roads near it and the
/// sweep between its arms are not asked again. A running town builds a
/// ring only where all of it holds and keeps it while its own roads stay
/// as they are, even when an edit next door would refuse it now; the load
/// keeps it too.
pub(crate) fn fit_saved(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, crate::junction::JunctionState>,
    n: NodeId,
    size: RoundaboutSize,
) -> Result<Vec<RingArm>, RingProblem> {
    fit_with(roads, states, n, size, false)
}

fn fit_with(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, crate::junction::JunctionState>,
    n: NodeId,
    size: RoundaboutSize,
    strict: bool,
) -> Result<Vec<RingArm>, RingProblem> {
    let node = roads.nodes.get(n).ok_or(RingProblem::TooFewArms)?;
    let deg = node.segments.len();
    // Two roads joining (a bend, a straight joint, where the highway meets
    // the town) take a ring too (#135): a turning circle, traffic calming.
    if deg < 2 {
        return Err(RingProblem::TooFewArms);
    }
    if deg > balance::RING_MAX_ARMS {
        return Err(RingProblem::TooManyArms);
    }
    let dims = size.dims();
    let c = node.pos;
    let reserve = dims.reserve_r();
    let map = crate::MAP_CELLS as f32 * crate::CELL_SIZE;
    if c[0] - reserve < 0.0 || c[1] - reserve < 0.0 || c[0] + reserve > map || c[1] + reserve > map {
        return Err(RingProblem::OffMap);
    }
    let mut arms = Vec::with_capacity(deg);
    for &s in &node.segments {
        let seg = &roads.segments[s];
        if seg.kind == RoadKind::Highway && size != RoundaboutSize::Grand {
            return Err(RingProblem::Highway);
        }
        if size == RoundaboutSize::Mini && seg.kind != RoadKind::Street {
            return Err(RingProblem::AvenueOnMini);
        }
        let other = if seg.a == n { seg.b } else { seg.a };
        let far_at = roads.nodes[other].pos;
        let Some(setback) = reach_radius(roads, n, s, dims.give_way_r()) else {
            return Err(RingProblem::NeighbourTooClose { at: far_at });
        };
        // Room before the next junction: its own box (as a ring too, if
        // it is one), and a stretch of road with room for a car or two.
        // (A junction not rebuilt yet after a road edit: its geometry now.)
        let far_degree_now = roads.nodes[other].segments.len();
        let far_setback = states
            .get(other)
            .filter(|j| j.arms.len() == far_degree_now)
            .and_then(|j| j.arm_of(s).map(|a| j.arms[a].setback))
            .unwrap_or_else(|| {
                let (arms, _) = crate::junction::build_geometry(roads, other);
                arms.iter().find(|a| a.segment == s).map_or(0.0, |a| a.setback)
            });
        let far_degree = roads.nodes[other].segments.len();
        let need = balance::RING_MIN_ARM_M + if far_degree >= 3 { far_setback } else { 0.0 };
        if strict && seg.length - setback < need {
            return Err(RingProblem::NeighbourTooClose { at: far_at });
        }
        let pose = seg.pose_dir(seg.a == n, setback, 0.0);
        arms.push(RingArm {
            segment: s,
            kind: seg.kind,
            setback,
            angle: angle_of(c, pose.pos),
            splitter: size != RoundaboutSize::Mini,
        });
    }
    if !strict {
        return Ok(arms);
    }
    // Roads that are not arms must keep off the ring's land.
    for (s, seg) in roads.segments.iter() {
        if node.segments.contains(&s) {
            continue;
        }
        let (lo, hi) = seg.curve.bounds();
        let r = reserve + seg.kind.half_width_m();
        if lo[0] > c[0] + r || hi[0] < c[0] - r || lo[1] > c[1] + r || hi[1] < c[1] - r {
            continue;
        }
        let (_, d, q) = seg.nearest(c);
        if d < r {
            return Err(RingProblem::RoadInTheWay { at: q });
        }
    }
    // Neighbouring arms: room on the ring between one arm's entry and the
    // next one's exit (the paths of the first exit).
    let angles: Vec<f32> = arms.iter().map(|a| a.angle).collect();
    for i in 0..deg {
        let next = (0..deg)
            .filter(|&j| j != i)
            .min_by(|&x, &y| sweep(angles[i], angles[x]).total_cmp(&sweep(angles[i], angles[y])))
            .expect("two or more arms");
        let (a, b) = (&arms[i], &arms[next]);
        let gap = sweep(a.angle, b.angle);
        let need = entry_angle(&dims, a, 0, 0) + exit_angle(&dims, b, 0, 0) + balance::RING_MIN_SWEEP;
        let kerbs = (a.kind.half_width_m() + b.kind.half_width_m() + 1.5) / dims.outer_r;
        if gap < need.max(kerbs) {
            let degrees = gap.to_degrees();
            let mid = on_circle(c, dims.outer_r, a.angle - gap * 0.5);
            return Err(RingProblem::ArmsTooClose { degrees, at: mid });
        }
    }
    Ok(arms)
}

/// Every roundabout as `(node, centre, reserve radius)`, in node order
/// (zoning keeps its land clear).
pub(crate) fn reserves(world: &World) -> Vec<(NodeId, [f32; 2], f32)> {
    world
        .traffic
        .junction_states
        .iter()
        .filter_map(|(n, j)| {
            let s = j.ring?;
            Some((n, world.roads.nodes.get(n)?.pos, s.dims().reserve_r()))
        })
        .collect()
}

/// The land a ring of `size` at node `n` takes beyond today's: the zone
/// cells under it and the buildings on it (in id order). One function for
/// the preview and the command (the rule roads use for buildings in their
/// way will meet it here).
pub(crate) fn land_taken(world: &World, n: NodeId, size: RoundaboutSize) -> (Vec<CellRef>, Vec<BuildingId>) {
    let Some(node) = world.roads.nodes.get(n) else {
        return (Vec::new(), Vec::new());
    };
    let c = node.pos;
    let r = size.dims().reserve_r();
    let cells = crate::blocks::cells_under_ring(world, c, r);
    let mut buildings: Vec<BuildingId> = cells
        .iter()
        .filter_map(|&cr| world.zoning.cell(cr).and_then(|x| x.building))
        .collect();
    for (id, b) in world.buildings.iter() {
        let p = b.center();
        let reach = r + (b.footprint.size[0].max(b.footprint.size[1]) as f32) * crate::CELL_SIZE;
        if geom::dist(p, c) > reach {
            continue;
        }
        let q = world.zoning.lot_quad(&b.footprint).unwrap_or_else(|| b.corners());
        if crate::build::point_polygon_distance(c, &q) < r {
            buildings.push(id);
        }
    }
    buildings.sort();
    buildings.dedup();
    let cells = cells
        .into_iter()
        .filter(|&cr| {
            world
                .zoning
                .cell(cr)
                .is_some_and(|x| x.blocked != Some(crate::Blocked::Road))
        })
        .collect();
    (cells, buildings)
}

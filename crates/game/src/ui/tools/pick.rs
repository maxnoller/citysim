//! Picking things in the world under the pointer: junctions, cars, people on foot, buildings, road stretches.

use super::*;

/// A junction (three or more arms, or a roundabout) within `reach` of `p`.
pub fn junction_near(world: &World, p: [f32; 2], reach: f32) -> Option<(NodeId, [f32; 2])> {
    node_near(world, p, reach, false)
}

/// [`junction_near`], and with `joints` also where two roads join (a bend, a
/// straight joint, the highway's end): the junction tool builds a ring
/// there too (#135).
pub fn node_near(world: &World, p: [f32; 2], reach: f32, joints: bool) -> Option<(NodeId, [f32; 2])> {
    let mut best: Option<(f32, NodeId, [f32; 2])> = None;
    for (n, node) in world.roads.nodes.iter() {
        let ring = citysim_sim::roundabout::roundabout(world, n).is_some();
        if node.segments.len() < 3 && !ring && !(joints && node.segments.len() == 2) {
            continue;
        }
        let d = dist(node.pos, p);
        if d <= reach && best.is_none_or(|b| d < b.0) {
            best = Some((d, n, node.pos));
        }
    }
    best.map(|b| (b.1, b.2))
}

/// How far behind the sim's point (the front of a car) its body reaches
/// for picking: a car's length plus what it is drawn behind (gfx draws one
/// fixed update back).
pub(super) const PICK_BODY_M: f32 = 5.0;

/// The vehicle nearest to `p` within `reach` metres of its body (from the
/// sim's point at its front back along its heading).
pub fn vehicle_near(world: &World, p: [f32; 2], reach: f32) -> Option<citysim_sim::VehicleId> {
    let mut best: Option<(f32, citysim_sim::VehicleId)> = None;
    for (id, v) in world.vehicles.iter() {
        if (v.pos[0] - p[0]).abs() > reach + 10.0 || (v.pos[1] - p[1]).abs() > reach + 10.0 {
            continue;
        }
        let (front, dir) = citysim_sim::drive::vehicle_pose(world, v);
        let (f, dir, q) = (Vec2::from(front), Vec2::from(dir).normalize_or(Vec2::X), Vec2::from(p));
        let back = (f - q).dot(dir).clamp(0.0, PICK_BODY_M);
        let d = q.distance(f - dir * back);
        if d <= reach && best.is_none_or(|b| d < b.0) {
            best = Some((d, id));
        }
    }
    best.map(|b| b.1)
}

/// What the inspect tool points at: a car, a building, a junction, a road
/// stretch (in that order).
pub fn target_at(world: &World, p: [f32; 2], radius: f32) -> Option<WorldTarget> {
    // Cars are small from far away: the reach grows with the zoom (the
    // cursor radius is a fixed number of pixels in metres).
    // A stop pointed at right on its pole (a bus standing at it is picked by its body further along).
    if let Some(s) = stop_near(world, p, 4.0) {
        return Some(WorldTarget::Stop(s));
    }
    if let Some(v) = vehicle_near(world, p, 3.2f32.max(radius * 0.45)) {
        return Some(WorldTarget::Vehicle(v));
    }
    // People are smaller still: a closer reach, and only near enough to
    // see them.
    if radius < 12.0
        && let Some(c) = walker_near(world, p, 1.2f32.max(radius * 0.35))
    {
        return Some(WorldTarget::Walker(c));
    }
    if let Some(s) = stop_near(world, p, 7.0f32.max(radius * 0.5)) {
        return Some(WorldTarget::Stop(s));
    }
    if let Some(b) = zoning::building_at(world, p) {
        return Some(WorldTarget::Building(b));
    }
    if let Some((node, pos)) = junction_near(world, p, radius.clamp(4.0, 10.0)) {
        return Some(WorldTarget::Junction { node, pos });
    }
    let (s, _, d) = world.roads.nearest_segment(p, 9.0)?;
    let half = world.roads.segments[s].kind.half_width_m() + 1.0;
    if d > half.max(radius * 0.5) {
        return None;
    }
    Some(WorldTarget::Road(stretch_target(world, &Stretch::of(world, s))))
}

pub fn stretch_target(world: &World, st: &Stretch) -> RoadStretch {
    RoadStretch {
        segments: st.segments(),
        points: st.polyline(world),
    }
}

pub fn target_exists(world: &World, t: &WorldTarget) -> bool {
    match t {
        WorldTarget::Building(id) => world.buildings.contains_key(*id),
        WorldTarget::Road(s) => s.segments.iter().all(|&id| world.roads.segments.contains_key(id)),
        WorldTarget::Junction { node, .. } => world.roads.nodes.get(*node).is_some_and(|n| n.segments.len() >= 3),
        WorldTarget::Vehicle(v) => world.vehicles.contains_key(*v),
        WorldTarget::Walker(c) => citysim_sim::walk::walker_of(world, *c).is_some(),
        WorldTarget::Stop(s) => world.transit.stops.contains_key(*s),
        WorldTarget::Line(l) => world.transit.lines.contains_key(*l),
    }
}

/// The person on foot nearest to `p` within `reach` metres (children walk
/// beside their adult: the adult is picked).
pub fn walker_near(world: &World, p: [f32; 2], reach: f32) -> Option<citysim_sim::CitizenId> {
    let mut best: Option<(f32, citysim_sim::CitizenId)> = None;
    for (&id, w) in world.walking.walkers.iter() {
        let d = dist(w.pos, p);
        if d <= reach && w.done_m() > 1.4 && w.left_m() > 1.4 && best.is_none_or(|b| d < b.0) {
            best = Some((d, id));
        }
    }
    best.map(|b| b.1)
}

/// The public transport stop nearest to `p` within `reach` metres.
pub fn stop_near(world: &World, p: [f32; 2], reach: f32) -> Option<citysim_sim::StopId> {
    world
        .transit
        .stops
        .iter()
        .map(|(id, s)| (dist(s.pos, p), id))
        .filter(|x| x.0 <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

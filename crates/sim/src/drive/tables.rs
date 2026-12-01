//! Tables the drivers read, rebuilt when junctions or their control change: stop-line setbacks, left-turn pockets,
//! the route search's junction delays and turn costs, and which lanes of a segment lead where.

use super::*;

/// Index of a lane: segment slot, direction, lane.
pub(crate) fn lane_key(s: SegmentId, forward: bool, lane: u8) -> usize {
    key_index(s) * 2 * LANE_SLOTS + RoadSegment::dir(forward) * LANE_SLOTS + (lane as usize).min(LANE_SLOTS - 1)
}

/// Stop lines per segment slot: `[setback at a, setback at b]`.
pub(crate) fn build_setbacks(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0f32; 2]; roads.segments.slot_count()];
    for (s, seg) in roads.segments.iter() {
        let at = |n: NodeId| {
            states
                .get(n)
                .and_then(|j| j.arm_of(s).map(|a| j.arms[a].setback))
                .unwrap_or(0.0)
        };
        out[key_index(s)] = [at(seg.a), at(seg.b)];
    }
    out
}

/// Expected wait at the junction a segment direction leads to, by its
/// control and this approach's role there (routing costs).
pub(crate) fn build_route_delays(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0f32; 2]; roads.segments.slot_count()];
    for (s, seg) in roads.segments.iter() {
        let wait = |n: NodeId| {
            let Some(j) = states.get(n).filter(|j| j.arms.len() >= 3 || j.ring.is_some()) else {
                return 0.0;
            };
            let Some(arm) = j.arm_of(s) else { return 0.0 };
            match j.control {
                JunctionControl::Signal => {
                    let main = j
                        .plan
                        .as_ref()
                        .and_then(|p| p.phases.get(p.main as usize))
                        .is_some_and(|ph| ph.arms.contains(&(arm as u8)));
                    if main {
                        balance::ROUTE_SIGNAL_MAIN_S
                    } else {
                        balance::ROUTE_SIGNAL_SIDE_S
                    }
                }
                JunctionControl::Roundabout => balance::ROUTE_RING_S,
                JunctionControl::Priority => {
                    if j.arms[arm].major {
                        balance::ROUTE_MAJOR_S
                    } else if j.arms.iter().any(|a| a.major) {
                        balance::ROUTE_GIVE_WAY_S
                    } else {
                        balance::ROUTE_ALL_WAY_S
                    }
                }
            }
        };
        // Travel a -> b waits at b, b -> a at a. Along a pedestrian street
        // only to reach its buildings: through routes pay for passing it.
        let through = if seg.kind.pedestrian() {
            balance::PEDESTRIAN_THROUGH_S
        } else {
            0.0
        };
        out[key_index(s)] = [wait(seg.b) + through, wait(seg.a) + through];
    }
    out
}

/// Extra routing cost of every turn at every junction (see
/// `Derived::route_turns`): drivers avoid turning left across a busy road
/// (the more oncoming lanes, the more so) and crossing a major road from a
/// minor one; at an all-way stop every way costs the same.
pub(crate) fn build_route_turns(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
) -> Vec<Vec<f32>> {
    let mut out = vec![Vec::new(); roads.nodes.slot_count()];
    for (n, node) in roads.nodes.iter() {
        let deg = node.segments.len();
        let Some(j) = states
            .get(n)
            .filter(|j| (j.arms.len() >= 3 || j.ring.is_some()) && j.arms.len() == deg)
        else {
            continue;
        };
        let any_major = j.arms.iter().any(|a| a.major);
        let mut t = vec![0.0f32; deg * deg];
        for (pi, &si) in node.segments.iter().enumerate() {
            let Some(a) = j.arm_of(si) else { continue };
            let arm = &j.arms[a];
            let mut oncoming = arm
                .opposite
                .and_then(|o| j.arms.get(o as usize))
                .map_or(1.0, |o| o.lanes_in as f32);
            // A left turn waiting in a pocket (with its own phase at
            // signals) costs less.
            if j.movements
                .iter()
                .any(|m| m.from_arm as usize == a && m.from_lane >= arm.lanes_in)
            {
                oncoming *= balance::ROUTE_POCKET_LEFT_SHARE;
            }
            let major_lanes: f32 = j
                .arms
                .iter()
                .filter(|x| x.major)
                .map(|x| x.lanes_in as f32)
                .sum::<f32>()
                * 0.5;
            for (po, &so) in node.segments.iter().enumerate() {
                let Some(b) = j.arm_of(so) else { continue };
                let turn = j.movements_between(a, b).next().map(|(_, m)| m.turn);
                let c = match (j.control, turn) {
                    (_, None) => 0.0,
                    // Round the ring: the time beyond crossing its box at
                    // the speed limit.
                    (JunctionControl::Roundabout, Some(_)) => j
                        .movements_between(a, b)
                        .find(|(_, m)| m.preferred)
                        .and_then(|(i, m)| {
                            let ring = j.ring_geom.0.as_ref()?;
                            let v = crate::roundabout::path_speed(ring, j, i);
                            let straight = (j.arms[a].setback + j.arms[b].setback) / balance::STREET_SPEED_LIMIT;
                            Some((m.length / v - straight).max(0.0))
                        })
                        .unwrap_or(0.0),
                    (JunctionControl::Signal, Some(Turn::Left)) => balance::ROUTE_LEFT_PER_LANE_S * oncoming,
                    (JunctionControl::Signal, Some(Turn::Right)) => balance::ROUTE_RIGHT_S,
                    (JunctionControl::Signal, _) => 0.0,
                    (JunctionControl::Priority, _) if !any_major => 0.0,
                    (JunctionControl::Priority, Some(turn)) => match (arm.major, turn) {
                        (true, Turn::Left) => balance::ROUTE_LEFT_PER_LANE_S * 0.5 * oncoming,
                        (true, _) => 0.0,
                        (false, Turn::Right) => balance::ROUTE_RIGHT_S,
                        (false, Turn::Left) => balance::ROUTE_LEFT_PER_LANE_S * major_lanes,
                        (false, _) => balance::ROUTE_LEFT_PER_LANE_S * 0.5 * major_lanes,
                    },
                };
                t[pi * deg + po] = c;
            }
        }
        out[key_index(n)] = t;
    }
    out
}

/// Turn pocket lengths per segment slot (`junction::pocket_lengths`).
pub(crate) fn build_pockets(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0f32; 2]; roads.segments.slot_count()];
    for (s, seg) in roads.segments.iter() {
        if seg.kind.pocket_lane().is_some() {
            out[key_index(s)] = crate::junction::pocket_lengths(roads, states, s);
        }
    }
    out
}

/// Where the turn pocket of segment `s` in direction `forward` opens, as
/// progress along travel, given its stop line (`None`: no pocket).
pub(super) fn pocket_start(pockets: &[[f32; 2]], s: SegmentId, forward: bool, stop: f32) -> Option<f32> {
    let len = pockets.get(key_index(s))?[usize::from(!forward)];
    (len > 0.0).then_some(stop - len)
}

/// Make sure the stop lines and routing delays match the junctions.
#[inline(never)]
pub(crate) fn ensure_tables(world: &mut World) {
    // (Pockets also end short of a tram island on a strip: `transit::island_pockets`.)
    let pockets_key = (world.traffic.junctions_version, world.transit.version);
    if world.cache.setbacks_key != Some(world.traffic.junctions_version) || world.cache.pockets_key != Some(pockets_key)
    {
        // Every junction's set-back stop lines (read before a junction's
        // entries are decided; after a load they are not built).
        for j in world.traffic.junction_states.values_mut() {
            j.ensure_waits();
        }
        world.cache.setbacks = build_setbacks(&world.roads, &world.traffic.junction_states);
        world.cache.pockets = build_pockets(&world.roads, &world.traffic.junction_states);
        if !world.transit.tracks.is_empty() {
            for (s, _) in world.roads.segments.iter() {
                let i = key_index(s);
                world.cache.pockets[i] = crate::transit::island_pockets(world, s, world.cache.pockets[i]);
            }
        }
        world.cache.setbacks_key = Some(world.traffic.junctions_version);
        world.cache.pockets_key = Some(pockets_key);
    }
    let key = (world.traffic.junctions_version, world.traffic.control_version);
    if world.cache.route_delay_key != Some(key) {
        world.cache.route_delay = build_route_delays(&world.roads, &world.traffic.junction_states);
        world.cache.route_turns = build_route_turns(&world.roads, &world.traffic.junction_states);
        world.cache.route_bound = crate::path::Bound::of(&world.roads);
        world.cache.route_delay_key = Some(key);
    }
}

/// Drivable stretch of a segment direction, metres from the node it is
/// entered by: from the end of the box behind to the stop line ahead.
pub(crate) fn lane_range(setbacks: &[[f32; 2]], s: SegmentId, forward: bool, len: f32) -> (f32, f32) {
    let [at_a, at_b] = setbacks.get(key_index(s)).copied().unwrap_or([0.0, 0.0]);
    let (start, end) = if forward { (at_a, at_b) } else { (at_b, at_a) };
    let stop = len - end;
    if start <= stop {
        (start, stop)
    } else {
        let m = ((start + stop) * 0.5).clamp(0.0, len);
        (m, m)
    }
}

/// Drivable stretch of segment `s` in direction `forward` (public view of
/// the stop lines: `(start, stop)` metres along the direction of travel).
pub fn drivable_range(world: &World, s: SegmentId, forward: bool) -> Option<(f32, f32)> {
    let seg = world.roads.segments.get(s)?;
    let at = |n: NodeId| crate::junction::setback(world, n, s);
    let (a, b) = (at(seg.a), at(seg.b));
    let sb = [[a, b]];
    // A one-entry table indexed like the real one.
    let mut table = vec![[0.0f32; 2]; key_index(s) + 1];
    table[key_index(s)] = sb[0];
    Some(lane_range(&table, s, forward, seg.length))
}

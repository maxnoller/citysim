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
    for s in roads.segments.keys() {
        out[key_index(s)] = setbacks_of(roads, states, s);
    }
    out
}

/// The stop lines of segment `s` (none: a segment that is gone).
fn setbacks_of(roads: &RoadNetwork, states: &crate::side::SideTable<NodeId, JunctionState>, s: SegmentId) -> [f32; 2] {
    let Some(seg) = roads.segments.get(s) else {
        return [0.0; 2];
    };
    let at = |n: NodeId| {
        states
            .get(n)
            .and_then(|j| j.arm_of(s).map(|a| j.arms[a].setback))
            .unwrap_or(0.0)
    };
    [at(seg.a), at(seg.b)]
}

/// Expected wait at the junction a segment direction leads to, by its
/// control and this approach's role there (routing costs).
pub(crate) fn build_route_delays(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0f32; 2]; roads.segments.slot_count()];
    for s in roads.segments.keys() {
        out[key_index(s)] = route_delay_of(roads, states, s);
    }
    out
}

/// The expected waits of segment `s`, `[travelling a -> b, b -> a]`.
fn route_delay_of(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
    s: SegmentId,
) -> [f32; 2] {
    let Some(seg) = roads.segments.get(s) else {
        return [0.0; 2];
    };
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
    [wait(seg.b) + through, wait(seg.a) + through]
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
    for n in roads.nodes.keys() {
        out[key_index(n)] = route_turns_of(roads, states, n);
    }
    out
}

/// The turn costs at junction `n` (empty: not a junction of three or more).
fn route_turns_of(roads: &RoadNetwork, states: &crate::side::SideTable<NodeId, JunctionState>, n: NodeId) -> Vec<f32> {
    {
        let Some(node) = roads.nodes.get(n) else {
            return Vec::new();
        };
        let deg = node.segments.len();
        let Some(j) = states
            .get(n)
            .filter(|j| (j.arms.len() >= 3 || j.ring.is_some()) && j.arms.len() == deg)
        else {
            return Vec::new();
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
        t
    }
}

/// Turn pocket lengths per segment slot (`junction::pocket_lengths`).
pub(crate) fn build_pockets(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0f32; 2]; roads.segments.slot_count()];
    for s in roads.segments.keys() {
        out[key_index(s)] = pockets_of(roads, states, s);
    }
    out
}

fn pockets_of(roads: &RoadNetwork, states: &crate::side::SideTable<NodeId, JunctionState>, s: SegmentId) -> [f32; 2] {
    match roads.segments.get(s) {
        Some(seg) if seg.kind.pocket_lane().is_some() => crate::junction::pocket_lengths(roads, states, s),
        _ => [0.0; 2],
    }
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
    let jv = world.traffic.junctions_version;
    let key = (jv, world.traffic.control_version);
    // (Pockets also end short of a tram island on a strip:
    // `transit::island_pockets`.)
    let pockets_key = (jv, world.transit.version);
    if world.cache.setbacks_key == Some(jv)
        && world.cache.pockets_key == Some(pockets_key)
        && world.cache.route_delay_key == Some(key)
    {
        return;
    }
    // Where road edits touched the junctions since the tables were made: only
    // the roads and junctions there are worked out again (everything, when
    // the record cannot say, the control of junctions changed or the lines
    // did).
    let mut cursor = world.cache.tables_touch;
    let touched = crate::changes::touched_since(world, &mut cursor);
    world.cache.tables_touch = cursor;
    let local = touched.filter(|_| {
        world.cache.setbacks_key.is_some()
            && world.cache.route_delay_key.is_some()
            && world.cache.pockets_key.is_some_and(|k| k.1 == pockets_key.1)
    });
    let (segs, nodes) = match local {
        Some((segs, nodes)) => {
            let roads = &world.roads;
            // (The tables are by slot: an id gone from a slot another now
            // holds stands for the slot, worked out for what is there.)
            let mut segs: std::collections::BTreeSet<SegmentId> = segs
                .into_iter()
                .map(|s| roads.segments.key_at(key_index(s)).unwrap_or(s))
                .collect();
            let mut nodes: std::collections::BTreeSet<NodeId> = nodes
                .into_iter()
                .map(|n| roads.nodes.key_at(key_index(n)).unwrap_or(n))
                .collect();
            for &n in &nodes {
                if let Some(x) = roads.nodes.get(n) {
                    segs.extend(x.segments.iter().copied());
                }
            }
            for &s in &segs {
                if let Some(x) = roads.segments.get(s) {
                    nodes.extend([x.a, x.b]);
                }
            }
            (Some(segs), nodes)
        }
        None => (None, Default::default()),
    };
    let roads = &world.roads;
    let (ns, nn) = (roads.segments.slot_count(), roads.nodes.slot_count());
    if world.cache.setbacks_key != Some(jv) || world.cache.pockets_key != Some(pockets_key) {
        // Every junction's set-back stop lines (read before a junction's
        // entries are decided; after a load they are not built).
        match &segs {
            Some(segs) => {
                for &n in &nodes {
                    if let Some(j) = world.traffic.junction_states.get_mut(n) {
                        j.ensure_waits();
                    }
                }
                let (roads, states) = (&world.roads, &world.traffic.junction_states);
                let c = &mut world.cache;
                c.setbacks.resize(ns, [0.0; 2]);
                c.pockets.resize(ns, [0.0; 2]);
                for &s in segs {
                    let k = key_index(s);
                    if k >= ns {
                        continue;
                    }
                    c.setbacks[k] = setbacks_of(roads, states, s);
                    c.pockets[k] = pockets_of(roads, states, s);
                }
            }
            None => {
                for j in world.traffic.junction_states.values_mut() {
                    j.ensure_waits();
                }
                let (roads, states) = (&world.roads, &world.traffic.junction_states);
                world.cache.setbacks = build_setbacks(roads, states);
                world.cache.pockets = build_pockets(roads, states);
            }
        }
        if !world.transit.tracks.is_empty() {
            let live: Vec<SegmentId> = match &segs {
                Some(segs) => segs
                    .iter()
                    .copied()
                    .filter(|&s| world.roads.segments.contains_key(s))
                    .collect(),
                None => world.roads.segments.keys().collect(),
            };
            for s in live {
                let i = key_index(s);
                world.cache.pockets[i] = crate::transit::island_pockets(world, s, world.cache.pockets[i]);
            }
        }
        world.cache.setbacks_key = Some(jv);
        world.cache.pockets_key = Some(pockets_key);
    }
    let (roads, states) = (&world.roads, &world.traffic.junction_states);
    if world.cache.route_delay_key != Some(key) {
        let c = &mut world.cache;
        match (&segs, c.route_delay_key.is_some_and(|k| k.1 == key.1)) {
            (Some(segs), true) => {
                c.route_delay.resize(ns, [0.0; 2]);
                c.route_turns.resize(nn, Vec::new());
                for &s in segs {
                    if key_index(s) < ns {
                        c.route_delay[key_index(s)] = route_delay_of(roads, states, s);
                    }
                }
                for &n in &nodes {
                    if key_index(n) < nn {
                        c.route_turns[key_index(n)] = route_turns_of(roads, states, n);
                    }
                }
                c.route_speeds.update(roads, segs.iter().copied());
            }
            _ => {
                c.route_delay = build_route_delays(roads, states);
                c.route_turns = build_route_turns(roads, states);
                c.route_speeds = crate::path::Speeds::of(roads);
            }
        }
        c.route_bound = c.route_speeds.bound(roads);
        c.route_delay_key = Some(key);
    }
}

/// The tables as made from nothing, against those kept (tests:
/// `World::check_derived`); only when they are up to date.
pub(crate) fn check_tables(world: &World) -> Result<(), String> {
    let key = (world.traffic.junctions_version, world.traffic.control_version);
    let c = &world.cache;
    if c.setbacks_key != Some(key.0)
        || c.pockets_key != Some((key.0, world.transit.version))
        || c.route_delay_key != Some(key)
    {
        return Ok(());
    }
    let (roads, states) = (&world.roads, &world.traffic.junction_states);
    let trim = |v: &[[f32; 2]]| -> Vec<[u32; 2]> {
        let mut v: Vec<[u32; 2]> = v.iter().map(|x| [x[0].to_bits(), x[1].to_bits()]).collect();
        while v.last().is_some_and(|x| *x == [0, 0]) {
            v.pop();
        }
        v
    };
    if trim(&c.setbacks) != trim(&build_setbacks(roads, states)) {
        return Err("stop lines differ from a rebuild".into());
    }
    let mut pockets = build_pockets(roads, states);
    if !world.transit.tracks.is_empty() {
        for s in roads.segments.keys() {
            let i = key_index(s);
            pockets[i] = crate::transit::island_pockets(world, s, pockets[i]);
        }
    }
    if trim(&c.pockets) != trim(&pockets) {
        return Err("turn pockets differ from a rebuild".into());
    }
    if trim(&c.route_delay) != trim(&build_route_delays(roads, states)) {
        return Err("route delays differ from a rebuild".into());
    }
    let turns = |v: &[Vec<f32>]| -> Vec<Vec<u32>> {
        let mut v: Vec<Vec<u32>> = v.iter().map(|x| x.iter().map(|f| f.to_bits()).collect()).collect();
        while v.last().is_some_and(|x| x.is_empty()) {
            v.pop();
        }
        v
    };
    let (ta, tb) = (turns(&c.route_turns), turns(&build_route_turns(roads, states)));
    if ta != tb {
        let k = (0..ta.len().max(tb.len())).find(|&k| ta.get(k) != tb.get(k));
        let node = k.and_then(|k| roads.nodes.key_at(k));
        let j = node.and_then(|n| states.get(n));
        return Err(format!(
            "turn costs differ from a rebuild at node slot {k:?} ({node:?}): kept {:?}, made {:?}; control {:?} \
             ring {:?}",
            k.and_then(|k| ta.get(k)),
            k.and_then(|k| tb.get(k)),
            j.map(|j| j.control),
            j.map(|j| j.ring)
        ));
    }
    let b = crate::path::Bound::of(roads);
    if (c.route_bound.speed.to_bits(), c.route_bound.slack.to_bits()) != (b.speed.to_bits(), b.slack.to_bits()) {
        return Err("the route bound differs from a rebuild".into());
    }
    Ok(())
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

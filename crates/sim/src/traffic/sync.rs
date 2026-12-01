//! Keeping vehicles and junctions in step with the road graph: cars re-anchored on split or removed segments,
//! junction states rebuilt for the nodes whose inputs changed, vehicles removed.

use super::*;

pub(super) fn lane_of(s: SegmentId, forward: bool) -> usize {
    key_index(s) * 2 + RoadSegment::dir(forward)
}

pub(crate) fn set_pose(roads: &RoadNetwork, v: &mut Vehicle) {
    let Some(s) = v.segment else { return };
    let Some(seg) = roads.segments.get(s) else { return };
    let p = seg.pose_dir(v.forward, v.progress.clamp(0.0, seg.length), 0.0);
    v.pos = p.pos;
    v.heading = p.heading();
}

pub(super) fn route_valid(roads: &RoadNetwork, v: &Vehicle, dest: Option<Access>) -> bool {
    let Some(seg) = v.segment.and_then(|s| roads.segments.get(s)) else {
        return false;
    };
    let mut node = if v.forward { seg.b } else { seg.a };
    let mut last = v.segment.expect("checked");
    for &r in &v.route {
        let Some(rs) = roads.segments.get(r) else {
            return false;
        };
        if rs.a == node {
            node = rs.b;
        } else if rs.b == node {
            node = rs.a;
        } else {
            return false;
        }
        last = r;
    }
    dest.is_none_or(|d| d.segment == last)
}

/// Find vehicle `id` a new route to its trip's place at the next re-plan, first in the queue.
pub(crate) fn replan_now(world: &mut World, id: VehicleId) {
    queue_replan(&mut world.traffic, id, true);
}

pub(super) fn queue_replan(traffic: &mut TrafficState, id: VehicleId, urgent: bool) {
    if let Some(t) = traffic.trips.get_mut(id)
        && !t.queued
    {
        t.queued = true;
        if urgent {
            traffic.replan.push_front(id);
        } else {
            traffic.replan.push_back(id);
        }
    }
}

pub(crate) fn remove_vehicle(world: &mut World, id: VehicleId, end: TripEnd, ended: &mut Vec<Ended>) {
    if world.transit.is_bus(id) {
        // A line's vehicle: its people go on without it, the line sends
        // another (no trip of anyone's ends here).
        world.vehicles.remove(id);
        world.traffic.trips.remove(id);
        crate::transit::removed(world, id);
        return;
    }
    let car = world.vehicles.remove(id);
    let at = car.as_ref().map(|v| v.pos);
    let household = car.and_then(|v| v.household);
    if let Some(trip) = world.traffic.trips.remove(id) {
        if let TripEnd::Arrived(s) | TripEnd::GaveUp(s) = end {
            world.traffic.trips_today += 1;
            if matches!(trip.purpose, TripPurpose::ToWork | TripPurpose::ToHome) {
                let t = &mut world.traffic;
                t.avg_commute_s = if t.avg_commute_s == 0.0 {
                    s
                } else {
                    t.avg_commute_s + (s - t.avg_commute_s) * 0.02
                };
            }
            // Commutes only (errands are short and may turn back), each
            // weighted by its length so a minute's drive counts more than
            // a hop round the corner.
            if let TripEnd::Arrived(s) = end
                && matches!(trip.purpose, TripPurpose::ToWork | TripPurpose::ToHome)
                && let (Some(a), Some(b)) = (place_pos(world, trip.from), place_pos(world, trip.to))
            {
                let est = crate::day::estimate_s(a, b);
                let r = (s / est).clamp(0.5, balance::DELAY_FACTOR_MAX);
                let k = 0.01 * (est / 60.0).min(3.0);
                let t = &mut world.traffic;
                t.delay_factor = if t.delay_factor == 0.0 {
                    r.max(1.0)
                } else {
                    (t.delay_factor + (r - t.delay_factor) * k).max(1.0)
                };
            }
        }
        ended.push(Ended {
            household,
            citizen: trip.citizen,
            owner: trip.owner,
            purpose: trip.purpose,
            end,
            to: trip.to,
            to_building: trip.to_building,
            at,
            vehicle: Some(id),
            from_building: trip.from_building,
            requested_tick: trip.requested_tick,
        });
    }
}

/// Re-anchor vehicles after the road graph changed. Called from
/// `World::apply` and at the start of every traffic tick (no-op when
/// nothing changed).
pub(crate) fn sync_network(world: &mut World, ended: &mut Vec<Ended>) {
    {
        let _p = crate::prof::span("roads.cache");
        world.cache.ensure_roads(&world.roads, world.versions.roads);
        let _z = crate::prof::span("roads.cache_zoning");
        world.cache.ensure_zoning(&world.zoning);
    }
    sync_junctions(world);
    if world.traffic.roads_version == world.versions.roads {
        return;
    }
    world.traffic.roads_version = world.versions.roads;
    let _p = crate::prof::span("roads.reanchor_cars");
    // What the edit changed, if known: only the cars it concerns are
    // looked at and re-plan (without it, every car).
    let change = world
        .cache
        .road_change
        .take()
        .filter(|c| c.version == world.versions.roads);
    // Stops and lines on what changed follow first (their vehicles' trips
    // with them).
    crate::transit::roads_changed(world, change.as_ref());
    // What the edit touched, for the state kept up to date where it did.
    if let Some(ch) = &change {
        crate::changes::record_touched(world, ch.segments.iter().copied());
    }
    // By segment slot: is the segment there changed, or at a changed node
    // (what `concerns` asks of every piece of a route).
    let hit: Option<Vec<bool>> = change.as_ref().map(|ch| {
        let mut hit = vec![false; world.roads.segments.slot_count()];
        for (s, seg) in world.roads.segments.iter() {
            hit[crate::idmap::key_index(s)] =
                ch.segments.contains(&s) || ch.nodes.contains(&seg.a) || ch.nodes.contains(&seg.b);
        }
        hit
    });
    let ids: Vec<VehicleId> = world.vehicles.keys().collect();
    // Cars of a changed box: put back on the lane they came from, or kept
    // in it just past the line.
    let mut unboxed: Vec<VehicleId> = Vec::new();
    for id in ids {
        if let Some(ch) = &change
            && !concerns(world, id, ch, hit.as_deref().unwrap_or(&[]))
        {
            continue;
        }
        // Inside a junction box: keep the movement if the junction still
        // has it, else put the car back at the stop line it came from.
        let mut ok = false;
        if let Some(jm) = world.vehicles[id].junction {
            let kept = world.traffic.junction_states.get(jm.node).and_then(|j| {
                let (a, b) = (j.arm_of(jm.from)?, j.arm_of(jm.to)?);
                let m = j.movement(a, jm.from_lane, b)?;
                Some((m, j.movements[m].length, j.movements[m].to_lane, j.arms[a].setback))
            });
            let seg_ok = world.roads.segments.contains_key(jm.from) && world.roads.segments.contains_key(jm.to);
            let v = &mut world.vehicles[id];
            match kept {
                Some((m, length, to_lane, setback)) if seg_ok => {
                    // The segment it left may have been cut or merged:
                    // stay at its stop line.
                    let from_len = world.roads.segments[jm.from].length;
                    v.progress = (from_len - setback).clamp(0.0, from_len);
                    let jm = v.junction.as_mut().expect("checked");
                    jm.movement = m as u16;
                    jm.length = length;
                    jm.to_lane = to_lane;
                    jm.distance = jm.distance.min(length);
                    ok = true;
                    unboxed.push(id);
                }
                _ => {
                    v.junction = None;
                    if let Some(seg) = world.roads.segments.get(jm.from) {
                        v.segment = Some(jm.from);
                        v.progress = v.progress.min(seg.length);
                        set_pose(&world.roads, v);
                        unboxed.push(id);
                    }
                }
            }
        }
        let v = &world.vehicles[id];
        if !ok
            && let Some(s) = v.segment
            && let Some(seg) = world.roads.segments.get(s)
            && v.progress <= seg.length + 0.01
        {
            // Where `set_pose` would put it (without copying the car).
            let p = seg.pose_dir(v.forward, v.progress.clamp(0.0, seg.length), 0.0);
            ok = geom::dist(p.pos, v.pos) < 0.5;
        }
        if !ok && !relocate(world, id) {
            remove_vehicle(world, id, TripEnd::Vanished, ended);
            continue;
        }
        // Refresh the destination and check the route still leads there.
        let to = world.traffic.trips.get(id).map(|t| (t.to, t.purpose, t.to_building));
        let household = world.vehicles.get(id).and_then(|v| v.household);
        let dest = to.and_then(|(p, purpose, b)| super::routing::resolve_end(world, p, purpose, household, b));
        if let Some(t) = world.traffic.trips.get_mut(id) {
            t.dest = dest;
        }
        let valid = dest.is_some() && route_valid(&world.roads, &world.vehicles[id], dest);
        if let Some(t) = world.traffic.trips.get_mut(id) {
            if !valid {
                t.needs_route = true;
            }
            // Everyone reconsiders their route (new roads may be faster);
            // broken routes first.
            queue_replan(&mut world.traffic, id, !valid);
        } else if !valid {
            // Untracked vehicle (no trip): just let it finish its segment.
            world.vehicles[id].route.clear();
        }
    }
    make_room(world, &unboxed);
}

/// Cars of a changed box (`moved`) keep their place, and the cars behind
/// them on the lane they came from give way to their bodies: on each such
/// lane every car keeps a bumper gap behind the one ahead (moved back as
/// far as needed, to the lane's start at most). A car in a box counts at
/// its line plus its distance in. A ring built under traffic keeps the
/// cars just into its box, and puts those of a box it replaced back at the
/// line, where others already wait.
fn make_room(world: &mut World, moved: &[VehicleId]) {
    /// A lane: segment, direction, lane.
    type LaneOf = (SegmentId, bool, u8);
    // (lane, progress along it, id, on the lane: may be moved back)
    let at = |v: &Vehicle| -> Option<(LaneOf, f32, bool)> {
        match &v.junction {
            Some(jm) => Some(((jm.from, v.forward, jm.from_lane), v.progress + jm.distance, false)),
            None => Some(((v.segment?, v.forward, v.lane), v.progress, true)),
        }
    };
    let lanes: std::collections::BTreeSet<LaneOf> = moved
        .iter()
        .filter_map(|&id| world.vehicles.get(id))
        .filter_map(|v| at(v).map(|x| x.0))
        .collect();
    if lanes.is_empty() {
        return;
    }
    let mut on: std::collections::BTreeMap<LaneOf, Vec<(f32, VehicleId, bool)>> = Default::default();
    for (id, v) in world.vehicles.iter() {
        if let Some((lane, p, movable)) = at(v)
            && lanes.contains(&lane)
        {
            on.entry(lane).or_default().push((p, id, movable));
        }
    }
    for (_, mut cars) in on {
        // Front first (ties: by id).
        cars.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for k in 1..cars.len() {
            let (ahead, (_, me, movable)) = (cars[k - 1], cars[k]);
            let a = &world.vehicles[ahead.1];
            let need = (a.class.dims()[0] + world.vehicles[me].class.dims()[0]) * 0.5 + balance::BUMPER_GAP_M;
            let (limit, ahead_speed) = ((ahead.0 - need).max(0.0), a.speed);
            let v = &mut world.vehicles[me];
            if movable && v.progress > limit {
                v.progress = limit;
                v.speed = v.speed.min(ahead_speed);
                set_pose(&world.roads, v);
                cars[k].0 = limit;
            }
        }
    }
}

/// Does a road edit concern this car: is it on, inside a junction of, or
/// routed over a changed piece, routed through a junction a changed road
/// meets (a new road there may be quicker), or bound for a place whose
/// nearest road may have changed?
/// `hit`: by segment slot, is the segment there changed or at a changed
/// node.
fn concerns(world: &World, id: VehicleId, ch: &crate::derived::RoadChange, hit: &[bool]) -> bool {
    let v = &world.vehicles[id];
    let Some(s) = v.segment else { return true };
    if ch.segments.contains(&s) {
        return true;
    }
    if let Some(jm) = v.junction {
        let at = world.roads.nodes.get(jm.node).map(|n| n.pos);
        if ch.segments.contains(&jm.from)
            || ch.segments.contains(&jm.to)
            || ch.nodes.contains(&jm.node)
            || at.is_none_or(|p| ch.near(p, p, 1.0))
        {
            return true;
        }
    }
    let ahead = world
        .roads
        .segments
        .get(s)
        .map(|seg| if v.forward { seg.b } else { seg.a });
    if ahead.is_none_or(|n| ch.nodes.contains(&n)) {
        return true;
    }
    // (A piece gone, or another in its slot: as changed.)
    for &r in &v.route {
        let k = crate::idmap::key_index(r);
        if world.roads.segments.key_at(k) != Some(r) || hit.get(k).copied().unwrap_or(true) {
            return true;
        }
    }
    let Some(t) = world.traffic.trips.get(id) else {
        return false;
    };
    let reach = (balance::ACCESS_SEARCH_CELLS + 1) as f32 * crate::CELL_SIZE;
    t.dest.is_none_or(|d| ch.segments.contains(&d.segment)) || matches!(t.to, Place::At(p) if ch.near(p, p, reach))
}

/// Rebuild junction geometry / control for the current road graph (no-op
/// when it did not change).
/// Saves written before turn pockets existed: rebuild every junction whose
/// geometry (its movements) is not what the roads give today, keeping its
/// setting and counters (a save of this version is left exactly as it was).
pub(crate) fn upgrade_junction_geometry(world: &mut World) {
    let roads = &world.roads;
    let states = &mut world.traffic.junction_states;
    let stale: Vec<NodeId> = roads
        .nodes
        .keys()
        .filter(|&n| {
            states
                .get(n)
                .is_some_and(|j| j.ring.is_none() && junction::build_geometry(roads, n).1.len() != j.movements.len())
        })
        .collect();
    for n in stale {
        let old = states.remove(n);
        let mut fresh = junction::build_state(roads, states, n, old.as_ref());
        if let Some(o) = old.filter(|o| o.queue.len() == fresh.queue.len()) {
            fresh.queue = o.queue;
        }
        states.insert(n, fresh);
    }
}

/// Remember every junction's inputs (a loaded world has none), so the next
/// road edit rebuilds only the junctions whose roads it changed, as in a
/// world that was never saved. Only when the junction states were built for
/// the roads as they are.
pub(crate) fn remember_junction_inputs(world: &mut World) {
    if world.traffic.junctions_version != world.versions.roads {
        return;
    }
    let roads = &world.roads;
    let inputs = &mut world.cache.junction_inputs;
    for n in roads.nodes.keys() {
        if world.traffic.junction_states.get(n).is_some() && inputs.get(n).is_none() {
            inputs.insert(n, junction::JunctionInputs::of(roads, n));
        }
    }
}

pub(crate) fn sync_junctions(world: &mut World) {
    if world.traffic.junctions_version == world.versions.roads {
        return;
    }
    let _p = crate::prof::span("roads.junctions");
    let before = world.traffic.junctions_version;
    world.traffic.junctions_version = world.versions.roads;
    // (Which nodes changed: `ensure_roads` notes them.)
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    // Only the junctions at nodes whose roads changed (`ensure_roads` notes
    // them) and the roundabouts, when those are known and so is which
    // junctions have queues (`update_loads`): every other one keeps what
    // a rebuild would give it (`rebuild_unchanged`: its control as it is,
    // its queues empty), which emptying the queued ones gives.
    let dirty = world.cache.junction_dirty.replace(Vec::new());
    let local: Option<Vec<NodeId>> = dirty.filter(|_| world.cache.queued_for == Some(before)).map(|mut d| {
        d.extend(
            world
                .traffic
                .junction_states
                .iter()
                .filter(|(_, j)| j.ring.is_some())
                .map(|(n, _)| n),
        );
        d.sort_unstable();
        d.dedup();
        d
    });
    let roads = &world.roads;
    let states = &mut world.traffic.junction_states;
    let inputs = &mut world.cache.junction_inputs;
    if let Some(local) = &local {
        let mut queued = std::mem::take(&mut world.cache.queued);
        queued.retain(|n| local.binary_search(n).is_err());
        for n in queued {
            if let Some(j) = states.get_mut(n) {
                j.queue.iter_mut().for_each(|q| *q = 0);
            }
        }
    }
    // The junctions looked at, in order.
    let consider: Vec<NodeId> = match &local {
        Some(l) => l
            .iter()
            .copied()
            .filter(|&n| states.get(n).is_some() || roads.nodes.contains_key(n))
            .collect(),
        None => states
            .iter()
            .map(|(n, _)| n)
            .chain(roads.nodes.keys())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
    };
    // Roundabouts whose node went keep their land blocked until zoning
    // looks again.
    let mut gone: Vec<([f32; 2], f32)> = Vec::new();
    for &n in &consider {
        if let Some(j) = states.get(n)
            && let Some(size) = j.ring
            && !roads.nodes.contains_key(n)
            && let Some(g) = &j.ring_geom.0
        {
            gone.push((g.center, size.dims().reserve_r()));
        }
    }
    // Roundabouts the edit leaves too little room: the largest size that
    // still fits (decided on the junctions as they were), or none.
    let mut shrunk: Vec<([f32; 2], f32)> = Vec::new();
    let mut changes: Vec<crate::command::RoundaboutChange> = Vec::new();
    let decided: Vec<(NodeId, crate::RoundaboutSize, Option<crate::RoundaboutSize>)> = states
        .iter()
        .filter_map(|(n, j)| Some((n, j.ring?)))
        .map(|(n, size)| (n, size, crate::roundabout::size_after(roads, states, n, size)))
        .filter(|x| Some(x.1) != x.2)
        .collect();
    for &(n, before, after) in &decided {
        if let Some(j) = states.get_mut(n) {
            j.ring = after;
            j.ring_geom = junction::RingCache::default();
        }
        changes.push(crate::command::RoundaboutChange {
            node: n,
            before: Some(before),
            after,
        });
        if let (Some(node), Some(_)) = (roads.nodes.get(n), after) {
            shrunk.push((node.pos, before.dims().reserve_r()));
        }
    }
    // (Junctions whose node went: what follows the junctions forgets them.)
    for &n in &consider {
        if states.get(n).is_some() && !roads.nodes.contains_key(n) {
            world.cache.touched.pending_nodes.push(n);
        }
    }
    if local.is_some() {
        for &n in &consider {
            if !roads.nodes.contains_key(n) {
                states.remove(n);
                inputs.remove(n);
            }
        }
    } else {
        states.retain_keys(|n| roads.nodes.contains_key(n));
        inputs.retain_keys(|n| roads.nodes.contains_key(n));
    }
    let mut rebuilt = Vec::new();
    for &n in consider.iter().filter(|&&n| roads.nodes.contains_key(n)) {
        // Only junctions whose own roads changed are built again; the rest
        // get what a rebuild would give them (`rebuild_unchanged`). A
        // roundabout is always built again: whether it still fits depends
        // on its neighbours too (its geometry is reused when unchanged).
        // (A junction whose ring this edit took away is built again: its
        // state still has the ring's arms and turns.)
        if let Some(j) = states.get_mut(n)
            && j.ring.is_none()
            && !decided.iter().any(|d| d.0 == n)
            && inputs.get(n).is_some_and(|i| i.matches(roads, n))
        {
            let control = j.control;
            junction::rebuild_unchanged(j);
            if j.control != control {
                // (Its control re-resolved: what follows the junctions
                // looks at it again.)
                world.cache.touched.pending_nodes.push(n);
            }
            continue;
        }
        let old = states.remove(n);
        let fresh = junction::build_state(roads, states, n, old.as_ref());
        world.cache.touched.pending_nodes.push(n);
        if old
            .as_ref()
            .is_none_or(|o| o.arms != fresh.arms || o.movements != fresh.movements)
        {
            rebuilt.push(n);
        }
        // A road edit left no room for the ring: an ordinary junction again.
        let was = decided
            .iter()
            .find(|d| d.0 == n)
            .map(|d| d.1)
            .or(old.as_ref().and_then(|o| o.ring));
        if let Some(size) = was
            && fresh.ring.is_none()
        {
            gone.push((roads.nodes[n].pos, size.dims().reserve_r()));
        }
        states.insert(n, fresh);
        inputs.insert(n, junction::JunctionInputs::of(roads, n));
    }
    // (The queues left are those of the junctions looked at.)
    if local.is_some() {
        world.cache.queued = consider
            .iter()
            .copied()
            .filter(|&n| states.get(n).is_some_and(|j| j.queue.iter().any(|&q| q > 0)))
            .collect();
        world.cache.queued_for = Some(world.traffic.junctions_version);
    }
    gone.extend(shrunk);
    world.cache.ring_resizes.extend(changes);
    // A junction whose arms or turns came out different (its roads changed:
    // a curve, a kind, an arm) is part of what the edit changed for the
    // cars: those in its box, on its arms or routed through it look again
    // (a change of kind alone leaves the roads' blocks, which note the
    // edit, as they were). Judged on the junction itself, so a rebuild of
    // an unchanged one adds nothing.
    if let Some(ch) = world.cache.road_change.as_mut() {
        for n in rebuilt {
            let Some(node) = world.roads.nodes.get(n) else { continue };
            ch.nodes.insert(n);
            ch.boxes.push((node.pos, node.pos));
            for &s in &node.segments {
                if let Some(seg) = world.roads.segments.get(s) {
                    ch.segments.insert(s);
                    ch.boxes.push(seg.curve.bounds());
                    ch.nodes.extend([seg.a, seg.b]);
                }
            }
        }
    }
    if !gone.is_empty() {
        world.traffic.control_version += 1;
        let boxes: Vec<([f32; 2], [f32; 2])> = gone
            .iter()
            .map(|&(c, r)| ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r]))
            .collect();
        let doomed = crate::blocks::refresh_boxes(world, &boxes);
        crate::growth::remove_buildings(world, &doomed);
    }
}

/// Put a vehicle on the segment under its position, keeping its heading.
pub(super) fn relocate(world: &mut World, id: VehicleId) -> bool {
    let v = &world.vehicles[id];
    let pos = v.pos;
    let dir = [libm::cosf(v.heading), libm::sinf(v.heading)];
    let c = crate::Cell::from_pos(pos);
    let mut best: Option<(f32, SegmentId, f32)> = None;
    for y in c.y - 1..=c.y + 1 {
        for x in c.x - 1..=c.x + 1 {
            for &s in world.cache.segments_in(crate::Cell::new(x, y)) {
                let Some(seg) = world.roads.segments.get(s) else {
                    continue;
                };
                let (from_a, d, _) = seg.nearest(pos);
                if d < 1.0 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, s, from_a));
                }
            }
        }
    }
    let Some((_, s, from_a)) = best else {
        return false;
    };
    let forward = geom::dot(world.roads.segments[s].pose(from_a, 0.0).dir, dir) >= 0.0;
    let len = world.roads.segments[s].length;
    let v = &mut world.vehicles[id];
    v.segment = Some(s);
    v.forward = forward;
    v.progress = if forward { from_a } else { len - from_a };
    set_pose(&world.roads, v);
    true
}

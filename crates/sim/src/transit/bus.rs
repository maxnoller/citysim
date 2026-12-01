//! A line's vehicles: out of the depot one at a time, from call to call (pulling in at each stop, into a bay where
//! there is one, doors open for the people getting off and on, a wait when well ahead of the timetable), back to
//! the depot when the line needs fewer of them.

use super::*;
use crate::derived::Access;
use crate::traffic::{Place, Trip, TripPurpose, Vehicle, secs_to_ticks};

/// The lane index of a bay: beside the single lane of a street (never a lane cars use: streets have one each way).
pub const BAY_LANE: u8 = 1;

/// Is this a depot for `fleet` (a bus depot for buses, a tram depot for trams)?
pub fn is_depot(b: &crate::Building, fleet: Fleet) -> bool {
    b.placed.is_some_and(|p| p.facility == fleet.depot())
}

/// The depots for `fleet`, by id (looked up when a vehicle is sent out: placed buildings are few).
pub fn depots(world: &World, fleet: Fleet) -> Vec<BuildingId> {
    world
        .buildings
        .iter()
        .filter(|(_, b)| is_depot(b, fleet))
        .map(|(id, _)| id)
        .collect()
}

/// Ticks of running cost: a line's vehicles in service this tick, by line.
pub(super) fn tick(world: &mut World) {
    let now = world.time.tick;
    // Running costs: every vehicle out of the depot.
    let per_tick: Vec<(LineId, f32)> = world
        .transit
        .buses
        .values()
        .filter_map(|b| {
            let l = world.transit.lines.get(b.line)?;
            Some((b.line, l.fleet.cost_per_hour() / balance::TICKS_PER_HOUR as f32))
        })
        .collect();
    for (l, c) in per_tick {
        world.transit.today.running += c;
        if let Some(line) = world.transit.lines.get_mut(l) {
            line.today.cost += c;
        }
    }
    // Lines short of vehicles send one out (one per headway, so they spread along the line); lines with too many
    // send the extra ones home.
    if !now.is_multiple_of(10) {
        return;
    }
    let ids: Vec<LineId> = world.transit.lines.keys().collect();
    // Bus depots and tram depots.
    let mut depots_cache: [Option<Vec<BuildingId>>; 2] = [None, None];
    for l in ids {
        let line = &world.transit.lines[l];
        let running = line.plan.cut.is_empty() && !line.plan.calls.is_empty();
        let mine: Vec<VehicleId> = world
            .transit
            .buses
            .iter()
            .filter(|(_, b)| b.line == l && b.state != BusState::ToDepot)
            .map(|(v, _)| v)
            .collect();
        let want = if running { line.vehicles as usize } else { 0 };
        if mine.len() > want {
            // The newest go back first.
            for &v in mine.iter().rev().take(mine.len() - want) {
                send_home(world, v);
            }
            continue;
        }
        if mine.len() == want {
            continue;
        }
        // Out one at a time, a few seconds apart; each starts at the stop its place in the timetable has.
        let gap = secs_to_ticks(balance::DEPOT_SPACING_S);
        if now.saturating_sub(line.dispatched) < gap {
            continue;
        }
        let fleet = line.fleet;
        let depots = depots_cache[usize::from(fleet.is_tram())].get_or_insert_with(|| depots(world, fleet));
        if depots.is_empty() {
            let (number, first) = (line.number, line.plan.calls.first().map(|c| c.stop));
            if !world
                .transit
                .notices
                .iter()
                .any(|n| n.line == l && n.what == NoticeKind::NoDepot)
            {
                let at = first
                    .and_then(|s| world.transit.stops.get(s))
                    .map_or([0.0; 2], |s| s.pos);
                world.transit.notice(Notice {
                    line: l,
                    number,
                    at,
                    what: NoticeKind::NoDepot,
                    tick: now,
                });
            }
            continue;
        }
        let depots = depots.clone();
        // The call for the next bus: where the gap between the buses out is widest, by the timetable.
        let start = start_call(world, l, &mine);
        if dispatch(world, l, &depots, start) {
            world.transit.lines[l].dispatched = now;
        }
    }
}

/// Where a vehicle leaving or reaching depot `d` meets the road: segment and metres from `a`.
fn depot_access(world: &World, d: BuildingId) -> Option<Access> {
    let b = world.buildings.get(d)?;
    world.cache.access_near(&world.roads, crate::services::drive_point(b))
}

/// The road point and access of call `call` of `line`.
fn call_access(world: &World, line: LineId, call: u16) -> Option<(Call, Access, [f32; 2])> {
    let c = *world.transit.lines.get(line)?.plan.calls.get(call as usize)?;
    let s = world.transit.stops.get(c.stop)?;
    Some((
        c,
        Access {
            segment: s.segment,
            from_a: s.from_a,
        },
        s.pos,
    ))
}

/// The last node a route passes before its last segment (`Vehicle::destination`), from the segment it starts on.
fn last_node(world: &World, start: SegmentId, forward: bool, route: &[SegmentId]) -> Option<crate::NodeId> {
    let seg = world.roads.segments.get(start)?;
    let mut node = if forward { seg.b } else { seg.a };
    let mut last = None;
    for &r in route {
        let rs = world.roads.segments.get(r)?;
        last = Some(node);
        node = if rs.a == node { rs.b } else { rs.a };
    }
    last
}

/// Send a vehicle of `line` out of the nearest depot towards its first call. False when it could not (no way, the
/// depot's road busy: tried again soon).
/// The call a new vehicle of `line` starts at: the middle of the widest gap (by the timetable) between the calls
/// the vehicles out are heading for (the first call when none is out).
fn start_call(world: &World, line: LineId, out: &[VehicleId]) -> u16 {
    let Some(l) = world.transit.lines.get(line) else {
        return 0;
    };
    let p = &l.plan;
    if p.calls.is_empty() || p.cycle_s <= 0.0 {
        return 0;
    }
    let mut at: Vec<f32> = out
        .iter()
        .filter_map(|v| world.transit.buses.get(*v))
        .filter_map(|b| p.at_s.get(b.call as usize).copied())
        .collect();
    if at.is_empty() {
        return 0;
    }
    at.sort_by(|a, b| a.total_cmp(b));
    let mut best = (f32::MIN, 0.0f32);
    for (k, &a) in at.iter().enumerate() {
        let b = if k + 1 < at.len() { at[k + 1] } else { at[0] + p.cycle_s };
        if b - a > best.0 {
            best = (b - a, a + (b - a) * 0.5);
        }
    }
    let t = best.1 % p.cycle_s;
    p.at_s
        .iter()
        .enumerate()
        .min_by(|x, y| (x.1 - t).abs().total_cmp(&(y.1 - t).abs()))
        .map_or(0, |(i, _)| i as u16)
}

fn dispatch(world: &mut World, line: LineId, depots: &[BuildingId], start: u16) -> bool {
    let Some((call, to, stop_pos)) = call_access(world, line, start) else {
        return false;
    };
    let fleet = world.transit.lines[line].fleet;
    let class = fleet.class();
    let mut best: Option<(f32, BuildingId, Access, bool, route::Way)> = None;
    let Some(target) = route::At::on(&world.roads, to.segment, to.from_a, call.forward) else {
        return false;
    };
    for &d in depots {
        let Some(a) = depot_access(world, d) else { continue };
        for fwd in [true, false] {
            let Some(from) = route::At::on(&world.roads, a.segment, a.from_a, fwd) else {
                continue;
            };
            if let Some(w) = route::way_between(world, from, target, fleet)
                && best.as_ref().is_none_or(|b| w.secs < b.0)
            {
                best = Some((w.secs, d, a, fwd, w));
            }
        }
    }
    let Some((_, depot, at, forward, way)) = best else {
        return false;
    };
    let seg = &world.roads.segments[at.segment];
    let half = class.dims()[0] * 0.5;
    let progress =
        (if forward { at.from_a } else { seg.length - at.from_a }).clamp(half, (seg.length - half).max(half));
    // The road at the depot's gate is clear.
    let clear = world.vehicles.values().all(|v| {
        v.segment != Some(at.segment)
            || v.forward != forward
            || (v.progress - progress).abs() > half + v.class.dims()[0] * 0.5 + balance::BAY_PULL_OUT_M
    });
    if !clear {
        return false;
    }
    let destination = last_node(world, at.segment, forward, &way.route);
    let seed = world.transit.lines[line].number as u32 * 7919 + world.time.tick as u32;
    let mut v = Vehicle {
        segment: Some(at.segment),
        progress,
        forward,
        route: way.route,
        destination,
        seed,
        class,
        ..Vehicle::default()
    };
    crate::traffic::set_pose(&world.roads, &mut v);
    let from_pos = v.pos;
    let id = world.vehicles.insert(v);
    let now = world.time.tick;
    world.traffic.trips.insert(
        id,
        Trip {
            purpose: TripPurpose::Goods,
            to: Place::At(stop_pos),
            dest: Some(to),
            requested_tick: now,
            wait_ticks: 0,
            needs_route: false,
            queued: false,
            citizen: None,
            owner: None,
            from: Place::At(from_pos),
            from_building: Some(depot),
            to_building: None,
            party: 0,
            cargo: 0.0,
            started_tick: now,
        },
    );
    world.transit.buses.insert(
        id,
        Bus {
            line,
            call: start,
            state: BusState::ToLine,
            aboard: Vec::new(),
            until: 0,
            due: 0,
            in_bay: false,
            depot: Some(depot),
            left: now,
        },
    );
    true
}

/// Is there room for a bay at stop `s` for vehicles travelling `forward` of `fleet`: a street's parking lane runs
/// past the stop far enough both ways?
pub fn bay_room(world: &World, s: StopId, forward: bool, fleet: Fleet) -> bool {
    let Some(st) = world.transit.stops.get(s) else {
        return false;
    };
    let Some(seg) = world.roads.segments.get(st.segment) else {
        return false;
    };
    if fleet.is_tram() || !matches!(seg.kind, crate::RoadKind::Street | crate::RoadKind::Narrow) {
        return false;
    }
    let need = fleet.class().dims()[0] * 0.5 + balance::BAY_EXTRA_M * 0.5;
    let bays = crate::parking::kerb_bays(world, st.segment);
    let side = usize::from(forward);
    bays[side]
        .iter()
        .any(|&(a, b)| st.from_a - need >= a && st.from_a + need <= b)
}

/// Vehicles of the drive phase that reached the end of their trip this tick (`drive::step`): at a call, at the
/// depot, or done at a stop.
pub(crate) fn arrived(world: &mut World, id: VehicleId) {
    let Some(b) = world.transit.buses.get(id) else {
        return;
    };
    match b.state {
        BusState::ToDepot => {
            despawn(world, id);
        }
        BusState::ToLine | BusState::Running => at_call(world, id),
        BusState::AtStop => leave(world, id),
    }
}

/// A vehicle reached its call: people off and on, the dwell, a bay.
fn at_call(world: &mut World, id: VehicleId) {
    let now = world.time.tick;
    let Some(b) = world.transit.buses.get(id).cloned() else {
        return;
    };
    let Some((call, _, _)) = call_access(world, b.line, b.call) else {
        send_home(world, id);
        return;
    };
    // On its own stop's road, the right way round? (A road edit may have sent it another way.)
    let placed = world.vehicles.get(id).is_some_and(|v| {
        world
            .transit
            .stops
            .get(call.stop)
            .is_some_and(|s| v.segment == Some(s.segment) && v.forward == call.forward)
    });
    let (off, on) = if placed {
        let (off, on, _) = ride::exchange(world, id, b.line, b.call);
        (off, on)
    } else {
        world.transit.today.missed += 1;
        (0, 0)
    };
    let line = &world.transit.lines[b.line];
    let fleet = line.fleet;
    // The timetable: the first call sets it; later calls are due a leg's run and the stop's allowance after.
    let due = if b.state == BusState::ToLine { now } else { b.due };
    let late = now.saturating_sub(due) as f32 / crate::TICKS_PER_SECOND as f32;
    let people = off + on;
    let mut dwell = if people > 0 {
        (balance::DWELL_BASE_S + people as f32 * balance::DWELL_PER_PERSON_S).min(balance::DWELL_MAX_S)
    } else {
        0.5
    };
    // Well ahead of time: wait for it (keeps the vehicles of a line spread out).
    let early = due as f32 / crate::TICKS_PER_SECOND as f32 - now as f32 / crate::TICKS_PER_SECOND as f32;
    if early > balance::HOLD_EARLY_S {
        dwell = dwell.max((early - balance::HOLD_EARLY_S).min(balance::HOLD_MAX_S));
    }
    let aboard = world.transit.buses.get(id).map_or(0, |b| b.aboard.len()) as u16;
    let l = &mut world.transit.lines[b.line];
    l.today.late_s += late;
    l.today.late_n += 1;
    if aboard > l.today.peak_load {
        l.today.peak_load = aboard;
        l.today.peak_call = b.call;
    }
    // Into the bay, where there is one.
    let in_bay = placed
        && people > 0
        && world.transit.stops.get(call.stop).is_some_and(|s| s.bay)
        && bay_room(world, call.stop, call.forward, fleet);
    if in_bay && let Some(v) = world.vehicles.get_mut(id) {
        v.lane = BAY_LANE;
        v.lane_shift = 1.0;
    }
    if let Some(bb) = world.transit.buses.get_mut(id) {
        bb.state = BusState::AtStop;
        bb.until = now + secs_to_ticks(dwell).max(1);
        bb.due = due;
        bb.in_bay = in_bay;
    }
    if let Some(t) = world.traffic.trips.get_mut(id) {
        t.wait_ticks = 0;
    }
}

/// A vehicle's time at a stop is up: out of the bay when the lane is clear, on to the next call.
fn leave(world: &mut World, id: VehicleId) {
    let now = world.time.tick;
    let Some(b) = world.transit.buses.get(id).cloned() else {
        return;
    };
    if b.in_bay && !lane_clear_behind(world, id) {
        if let Some(bb) = world.transit.buses.get_mut(id) {
            bb.until = now + 1;
        }
        return;
    }
    if b.in_bay
        && let Some(v) = world.vehicles.get_mut(id)
    {
        v.lane = 0;
        v.lane_shift = -1.0;
    }
    let Some(line) = world.transit.lines.get(b.line) else {
        send_home(world, id);
        return;
    };
    if !line.plan.cut.is_empty() || line.plan.calls.is_empty() {
        send_home(world, id);
        return;
    }
    let next = line.plan.next(b.call);
    let leg = line.plan.legs.get(b.call as usize).cloned().unwrap_or_default();
    let run = leg.run_s;
    let Some((call, to, stop_pos)) = call_access(world, b.line, next) else {
        send_home(world, id);
        return;
    };
    let fleet = line.fleet;
    // Its leg's route when it stands where the leg starts, else a way found from where it is.
    let cur = world
        .transit
        .lines
        .get(b.line)
        .and_then(|l| l.plan.calls.get(b.call as usize))
        .copied();
    let Some(v) = world.vehicles.get(id) else { return };
    let here_ok = cur.is_some_and(|c| {
        world
            .transit
            .stops
            .get(c.stop)
            .is_some_and(|s| v.segment == Some(s.segment) && v.forward == c.forward)
    }) && leg.route.iter().all(|s| world.roads.segments.contains_key(*s));
    let route = if here_ok {
        Some(leg.route)
    } else {
        v.segment
            .and_then(|s| {
                let from = route::At {
                    segment: s,
                    forward: v.forward,
                    progress: v.progress,
                };
                let target = route::At::on(&world.roads, to.segment, to.from_a, call.forward)?;
                route::way_between(world, from, target, fleet)
            })
            .map(|w| w.route)
    };
    let Some(route) = route else {
        send_home(world, id);
        return;
    };
    let (start, forward) = (v.segment.expect("on a lane"), v.forward);
    let destination = last_node(world, start, forward, &route);
    if let Some(v) = world.vehicles.get_mut(id) {
        v.route = route;
        v.destination = destination;
    }
    if let Some(t) = world.traffic.trips.get_mut(id) {
        t.to = Place::At(stop_pos);
        t.dest = Some(to);
        t.wait_ticks = 0;
        t.needs_route = false;
    }
    if let Some(bb) = world.transit.buses.get_mut(id) {
        bb.call = next;
        bb.state = BusState::Running;
        bb.in_bay = false;
        bb.due = bb.due.max(now.saturating_sub(secs_to_ticks(balance::HOLD_MAX_S)))
            + secs_to_ticks(run + balance::SCHEDULE_STOP_S);
        bb.left = now;
    }
}

/// Nothing in the lane just behind a vehicle in a bay (it may pull out: cars behind let a bus out once it moves).
fn lane_clear_behind(world: &World, id: VehicleId) -> bool {
    let Some(v) = world.vehicles.get(id) else {
        return true;
    };
    let half = v.class.dims()[0] * 0.5;
    world.vehicles.iter().all(|(o, w)| {
        o == id
            || w.segment != v.segment
            || w.forward != v.forward
            || w.lane != 0
            || w.progress > v.progress + half
            || v.progress - w.progress > half + w.class.dims()[0] * 0.5 + balance::BAY_PULL_OUT_M + w.speed * 1.5
    })
}

/// Send vehicle `id` back to its depot (or the nearest): its riders get off at the next stop... none are left
/// aboard: they go on without.
pub(crate) fn send_home(world: &mut World, id: VehicleId) {
    // (The line may be gone: the vehicle tells which depot.)
    let fleet = match world.vehicles.get(id).map(|v| v.class) {
        Some(VehicleClass::Tram) => Fleet::Tram,
        _ => Fleet::Bus,
    };
    let Some(b) = world.transit.buses.get(id).cloned() else {
        return;
    };
    for a in &b.aboard {
        ride::give_up(world, a.who);
    }
    if let Some(bb) = world.transit.buses.get_mut(id) {
        bb.aboard.clear();
        bb.state = BusState::ToDepot;
        bb.in_bay = false;
    }
    if let Some(v) = world.vehicles.get_mut(id)
        && v.lane == BAY_LANE
        && v.junction.is_none()
        && world
            .roads
            .segments
            .get(v.segment.unwrap_or_default())
            .is_some_and(|s| s.lane_count() < 2)
    {
        v.lane = 0;
        v.lane_shift = -1.0;
    }
    let depot = b
        .depot
        .filter(|d| world.buildings.get(*d).is_some_and(|x| is_depot(x, fleet)))
        .or_else(|| depots(world, fleet).first().copied());
    let target = depot.and_then(|d| depot_access(world, d).map(|a| (d, a)));
    let Some((d, a)) = target else {
        despawn(world, id);
        return;
    };
    let pos = world
        .buildings
        .get(d)
        .map(crate::services::drive_point)
        .unwrap_or_default();
    if let Some(t) = world.traffic.trips.get_mut(id) {
        t.to = Place::At(pos);
        t.dest = Some(a);
        t.to_building = Some(d);
        t.needs_route = true;
        t.wait_ticks = 0;
    }
    if let Some(v) = world.vehicles.get_mut(id) {
        v.route.clear();
    }
    crate::traffic::replan_now(world, id);
}

/// Take a vehicle off the road and out of the line (in the depot, or its road gone).
fn despawn(world: &mut World, id: VehicleId) {
    world.vehicles.remove(id);
    world.traffic.trips.remove(id);
    if let Some(b) = world.transit.buses.remove(id) {
        for a in b.aboard {
            ride::give_up(world, a.who);
        }
    }
}

/// The traffic took vehicle `id` off the road (stuck too long, its road gone): the people aboard go on without it,
/// and the line sends another.
pub(crate) fn removed(world: &mut World, id: VehicleId) {
    if let Some(b) = world.transit.buses.remove(id) {
        for a in b.aboard {
            ride::give_up(world, a.who);
        }
    }
}

/// Line `line` is gone: its vehicles go home.
pub(crate) fn line_gone(world: &mut World, line: LineId) {
    let ids: Vec<VehicleId> = world
        .transit
        .buses
        .iter()
        .filter(|(_, b)| b.line == line)
        .map(|(v, _)| v)
        .collect();
    for v in ids {
        send_home(world, v);
    }
}

/// Line `line` is cut: its vehicles go home until it is mended.
pub(crate) fn line_cut(world: &mut World, line: LineId) {
    line_gone(world, line);
}

/// A line changed fleet: the vehicles of the old one go home (new ones come out).
pub(crate) fn retire_fleet(world: &mut World, line: LineId) {
    let class = world.transit.lines.get(line).map(|l| l.fleet.class());
    let ids: Vec<VehicleId> = world
        .transit
        .buses
        .iter()
        .filter(|(v, b)| b.line == line && world.vehicles.get(*v).map(|x| x.class) != class)
        .map(|(v, _)| v)
        .collect();
    for v in ids {
        send_home(world, v);
    }
}

/// Line `line` has a new plan (`map`: each old call's index in it): each vehicle heads for the call it was heading
/// for if it is still there, else for the first call (and gets a way there when it next leaves a stop or now).
pub(crate) fn remap(world: &mut World, line: LineId, map: &[Option<u16>]) {
    let ids: Vec<VehicleId> = world
        .transit
        .buses
        .iter()
        .filter(|(_, b)| b.line == line && b.state != BusState::ToDepot)
        .map(|(v, _)| v)
        .collect();
    for v in ids {
        let Some(b) = world.transit.buses.get(v).cloned() else {
            continue;
        };
        match map.get(b.call as usize).copied().flatten() {
            Some(c) => {
                if let Some(bb) = world.transit.buses.get_mut(v) {
                    bb.call = c;
                }
            }
            None => {
                // Its call is gone: on to the line's first call from where it is.
                if let Some(bb) = world.transit.buses.get_mut(v) {
                    bb.call = 0;
                    if bb.state == BusState::Running {
                        bb.state = BusState::ToLine;
                    }
                }
                if b.state != BusState::AtStop {
                    head_for(world, v, 0);
                }
            }
        }
    }
}

/// Send a running vehicle on its way to call `call` from where it is.
fn head_for(world: &mut World, id: VehicleId, call: u16) {
    let Some(b) = world.transit.buses.get(id) else { return };
    let Some((_, to, pos)) = call_access(world, b.line, call) else {
        send_home(world, id);
        return;
    };
    if let Some(t) = world.traffic.trips.get_mut(id) {
        t.to = Place::At(pos);
        t.dest = Some(to);
        t.needs_route = true;
    }
    crate::traffic::replan_now(world, id);
}

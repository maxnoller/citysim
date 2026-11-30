//! Riders: setting off by public transport, the walk to the stop, waiting, boarding and getting off, a change,
//! the walk on, giving up.

use super::*;
use crate::citizens::{Activity, Journey, Location, TravelMode};
use crate::traffic::secs_to_ticks;

/// The pavement point beside stop `s` for vehicles travelling `forward` on its road (where people wait).
pub fn kerb_point(world: &World, s: StopId, forward: bool) -> Option<[f32; 2]> {
    let st = world.transit.stops.get(s)?;
    let seg = world.roads.segments.get(st.segment)?;
    let out = seg.kind.half_width_m() + crate::walk::pavement_m(seg.kind) * 0.5 + 0.6;
    let p = seg.pose(st.from_a.clamp(0.0, seg.length), if forward { out } else { -out });
    Some(p.pos)
}

/// The call of a ride leg.
fn call_of(world: &World, line: LineId, call: u16) -> Option<Call> {
    world.transit.lines.get(line)?.plan.calls.get(call as usize).copied()
}

/// Set off by public transport (`day::depart` with a `Transit` choice): the rider walks to the first stop.
pub(crate) fn start(world: &mut World, id: CitizenId, from: Option<BuildingId>, to: BuildingId, offer: &Offer) {
    let now = world.time.tick;
    world.transit.today.trips += 1;
    world.transit.riders.insert(
        id,
        Rider {
            to,
            legs: offer.legs.clone(),
            leg: 0,
            stage: RideStage::ToStop,
            since: now,
            at: None,
        },
    );
    let Some(first) = offer.legs.first().copied() else {
        give_up(world, id);
        return;
    };
    let Some(call) = call_of(world, first.line, first.board) else {
        give_up(world, id);
        return;
    };
    let Some(kerb) = kerb_point(world, call.stop, call.forward) else {
        give_up(world, id);
        return;
    };
    let door = from.and_then(|b| world.buildings.get(b)).map(|b| {
        let who = crate::idmap::key_index(world.citizens[id].household) as u64;
        crate::walk::door_path(b, who)
    });
    let pace = crate::walk::pace(world, id);
    // On the map while the walks of this person are drawn and there is room.
    if let Some(dp) = door
        && crate::day::walks_drawn(world, id)
        && world.walking.walkers.len() < crate::walk::walker_budget(world)
        && !world.walking.walkers.contains_key(&id)
    {
        crate::walk::ensure_net(world);
        if let Some(r) = world
            .walking
            .net
            .route(dp[1], kerb, balance::STOP_WALK_MAX_M * 2.0)
            .map(|r| r.between_doors(Some(dp[0]), None))
        {
            crate::walk::start(world, id, &[], from, to, r);
            return;
        }
    }
    let start = door.map_or(crate::day::pos_of(world, from), |d| d[0]);
    let walk_s = crate::geom::dist(start, kerb) * balance::OFFSCREEN_ROUTE_FACTOR / pace;
    set_until(world, id, now + secs_to_ticks(walk_s).max(1));
}

/// The citizen's activity runs until `t` (their trip goes on).
fn set_until(world: &mut World, id: CitizenId, t: u64) {
    let Some(c) = world.citizens.get(id) else { return };
    let loc = c.location;
    crate::people::set_place(world, id, Activity::Travelling, loc, t);
}

/// Is `id` on foot as part of a ride (to or from a stop)?
pub fn on_foot(world: &World, id: CitizenId) -> bool {
    world
        .transit
        .riders
        .get(id)
        .is_some_and(|r| matches!(r.stage, RideStage::ToStop | RideStage::FromStop))
}

/// A walker of a ride reached the end of its walk (`walk` callback): the stop, or the door. False when this walk
/// is not part of a ride.
pub(crate) fn walk_done(world: &mut World, id: CitizenId) -> bool {
    let Some(r) = world.transit.riders.get(id) else {
        return false;
    };
    match r.stage {
        RideStage::ToStop => {
            join_queue(world, id);
            true
        }
        RideStage::FromStop => {
            finish(world, id);
            true
        }
        _ => false,
    }
}

/// The time set for a rider's stage is up (`day::decide`): a timed walk is over, or they waited too long.
pub(crate) fn advance(world: &mut World, id: CitizenId) {
    let Some(r) = world.transit.riders.get(id) else {
        crate::day::continue_off_screen(world, id);
        return;
    };
    let now = world.time.tick;
    let walking = world.walking.walkers.contains_key(&id);
    match r.stage {
        RideStage::ToStop if !walking => join_queue(world, id),
        RideStage::FromStop if !walking => finish(world, id),
        RideStage::ToStop | RideStage::FromStop => set_until(world, id, now + crate::balance::TICKS_PER_HOUR as u64),
        RideStage::Waiting => {
            let leg = r.current();
            let line = leg.and_then(|l| world.transit.lines.get(l.line));
            if let Some(l) = line {
                let mut d = l.today;
                d.gave_up += 1;
                world.transit.lines[leg.expect("checked").line].today = d;
            }
            world.transit.today.gave_up += 1;
            give_up(world, id);
        }
        RideStage::Riding(v) => {
            if world
                .transit
                .buses
                .get(v)
                .is_some_and(|b| b.aboard.iter().any(|a| a.who == id))
            {
                set_until(world, id, now + crate::balance::TICKS_PER_HOUR as u64);
            } else {
                give_up(world, id);
            }
        }
    }
}

/// How long someone waits for `line` before giving up, ticks.
fn patience(world: &World, line: LineId) -> u64 {
    let h = world.transit.lines.get(line).and_then(|l| l.headway_s()).unwrap_or(0.0);
    secs_to_ticks((h * balance::GIVE_UP_HEADWAYS).max(balance::GIVE_UP_MIN_S))
}

/// The rider is at the stop of their current leg: into its queue (or, the line no longer running, on without it).
fn join_queue(world: &mut World, id: CitizenId) {
    let now = world.time.tick;
    let Some(leg) = world.transit.riders.get(id).and_then(|r| r.current()) else {
        give_up(world, id);
        return;
    };
    let running = world
        .transit
        .lines
        .get(leg.line)
        .is_some_and(|l| l.plan.cut.is_empty() && l.vehicles > 0);
    let Some(call) = call_of(world, leg.line, leg.board).filter(|_| running) else {
        give_up(world, id);
        return;
    };
    let Some(stop) = world.transit.stops.get_mut(call.stop) else {
        give_up(world, id);
        return;
    };
    stop.queue.push(Waiting {
        who: id,
        since: now,
        forward: call.forward,
    });
    if let Some(r) = world.transit.riders.get_mut(id) {
        r.stage = RideStage::Waiting;
        r.since = now;
        r.at = Some(call.stop);
    }
    let p = patience(world, leg.line);
    set_until(world, id, now + p);
}

/// Vehicle `v` of `line` stands at call `call` (stop `stop`): who gets off, who gets on (up to `room`). Returns
/// (off, on, left behind) and the riders on board after it.
pub(crate) fn exchange(world: &mut World, v: VehicleId, line: LineId, call: u16) -> (u32, u32, u32) {
    let Some(c) = call_of(world, line, call) else {
        return (0, 0, 0);
    };
    let now = world.time.tick;
    // Off first.
    let mut off: Vec<CitizenId> = Vec::new();
    if let Some(b) = world.transit.buses.get_mut(v) {
        b.aboard.retain(|a| {
            if a.alight == call {
                off.push(a.who);
                false
            } else {
                true
            }
        });
    }
    for &who in &off {
        alighted(world, who, c.stop);
    }
    // Then on, those waiting longest first, while there is room.
    let cap = world.transit.lines.get(line).map_or(0, |l| l.fleet.capacity()) as usize;
    let aboard = world.transit.buses.get(v).map_or(0, |b| b.aboard.len());
    let mut room = cap.saturating_sub(aboard);
    let mut on: Vec<(CitizenId, u16)> = Vec::new();
    let mut behind = 0u32;
    if let Some(stop) = world.transit.stops.get(c.stop) {
        for w in &stop.queue {
            if w.forward != c.forward {
                continue;
            }
            let Some(leg) = world.transit.riders.get(w.who).and_then(|r| r.current()) else {
                continue;
            };
            if leg.line != line || leg.board != call {
                continue;
            }
            if room == 0 {
                behind += 1;
                continue;
            }
            room -= 1;
            on.push((w.who, leg.alight));
        }
    }
    if !on.is_empty()
        && let Some(stop) = world.transit.stops.get_mut(c.stop)
    {
        stop.queue.retain(|w| !on.iter().any(|o| o.0 == w.who));
    }
    let fare = world.transit.lines.get(line).map_or(0.0, |l| l.fare as f32 / 100.0);
    let mut paid = 0.0;
    for &(who, alight) in &on {
        let first = world.transit.riders.get(who).is_some_and(|r| r.leg == 0);
        if let Some(r) = world.transit.riders.get_mut(who) {
            r.stage = RideStage::Riding(v);
            r.since = now;
            r.at = None;
        }
        if let Some(b) = world.transit.buses.get_mut(v) {
            b.aboard.push(Aboard { who, alight });
        }
        if let Some(c) = world.citizens.get_mut(who)
            && let Location::Travelling(j) = &mut c.location
        {
            j.vehicle = Some(v);
        }
        set_until(world, who, now + crate::balance::TICKS_PER_HOUR as u64);
        // One ticket for the whole trip, bought on the first vehicle.
        if first {
            paid += fare;
            pay(world, who, fare);
        }
    }
    let t = &mut world.transit;
    t.today.boardings += on.len() as u32;
    t.today.fares += paid;
    if let Some(l) = t.lines.get_mut(line) {
        l.today.riders += on.len() as u32;
        l.today.fares += paid;
        l.today.left_behind += behind;
    }
    (off.len() as u32, on.len() as u32, behind)
}

/// The rider pays `fare` dollars from the household's money.
fn pay(world: &mut World, who: CitizenId, fare: f32) {
    let Some(hid) = world.citizens.get(who).map(|c| c.household) else {
        return;
    };
    let cents = (fare * 100.0).round() as i64;
    if let Some(h) = world.households.get_mut(hid) {
        // (Whole dollars in the household's books: the city's line keeps the cents.)
        let d = cents / 100;
        h.money -= d;
        h.ledger.leisure += d;
        h.today.leisure += d;
    }
}

/// `who` got off at `stop`: a change (into the queue there), or the walk on.
fn alighted(world: &mut World, who: CitizenId, stop: StopId) {
    let now = world.time.tick;
    if let Some(c) = world.citizens.get_mut(who)
        && let Location::Travelling(j) = &mut c.location
    {
        j.vehicle = None;
    }
    let Some(r) = world.transit.riders.get_mut(who) else {
        return;
    };
    if (r.leg as usize) + 1 < r.legs.len() {
        r.leg += 1;
        r.stage = RideStage::ToStop;
        r.since = now;
        join_queue(world, who);
        return;
    }
    r.stage = RideStage::FromStop;
    r.since = now;
    let to = r.to;
    let Some(c) = world.citizens.get(who) else { return };
    let Location::Travelling(j) = c.location else { return };
    let forward = world
        .transit
        .stops
        .get(stop)
        .map(|_| {
            world
                .transit
                .riders
                .get(who)
                .and_then(|r| r.legs.last().copied())
                .and_then(|l| call_of(world, l.line, l.alight))
                .is_none_or(|c| c.forward)
        })
        .unwrap_or(true);
    let Some(kerb) = kerb_point(world, stop, forward) else {
        give_up(world, who);
        return;
    };
    let pace = crate::walk::pace(world, who);
    if let Some(b) = world.buildings.get(to) {
        let h = crate::idmap::key_index(c.household) as u64;
        let dp = crate::walk::door_path(b, h);
        if crate::day::walks_drawn(world, who)
            && world.walking.walkers.len() < crate::walk::walker_budget(world)
            && !world.walking.walkers.contains_key(&who)
        {
            crate::walk::ensure_net(world);
            if let Some(r) = world
                .walking
                .net
                .route(kerb, dp[1], balance::STOP_WALK_MAX_M * 2.0)
                .map(|r| r.between_doors(None, Some(dp[0])))
            {
                crate::walk::start(world, who, &[], None, j.to, r);
                set_until(world, who, now + crate::balance::TICKS_PER_HOUR as u64);
                return;
            }
        }
        let walk_s = crate::geom::dist(kerb, dp[0]) * balance::OFFSCREEN_ROUTE_FACTOR / pace;
        set_until(world, who, now + secs_to_ticks(walk_s).max(1));
    } else {
        set_until(world, who, now + 1);
    }
}

/// The rider is at the door: the trip is over.
fn finish(world: &mut World, id: CitizenId) {
    let now = world.time.tick;
    if let Some(c) = world.citizens.get(id)
        && let Location::Travelling(j) = c.location
    {
        let s = now.saturating_sub(j.departed_tick) as f32 / crate::TICKS_PER_SECOND as f32;
        world.transit.today.ride_s += s as f64;
        world.transit.today.rides += 1;
        crate::day::transit_arrived(world, id, s);
    }
    world.transit.riders.remove(id);
}

/// The rider goes on without public transport, off the map from where they are (`day::continue_off_screen`, as
/// a trip without a car).
pub(crate) fn give_up(world: &mut World, id: CitizenId) {
    let at = where_is(world, id);
    remove_from_queues(world, id);
    world.transit.riders.remove(id);
    world.walking.walkers.remove(&id);
    let Some(c) = world.citizens.get(id) else { return };
    let Location::Travelling(j) = c.location else { return };
    if j.mode != TravelMode::Transit {
        return;
    }
    let (from, to) = (crate::day::pos_of(world, j.from), crate::day::pos_of(world, Some(j.to)));
    let t = crate::day::offmap_arrival(world, id, TravelMode::NoCar, at, from, to, j.departed_tick);
    // (Still a trip by public transport, off the map now: judged by its timetable, not as a drive.)
    let nj = Journey {
        vehicle: None,
        arrive_tick: Some(t),
        due_tick: j.due_tick.max(t),
        ..j
    };
    crate::people::set_place(world, id, Activity::Travelling, Location::Travelling(nj), t);
}

/// Where a rider is now: on the vehicle, at the stop, walking.
pub fn where_is(world: &World, id: CitizenId) -> Option<[f32; 2]> {
    let r = world.transit.riders.get(id)?;
    match r.stage {
        RideStage::Riding(v) => world.vehicles.get(v).map(|v| v.pos),
        RideStage::Waiting => {
            let leg = r.current()?;
            let c = call_of(world, leg.line, leg.board)?;
            kerb_point(world, c.stop, c.forward)
        }
        _ => crate::walk::walker_of(world, id).map(|(_, w)| w.pos),
    }
}

fn remove_from_queues(world: &mut World, id: CitizenId) {
    let Some(r) = world.transit.riders.get(id) else {
        return;
    };
    match r.stage {
        RideStage::Waiting => {
            if let Some(s) = r.at.and_then(|s| world.transit.stops.get_mut(s)) {
                s.queue.retain(|w| w.who != id);
            }
        }
        RideStage::Riding(v) => {
            if let Some(b) = world.transit.buses.get_mut(v) {
                b.aboard.retain(|a| a.who != id);
            }
        }
        _ => {}
    }
}

/// A citizen leaves the city or is put back by undo: any ride of theirs is over (nothing else of them is touched).
pub(crate) fn forget(world: &mut World, id: CitizenId) {
    world.transit.commuters.remove(id);
    if world.transit.riders.get(id).is_none() {
        return;
    }
    remove_from_queues(world, id);
    world.transit.riders.remove(id);
}

/// Line `line` is gone: everyone waiting for it or aboard its vehicles goes on without it.
pub(crate) fn line_gone(world: &mut World, line: LineId) {
    let who: Vec<CitizenId> = world
        .transit
        .riders
        .iter()
        .filter(|(_, r)| r.legs.iter().any(|l| l.line == line))
        .map(|(c, _)| c)
        .collect();
    for c in who {
        let stage = world.transit.riders.get(c).map(|r| r.stage);
        match stage {
            // Still walking to the stop: they find out there.
            Some(RideStage::ToStop) => {}
            _ => give_up(world, c),
        }
    }
}

/// Stop `s` is gone: everyone waiting there goes on without.
pub(crate) fn stop_gone(world: &mut World, s: StopId) {
    let who: Vec<CitizenId> = world
        .transit
        .stops
        .get(s)
        .map(|st| st.queue.iter().map(|w| w.who).collect())
        .unwrap_or_default();
    for c in who {
        give_up(world, c);
    }
}

/// Line `line` has a new plan (`map`: each old call's index in it): riders' calls follow; those whose call is gone
/// go on without.
pub(crate) fn remap(world: &mut World, line: LineId, map: &[Option<u16>]) {
    let who: Vec<CitizenId> = world
        .transit
        .riders
        .iter()
        .filter(|(_, r)| r.legs.iter().any(|l| l.line == line))
        .map(|(c, _)| c)
        .collect();
    let mut lost = Vec::new();
    for c in who {
        let Some(r) = world.transit.riders.get_mut(c) else {
            continue;
        };
        let mut ok = true;
        for (i, l) in r.legs.iter_mut().enumerate() {
            if l.line != line {
                continue;
            }
            let get = |k: u16| map.get(k as usize).copied().flatten();
            let boarded = i < r.leg as usize || matches!(r.stage, RideStage::Riding(_)) && i == r.leg as usize;
            match (get(l.board), get(l.alight)) {
                (Some(b), Some(a)) => {
                    l.board = b;
                    l.alight = a;
                }
                // Aboard, the call they got on at gone from the plan: the leg goes on from where they will get
                // off (its old index may be past the new plan's end).
                (_, Some(a)) if boarded => {
                    l.board = a;
                    l.alight = a;
                }
                _ => ok = false,
            }
        }
        if !ok {
            lost.push(c);
        }
    }
    for c in lost {
        give_up(world, c);
    }
    // Aboard: the call they get off at follows too.
    let buses: Vec<VehicleId> = world
        .transit
        .buses
        .iter()
        .filter(|(_, b)| b.line == line)
        .map(|(v, _)| v)
        .collect();
    for v in buses {
        let Some(bus) = world.transit.buses.get(v) else {
            continue;
        };
        let alight: Vec<(CitizenId, Option<u16>)> = bus
            .aboard
            .iter()
            .map(|a| {
                (
                    a.who,
                    world
                        .transit
                        .riders
                        .get(a.who)
                        .and_then(|r| r.current())
                        .map(|l| l.alight),
                )
            })
            .collect();
        let Some(b) = world.transit.buses.get_mut(v) else {
            continue;
        };
        for (a, (_, al)) in b.aboard.iter_mut().zip(alight) {
            if let Some(x) = al {
                a.alight = x;
            }
        }
    }
}

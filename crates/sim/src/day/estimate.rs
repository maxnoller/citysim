//! Trip time estimates: by road, on foot, off screen, and the calendar time a trip takes.

use super::*;

/// Ticks a worker expects their trip to work to take, door to door: the
/// last one's (with a margin), or the estimate before the first.
pub(crate) fn expected_commute_ticks(world: &World, id: CitizenId) -> u64 {
    let c = &world.citizens[id];
    let t = if c.commute_ticks > 0 {
        c.commute_ticks as f32
    } else {
        // Before the first trip: the free-flow estimate, but at least most
        // of what a commute in this city takes these days.
        let home = world.households.get(c.household).map(|h| h.home);
        let (a, b) = (pos_of(world, home), pos_of(world, c.workplace()));
        let est = secs_to_ticks(estimate_s(a, b)) as f32;
        // Someone who will walk it: about the walking time.
        let d = geom::dist(a, b) * balance::OFFSCREEN_ROUTE_FACTOR;
        let walks = c.stage != LifeStage::Child
            && habit(c.seed, 0x3A1F)
                < balance::WALK_COMMUTE_FACTOR * crate::walk::walk_share(d, c.stage == LifeStage::Senior)
            && d / crate::walk::pace(world, id) <= balance::WALK_COMMUTE_MAX_H * HOUR as f32 / TICKS_PER_SECOND as f32;
        if walks {
            secs_to_ticks(d / crate::walk::pace(world, id)) as f32
        } else {
            est.max(world.traffic.avg_commute_s * 0.75 * TICKS_PER_SECOND as f32)
        }
    };
    (t * balance::COMMUTE_TIME_MARGIN).min(MAX_PLANNED_TRIP_H * balance::TICKS_PER_HOUR as f32) as u64
}

/// Estimated drive time between two points, vehicle seconds.
pub(crate) fn estimate_s(from: [f32; 2], to: [f32; 2]) -> f32 {
    geom::dist(from, to) * balance::OFFSCREEN_ROUTE_FACTOR / balance::OFFSCREEN_SPEED + balance::OFFSCREEN_BASE_S
}

/// Expected time of a trip by road between two points right now: the
/// free-flow estimate times what the roads are doing to car trips
/// (`traffic::delay_factor`), vehicle seconds.
pub(crate) fn road_s(world: &World, from: [f32; 2], to: [f32; 2]) -> f32 {
    estimate_s(from, to) * traffic::delay_factor(world)
}

/// Off-screen time of a trip: commutes in today's traffic ([`road_s`],
/// what the delay factor is measured on), other trips at the free-flow
/// estimate.
pub(super) fn trip_s(world: &World, purpose: TripPurpose, from: [f32; 2], to: [f32; 2]) -> f32 {
    if matches!(purpose, TripPurpose::ToWork | TripPurpose::ToHome) {
        road_s(world, from, to)
    } else {
        estimate_s(from, to)
    }
}

/// Vehicle seconds an off-screen trip estimated at `s` takes: at most
/// `OFFSCREEN_MAX_TRIP_H`, more in proportion when traffic is bad.
pub(crate) fn offscreen_s(world: &World, s: f32) -> f32 {
    let tps = TICKS_PER_SECOND as f32;
    let cap_s = balance::OFFSCREEN_MAX_TRIP_H * balance::TICKS_PER_HOUR as f32 / tps
        * (traffic::delay_factor(world) / balance::DELAY_OK_FACTOR).max(1.0);
    s.min(cap_s)
}

/// Ticks a trip of `s` estimated vehicle seconds takes, on the road or off
/// screen alike (vehicle time is real time, see the `balance` time scales).
pub(super) fn secs_to_ticks(s: f32) -> u64 {
    (s * balance::OFFSCREEN_CALENDAR_FACTOR * TICKS_PER_SECOND as f32)
        .round()
        .max(1.0) as u64
}

/// Seconds to walk from `a` to `b` (by the pavements, estimated).
pub(crate) fn walk_s(world: &World, id: CitizenId, a: [f32; 2], b: [f32; 2]) -> f32 {
    geom::dist(a, b) * balance::OFFSCREEN_ROUTE_FACTOR / crate::walk::pace(world, id)
}

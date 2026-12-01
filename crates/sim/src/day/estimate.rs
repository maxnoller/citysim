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
        // Someone who will walk it (the mode choice's rule on the estimated
        // length): about the walking time.
        let d = geom::dist(a, b) * balance::OFFSCREEN_ROUTE_FACTOR;
        if would_walk(world, id, TripPurpose::ToWork, d) {
            secs_to_ticks(d / crate::walk::pace(world, id)) as f32
        } else {
            est.max(world.traffic.avg_commute_s * 0.75 * TICKS_PER_SECOND as f32)
        }
    };
    // Someone who rides to work plans by the ride (its walks are long on the clock), up to the longest ride.
    let cap = if world.transit.riders.get(id).is_some() || world.transit.commuters.get(id).is_some() {
        (balance::RIDE_MAX_S * TICKS_PER_SECOND as f32).max(MAX_PLANNED_TRIP_H * balance::TICKS_PER_HOUR as f32)
    } else {
        MAX_PLANNED_TRIP_H * balance::TICKS_PER_HOUR as f32
    };
    (t * balance::COMMUTE_TIME_MARGIN).min(cap) as u64
}

/// Ticks a pupil expects the trip from home to school `school` to take,
/// door to door: the last one's (pupils without a job keep it in
/// `Citizen::commute_ticks`), or as a worker's first commute is estimated
/// (on foot where they would walk it, else by road or off screen).
pub(crate) fn expected_school_ticks(world: &World, id: CitizenId, school: BuildingId) -> u64 {
    let c = &world.citizens[id];
    if c.job.is_none() && c.commute_ticks > 0 {
        // The last trip there (`day::arrive`), with a margin.
        return ((c.commute_ticks as f32) * balance::COMMUTE_TIME_MARGIN)
            .min(balance::SCHOOL_TRIP_MAX_H * balance::TICKS_PER_HOUR as f32) as u64;
    }
    let home = world.households.get(c.household).map(|h| h.home);
    let (a, b) = (pos_of(world, home), pos_of(world, Some(school)));
    let d = geom::dist(a, b) * balance::OFFSCREEN_ROUTE_FACTOR;
    let s = if would_walk(world, id, TripPurpose::ToWork, d) {
        d / crate::walk::pace(world, id)
    } else if c.drives() {
        road_s(world, a, b)
    } else {
        offmap_s(world, TravelMode::NoCar, free_s(TravelMode::NoCar, a, b, 1.0))
    };
    ((secs_to_ticks(s) as f32) * balance::COMMUTE_TIME_MARGIN)
        .min(balance::SCHOOL_TRIP_MAX_H * balance::TICKS_PER_HOUR as f32) as u64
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

/// Ticks a trip of `s` estimated vehicle seconds takes, on the road or off
/// screen alike (vehicle time is real time, see the `balance` time scales).
pub(super) fn secs_to_ticks(s: f32) -> u64 {
    (s * balance::OFFSCREEN_CALENDAR_FACTOR * TICKS_PER_SECOND as f32)
        .round()
        .max(1.0) as u64
}

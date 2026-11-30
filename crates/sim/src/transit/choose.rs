//! Public transport's part of how people travel (`day::mode`): the best ride between two places (walk to a stop,
//! wait, ride, change at most once, walk on) from the tables, and whether this person takes it over the car or
//! over going without.

use super::*;
use crate::geom;

/// A ride on offer between two places.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub legs: Vec<RideLeg>,
    /// Metres walked to the first stop and from the last (as the crow flies).
    pub walk_in: f32,
    pub walk_out: f32,
    /// Expected seconds door to door (half the headways waited) and as it feels (`WAIT_WEIGHT`, `WALK_WEIGHT`, a
    /// change's penalty).
    pub time_s: f32,
    pub felt_s: f32,
    /// Dollars.
    pub fare: f32,
}

/// The best ride from `from` to `to` (points: doors) for someone walking at `pace` m/s, if any is worth naming
/// (both ends within `STOP_WALK_MAX_M` of a stop, and not the same stop).
pub fn offer(world: &World, from: [f32; 2], to: [f32; 2], pace: f32) -> Option<Offer> {
    let t = &world.transit;
    if t.lines.is_empty() {
        return None;
    }
    let reach = balance::STOP_WALK_MAX_M;
    let near_from = t.cache.stops_near(t, from, reach);
    if near_from.is_empty() {
        return None;
    }
    let near_to = t.cache.stops_near(t, to, reach);
    if near_to.is_empty() {
        return None;
    }
    let rides = t.cache.rides(t);
    let n = rides.n;
    let walk_felt = |d: f32| d * balance::OFFSCREEN_ROUTE_FACTOR / pace * balance::WALK_WEIGHT;
    let mut best: Option<(f32, u32, u32, f32, f32)> = None;
    for &(s, ds) in &near_from {
        let wi = walk_felt(ds);
        if best.is_some_and(|b| wi >= b.0) {
            break;
        }
        for &(u, du) in &near_to {
            if s == u {
                continue;
            }
            let b = rides.best[s as usize * n + u as usize];
            if !b.cost.is_finite() {
                continue;
            }
            let c = wi + b.cost + walk_felt(du);
            if best.is_none_or(|x| c < x.0) {
                best = Some((c, s, u, ds, du));
            }
        }
    }
    let (felt, s, u, walk_in, walk_out) = best?;
    let ix = t.cache.index(t);
    let b = rides.best[s as usize * n + u as usize];
    let parts: Vec<(u32, u32)> = if b.via == table::NO {
        vec![(s, u)]
    } else {
        vec![(s, b.via as u32), (b.via as u32, u)]
    };
    let mut legs = Vec::with_capacity(parts.len());
    let mut time = (walk_in + walk_out) * balance::OFFSCREEN_ROUTE_FACTOR / pace;
    let mut fare = 0.0;
    for (k, &(a, z)) in parts.iter().enumerate() {
        let d = rides.direct[a as usize * n + z as usize];
        let lid = *ix.lines.get(d.line as usize)?;
        let l = t.lines.get(lid)?;
        time += l.headway_s()? * 0.5 + l.plan.ride_s(d.board, d.alight);
        if k == 0 {
            fare = l.fare as f32 / 100.0;
        }
        legs.push(RideLeg {
            line: lid,
            board: d.board,
            alight: d.alight,
        });
    }
    Some(Offer {
        legs,
        walk_in,
        walk_out,
        time_s: time,
        felt_s: felt,
        fare,
    })
}

/// How a ride weighs against the other way for one trip (`takes`; read by the `transit_share` example).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RideChoice {
    /// Longer door to door than `RIDE_MAX_S`: not taken whatever else.
    pub over_cap: bool,
    /// The ride as it feels with its fare, seconds.
    pub ride_s: f32,
    /// The other way as it feels: the car with parking and its cost, or (without one) the way they go otherwise
    /// times `CARLESS_RIDE_FACTOR`.
    pub other_s: f32,
    /// With a car: the share of such people who ride (the draw is against it); without: 1 or 0.
    pub share: f32,
}

/// The parts of [`takes`] for a trip (see there).
pub fn ride_choice(
    world: &World,
    purpose: crate::TripPurpose,
    may_drive: bool,
    o: &Offer,
    from: [f32; 2],
    to: [f32; 2],
    dest: BuildingId,
) -> RideChoice {
    let over_cap = o.time_s > balance::RIDE_MAX_S;
    let delay = crate::traffic::delay_factor(world);
    let est = crate::day::estimate_s(from, to);
    let ride = o.felt_s + o.fare * balance::SECONDS_PER_DOLLAR;
    if !may_drive {
        let without = est * balance::CARLESS_TIME_FACTOR * delay * balance::CARLESS_RIDE_FACTOR;
        return RideChoice {
            over_cap,
            ride_s: ride,
            other_s: without,
            share: if ride <= without { 1.0 } else { 0.0 },
        };
    }
    let km = geom::dist(from, to) * balance::OFFSCREEN_ROUTE_FACTOR / 1000.0;
    // Parking is paid where it is scarce (not at home).
    let fee = world
        .buildings
        .get(dest)
        .filter(|_| !matches!(purpose, crate::TripPurpose::ToHome))
        .map_or(0.0, |b| balance::PARK_FEE[crate::derived::zone_index(b.zone).min(5)]);
    let car = est * delay + balance::CAR_PARK_S + (km * balance::CAR_COST_PER_KM + fee) * balance::SECONDS_PER_DOLLAR;
    let scale = balance::CHOICE_SPREAD_S / (2.0 * libm::logf(3.0));
    RideChoice {
        over_cap,
        ride_s: ride,
        other_s: car,
        share: balance::TRANSIT_SHARE_MAX / (1.0 + libm::expf(((ride - car) / scale).clamp(-30.0, 30.0))),
    }
}

/// Does citizen `id` take the ride `o` for a trip of `purpose` between `from` and `to`? With a car to hand
/// (`may_drive`) by a draw against the share that would, from how much better or worse it feels than driving
/// (time in today's traffic, finding a space, the car's running cost against the fare); without, when it feels
/// no worse than `CARLESS_RIDE_FACTOR` times the way they would go otherwise. Nobody rides further than a commute
/// worth having (`RIDE_MAX_S`: the walks to and from the stops are in real time on a compressed day: a ride that
/// takes longer eats the day).
#[allow(clippy::too_many_arguments)]
pub(crate) fn takes(
    world: &World,
    id: CitizenId,
    purpose: crate::TripPurpose,
    may_drive: bool,
    o: &Offer,
    from: [f32; 2],
    to: [f32; 2],
    dest: BuildingId,
) -> bool {
    let c = ride_choice(world, purpose, may_drive, o, from, to, dest);
    if c.over_cap {
        return false;
    }
    if !may_drive {
        return c.share >= 1.0;
    }
    let Some(cz) = world.citizens.get(id) else {
        return false;
    };
    let commute = matches!(purpose, crate::TripPurpose::ToWork | crate::TripPurpose::ToHome);
    let draw = if commute {
        crate::people::habit(cz.seed, 0x7A15)
    } else {
        crate::people::daily(cz.seed, world.time.day, 0x7A16 + purpose.index() as u64)
    };
    draw < c.share
}

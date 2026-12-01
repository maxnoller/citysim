//! A day of their own: each citizen decides what to do next from their
//! needs and the time of day, and their decisions create the trips.
//!
//! * Citizens think in rotating buckets (`balance::THINK_BUCKETS`), and only
//!   once their current activity is over (`Citizen::until_tick`), or when a
//!   trip ends (traffic calls [`trip_ended`]).
//! * Workers leave home a little before their shift (staggered per
//!   workplace and per person, with days off), work until the shift ends,
//!   then go home (or shopping on the way).
//! * At home, an adult goes shopping when the household's goods run low and
//!   nobody else is out shopping (choosing a shop by distance and stock), or
//!   out for leisure when their need is high and they have time (choosing a
//!   venue by distance and how well it restores the need; children come
//!   along). Otherwise they stay in, and sleep at night.
//! * The car share of the trips by car (`traffic::car_share`) is drawn as
//!   cars on the road while the vehicle budget allows (at most
//!   `balance::MAX_VEHICLES`); the others happen off screen and take the
//!   estimated drive time. A drawn car's driver and passengers are in the
//!   car from departure until it arrives, however long the drive takes on
//!   the calendar; what they do next starts when they arrive. Workers leave
//!   home early enough for the door-to-door time their last commute took.
//!   Without a free car an adult rides with a member going to a workplace
//!   nearby (car-sharing), or travels off screen for
//!   `balance::CARLESS_TIME_FACTOR` times as long. A short trip may be
//!   walked instead (`walk_choice`), on the map while the walker budget
//!   allows. Children only travel with an adult (in the car, or walking
//!   beside them); teens may walk, or without a car travel off screen.

use crate::citizens::{Activity, CitizenId, Journey, LifeStage, Location, TravelMode};
use crate::derived::rect_center;
use crate::households::place_of;
use crate::people::{self, daily, habit, hours};
use crate::traffic::{self, Departure, Ended, Place, TripEnd, TripPurpose};
use crate::{BuildingId, TICKS_PER_SECOND, World, balance, geom};

mod arrive;
mod car;
mod choose;
mod decide;
mod estimate;
mod schedule;
mod trip;
pub(crate) use arrive::*;
#[cfg(test)]
pub(crate) use car::arrived as car_arrived;
pub(crate) use car::{abandon as drop_car_trip, boarded, parking_tick, walks_drawn};
pub(crate) use choose::*;
pub(crate) use decide::*;
pub(crate) use estimate::*;
pub(crate) use schedule::*;
pub(crate) use trip::*;

const DAY: i64 = balance::TICKS_PER_DAY as i64;
const HOUR: u64 = balance::TICKS_PER_HOUR as u64;

/// Tick (may be negative before the game started) of the midnight that
/// starts day `day`.
fn midnight(world: &World, day: u32) -> i64 {
    let t = &world.time;
    t.tick as i64 - t.tick_of_day as i64 + (day as i64 - t.day as i64) * DAY
}

fn at(t: i64) -> u64 {
    t.max(0) as u64
}

/// Personal offset in hours, uniform in `-spread..spread`.
fn spread(seed: u32, salt: u64, spread: f32) -> f32 {
    (habit(seed, salt) * 2.0 - 1.0) * spread
}

/// Longest trip time a worker plans for, hours (a commute that took longer
/// once is not planned around).
const MAX_PLANNED_TRIP_H: f32 = 3.0;

/// Expected ticks of a car trip from `from` to `to` (see
/// `Journey::due_tick`).
pub(crate) fn due_after(world: &World, from: Option<BuildingId>, to: Option<BuildingId>) -> u64 {
    secs_to_ticks(estimate_s(pos_of(world, from), pos_of(world, to)))
}

pub(crate) fn pos_of(world: &World, b: Option<BuildingId>) -> [f32; 2] {
    match b.and_then(|b| world.buildings.get(b)) {
        Some(b) => rect_center(b.footprint),
        None => world
            .roads
            .entry
            .and_then(|e| world.roads.nodes.get(e))
            .map_or([0.0, world.map.size_m() / 2.0], |n| n.pos),
    }
}

// --------------------------------------------------------------- tick ----

/// Let this tick's bucket of citizens decide (those whose activity is over).
pub(crate) fn tick(world: &mut World) {
    let buckets = balance::THINK_BUCKETS;
    let now = world.time.tick;
    let n = world.citizens.slot_count();
    if !world.cache.until_ok || world.cache.until.len() < n {
        let mut v = vec![u64::MAX; n];
        for (id, c) in world.citizens.iter() {
            v[crate::idmap::key_index(id)] = c.until_tick;
        }
        world.cache.until = v;
        world.cache.until_ok = true;
    }
    let mut i = (now % buckets) as usize;
    while i < n {
        if world.cache.until[i] <= now
            && let Some(id) = world.citizens.key_at(i)
        {
            if world.citizens[id].until_tick <= now {
                decide(world, id);
            } else {
                world.cache.until[i] = world.citizens[id].until_tick;
            }
        }
        i += buckets as usize;
    }
}

/// Decide what to do next (the current activity is over).
pub(crate) fn decide(world: &mut World, id: CitizenId) {
    people::catch_up_need(world, id);
    let now = world.time.tick;
    let c = &world.citizens[id];
    let hid = c.household;
    let Some(h) = world.households.get(hid) else { return };
    let home = h.home;
    match c.location {
        Location::Travelling(j) => {
            if let Some(t) = j.arrive_tick {
                if t <= now {
                    arrive(world, id);
                } else {
                    people::set_until(world, id, t);
                }
                return;
            }
            // On a ride: the stage's time is up (a timed walk over, waited
            // too long), or a look in case the vehicle is lost.
            if j.mode == TravelMode::Transit {
                crate::transit::advance(world, id);
                return;
            }
            // On the road or waiting for the car: the traffic callback
            // ends it when the car arrives (or gives up, or could not
            // start). Look again in a while in case the car is lost.
            let lost = match j.mode {
                TravelMode::Passenger => j.driver.is_none_or(|d| {
                    world
                        .citizens
                        .get(d)
                        .is_none_or(|d| !matches!(d.location, Location::Travelling(dj) if dj.arrive_tick.is_none()))
                }),
                TravelMode::Walking => crate::walk::walker_of(world, id).is_none(),
                // Walking to or from the car.
                _ if world.walking.walkers.contains_key(&id) && world.parking.trips.contains_key(&id) => false,
                _ => match j.vehicle {
                    Some(v) => !world.vehicles.contains_key(v),
                    None => !world.traffic.pending.iter().any(|d| d.citizen == Some(id)),
                },
            };
            if lost {
                continue_off_screen(world, id);
            } else {
                if j.mode == TravelMode::Driving && j.to != home && closed_by_now(world, j.purpose) {
                    turn_back(world, id, home);
                }
                people::set_until(world, id, now + HOUR);
            }
        }
        Location::In(b) if b == home => at_home(world, id),
        Location::In(b) => away(world, id, b),
    }
}

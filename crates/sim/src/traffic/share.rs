//! How much of the city's travel is drawn on the map: the vehicle budget, the car and truck shares, which trips are
//! drawn, and the delay that roads put on trips made off screen.

use super::*;

/// Cars allowed on the road (and waiting to start) at once: 125 per 1,000
/// residents, at least 150, at most `balance::MAX_VEHICLES`.
pub fn vehicle_budget(world: &World) -> usize {
    (world.citizens.len() * balance::VEHICLES_PER_1000 / 1000).clamp(balance::MIN_VEHICLE_BUDGET, balance::MAX_VEHICLES)
}

/// Is there room in the vehicle budget ([`vehicle_budget`]) for one more
/// car?
pub fn has_room(world: &World) -> bool {
    world.vehicles.len() + world.traffic.pending.len() < vehicle_budget(world)
}

/// Share of citizens' car trips driven as real cars right now
/// (`balance::CAR_SHARE_*`, by residents).
pub fn car_share(world: &World) -> f32 {
    let large = balance::CAR_SHARE_LARGE;
    let pop = world.stats.population as f32;
    let t = ((pop - balance::CAR_SHARE_FROM_POP) / (balance::CAR_SHARE_TO_POP - balance::CAR_SHARE_FROM_POP))
        .clamp(0.0, 1.0);
    1.0 + (large - 1.0) * t
}

/// Share of goods trips driven as real trucks (`balance::TRUCK_SHARE` of
/// [`car_share`]); the others are delivered off screen.
pub fn truck_share(world: &World) -> f32 {
    car_share(world) * balance::TRUCK_SHARE
}

/// Is this citizen's car trip one of the drawn ones ([`car_share`])?
pub(crate) fn drawn_driver(world: &World, citizen: CitizenId) -> bool {
    drawn_at(world, citizen, car_share(world))
}

/// ... a lunch (a midday trip to or from a venue): drawn at most at a big
/// city's share (`balance::LUNCH_CAR_SHARE`) whatever the town's size;
/// a small town's lunches are short hops, most of them off screen.
pub(crate) fn drawn_lunch(world: &World, citizen: CitizenId) -> bool {
    drawn_at(world, citizen, car_share(world).min(balance::LUNCH_CAR_SHARE))
}

pub(super) fn drawn_at(world: &World, citizen: CitizenId, share: f32) -> bool {
    world
        .citizens
        .get(citizen)
        .is_some_and(|c| crate::people::habit(c.seed, 0xCA75_4A3E) < share)
}

/// [`TrafficState::delay_factor`], at least 1.
pub fn delay_factor(world: &World) -> f32 {
    world.traffic.delay_factor.max(1.0)
}

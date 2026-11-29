//! A building as the interface shows it: who lives and works there, who is inside, households and jobs by tier.

use super::*;

/// Who a building houses or employs.
#[derive(Debug, Clone, Copy)]
pub struct BuildingView<'a> {
    /// The zone it grew on.
    pub zone: Zone,
    /// What it holds, from the street up, each use with its capacity and
    /// occupancy (residents of the homes, workers of each workplace).
    pub uses: crate::Uses,
    /// Households living here (homes).
    pub households: &'a [HouseholdId],
    /// Citizens employed here (workplaces).
    pub workers: &'a [CitizenId],
    /// Workers on shift and visitors (shoppers, leisure) inside now.
    pub staff_present: u16,
    pub visitors: u16,
    /// Shops: goods on the shelves and shelf space, units; sold today.
    pub stock: f32,
    pub stock_cap: f32,
    pub sold_today: f32,
    /// Homes: rent paid per day by all its households, dollars.
    pub rent_per_day: i64,
    /// Workplaces: wages paid per day to all its workers, dollars.
    pub wages_per_day: i64,
}

/// Look up who lives or works in a building.
pub fn building(world: &World, id: BuildingId) -> Option<BuildingView<'_>> {
    const NONE_H: &[HouseholdId] = &[];
    const NONE_C: &[CitizenId] = &[];
    let b = world.buildings.get(id)?;
    let p = world.people.places.get(id);
    let households = p.map_or(NONE_H, |p| &p.households[..]);
    let workers = p.map_or(NONE_C, |p| &p.workers[..]);
    let rent_per_day = households
        .iter()
        .filter_map(|&h| world.households.get(h))
        .map(|h| h.rent)
        .sum();
    let wages_per_day = workers
        .iter()
        .filter_map(|&c| world.citizens.get(c)?.job)
        .map(|j| j.wage as i64)
        .sum();
    Some(BuildingView {
        zone: b.zone,
        uses: b.uses,
        households,
        workers,
        staff_present: p.map_or(0, |p| p.staff_present),
        visitors: p.map_or(0, |p| p.visitors),
        stock: p.map_or(0.0, |p| p.stock),
        stock_cap: crate::errands::stock_cap(b),
        sold_today: p.map_or(0.0, |p| p.sold_today),
        rent_per_day,
        wages_per_day,
    })
}

/// Everyone inside a building right now: residents at home, staff on
/// shift, shoppers and visitors (no allocation).
pub fn inside(world: &World, id: BuildingId) -> impl Iterator<Item = CitizenId> + '_ {
    let at_home = residents(world, id).filter(move |&c| world.citizens[c].location == Location::In(id));
    let guests = world
        .people
        .places
        .get(id)
        .into_iter()
        .flat_map(|p| p.guests.iter().copied());
    at_home.chain(guests)
}

/// Everyone who lives in a building (no allocation).
pub fn residents(world: &World, id: BuildingId) -> impl Iterator<Item = CitizenId> + '_ {
    world
        .people
        .places
        .get(id)
        .into_iter()
        .flat_map(|p| p.households.iter())
        .filter_map(|&h| world.households.get(h))
        .flat_map(|h| h.citizens.iter().copied())
}

/// Building at a point (sim metres), if any.
pub fn building_at(world: &World, pos: [f32; 2]) -> Option<BuildingId> {
    crate::zoning::building_at(world, pos)
}

/// Citizens in a vehicle, driver first (no allocation).
pub fn occupants(world: &World, id: VehicleId) -> impl Iterator<Item = CitizenId> + '_ {
    let driver = world
        .traffic
        .trips
        .get(id)
        .and_then(|t| t.citizen)
        .filter(|&c| world.citizens.contains_key(c));
    let members: &[CitizenId] = driver
        .and_then(|d| world.households.get(world.citizens[d].household))
        .map_or(&[], |h| &h.citizens[..]);
    driver.into_iter().chain(members.iter().copied().filter(move |&m| {
        Some(m) != driver
            && world.citizens.get(m).is_some_and(|c| {
                matches!(&c.location, Location::Travelling(j) if j.mode == TravelMode::Passenger && j.driver == driver)
            })
    }))
}

/// Households of each kind and their share (for a legend).
pub fn household_mix(world: &World) -> [(HouseholdKind, u32); 4] {
    let k = world.people.stats.by_kind;
    HouseholdKind::ALL.map(|x| (x, k[x.index()]))
}

/// Employment by job tier (for a legend).
pub fn employment_by_tier(world: &World) -> [(JobTier, u32); 3] {
    let k = world.people.stats.employed_by_tier;
    JobTier::ALL.map(|x| (x, k[x.index()]))
}

/// Does building `id` face a square or stand on a pedestrian street (its
/// shops and cafés draw more customers there)?
pub fn faces_a_plaza(world: &World, id: BuildingId) -> bool {
    world
        .buildings
        .get(id)
        .is_some_and(|b| crate::day::on_a_plaza(world, b))
}

//! Households leaving the city or moving, and what happens to those in buildings that are removed.

use super::*;

/// Remove a household and all its members from the city, freeing its home
/// and their jobs. Members out in a car drive on out of the city in it
/// (their trip becomes the household's move out); `drive_out`: when nobody
/// is on the road, a car with the whole household drives out to the
/// highway.
pub(crate) fn leave(world: &mut World, id: HouseholdId, drive_out: bool) {
    let Some(h) = world.households.get(id) else { return };
    let home = h.home;
    let members = h.citizens.clone();
    let n = members.len() as u32;
    // Cars on the road with members in them, and how many each carries.
    let mut cars: Vec<(crate::VehicleId, u8)> = Vec::new();
    for &m in &members {
        let Some(c) = world.citizens.get(m) else { continue };
        if let Location::Travelling(j) = &c.location
            && let Some(v) = j.vehicle
            && world.vehicles.contains_key(v)
        {
            match cars.iter_mut().find(|x| x.0 == v) {
                Some(x) => x.1 = x.1.saturating_add(1),
                None => cars.push((v, 1)),
            }
        }
    }
    for m in members {
        remove_member(world, m);
    }
    for &(v, party) in &cars {
        traffic::move_out(world, v, party);
    }
    let Some(h) = world.households.remove(id) else { return };
    world.people.known_households = world.households.len();
    if let Some(p) = world.people.places.get_mut(home) {
        p.households.retain(|&x| x != id);
    }
    if let Some(b) = world.buildings.get_mut(home) {
        // Members of a legacy household without citizens.
        if n == 0 {
            b.occupied = b.occupied.saturating_sub(h.members as u32);
        }
    }
    for v in world.vehicles.values_mut() {
        if v.household == Some(id) {
            v.household = None;
        }
    }
    world.people.events_today.households_left += 1;
    world.people.events_today.citizens_left += n;
    if drive_out
        && cars.is_empty()
        && n > 0
        && traffic::has_room(world)
        && world.rng.next_f32() < traffic::car_share(world)
        && let Some(from) = place_of(world, home)
    {
        let mut d = traffic::Departure::new(world, TripPurpose::MoveOut, from, Place::Entry);
        d.from_building = Some(home);
        d.party = n.min(u8::MAX as u32) as u8;
        traffic::request_trip(world, d);
        people::count_trip(world, TripPurpose::MoveOut);
    }
}

/// Move a whole household (everyone at home) to another home.
pub(crate) fn relocate(world: &mut World, id: HouseholdId, to: BuildingId) {
    let Some(h) = world.households.get(id) else { return };
    let from = h.home;
    let n = h.citizens.len() as u32;
    if from == to {
        return;
    }
    if let Some(b) = world.buildings.get_mut(from) {
        b.occupied = b.occupied.saturating_sub(n);
    }
    if let Some(p) = world.people.places.get_mut(from) {
        p.households.retain(|&x| x != id);
    }
    world.buildings[to].occupied += n;
    people::place(world, to).households.push(id);
    world.households[id].home = to;
    let now = world.time.tick;
    for m in world.households[id].citizens.clone() {
        let c = &world.citizens[m];
        if c.location == Location::In(from) {
            let a = c.activity;
            people::set_place(world, m, a, Location::In(to), now);
        }
    }
}

/// Buildings were removed (bulldozed or abandoned): their residents leave,
/// their workers lose the job, people inside go home.
pub(crate) fn buildings_removed(world: &mut World, ids: &[BuildingId]) {
    if ids.is_empty() {
        return;
    }
    let mut leaving = Vec::new();
    let mut fired = Vec::new();
    for (hid, h) in world.households.iter() {
        if ids.contains(&h.home) {
            leaving.push(hid);
        }
    }
    for &b in ids {
        if let Some(p) = world.people.places.get(b) {
            fired.extend(p.workers.iter().copied());
        }
    }
    for hid in leaving {
        leave(world, hid, false);
    }
    for c in fired {
        people::fire(world, c, true);
    }
    // Legacy households (no citizens) that worked there.
    for h in world.households.values_mut() {
        if h.citizens.is_empty() && h.job.is_some_and(|j| ids.contains(&j)) {
            h.job = None;
        }
    }
    // Anyone still inside (shoppers, visitors, fired staff) goes home.
    let now = world.time.tick;
    let inside: Vec<CitizenId> = world
        .citizens
        .iter()
        .filter(|(_, c)| matches!(c.location, Location::In(b) if ids.contains(&b)))
        .map(|(id, _)| id)
        .collect();
    for id in inside {
        let hid = world.citizens[id].household;
        let home = world.households[hid].home;
        if world.citizens[id].has_car {
            world.citizens[id].has_car = false;
        }
        people::set_place(world, id, Activity::Home, Location::In(home), now);
        if world.households[hid].shopper == Some(id) {
            world.households[hid].shopper = None;
        }
    }
    for b in ids {
        world.people.places.remove(*b);
    }
}

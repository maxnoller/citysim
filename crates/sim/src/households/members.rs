//! Household members: new citizens, joining and leaving a household.

use super::*;

/// A new citizen of `age_days`, not yet anywhere (the caller places them).
pub(crate) fn new_citizen(world: &mut World, hid: HouseholdId, age_days: u32, role: HouseholdRole) -> Citizen {
    let stage = LifeStage::of_years(age_days / balance::DAYS_PER_YEAR);
    let seed = world.rng.next_u64() as u32;
    let home = world.households[hid].home;
    let now = world.time.tick;
    Citizen {
        household: hid,
        role,
        age_days,
        stage,
        seed,
        // (A child born here has none yet; a newcomer brings theirs.)
        education: crate::services::education::newcomer(seed, age_days / balance::DAYS_PER_YEAR),
        job: None,
        retired: stage == LifeStage::Senior,
        homemaker: false,
        activity: Activity::Home,
        location: Location::In(home),
        until_tick: now,
        leisure_need: habit(seed, 0x1E15) * 0.5,
        need_tick: now,
        has_car: false,
        happiness: Default::default(),
        journal: Vec::new(),
        last_commute_s: 0.0,
        commute_ticks: 0,
        hopeless_commutes: 0,
        unemployed_days: 0,
        worked_day: 0,
        arrived_day: world.time.day,
    }
}

/// Add a citizen to a household (the home's occupancy grows by one).
pub(crate) fn add_member(world: &mut World, c: Citizen) -> CitizenId {
    let hid = c.household;
    let home = world.households[hid].home;
    let (activity, location, until) = (c.activity, c.location, c.until_tick);
    let wf = c.in_workforce();
    // Insert at a neutral state; `set_place` books the presence.
    let id = world.citizens.insert(Citizen {
        activity: Activity::Home,
        location: Location::In(home),
        ..c
    });
    world.people.activity_counts[Activity::Home.index()] += 1;
    world.people.workforce += u32::from(wf);
    let h = &mut world.households[hid];
    let pos = if world.citizens[id].role == HouseholdRole::Head {
        h.citizens
            .iter()
            .position(|&m| world.citizens.get(m).is_some_and(|m| m.role != HouseholdRole::Head))
            .unwrap_or(h.citizens.len())
    } else {
        h.citizens.len()
    };
    h.citizens.insert(pos, id);
    if let Some(b) = world.buildings.get_mut(home) {
        b.enter_home(1);
    }
    people::set_place(world, id, activity, location, until);
    people::seek(world, id);
    id
}

/// Take a citizen out of their household and the city's books (job,
/// presence, home occupancy, any car trip they are on). The household
/// itself stays, even if now empty.
pub(crate) fn remove_member(world: &mut World, id: CitizenId) -> Option<Citizen> {
    people::fire(world, id, false);
    // A car trip of theirs is over (the car stays where it stands).
    crate::day::drop_car_trip(world, id);
    crate::transit::forget(world, id);
    let c = world.citizens.get(id)?;
    let hid = c.household;
    // Off the books: presence, guest lists and workforce.
    people::set_place(world, id, Activity::Home, c.location, 0);
    people::leave_guests(world, id);
    let home = world.households.get(hid).map(|h| h.home);
    let c = world.citizens.remove(id)?;
    crate::services::education::gone(world, id);
    let n = &mut world.people.activity_counts[Activity::Home.index()];
    *n = n.saturating_sub(1);
    if c.in_workforce() {
        world.people.workforce = world.people.workforce.saturating_sub(1);
    }
    // A car they drive keeps going without them (callers turn the cars of
    // a household leaving town into its move out first); a car still
    // waiting to start is not needed any more.
    if let Location::Travelling(j) = c.location
        && j.mode != TravelMode::Passenger
    {
        if let Some(v) = j.vehicle
            && let Some(t) = world.traffic.trips.get_mut(v)
        {
            t.citizen = None;
        }
        world.traffic.pending.retain(|d| d.citizen != Some(id));
    }
    if let Some(h) = world.households.get_mut(hid) {
        h.citizens.retain(|&m| m != id);
        if h.shopper == Some(id) {
            h.shopper = None;
        }
    }
    if let Some(b) = home.and_then(|home| world.buildings.get_mut(home)) {
        b.leave_home(1);
    }
    // Passengers of a driver who is gone travel on by themselves.
    let riders: Vec<CitizenId> = world
        .households
        .get(hid)
        .map(|h| h.citizens.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|&m| {
            world.citizens.get(m).is_some_and(
                |m| matches!(&m.location, Location::Travelling(j) if j.mode == TravelMode::Passenger && j.driver == Some(id)),
            )
        })
        .collect();
    for m in riders {
        crate::day::continue_off_screen(world, m);
    }
    people::refresh_household(world, hid);
    Some(c)
}

/// Register a new household with its home (members are added after).
pub(crate) fn insert(world: &mut World, h: Household) -> HouseholdId {
    let home = h.home;
    let id = world.households.insert(h);
    people::place(world, home).households.push(id);
    world.people.known_households = world.households.len();
    id
}

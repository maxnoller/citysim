//! Households from old saves (format versions 3 and 4): citizens, money and cars generated for them on load.

use super::*;

/// Households added or removed behind the population model's back (old
/// saves, worlds put together by writing public fields): give households
/// without citizens plausible members, money and places; drop citizens
/// whose household is gone.
pub(crate) fn adopt(world: &mut World) {
    let orphans: Vec<CitizenId> = world
        .citizens
        .iter()
        .filter(|(_, c)| !world.households.contains_key(c.household))
        .map(|(id, _)| id)
        .collect();
    for id in orphans {
        if let Some(c) = world.citizens.remove(id) {
            crate::services::education::gone(world, id);
            let n = &mut world.people.activity_counts[c.activity.index()];
            *n = n.saturating_sub(1);
            if c.in_workforce() {
                world.people.workforce = world.people.workforce.saturating_sub(1);
            }
        }
    }
    let legacy: Vec<HouseholdId> = world
        .households
        .iter()
        .filter(|(_, h)| h.citizens.is_empty())
        .map(|(id, _)| id)
        .collect();
    for hid in legacy {
        populate(world, hid);
    }
    world.people.known_households = world.households.len();
}

/// Generate the members of a legacy household (format-3 and format-4 saves:
/// a home, maybe one job, a member count, maybe a car on the road).
pub(super) fn populate(world: &mut World, hid: HouseholdId) {
    let h = &world.households[hid];
    let home = h.home;
    if !world.buildings.contains_key(home) {
        world.households.remove(hid);
        return;
    }
    let n = (h.members.max(1) as u32).min(8);
    let (seed, job, state, vehicle) = (h.seed, h.job, h.state, h.vehicle);
    let job = job.filter(|j| world.buildings.get(*j).is_some_and(|b| b.has_jobs()));
    // Ages: seniors only if nobody works.
    let r = habit(seed, 0x1E6A);
    let head = HouseholdRole::Head;
    let mut ages: Vec<(u32, HouseholdRole)> = Vec::new();
    let rr = |k: u64, lo: u32, hi: u32| lo + (habit(seed, k) * (hi - lo + 1) as f32) as u32;
    match n {
        1 if job.is_none() && r < balance::LEGACY_SENIOR_SHARE => ages.push((rr(1, 65, 82), head)),
        1 => ages.push((rr(1, 20, 55), head)),
        2 if job.is_none() && r < balance::LEGACY_SENIOR_SHARE => {
            ages.push((rr(1, 65, 82), head));
            ages.push((rr(2, 65, 82), head));
        }
        2 => {
            ages.push((rr(1, 22, 55), head));
            ages.push((rr(2, 22, 55), head));
        }
        _ => {
            let a = rr(1, 28, 48);
            ages.push((a, head));
            ages.push(((a as i32 + rr(2, 0, 6) as i32 - 3) as u32, head));
            for k in 0..n - 2 {
                ages.push((rr(10 + k as u64, 0, (a - 19).min(17)), HouseholdRole::Dependant));
            }
        }
    }
    // The legacy counts move to the citizens.
    if let Some(h) = world.buildings[home].slot_mut(Use::Homes) {
        h.occupied = h.occupied.saturating_sub(n);
    }
    let job = job.map(|j| (j, world.buildings[j].uses.work().next().map_or(Use::Shops, |s| s.kind)));
    if let Some((j, work)) = job
        && let Some(s) = world.buildings[j].slot_mut(work)
    {
        s.occupied = s.occupied.saturating_sub(1);
    }
    let rent = crate::life::rent_for(world, home, n);
    let money = (expected_daily_costs(n, rent) as f32 * balance::LEGACY_SAVINGS_DAYS).round() as i64;
    {
        let h = &mut world.households[hid];
        h.money = money;
        h.ledger = Ledger {
            opening: money,
            ..Ledger::default()
        };
        h.rent = rent;
        h.goods = n as f32 * balance::ARRIVAL_GOODS_DAYS;
        h.arrived_day = world.time.day;
        h.vehicle = None;
        h.job = None;
    }
    if !world
        .people
        .places
        .get(home)
        .is_some_and(|p| p.households.contains(&hid))
    {
        people::place(world, home).households.push(hid);
    }
    let mut ids = Vec::new();
    for (k, &(years, role)) in ages.iter().enumerate() {
        let days =
            years * balance::DAYS_PER_YEAR + (habit(seed, 100 + k as u64) * balance::DAYS_PER_YEAR as f32) as u32;
        let c = new_citizen(world, hid, days, role);
        ids.push(add_member(world, c));
    }
    let adults = ids.iter().filter(|&&id| world.citizens[id].drives()).count();
    // (Every household of the old saves drove: at least one car.)
    world.households[hid].cars = cars_for(world, seed, adults, home).max(u8::from(adults > 0));
    // The old job goes to the first adult.
    let worker = ids
        .iter()
        .copied()
        .find(|&id| world.citizens[id].stage == LifeStage::Adult);
    if let (Some((j, work)), Some(w)) = (job, worker) {
        let shift = crate::life::shift_for(world, j, work, false);
        people::hire(world, w, j, work, shift);
    }
    crate::life::settle_household(world, hid);
    // Where they are: the worker as the old household state says.
    let now = world.time.tick;
    let who = worker.unwrap_or(ids[0]);
    let trip = vehicle.filter(|v| world.vehicles.contains_key(*v)).and_then(|v| {
        let t = world.traffic.trips.get(v)?;
        Some((v, t.purpose))
    });
    match (state, trip) {
        (_, Some((v, purpose))) if world.citizens[who].drives() => {
            let (from, to) = match purpose {
                TripPurpose::ToWork => (Some(home), job.map_or(home, |j| j.0)),
                TripPurpose::MoveIn => (None, home),
                _ => (job.map(|j| j.0), home),
            };
            if let Some(t) = world.traffic.trips.get_mut(v) {
                t.citizen = Some(who);
                t.owner = Some(who);
            }
            world.citizens[who].has_car = true;
            let j = crate::citizens::Journey {
                purpose,
                from,
                to,
                mode: TravelMode::Driving,
                driver: None,
                vehicle: Some(v),
                departed_tick: now,
                arrive_tick: None,
                due_tick: now + crate::day::due_after(world, Some(home), Some(home)),
            };
            people::set_place(world, who, Activity::Travelling, Location::Travelling(j), now + 200);
            if purpose == TripPurpose::MoveIn {
                for &m in &ids {
                    if m != who {
                        let pj = crate::citizens::Journey {
                            mode: TravelMode::Passenger,
                            driver: Some(who),
                            ..j
                        };
                        people::set_place(world, m, Activity::Travelling, Location::Travelling(pj), now + 200);
                    }
                }
            }
        }
        (HouseholdState::AtWork, _) if world.citizens[who].job.is_some() => {
            let wp = world.citizens[who].job.expect("checked").workplace;
            let end = now + (balance::TICKS_PER_HOUR * 4) as u64;
            world.citizens[who].worked_day = world.time.day;
            people::set_place(world, who, Activity::Working, Location::In(wp), end);
        }
        _ => {}
    }
    // A departure queued for the household is the worker's (or drops).
    for d in world.traffic.pending.iter_mut().filter(|d| d.household == Some(hid)) {
        d.household = None;
    }
    if let Some(t) = trip.map(|t| t.0)
        && world.citizens[who].location.journey().is_none()
        && let Some(v) = world.vehicles.get_mut(t)
    {
        v.household = None;
    }
    people::refresh_household(world, hid);
}

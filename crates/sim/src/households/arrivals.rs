//! Households arriving: which kinds, their ages, money and cars, where they move in.

use super::*;

/// Household types arriving, with relative weights for the current city
/// (`balance::ARRIVAL_WEIGHTS`, shifted by free jobs and rents).
pub(super) fn arrival_weights(world: &World) -> [f32; 4] {
    let mut w = balance::ARRIVAL_WEIGHTS;
    let s = &world.stats;
    let jobs_free = s.vacant_jobs as f32 / (s.workforce as f32 + balance::DEMAND_SMALL_CITY);
    // Free jobs draw working households; no jobs leaves mostly retirees.
    let work = (0.6 + jobs_free * balance::ARRIVAL_JOBS_PULL).clamp(0.6, 1.4);
    w[HouseholdKind::Single.index()] *= work;
    w[HouseholdKind::Couple.index()] *= work;
    w[HouseholdKind::Family.index()] *= work;
    // High rent burden puts families off.
    let burden = world.people.stats.avg_rent_burden;
    if burden > balance::RENT_BURDEN_OK {
        w[HouseholdKind::Family.index()] *= (1.0 - (burden - balance::RENT_BURDEN_OK) * 2.0).max(0.3);
    }
    w
}

pub(super) fn pick(world: &mut World, w: &[f32]) -> usize {
    let total: f32 = w.iter().sum();
    let mut r = world.rng.next_f32() * total;
    for (i, &x) in w.iter().enumerate() {
        if r < x {
            return i;
        }
        r -= x;
    }
    w.len() - 1
}

/// Ages in years of the members of a new household of `kind` (heads
/// first, then children), fitting in `room` places.
pub(super) fn arrival_ages(world: &mut World, kind: HouseholdKind, room: u32) -> Vec<(u32, HouseholdRole)> {
    // Ages skewed to the young end of each range (the lower of two draws):
    // people who move to a new town are mostly at the start of their
    // working lives or have young families.
    let young = |world: &mut World, lo: u32, hi: u32| {
        let u = world.rng.next_f32().min(world.rng.next_f32());
        lo + (u * (hi - lo + 1) as f32) as u32
    };
    let near = |world: &mut World, a: u32, lo: u32, hi: u32| {
        (a as i32 + world.rng.below(7) as i32 - 3).clamp(lo as i32, hi as i32) as u32
    };
    let head = HouseholdRole::Head;
    let [s0, s1] = balance::ARRIVAL_SINGLE_YEARS;
    let [c0, c1] = balance::ARRIVAL_COUPLE_YEARS;
    let [f0, f1] = balance::ARRIVAL_PARENT_YEARS;
    let [o0, o1] = balance::ARRIVAL_SENIOR_YEARS;
    let mut v = match kind {
        HouseholdKind::Single => vec![(young(world, s0, s1), head)],
        HouseholdKind::Couple => {
            let a = young(world, c0, c1);
            let b = near(world, a, s0, c1 + 3);
            vec![(a, head), (b, head)]
        }
        HouseholdKind::Family => {
            let a = young(world, f0, f1);
            let mut v = vec![(a, head)];
            if world.rng.next_f32() >= balance::SINGLE_PARENT_SHARE {
                let b = near(world, a, s0, f1 + 3);
                v.push((b, head));
            }
            let kids = 1 + pick(world, &balance::FAMILY_CHILDREN_WEIGHTS) as u32;
            let oldest = (a - 19).min(17);
            for _ in 0..kids {
                let k = young(world, 0, oldest);
                v.push((k, HouseholdRole::Dependant));
            }
            v
        }
        HouseholdKind::Seniors => {
            let a = young(world, o0, o1);
            let mut v = vec![(a, head)];
            if world.rng.next_f32() < balance::SENIOR_COUPLE_SHARE {
                v.push((near(world, a, o0 - 3, o1 + 3), head));
            }
            v
        }
    };
    v.truncate(room.max(1) as usize);
    v
}

/// Places newcomers leave free in a home (for births and moves within the
/// city): one in buildings of `balance::RESERVE_FROM_CAPACITY` places or
/// more.
pub(crate) fn reserve(b: &crate::Building) -> u32 {
    u32::from(b.home_capacity() >= balance::RESERVE_FROM_CAPACITY)
}

/// Daily costs a household of `n` expects (rent at level 1, goods), for
/// arrival savings and austerity.
pub(crate) fn expected_daily_costs(n: u32, rent: i64) -> i64 {
    rent + (n as f32 * balance::GOODS_PER_PERSON_PER_DAY * balance::GOODS_PRICE).round() as i64
}

/// Newcomers: every tick, pending arrivals accumulate with the free housing
/// while the city is attractive; each arrival is one household of a type
/// drawn from `arrival_weights`, moving into a random free home it fits.
pub(crate) fn arrivals(world: &mut World) {
    let free = world.stats.residential_capacity.saturating_sub(world.stats.population) as f32;
    let happy = world.people.stats.avg_happiness;
    let mood = if world.stats.population > 0 {
        (1.0 + (happy - balance::HAPPINESS_NEUTRAL) * balance::ARRIVAL_HAPPINESS_WEIGHT).clamp(0.3, 1.5)
    } else {
        1.0
    };
    // Newcomers arrive by day (the same number per day, few at night).
    let h = world.time.hour();
    let by_day = if (balance::MOVE_IN_DAY_H[0]..balance::MOVE_IN_DAY_H[1]).contains(&h) {
        1.0 + (1.0 - balance::MOVE_IN_NIGHT_SHARE) * (24.0 - balance::MOVE_IN_DAY_H[1] + balance::MOVE_IN_DAY_H[0])
            / (balance::MOVE_IN_DAY_H[1] - balance::MOVE_IN_DAY_H[0])
    } else {
        balance::MOVE_IN_NIGHT_SHARE
    };
    let rate = if world.growth.attractiveness > balance::MOVE_IN_MIN_DEMAND && free >= 1.0 {
        (free / balance::ARRIVAL_AVG_SIZE * balance::MOVE_IN_FILL_PER_HOUR * mood * by_day)
            .min(balance::MOVE_IN_MAX_PER_HOUR)
    } else {
        0.0
    };
    let g = &mut world.growth;
    g.move_in_acc = (g.move_in_acc + rate / balance::TICKS_PER_HOUR as f32).min(4.0);
    if rate == 0.0 {
        g.move_in_acc = 0.0;
    }
    if g.move_in_acc < 1.0 {
        return;
    }
    while world.growth.move_in_acc >= 1.0 {
        world.growth.move_in_acc -= 1.0;
        let w = arrival_weights(world);
        let kind = HouseholdKind::ALL[pick(world, &w)];
        let ages = arrival_ages(world, kind, u32::MAX);
        // A home it fits in (the one with the least missing room of a few,
        // the better land breaking ties: `land::desirability`).
        let n = ages.len() as u32;
        let room = |b: &crate::Building| b.home_capacity().saturating_sub(b.residents() + reserve(b));
        let home = crate::day::pick_home(world, 1, None, 0.0, |w, _, b| {
            let r = room(b);
            let worse = 1.0 - crate::land::desirability_at(w, b.zone, crate::land::spot_of(b));
            // A house is for a household that fills it: a small one would rather
            // a flat.
            let spare = if b.one_household() {
                r.saturating_sub(n) as f32
            } else {
                0.0
            };
            (r > 0).then(|| {
                n.saturating_sub(r) as f32
                    + balance::NEWCOMER_VALUE_WEIGHT * worse
                    + balance::NEWCOMER_SPARE_ROOM_WEIGHT * spare
            })
        });
        let Some(home) = home else {
            world.growth.move_in_acc = 0.0;
            break;
        };
        // A household moves only into a home with room for all of it: one
        // that finds only a smaller one stays away (the next arrival is
        // drawn afresh). Cutting it down to the room would turn the
        // families meant for small homes into single workers.
        if room(&world.buildings[home]) < n {
            continue;
        }
        arrive(world, home, &ages);
    }
}

/// A household with members of these ages (years) arrives at the highway
/// and drives to `home`.
pub(crate) fn arrive(world: &mut World, home: BuildingId, ages: &[(u32, HouseholdRole)]) -> HouseholdId {
    let n = ages.len() as u32;
    let rent = crate::life::rent_for(world, home, n);
    let costs = expected_daily_costs(n, rent);
    let savings = (costs as f32 * (balance::ARRIVAL_SAVINGS_DAYS + world.rng.next_f32())).round() as i64;
    let seed = world.rng.next_u64() as u32;
    let day = world.time.day;
    let mut h = Household::empty(home, seed, savings, day);
    h.rent = rent;
    h.goods = n as f32 * balance::ARRIVAL_GOODS_DAYS;
    let hid = insert(world, h);
    let now = world.time.tick;
    let mut ids = Vec::new();
    for &(years, role) in ages {
        let days = years * balance::DAYS_PER_YEAR + world.rng.below(balance::DAYS_PER_YEAR);
        let mut c = new_citizen(world, hid, days, role);
        c.log(day, LifeEvent::MovedIn);
        ids.push(add_member(world, c));
    }
    crate::life::settle_household(world, hid);
    let adults = ids.iter().filter(|&&id| world.citizens[id].drives()).count();
    world.households[hid].cars = cars_for(world, seed, adults, home);
    let e = &mut world.people.events_today;
    e.households_arrived += 1;
    e.citizens_arrived += n;
    // Everyone drives in together; the first driver drives.
    let driver = ids
        .iter()
        .copied()
        .find(|&id| world.citizens[id].drives())
        .unwrap_or(ids[0]);
    crate::day::move_in(world, hid, driver, &ids, now);
    hid
}

/// Cars of a household with `adults` drivers living in `home`: fewer where
/// shops and work are a walk away (the town centre, flats in town), more in
/// houses at the edge (`balance::CAR_SHARES`).
pub(crate) fn cars_for(world: &World, seed: u32, adults: usize, home: BuildingId) -> u8 {
    let [none, two] = balance::CAR_SHARES[car_district(world, home)];
    match adults {
        0 => 0,
        _ if habit(seed, 0xCA26) < none => 0,
        1 => 1,
        _ if habit(seed, 0xCA25) < two => 2,
        _ => 1,
    }
}

/// Which row of `balance::CAR_SHARES` a home is in: 0 the town centre, 1
/// flats (rows and corners of a perimeter block), 2 terraces, 3 houses.
pub fn car_district(world: &World, home: BuildingId) -> usize {
    let Some(b) = world.buildings.get(home) else { return 2 };
    match (b.zone, b.form) {
        (crate::Zone::Mixed, _) => 0,
        (_, crate::Form::Row | crate::Form::Corner) => 1,
        (_, crate::Form::Terrace) => 2,
        _ => 3,
    }
}

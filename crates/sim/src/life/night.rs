//! The night's life events: ageing, births, couples, moving out, deaths, households dissolving or settling, the
//! household's day reviewed.

use super::*;

/// Life events, money rules, happiness and leaving, once a day: the
/// counters roll over at midnight, then every household is reviewed, in
/// `balance::NIGHT_CHUNKS` slices over the first ticks of the day (a single
/// pass over a big city would stall one step).
pub(crate) fn night(world: &mut World) {
    let tod = world.time.tick_of_day;
    if tod == 0 {
        let p = &mut world.people;
        p.events_yesterday = p.events_today;
        p.events_today = Default::default();
        p.trips_yesterday = p.trips_today;
        p.modes_yesterday = p.modes_today;
        p.modes_today = Default::default();
        p.trips_today = Default::default();
        p.trips_by_hour_yesterday = p.trips_by_hour;
        p.trips_by_hour = Default::default();
        p.trip_times_yesterday = p.trip_times_today;
        p.trip_times_today = Default::default();
        p.commute_moves_yesterday = p.commute_moves_today;
        p.commute_moves_today = Default::default();
        for pl in p.places.values_mut() {
            pl.sold_yesterday = pl.sold_today;
            pl.sold_today = 0.0;
        }
        let s = &world.people.stats;
        let day = crate::people::PeopleDay {
            day: world.time.day.saturating_sub(1),
            population: world.citizens.len() as u32,
            by_stage: s.by_stage,
            by_kind: s.by_kind,
            avg_happiness: s.avg_happiness,
            avg_money: s.avg_money,
            events: world.people.events_yesterday,
            trips: world.people.trips_yesterday,
        };
        world.people.history.push(day);
    }
    // The review, payday included, runs in the ticks after midnight
    // (midnight itself books the budget and checks abandonment).
    let chunks = balance::NIGHT_CHUNKS;
    if tod == 1 {
        // Tonight's households (gathered after midnight's step, which only
        // books the day).
        world.people.night = world.households.keys().collect();
    }
    if tod == 0 || tod > chunks || world.people.night.is_empty() {
        return;
    }
    let tod = tod - 1;
    world.cache.ensure_access(&world.buildings, world.versions.buildings);
    let todo: Vec<HouseholdId> = world
        .people
        .night
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as u32 % chunks == tod)
        .map(|(_, &h)| h)
        .collect();
    for hid in todo {
        review(world, hid);
    }
    if tod + 1 == chunks {
        world.people.night.clear();
        // Fresh job-seeker queue (drops duplicates and stale ids).
        let seekers: Vec<CitizenId> = world
            .citizens
            .iter()
            .filter(|(_, c)| c.job_seeker())
            .map(|(id, _)| id)
            .collect();
        world.people.seekers = seekers.into();
    }
}

/// One household's day: ageing, money, happiness, leaving, life events.
pub(super) fn review(world: &mut World, hid: HouseholdId) {
    if !world.households.contains_key(hid) || world.households[hid].citizens.is_empty() {
        return;
    }
    // Payday first: yesterday's wages and pensions in, tax and rent out.
    payday_of(world, hid);
    age_household(world, hid);
    if !world.households.contains_key(hid) {
        return;
    }
    match household_day(world, hid) {
        Some(true) => households::leave(world, hid, balance::MOVE_OUT_DRIVES),
        Some(false) => {}
        None => events(world, hid),
    }
}

/// Ageing, stage changes and deaths in one household.
pub(crate) fn age_household(world: &mut World, hid: HouseholdId) {
    let day = world.time.day;
    let members = world.households[hid].citizens.clone();
    let mut died = Vec::new();
    for m in members {
        let Some(c) = world.citizens.get(m) else { continue };
        let old = c.stage;
        let age = c.age_days + 1;
        let new = LifeStage::of_years(age / balance::DAYS_PER_YEAR);
        people::update(world, m, |c| {
            c.age_days = age;
            c.stage = new;
        });
        if new != old {
            match new {
                LifeStage::Teen => world.citizens[m].log(day, LifeEvent::BecameTeen),
                LifeStage::Adult => {
                    world.citizens[m].log(day, LifeEvent::BecameAdult);
                    // Part-time teen job ends; looks for a real one.
                    if world.citizens[m].job.is_some_and(|j| j.part_time) {
                        people::fire(world, m, false);
                    }
                    people::seek(world, m);
                }
                LifeStage::Senior => {
                    let had_job = world.citizens[m].job.is_some();
                    people::fire(world, m, false);
                    people::update(world, m, |c| {
                        c.retired = true;
                        c.homemaker = false;
                    });
                    let _ = had_job;
                    world.people.events_today.retired += 1;
                    world.citizens[m].log(day, LifeEvent::Retired);
                }
                LifeStage::Child => {}
            }
        }
        // Old age.
        let years = age / balance::DAYS_PER_YEAR;
        if years >= balance::DEATH_FROM_YEARS {
            let p_year = if years >= balance::MAX_AGE_YEARS {
                1.0
            } else {
                balance::DEATH_RATE_AT_START
                    * libm::powf(balance::DEATH_RATE_GROWTH, (years - balance::DEATH_FROM_YEARS) as f32)
            };
            // Poor health (the air at home) shortens old age.
            let frail = 1.0 + balance::DEATH_HEALTH_FACTOR * (1.0 - world.citizens[m].happiness.health).clamp(0.0, 1.0);
            // An untreated patient (`services::civic`).
            let (untreated, least) = crate::services::frailty(world, m);
            let p_day = (p_year * frail * untreated / balance::DAYS_PER_YEAR as f32)
                .max(least)
                .min(1.0);
            let home = world.households[hid].home;
            if world.citizens[m].location == Location::In(home) && world.rng.next_f32() < p_day {
                died.push(m);
            }
        }
    }
    for m in died {
        crate::services::died(world, m);
        households::remove_member(world, m);
        world.people.events_today.deaths += 1;
        for o in world.households[hid].citizens.clone() {
            world.citizens[o].log(day, LifeEvent::Bereaved(m));
        }
    }
    // School places: a child of school age gets one, a pupil who aged out
    // leaves with what they finished (`services::education`).
    for m in world.households[hid].citizens.clone() {
        crate::services::education::review(world, m);
    }
    if world.households[hid].citizens.is_empty() {
        dissolve(world, hid);
    } else {
        settle_household(world, hid);
    }
}

/// Remove a household that has nobody left (its home is free again).
pub(super) fn dissolve(world: &mut World, hid: HouseholdId) {
    let Some(h) = world.households.remove(hid) else { return };
    world.people.known_households = world.households.len();
    if let Some(p) = world.people.places.get_mut(h.home) {
        p.households.retain(|&x| x != hid);
    }
    for v in world.vehicles.values_mut() {
        if v.household == Some(hid) {
            v.household = None;
        }
    }
}

/// Stay-at-home parents while there are young children; recompute the
/// summary fields.
pub(crate) fn settle_household(world: &mut World, hid: HouseholdId) {
    let h = &world.households[hid];
    let seed = h.seed;
    let mut heads: Vec<CitizenId> = Vec::new();
    let mut young_kids = false;
    for &m in &h.citizens {
        let c = &world.citizens[m];
        if c.role == HouseholdRole::Head && c.stage == LifeStage::Adult {
            heads.push(m);
        }
        young_kids |= c.stage == LifeStage::Child;
    }
    let share = if young_kids {
        balance::HOMEMAKER_SHARE
    } else {
        balance::STAY_AT_HOME_SHARE
    };
    let stay = heads.len() >= 2 && habit(seed, 0x40AE) < share;
    for (k, &m) in heads.iter().enumerate() {
        let want = stay && k == 1;
        if world.citizens[m].homemaker != want {
            if want {
                people::fire(world, m, false);
            }
            people::update(world, m, |c| c.homemaker = want);
            if !want {
                people::seek(world, m);
            }
        }
    }
    people::refresh_household(world, hid);
}

/// Money, happiness and the reasons to leave. `Some(true)`: leaves the
/// city; `Some(false)`: moved home (no other events today); `None`: stays.
pub(super) fn household_day(world: &mut World, hid: HouseholdId) -> Option<bool> {
    let day = world.time.day;
    // Goods used up.
    let use_ = goods_per_day(world, hid);
    let h = &mut world.households[hid];
    h.goods = (h.goods - use_).max(0.0);
    let ran_out = h.goods <= 0.0;
    // Employment streaks.
    let mut workforce = 0;
    let mut employed = 0;
    for m in world.households[hid].citizens.clone() {
        let c = &mut world.citizens[m];
        if c.in_workforce() {
            workforce += 1;
            if c.job.is_some() {
                employed += 1;
                c.unemployed_days = 0;
            } else {
                c.unemployed_days = c.unemployed_days.saturating_add(1);
            }
        }
    }
    let n = world.households[hid].citizens.len() as u32;
    let rent = rent_for(world, world.households[hid].home, n);
    let costs = households::expected_daily_costs(n, rent);
    let income = daily_income(world, hid);
    let h = &mut world.households[hid];
    h.rent = rent;
    h.unemployed_days = if workforce > 0 && employed == 0 {
        h.unemployed_days.saturating_add(1)
    } else {
        0
    };
    // Money: cut spending, then a cheaper home, then leave.
    h.austerity = h.money < costs * balance::AUSTERITY_BELOW_DAYS as i64;
    // Broke: in the red, or cannot cover tomorrow with nothing coming in.
    if h.money < 0 || (h.money < costs && income <= 0) {
        h.broke_days = h.broke_days.saturating_add(1);
    } else {
        h.broke_days = 0;
    }
    let broke_days = h.broke_days;
    happiness(world, hid, income, costs, ran_out);
    let h = &mut world.households[hid];
    if h.happiness < balance::UNHAPPY_LEAVE_BELOW {
        h.unhappy_days = h.unhappy_days.saturating_add(1);
    } else {
        h.unhappy_days = 0;
    }
    let unhappy = h.unhappy_days >= balance::UNHAPPY_LEAVE_DAYS;
    let hopeless = h.hopeless_commutes >= balance::HOPELESS_COMMUTES_TO_LEAVE;
    if broke_days >= 1 {
        if broke_days == 1
            && let Some(home) = cheaper_home(world, hid, n, rent)
            && all_home(world, hid)
        {
            households::relocate(world, hid, home);
            world.households[hid].rent = rent_for(world, home, n);
            for m in world.households[hid].citizens.clone() {
                world.citizens[m].log(day, LifeEvent::MovedHome);
            }
            world.people.events_today.moved_home += 1;
            return Some(false);
        }
        if broke_days >= balance::BROKE_LEAVE_DAYS {
            return Some(true);
        }
    }
    if unhappy || hopeless {
        return Some(true);
    }
    // Fed up with the traffic: move nearer work, or leave.
    if let Some(work) = fed_up_with_commute(world, hid)
        && world.rng.next_f32() < balance::COMMUTE_FED_UP_CHANCE
    {
        if all_home(world, hid)
            && let Some(home) = nearer_home(world, hid, n, work)
        {
            world.people.commute_moves_today.moved_nearer += 1;
            households::relocate(world, hid, home);
            world.households[hid].rent = rent_for(world, home, n);
            for m in world.households[hid].citizens.clone() {
                world.citizens[m].log(day, LifeEvent::MovedHome);
            }
            world.people.events_today.moved_home += 1;
            return Some(false);
        }
        world.people.commute_moves_today.left += 1;
        return Some(true);
    }
    None
}

pub(super) fn all_home(world: &World, hid: HouseholdId) -> bool {
    let h = &world.households[hid];
    h.citizens.iter().all(|&m| {
        world
            .citizens
            .get(m)
            .is_some_and(|c| c.location == Location::In(h.home))
    })
}

/// Births, moving out, couples.
pub(crate) fn events(world: &mut World, hid: HouseholdId) {
    let day = world.time.day;
    let h = &world.households[hid];
    let home = h.home;
    let everyone_home = all_home(world, hid);
    let members: Vec<CitizenId> = h.citizens.clone();
    let heads: Vec<CitizenId> = members
        .iter()
        .copied()
        .filter(|&m| world.citizens[m].role == HouseholdRole::Head)
        .collect();
    let children = members.len() - heads.len();
    let room = world.buildings.get(home).is_some_and(|b| b.room_for(1));
    // A child is born.
    let parents_age = heads.iter().any(|&m| {
        let y = world.citizens[m].age_years();
        world.citizens[m].stage == LifeStage::Adult
            && (balance::BIRTH_MIN_YEARS..=balance::BIRTH_MAX_YEARS).contains(&y)
    });
    let wants_child = heads.len() >= 2
        && parents_age
        && children < balance::MAX_CHILDREN as usize
        && world.households[hid].money >= 0
        && world.economy.fiscal.service_level >= balance::BIRTH_MIN_SERVICE_LEVEL
        && world.rng.next_f32() < balance::BIRTH_CHANCE_PER_DAY;
    if wants_child && !room && everyone_home {
        // No room for a baby: move to a home with room for one more (rent
        // not much higher), if there is one.
        let n = members.len() as u32;
        let rent = world.households[hid].rent;
        if let Some(bigger) = roomier_home(world, hid, n + 1, rent) {
            households::relocate(world, hid, bigger);
            world.households[hid].rent = rent_for(world, bigger, n);
            for &m in &members {
                world.citizens[m].log(day, LifeEvent::MovedHome);
            }
            world.people.events_today.moved_home += 1;
        }
        return;
    }
    if wants_child && room {
        let mut c = households::new_citizen(world, hid, 0, HouseholdRole::Dependant);
        c.log(day, LifeEvent::Born);
        c.activity = Activity::Sleeping;
        let kid = households::add_member(world, c);
        for &p in &heads {
            world.citizens[p].log(day, LifeEvent::ChildBorn(kid));
        }
        world.people.events_today.births += 1;
        settle_household(world, hid);
        return;
    }
    if !everyone_home {
        return;
    }
    // A grown-up child moves out (only when a home is free; one left alone
    // at home, their parents gone, already has a home of their own: moving
    // would leave a household of nobody behind).
    for &m in &members {
        let c = &world.citizens[m];
        if members.len() < 2
            || c.role != HouseholdRole::Dependant
            || c.stage != LifeStage::Adult
            || c.age_years() < balance::MOVE_OUT_MIN_YEARS
            || world.rng.next_f32() >= balance::MOVE_OUT_CHANCE_PER_DAY
        {
            continue;
        }
        let near = c
            .workplace()
            .and_then(|w| world.buildings.get(w))
            .map_or_else(|| home_pos(world, home), |b| rect_center(b.footprint));
        let Some(new_home) = free_home(world, near, home) else {
            continue;
        };
        let seed = world.rng.next_u64() as u32;
        let mut nh = households::Household::empty(new_home, seed, 0, day);
        nh.cars = households::cars_for(world, seed, 1, new_home);
        nh.goods = balance::ARRIVAL_GOODS_DAYS;
        let nid = households::insert(world, nh);
        transfer(world, m, nid);
        let share = (world.households[hid].money as f32 * balance::MOVE_OUT_MONEY_SHARE).max(0.0) as i64;
        move_money(world, hid, nid, share);
        world.households[nid].rent = rent_for(world, new_home, 1);
        world.citizens[m].log(day, LifeEvent::MovedOut);
        world.people.events_today.moved_out += 1;
        settle_household(world, hid);
        settle_household(world, nid);
        return;
    }
    // Two singles move in together.
    if world.households[hid].kind == HouseholdKind::Single
        && heads.len() == 1
        && members.len() == 1
        && world.rng.next_f32() < balance::COUPLE_CHANCE_PER_DAY
    {
        let me = heads[0];
        let my_age = world.citizens[me].age_years();
        if !(balance::COUPLE_MIN_YEARS..=balance::COUPLE_MAX_YEARS).contains(&my_age) {
            return;
        }
        let n = world.households.slot_count();
        for _ in 0..balance::COUPLE_SAMPLES {
            let Some(other) = world.households.key_at(world.rng.below(n as u32) as usize) else {
                continue;
            };
            if other == hid {
                continue;
            }
            let o = &world.households[other];
            if o.kind != HouseholdKind::Single || o.citizens.len() != 1 || !all_home(world, other) {
                continue;
            }
            let them = o.citizens[0];
            let age = world.citizens[them].age_years();
            if age.abs_diff(my_age) > balance::COUPLE_MAX_AGE_GAP_YEARS
                || world.citizens[them].stage != LifeStage::Adult
            {
                continue;
            }
            // They move in here if there is room, else this one moves there.
            let other_home = o.home;
            let (stay, go) = if room {
                (hid, other)
            } else if world.buildings.get(other_home).is_some_and(|b| b.room_for(1)) {
                (other, hid)
            } else {
                continue;
            };
            let mover = world.households[go].citizens[0];
            let money = world.households[go].money;
            move_money(world, go, stay, money);
            transfer(world, mover, stay);
            let cars = world.households[go].cars;
            let goods = world.households[go].goods;
            let s = &mut world.households[stay];
            s.cars = (s.cars + cars).min(2);
            s.goods += goods;
            let ledger_left = world.households[go].ledger;
            debug_assert_eq!(ledger_left.net(), world.households[go].money);
            dissolve(world, go);
            let (a, b) = (me, them);
            world.citizens[a].log(day, LifeEvent::Partner(b));
            world.citizens[b].log(day, LifeEvent::Partner(a));
            world.people.events_today.couples += 1;
            settle_household(world, stay);
            return;
        }
    }
}

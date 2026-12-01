//! What a citizen does next: at home, at work or out; shopping, leisure and lunch, and where to go for them.

use super::*;

/// Decisions away from home: the activity there is over.
pub(super) fn away(world: &mut World, id: CitizenId, b: BuildingId) {
    let c = &world.citizens[id];
    if c.stage == LifeStage::Child && !crate::services::education::at_school(world, id, b) {
        // Children never travel alone (but home from school): wait for the household (or go home
        // off screen if nobody who brought them is here any more).
        let hid = c.household;
        let carer = world.households[hid].citizens.iter().any(|&m| {
            m != id
                && world
                    .citizens
                    .get(m)
                    .is_some_and(|m| m.drives() && m.location == Location::In(b))
        });
        if carer {
            people::set_until(world, id, world.time.tick + HOUR / 2);
            return;
        }
    }
    let (activity, hid) = (c.activity, c.household);
    let now = world.time.tick as i64;
    let left = |end: i64| end - now > hours(balance::LUNCH_MIN_LEFT_H) as i64;
    match (activity, on_shift(world, id)) {
        // Lunch time at work (the shift goes on): out for lunch, or back
        // to work if there is nowhere to go.
        (Activity::Working, Some(end)) if left(end) => {
            if !go_lunch(world, id) {
                people::set_until(world, id, at(end));
            }
            return;
        }
        // Lunch is over: back to work.
        (Activity::Leisure, Some(end)) if end > now + HOUR as i64 / 4 => {
            if let Some(wp) = world.citizens[id].workplace() {
                go(world, id, wp, TripPurpose::Leisure, &[]);
                return;
            }
        }
        _ => {}
    }
    // Leaving work: maybe shopping on the way.
    if activity == Activity::Working && wants_to_shop(world, id, true) && go_shopping(world, id) {
        return;
    }
    let purpose = match activity {
        Activity::Shopping => TripPurpose::Shopping,
        Activity::Leisure => TripPurpose::Leisure,
        _ => TripPurpose::ToHome,
    };
    let home = world.households[hid].home;
    // Children here come home with this driver.
    let kids = companions_at(world, id, b, false);
    go(world, id, home, purpose, &kids);
}

/// Household members (children, and teens when `with_teens`) in building
/// `b` right now who can ride with `id`.
pub(super) fn companions_at(world: &World, id: CitizenId, b: BuildingId, with_teens: bool) -> Vec<CitizenId> {
    let c = &world.citizens[id];
    if !c.drives() {
        return Vec::new();
    }
    world.households[c.household]
        .citizens
        .iter()
        .copied()
        .filter(|&m| {
            m != id
                && world.citizens.get(m).is_some_and(|m| {
                    m.location == Location::In(b)
                        && m.activity != Activity::Sleeping
                        && (m.stage == LifeStage::Child || (with_teens && m.stage == LifeStage::Teen))
                })
        })
        .take(4)
        .collect()
}

/// Goes shopping now? Goods are low, nobody else is out shopping, the
/// shops are open, and it is past this citizen's usual shopping time (or
/// they are out anyway, `on_the_way`).
pub(super) fn wants_to_shop(world: &World, id: CitizenId, on_the_way: bool) -> bool {
    let c = &world.citizens[id];
    let h = &world.households[c.household];
    let n = h.citizens.len() as f32;
    let tod = world.time.hour();
    let usual = balance::SHOP_OPEN_H + habit(c.seed, 0x5409) * (balance::SHOP_CLOSE_H - 1.0 - balance::SHOP_OPEN_H);
    c.drives()
        && h.shopper.is_none()
        && h.goods < n * balance::SHOP_BELOW_DAYS
        && (balance::SHOP_OPEN_H..balance::SHOP_CLOSE_H).contains(&tod)
        && (on_the_way || tod >= usual)
}

/// Out for lunch today, and is it the time? A share of days
/// (`MIDDAY_OUT_SHARE`, per person and day), at a personal hour in
/// `MIDDAY_OUT_H` (a window of `HOME_RECHECK_H`: one look at home falls in
/// it). Not in austerity.
pub(super) fn goes_out_for_lunch(world: &World, id: CitizenId, tod: f32) -> bool {
    let c = &world.citizens[id];
    let [lo, hi] = balance::MIDDAY_OUT_H;
    let start = lo + habit(c.seed, 0x1C4) * (hi - lo - balance::HOME_RECHECK_H);
    (start..start + balance::HOME_RECHECK_H).contains(&tod)
        && daily(c.seed, world.time.day, 0x1C4B) < balance::MIDDAY_OUT_SHARE * lunch_room(world)
        && !world.households[c.household].austerity
}

/// Out of work for lunch: to the nearest of a few open venues, by the car
/// they came in or on foot, the way the mode choice says. False if there
/// is none near enough.
pub(super) fn go_lunch(world: &mut World, id: CitizenId) -> bool {
    let c = &world.citizens[id];
    let Some(from) = c.location.building() else {
        return false;
    };
    let car = c.has_car && c.drives();
    let Some(venue) = pick_lunch(world, from, !car) else {
        return false;
    };
    let ask = Ask {
        id,
        from: Some(from),
        to: venue,
        purpose: TripPurpose::Leisure,
        passengers: &[],
    };
    let choice = mode(world, &ask);
    let longest = if choice.mode == TravelMode::Walking {
        balance::LUNCH_WALK_MAX_TRIP_H
    } else {
        balance::LUNCH_MAX_TRIP_H
    };
    if secs_to_ticks(choice.free_s) as f32 / HOUR as f32 > longest {
        return false;
    }
    depart(world, &ask, choice);
    true
}

/// A visit to a venue starting at `tod` (hours) is a midday visit (lunch
/// out), not a night out.
pub(crate) fn midday_visit(tod: f32) -> bool {
    tod < balance::MIDDAY_VISIT_BEFORE_H
}

/// Decisions at home.
pub(super) fn at_home(world: &mut World, id: CitizenId) {
    let now = world.time.tick;
    let tod = world.time.hour();
    let c = &world.citizens[id];
    let home = world.households[c.household].home;
    if c.has_car {
        world.citizens[id].has_car = false;
        // The car stays where it stands, free for the household.
        crate::parking::let_go(world, id);
    }
    let next = next_shift(world, id);
    if let Some((d, leave, _)) = next
        && leave <= now as i64
    {
        if crate::services::is_sick(world, id) {
            // Ill: the shift is missed (`services::civic`).
            world.citizens[id].worked_day = d;
        } else {
            commute(world, id, d);
            return;
        }
    }
    // School (`services::education`): off at the pupil's time on school days.
    let school = crate::services::education::leave_tick(world, id);
    if let Some(leave) = school
        && leave <= now as i64
        && let Some(b) = crate::services::education::school_of(world, id)
    {
        go(world, id, b, TripPurpose::ToWork, &[]);
        return;
    }
    let next = next_shift(world, id);
    let free_until = next.map_or(i64::MAX, |n| n.1).min(school.unwrap_or(i64::MAX));
    let free_h = (free_until - now as i64) as f32 / balance::TICKS_PER_HOUR as f32;
    let c = &world.citizens[id];
    let (wake, bed) = wake_bed(world, id);
    let night = tod >= bed || tod < wake;
    if !night && c.stage != LifeStage::Child {
        if free_h >= balance::SHOP_FREE_H && wants_to_shop(world, id, false) && go_shopping(world, id) {
            return;
        }
        if free_h >= balance::MIDDAY_FREE_H && goes_out_for_lunch(world, id, tod) && go_leisure(world, id) {
            return;
        }
        let c = &world.citizens[id];
        let h = &world.households[c.household];
        let usual = balance::LEISURE_OPEN_H
            + habit(c.seed, 0x1E15E) * (balance::LEISURE_CLOSE_H - 2.0 - balance::LEISURE_OPEN_H);
        // After a day's work only when the need is urgent: most go out on
        // their days off (in the daytime).
        let worked_today = c.worked_day == world.time.day;
        let urgent = c.leisure_need >= balance::LEISURE_URGENT_NEED;
        if c.leisure_need >= balance::LEISURE_GO_NEED
            && (tod >= usual || urgent)
            && (!worked_today || urgent)
            && free_h >= balance::LEISURE_FREE_H
            && !h.austerity
            && (balance::LEISURE_OPEN_H..balance::LEISURE_CLOSE_H).contains(&tod)
            && go_leisure(world, id)
        {
            return;
        }
    }
    // Stay in: sleep at night, else look again in a while.
    let today = world.time.day;
    let wake_tick = |d: u32| midnight(world, d) + hours(wake) as i64;
    let (activity, until) = if night {
        let w = if tod < wake {
            wake_tick(today)
        } else {
            wake_tick(today + 1)
        };
        (Activity::Sleeping, w.min(free_until))
    } else {
        let bed_t = midnight(world, today) + hours(bed) as i64;
        let recheck = now as i64 + (balance::HOME_RECHECK_H * balance::TICKS_PER_HOUR as f32) as i64;
        let mut u = recheck.min(free_until);
        if bed_t > now as i64 {
            u = u.min(bed_t);
        }
        (Activity::Home, u)
    };
    let until = at(until.max(now as i64 + 1));
    if world.citizens[id].activity == activity {
        people::set_until(world, id, until);
    } else {
        people::set_place(world, id, activity, Location::In(home), until);
    }
}

/// Set off to the shift of day `d`.
pub(super) fn commute(world: &mut World, id: CitizenId, d: u32) {
    let Some(job) = world.citizens[id].job else { return };
    if !world.buildings.contains_key(job.workplace) {
        return;
    }
    world.citizens[id].worked_day = d;
    world.economy.attendance.scheduled_ticks += job.shift.length as u64;
    let hid = world.citizens[id].household;
    world.households[hid].last_work_day = world.time.day;
    let driver_takes_last_car =
        world.citizens[id].drives() && world.households[hid].free_cars(world) == 1 && !world.citizens[id].has_car;
    // Car-sharing: a member leaving soon for a workplace near this one
    // rides along when this takes the last car.
    let mut riders = Vec::new();
    if driver_takes_last_car {
        let now = world.time.tick as i64;
        let wp = pos_of(world, Some(job.workplace));
        let window = (balance::CARSHARE_WINDOW_H * balance::TICKS_PER_HOUR as f32) as i64;
        for m in world.households[hid].citizens.clone() {
            if m == id {
                continue;
            }
            let Some(mc) = world.citizens.get(m) else { continue };
            let Some(mj) = mc.job else { continue };
            if mc.location != Location::In(world.households[hid].home) || mc.has_car {
                continue;
            }
            if let Some((md, leave, _)) = next_shift(world, m)
                && leave - now <= window
                && geom::dist(wp, pos_of(world, Some(mj.workplace))) <= balance::CARSHARE_RADIUS_M
            {
                world.citizens[m].worked_day = md;
                riders.push(m);
            }
        }
    }
    go(world, id, job.workplace, TripPurpose::ToWork, &riders);
}

pub(super) fn go_shopping(world: &mut World, id: CitizenId) -> bool {
    let c = &world.citizens[id];
    let Some(from) = c.location.building() else {
        return false;
    };
    let h = &world.households[c.household];
    let want = (h.citizens.len() as f32 * balance::BUY_UP_TO_DAYS - h.goods).max(1.0);
    let hid = c.household;
    let fp = pos_of(world, Some(from));
    let Some(shop) = pick_shop(world, fp, want) else {
        return false;
    };
    let ask = Ask {
        id,
        from: Some(from),
        to: shop,
        purpose: TripPurpose::Shopping,
        passengers: &[],
    };
    let choice = mode(world, &ask);
    // Only if they get there (in today's traffic) before the shop shuts.
    let arrive_h = world.time.hour() + secs_to_ticks(offmap_s(world, choice.mode, choice.free_s)) as f32 / HOUR as f32;
    if arrive_h > balance::SHOP_CLOSE_H - balance::SHOP_LAST_ENTRY_BEFORE_CLOSE_H {
        return false;
    }
    world.households[hid].shopper = Some(id);
    depart(world, &ask, choice);
    true
}

pub(crate) fn go_leisure(world: &mut World, id: CitizenId) -> bool {
    let c = &world.citizens[id];
    let Some(from) = c.location.building() else {
        return false;
    };
    let fp = pos_of(world, Some(from));
    let Some(venue) = pick_venue(world, fp) else {
        return false;
    };
    let kids = companions_at(world, id, from, true);
    let ask = Ask {
        id,
        from: Some(from),
        to: venue,
        purpose: TripPurpose::Leisure,
        passengers: &kids,
    };
    let choice = mode(world, &ask);
    // Only if getting there takes less than the night out itself (a long
    // trip without a car is not worth it) and there is time for it before
    // the venue closes, there and back in today's traffic.
    let trip_h = secs_to_ticks(choice.free_s) as f32 / HOUR as f32;
    let road_h = secs_to_ticks(offmap_s(world, choice.mode, choice.free_s)) as f32 / HOUR as f32;
    let longest = match choice.mode {
        TravelMode::Walking if midday_visit(world.time.hour()) => balance::LUNCH_WALK_MAX_TRIP_H,
        TravelMode::Walking => balance::WALK_TRIP_MAX_H,
        _ => balance::LEISURE_DURATION_H,
    };
    let hour = world.time.hour();
    if trip_h > longest
        || hour + road_h + balance::LEISURE_DURATION_H > balance::LEISURE_LAST_H
        || hour + 2.0 * road_h + balance::LEISURE_DURATION_H > balance::LEISURE_HOME_BY_H
    {
        return false;
    }
    depart(world, &ask, choice);
    true
}

/// Leisure need change per hour while doing `activity` at `location`.
pub(crate) fn need_rate(world: &World, activity: Activity, location: &Location) -> f32 {
    match activity {
        Activity::Sleeping => 0.0,
        Activity::Working => balance::LEISURE_NEED_PER_HOUR * balance::LEISURE_NEED_WORK_FACTOR,
        Activity::Leisure => {
            let level = location
                .building()
                .and_then(|b| world.buildings.get(b))
                .map_or(1, |b| b.level);
            -restore_rate(level)
        }
        Activity::Home => balance::LEISURE_NEED_PER_HOUR - balance::LEISURE_HOME_RESTORE_PER_HOUR,
        _ => balance::LEISURE_NEED_PER_HOUR,
    }
}

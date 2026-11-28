//! The times of a citizen's day: shifts, waking and bed, opening hours, lunch.

use super::*;

/// Shift times of citizen `id` on day `d`: (leave home, start, end),
/// absolute ticks. They leave the expected trip time plus a personal slack
/// before the start.
pub(super) fn shift_times(world: &World, id: CitizenId, shift: crate::citizens::Shift, d: u32) -> (i64, i64, i64) {
    let seed = world.citizens[id].seed;
    let wobble = (daily(seed, d, 0x5717) * 2.0 - 1.0) * balance::SHIFT_DAILY_WOBBLE_H;
    let start = midnight(world, d) + shift.start as i64 + (wobble * balance::TICKS_PER_HOUR as f32) as i64;
    let slack = balance::COMMUTE_LEAD_H + habit(seed, 0x1EAD) * balance::COMMUTE_LEAD_SPREAD_H;
    let lead = (slack * balance::TICKS_PER_HOUR as f32) as i64 + expected_commute_ticks(world, id) as i64;
    (start - lead, start, start + shift.length as i64)
}

/// The next shift this citizen still has to go to: (day, leave, end).
pub(crate) fn next_shift(world: &World, id: CitizenId) -> Option<(u32, i64, i64)> {
    let c = &world.citizens[id];
    let job = c.job?;
    let now = world.time.tick as i64;
    let today = world.time.day;
    let min_work = (balance::MIN_WORK_H * balance::TICKS_PER_HOUR as f32) as i64;
    for d in today.saturating_sub(1).max(1)..=today + 1 {
        if !job.shift.works_on(d) || c.worked_day >= d {
            continue;
        }
        let (leave, _, end) = shift_times(world, id, job.shift, d);
        if now < end - min_work {
            return Some((d, leave, end));
        }
    }
    None
}

/// Waking and bedtime in hours for a citizen.
pub(crate) fn wake_bed(world: &World, id: CitizenId) -> (f32, f32) {
    let c = &world.citizens[id];
    let shift: f32 = match c.stage {
        LifeStage::Senior => -1.0,
        LifeStage::Teen => 1.0,
        LifeStage::Child => -1.5,
        LifeStage::Adult => 0.0,
    };
    let wake = balance::WAKE_H + spread(c.seed, 0x3A7E, balance::SLEEP_SPREAD_H) + shift.min(0.0) * 0.5;
    let bed = balance::BED_H + spread(c.seed, 0xBED, balance::SLEEP_SPREAD_H) + shift;
    (wake, bed)
}

/// Has the place a trip of `purpose` goes to closed by now (shops,
/// leisure venues)?
pub(super) fn closed_by_now(world: &World, purpose: TripPurpose) -> bool {
    let tod = world.time.hour();
    match purpose {
        TripPurpose::Shopping => !(balance::SHOP_OPEN_H..balance::SHOP_CLOSE_H).contains(&tod),
        TripPurpose::Leisure => !(balance::LEISURE_OPEN_H..balance::LEISURE_LAST_H).contains(&tod),
        _ => false,
    }
}

/// Share of the people who would go out for lunch that do, by how slow
/// the roads are (`balance::LUNCH_DELAY`).
pub(crate) fn lunch_room(world: &World) -> f32 {
    let [full, none] = balance::LUNCH_DELAY;
    ((none - crate::traffic::delay_factor(world)) / (none - full)).clamp(0.0, 1.0)
}

/// The end of the shift `id` is at or on a break from (they set off to
/// it and it is not over), absolute tick.
pub(crate) fn on_shift(world: &World, id: CitizenId) -> Option<i64> {
    let c = &world.citizens[id];
    let job = c.job?;
    let now = world.time.tick as i64;
    if c.worked_day == 0 || c.worked_day + 1 < world.time.day {
        return None;
    }
    let (_, _, end) = shift_times(world, id, job.shift, c.worked_day);
    (now < end).then_some(end)
}

/// When a worker leaves work for lunch on the shift of day `d` (`start`
/// and `end` ticks), if they take a break that day.
pub(super) fn lunch_tick(world: &World, id: CitizenId, d: u32, start: i64, end: i64) -> Option<i64> {
    let seed = world.citizens[id].seed;
    if daily(seed, d, 0x10C4) >= balance::LUNCH_BREAK_SHARE * lunch_room(world) {
        return None;
    }
    let [lo, hi] = balance::LUNCH_BREAK_H;
    let t = midnight(world, d) + hours(lo + habit(seed, 0x10C5) * (hi - lo)) as i64;
    (t > start + HOUR as i64 && t + (hours(balance::LUNCH_MIN_LEFT_H) as i64) < end).then_some(t)
}

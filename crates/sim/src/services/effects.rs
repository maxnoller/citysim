//! What buildings need, what providers can give, and what going without
//! does: the one place where the rules read the services.
//!
//! * growth: a building that goes without anything does not level up
//!   (`can_upgrade`), and the city's unmet share lowers demand
//!   (`demand_penalty`);
//! * shops: a shop floor without power has no customers (`open_for_customers`);
//! * homes: a home without power, water or sewers, or with dirty water, makes
//!   its people unhappy (`home_comfort`), and households whose home went
//!   without for days move away (`night`);
//! * fire, police, health (the calls themselves: `incidents`): a building a
//!   fire damaged does not level up and its people are unhappy until it is
//!   repaired; nothing grows to the third level outside a fire station's
//!   cover; crime lowers the land value around it (`civic::crime_at`, read
//!   by `land::parts_at`); care within a clinic's or hospital's area raises
//!   its residents' health (`civic::care_at`, read by `land::health_care`)
//!   and lowers illness; the ill miss work (`civic::is_sick`), the untreated
//!   old may die (`civic::frailty`);
//! * schools: a building levels up to work that asks for an education only
//!   while a quarter of its workers have it (`educated_enough`).

use super::{Lack, Service};
use crate::{Building, BuildingId, HouseholdId, World, balance};

/// Could `b` ever need `s` (is it on that service's consumer list)?
pub(crate) fn consumes(b: &Building, s: Service) -> bool {
    match b.placed {
        Some(p) => p.spec().needs.iter().any(|n| n.0 == s),
        // Power and water for every building with uses; sewage takes their water away.
        None => matches!(s, Service::Power | Service::Water | Service::Sewage) && !b.uses.is_empty(),
    }
}

/// A day's curve through `(hour, share)` points, linear between them.
fn curve(points: &[(f32, f32)], hour: f32) -> f32 {
    let h = hour.rem_euclid(24.0);
    for w in points.windows(2) {
        let ((h0, a), (h1, b)) = (w[0], w[1]);
        if h >= h0 && h <= h1 {
            return a + (b - a) * (h - h0) / (h1 - h0).max(1e-3);
        }
    }
    points.last().map_or(1.0, |p| p.1)
}

/// How much of its power a use draws at `hour`: homes low at night, a bump
/// at breakfast, the evening peak; shops and offices in opening hours;
/// works through two shifts, less at night.
pub fn day_curve(u: crate::Use, hour: f32) -> f32 {
    use crate::Use;
    match u {
        Use::Homes => curve(
            &[
                (0.0, 0.45),
                (5.0, 0.35),
                (7.0, 0.9),
                (9.0, 0.7),
                (12.0, 0.6),
                (17.0, 0.8),
                (19.0, 1.4),
                (21.0, 1.3),
                (23.0, 0.7),
                (24.0, 0.45),
            ],
            hour,
        ),
        Use::Shops => curve(
            &[
                (0.0, 0.2),
                (7.0, 0.2),
                (8.0, 1.0),
                (20.0, 1.0),
                (21.0, 0.2),
                (24.0, 0.2),
            ],
            hour,
        ),
        Use::Offices | Use::Public => curve(
            &[
                (0.0, 0.15),
                (7.0, 0.15),
                (8.0, 1.0),
                (18.0, 1.0),
                (19.0, 0.15),
                (24.0, 0.15),
            ],
            hour,
        ),
        Use::Industry => curve(
            &[
                (0.0, 0.6),
                (5.5, 0.6),
                (6.5, 1.0),
                (21.5, 1.0),
                (22.5, 0.6),
                (24.0, 0.6),
            ],
            hour,
        ),
    }
}

/// How much of its water a use draws at `hour`: homes peak at breakfast and
/// again in the evening and draw little at night; workplaces in their
/// hours as for power.
pub fn water_curve(u: crate::Use, hour: f32) -> f32 {
    match u {
        crate::Use::Homes => curve(
            &[
                (0.0, 0.3),
                (5.0, 0.3),
                (6.5, 1.7),
                (8.5, 1.2),
                (12.0, 0.8),
                (17.0, 0.9),
                (19.0, 1.3),
                (22.0, 0.8),
                (24.0, 0.3),
            ],
            hour,
        ),
        other => day_curve(other, hour),
    }
}

/// What `b` needs of `s` now (`Service::unit`), at `hour` of the day: power
/// by its uses (residents at home, job places at work), its level and the
/// time of day; a placed building its catalogue `needs`. Sewage comes on top
/// of what follows from the water a building got.
pub fn need(_world: &World, b: &Building, s: Service, hour: f32) -> f32 {
    if let Some(p) = b.placed {
        return p.spec().needs.iter().filter(|n| n.0 == s).map(|n| n.1).sum();
    }
    if s == Service::Water {
        let mut m3h = 0.0;
        for u in b.uses.iter() {
            let (per, n) = match u.kind {
                crate::Use::Homes => (balance::WATER_M3H_PER_RESIDENT, u.occupied),
                crate::Use::Shops => (balance::WATER_M3H_PER_SHOP_JOB, u.capacity),
                crate::Use::Offices => (balance::WATER_M3H_PER_OFFICE_JOB, u.capacity),
                crate::Use::Industry => (balance::WATER_M3H_PER_INDUSTRY_JOB, u.capacity),
                crate::Use::Public => (0.0, 0),
            };
            m3h += per * n as f32 * water_curve(u.kind, hour);
        }
        return m3h;
    }
    if s != Service::Power {
        return 0.0;
    }
    let level = 1.0 + balance::POWER_PER_LEVEL * (b.level.max(1) - 1) as f32;
    let mut kw = 0.0;
    for u in b.uses.iter() {
        let (per, n) = match u.kind {
            crate::Use::Homes => (balance::POWER_KW_PER_RESIDENT, u.occupied),
            crate::Use::Shops => (balance::POWER_KW_PER_SHOP_JOB, u.capacity),
            crate::Use::Offices => (balance::POWER_KW_PER_OFFICE_JOB, u.capacity),
            crate::Use::Industry => (balance::POWER_KW_PER_INDUSTRY_JOB, u.capacity),
            crate::Use::Public => (0.0, 0),
        };
        kw += per * n as f32 * day_curve(u.kind, hour);
    }
    kw * level / 1000.0
}

/// The wind now, 0.05..1 of a turbine's most (smooth, from the clock and
/// the world's seed: no random draw).
pub fn wind(world: &World) -> f32 {
    let h = world.time.day as f32 * 24.0 + world.time.hour();
    let phase = (world.seed % 1000) as f32 * 0.37;
    let w = 0.5 + 0.3 * libm::sinf(h / 7.3 + phase) + 0.2 * libm::sinf(h / 2.9 + 1.7 * phase);
    w.clamp(0.05, 1.0)
}

/// The sun now, 0..1 of a solar field's most: from 6:00 to 20:00, highest at
/// 13:00, a little less under cloud (when the wind is up).
pub fn sun(world: &World) -> f32 {
    let h = world.time.hour();
    if !(6.0..20.0).contains(&h) {
        return 0.0;
    }
    let s = libm::sinf(std::f32::consts::PI * (h - 6.0) / 14.0).max(0.0);
    s * (0.85 + 0.15 * (1.0 - wind(world)))
}

/// What placed provider `b` can give of `s` now: its capacity at its
/// funding; nothing while it goes without the power it runs on.
pub(crate) fn available(world: &World, id: BuildingId, b: &Building, s: Service, _hour: f32, lack: Lack) -> f32 {
    let Some(p) = b.placed else { return 0.0 };
    let spec = p.spec();
    let Some((what, amount)) = spec.provides else {
        return 0.0;
    };
    if what != s {
        return 0.0;
    }
    if spec.needs.iter().any(|n| lack.has(n.0)) {
        return 0.0;
    }
    let weather = match p.facility {
        crate::Facility::WindTurbine => wind(world),
        crate::Facility::SolarField => sun(world),
        // (An incinerator makes power while it has refuse to burn.)
        crate::Facility::Incinerator => {
            if super::waste::burning(world, id) {
                1.0
            } else {
                0.0
            }
        }
        _ => 1.0,
    };
    amount * p.share() * weather
}

/// The city's connection at the highway: what it can bring in of `s`.
pub(crate) fn import_capacity(s: Service) -> f32 {
    match s {
        Service::Power => balance::IMPORT_CAPACITY[0],
        Service::Water => balance::IMPORT_CAPACITY[1],
        Service::Sewage => balance::IMPORT_CAPACITY[2],
        _ => 0.0,
    }
}

/// What a unit-hour bought through it costs.
pub(crate) fn import_price(s: Service) -> f32 {
    match s {
        Service::Power => balance::IMPORT_PRICE[0],
        Service::Water => balance::IMPORT_PRICE[1],
        Service::Sewage => balance::IMPORT_PRICE[2],
        _ => 0.0,
    }
}

/// May `b` level up? Not while it goes without anything, nor while a fire's
/// damage is unrepaired; and to the third level only within a fire
/// station's cover (after the town's grace).
pub(crate) fn can_upgrade(world: &World, b: BuildingId) -> bool {
    if !world.services.lack(b).is_empty() || world.services.civic.damaged.contains_key(&b) {
        return false;
    }
    let tall = world.buildings.get(b).is_some_and(|x| x.level >= 2);
    if tall && !world.services.civic.in_grace(world.time.tick) && !super::cover::covered(world, Service::Fire, b) {
        return false;
    }
    educated_enough(world, b)
}

/// Are at least a quarter of `b`'s workers educated for the work its next level
/// brings (skilled work secondary school, professional work a college:
/// `Education::for_tier`)? A town without the education cannot grow the work
/// that asks for it.
fn educated_enough(world: &World, b: BuildingId) -> bool {
    let Some(x) = world.buildings.get(b) else { return false };
    let mut next = x.clone();
    next.level = x.level.saturating_add(1);
    let need = next
        .uses
        .work()
        .map(|u| crate::Education::for_tier(crate::people::job_tier(&next, u.kind)))
        .max()
        .unwrap_or(crate::Education::None);
    if need == crate::Education::None {
        return true;
    }
    let Some(p) = world.people.places.get(b) else {
        return true;
    };
    if p.workers.is_empty() {
        return true;
    }
    let ok = p
        .workers
        .iter()
        .filter(|&&c| world.citizens.get(c).is_some_and(|c| c.education >= need))
        .count();
    ok * 4 >= p.workers.len()
}

/// Do customers come to `b` (its shop floor has power)?
pub(crate) fn open_for_customers(world: &World, b: BuildingId) -> bool {
    !world.services.lack(b).has(Service::Power)
}

/// How a home's services feel to the people living there, 0 to 1 (part of
/// their housing happiness).
pub(crate) fn home_comfort(world: &World, home: BuildingId) -> f32 {
    let l = world.services.lack(home);
    let mut c = 1.0;
    for s in l.services() {
        c -= balance::LACK_COMFORT[s.index()];
    }
    if l.dirty_water() {
        c -= balance::DIRTY_WATER_COMFORT;
    }
    // A fire's damage not yet repaired.
    if world.services.civic.damaged.contains_key(&home) {
        c -= 0.4;
    }
    // Refuse waiting for days.
    if !world.services.civic.in_grace(world.time.tick)
        && super::waste::days_waiting(world, home) > balance::WASTE_HOME_DAYS
    {
        c -= balance::WASTE_COMFORT;
    }
    c.max(0.0)
}

/// How much the city's shortages lower demand (0 without any): the worst
/// unmet share of a networked service at the last sharing-out.
pub fn demand_penalty(world: &World) -> f32 {
    let worst = world.services.unmet.iter().copied().fold(0.0f32, f32::max);
    balance::SHORTAGE_DEMAND_WEIGHT * worst
}

/// Midnight: each building's day of shortages counted; households whose
/// home went without a service for `SHORT_LEAVE_DAYS` days in a row may
/// move away.
pub(crate) fn night(world: &mut World) {
    let rounds = world.services.rounds_today.max(1) as f32;
    let mut short_homes: Vec<BuildingId> = Vec::new();
    let ids: Vec<BuildingId> = world.services.supply.iter().map(|(k, _)| k).collect();
    for id in ids {
        let Some(r) = world.services.supply.get_mut(id) else {
            continue;
        };
        let mut long = false;
        for k in 0..3 {
            let short = r.short_rounds[k] as f32 / rounds >= balance::SHORT_DAY_SHARE;
            r.short_days[k] = if short { r.short_days[k].saturating_add(1) } else { 0 };
            r.short_rounds[k] = 0;
            long |= r.short_days[k] >= balance::SHORT_LEAVE_DAYS;
        }
        if long && world.buildings.get(id).is_some_and(|b| b.has_homes()) {
            short_homes.push(id);
        }
    }
    if short_homes.is_empty() {
        return;
    }
    short_homes.sort();
    let leaving: Vec<HouseholdId> = world
        .households
        .iter()
        .filter(|(_, h)| short_homes.binary_search(&h.home).is_ok())
        .map(|(id, _)| id)
        .collect();
    let mut gone = Vec::new();
    for h in leaving {
        if world.rng.next_f32() < balance::SHORT_LEAVE_CHANCE {
            gone.push(h);
        }
    }
    for h in gone {
        crate::households::leave(world, h, balance::MOVE_OUT_DRIVES);
    }
}

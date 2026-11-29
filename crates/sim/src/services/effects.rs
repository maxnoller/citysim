//! What buildings need, what providers can give, and what going without
//! does: the one place where the rules read the services.
//!
//! * growth: a building that goes without anything does not level up
//!   (`can_upgrade`), and the city's unmet share lowers demand
//!   (`demand_penalty`);
//! * shops: a shop floor without power has no customers (`open_for_customers`);
//! * homes: a home without power, water or sewers, or with dirty water, makes
//!   its people unhappy (`home_comfort`), and households whose home went
//!   without for days move away (`night`).

use super::{Lack, Service};
use crate::{Building, BuildingId, HouseholdId, World, balance};

/// Could `b` ever need `s` (is it on that service's consumer list)?
pub(crate) fn consumes(b: &Building, s: Service) -> bool {
    match b.placed {
        Some(p) => p.spec().needs.iter().any(|n| n.0 == s),
        None => false,
    }
}

/// What `b` needs of `s` now (`Service::unit`), at `hour` of the day. Sewage
/// comes on top of what follows from the water a building got.
pub fn need(_world: &World, b: &Building, s: Service, _hour: f32) -> f32 {
    match b.placed {
        Some(p) => p.spec().needs.iter().filter(|n| n.0 == s).map(|n| n.1).sum(),
        None => 0.0,
    }
}

/// What placed provider `b` can give of `s` now: its capacity at its
/// funding; nothing while it goes without the power it runs on.
pub(crate) fn available(_world: &World, b: &Building, s: Service, _hour: f32, lack: Lack) -> f32 {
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
    amount * p.share()
}

/// The city's connection at the highway: what it can bring in of `s`.
pub(crate) fn import_capacity(s: Service) -> f32 {
    match s {
        Service::Power => balance::IMPORT_CAPACITY[0],
        Service::Water => balance::IMPORT_CAPACITY[1],
        Service::Sewage => balance::IMPORT_CAPACITY[2],
        Service::Parking => 0.0,
    }
}

/// What a unit-hour bought through it costs.
pub(crate) fn import_price(s: Service) -> f32 {
    match s {
        Service::Power => balance::IMPORT_PRICE[0],
        Service::Water => balance::IMPORT_PRICE[1],
        Service::Sewage => balance::IMPORT_PRICE[2],
        Service::Parking => 0.0,
    }
}

/// May `b` level up (it goes without nothing)?
pub(crate) fn can_upgrade(world: &World, b: BuildingId) -> bool {
    world.services.lack(b).is_empty()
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

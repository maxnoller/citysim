//! Household money: rent, income, goods, payday and money moving between households.

use super::*;

/// Daily rent of a home for `n` residents: per place by the building's
/// level, times the housing market (residential demand), times what its
/// land is worth (`land::rent_factor`).
pub fn rent_for(world: &World, home: BuildingId, n: u32) -> i64 {
    let level = world.buildings.get(home).map_or(1, |b| b.level.clamp(1, 3));
    let base = balance::RENT_PER_PLACE[(level - 1) as usize] * n as f32;
    let market = 1.0 + balance::RENT_MARKET_WEIGHT * world.demand.residential.clamp(-1.0, 1.0);
    (base * market * crate::land::rent_factor(world, home)).round().max(0.0) as i64
}

/// The property tax on homes for a day of rents: `PROPERTY_TAX_OF_RENT` of
/// them at the default tax rate, more or less with the rate.
pub fn property_tax(world: &World) -> i64 {
    let rents: i64 = world
        .households
        .values()
        .filter(|h| !h.citizens.is_empty())
        .map(|h| h.rent)
        .sum();
    let share = balance::PROPERTY_TAX_OF_RENT * world.economy.tax_rate / balance::DEFAULT_TAX_RATE;
    (rents as f64 * share as f64).round() as i64
}

/// Expected daily income of a household (wages after tax, pensions).
pub fn daily_income(world: &World, hid: HouseholdId) -> i64 {
    let Some(h) = world.households.get(hid) else { return 0 };
    let (mut wages, mut pensions) = (0u32, 0i64);
    for c in h.citizens.iter().filter_map(|&m| world.citizens.get(m)) {
        match (c.job, c.retired) {
            (Some(j), _) => wages += j.wage,
            (None, true) => pensions += balance::PENSION_PER_DAY,
            _ => {}
        }
    }
    wages as i64 - people::tax_on(wages, world.economy.tax_rate) + pensions
}

/// Goods a household uses per day.
pub(super) fn goods_per_day(world: &World, hid: HouseholdId) -> f32 {
    world.households[hid]
        .citizens
        .iter()
        .filter_map(|&m| world.citizens.get(m))
        .map(|c| {
            if c.stage == LifeStage::Child {
                balance::GOODS_PER_CHILD_PER_DAY
            } else {
                balance::GOODS_PER_PERSON_PER_DAY
            }
        })
        .sum()
}

/// Pay every household at once (see [`payday_of`]); returns the
/// residential tax taken. For tests and tools: the simulation pays each
/// household at the start of its night review, spread over the first ticks
/// of the day.
pub fn payday(world: &mut World) -> i64 {
    let ids: Vec<HouseholdId> = world.households.keys().collect();
    ids.into_iter().map(|h| payday_of(world, h)).sum()
}

/// Payday of one household: wages and pensions in, the residential tax
/// (`tax rate * wages`) and rent out, the day's ledger rolled over. Returns
/// the tax. Each household is paid at the start of its night review
/// (`night::review`), so the work is spread over the ticks after midnight
/// (#29); the city books the day's residential tax at midnight from the
/// wages of everyone employed (`people::residential_tax`).
pub(crate) fn payday_of(world: &mut World, hid: HouseholdId) -> i64 {
    let rate = world.economy.tax_rate;
    let citizens = &world.citizens;
    let Some(h) = world.households.get_mut(hid) else {
        return 0;
    };
    if h.citizens.is_empty() {
        return 0;
    }
    let (mut wages, mut pensions) = (0i64, 0i64);
    for &m in &h.citizens {
        let Some(c) = citizens.get(m) else { continue };
        if let Some(j) = c.job {
            wages += j.wage as i64;
        } else if c.retired {
            pensions += balance::PENSION_PER_DAY;
        }
    }
    let tax = people::tax_on(wages as u32, rate);
    let rent = h.rent;
    h.money += wages + pensions - tax - rent;
    for l in [&mut h.ledger, &mut h.today] {
        l.wages += wages;
        l.pensions += pensions;
        l.tax += tax;
        l.rent += rent;
    }
    h.yesterday = h.today;
    h.today = Default::default();
    tax
}

/// Move one citizen into another household (keeping their job).
pub(super) fn transfer(world: &mut World, id: CitizenId, to: HouseholdId) {
    let c = &world.citizens[id];
    let from = c.household;
    if from == to {
        return;
    }
    let old_home = world.households[from].home;
    let new_home = world.households[to].home;
    world.households[from].citizens.retain(|&m| m != id);
    if world.households[from].shopper == Some(id) {
        world.households[from].shopper = None;
    }
    if let Some(b) = world.buildings.get_mut(old_home) {
        b.leave_home(1);
    }
    world.buildings[new_home].enter_home(1);
    world.households[to].citizens.push(id);
    let loc = world.citizens[id].location;
    people::update(world, id, |c| {
        c.household = to;
        c.role = HouseholdRole::Head;
        c.has_car = false;
    });
    let now = world.time.tick;
    if loc == Location::In(old_home) {
        let a = world.citizens[id].activity;
        people::set_place(world, id, a, Location::In(new_home), now);
    }
    people::refresh_household(world, from);
    people::refresh_household(world, to);
}

pub(super) fn move_money(world: &mut World, from: HouseholdId, to: HouseholdId, amount: i64) {
    if amount == 0 {
        return;
    }
    let a = &mut world.households[from];
    a.money -= amount;
    a.ledger.transfers -= amount;
    let b = &mut world.households[to];
    b.money += amount;
    b.ledger.transfers += amount;
}

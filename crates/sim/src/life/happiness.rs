//! Happiness and its parts, and when a commute is too much.

use super::*;

pub(super) fn lin(x: f32, good: f32, bad: f32) -> f32 {
    ((x - bad) / (good - bad)).clamp(0.0, 1.0)
}

/// Recompute every member's happiness and the household average.
pub(super) fn happiness(world: &mut World, hid: HouseholdId, income: i64, costs: i64, ran_out: bool) {
    let h = &world.households[hid];
    let home = h.home;
    let rate = world.economy.tax_rate;
    let f = &world.economy.fiscal;
    let earners = h
        .citizens
        .iter()
        .filter(|&&m| world.citizens.get(m).is_some_and(|c| c.job.is_some() || c.retired))
        .count();
    // Household: affordability.
    let burden = h.rent as f32 / income.max(1) as f32;
    let reserve_days = h.money as f32 / costs.max(1) as f32;
    let mut afford = 0.6 * lin(burden, balance::RENT_BURDEN_OK, balance::RENT_BURDEN_BAD)
        + 0.4 * lin(reserve_days, balance::RESERVE_GOOD_DAYS, 0.0);
    if h.austerity {
        afford *= 0.7;
    }
    if h.money < 0 {
        afford = 0.0;
    }
    // City: taxes and finances.
    let taxes = if rate <= balance::DEFAULT_TAX_RATE {
        1.0
    } else {
        lin(rate, balance::DEFAULT_TAX_RATE, balance::MAX_TAX_RATE)
    };
    let mut finances = lin(f.service_level, 1.0, balance::SERVICE_LEVEL_MIN);
    if world.economy.money < 0 {
        finances = (finances - 0.3).max(0.0);
    }
    // Home: shops and leisure nearby.
    let (shop_d, venue_d) = world.cache.access_at(world.buildings.get(home).map(|b| b.footprint));
    let shop = lin(shop_d, balance::ACCESS_GOOD_M, balance::ACCESS_BAD_M);
    // Home: its air and noise, and the residents' health.
    let (surroundings, health) = match world.buildings.get(home) {
        Some(b) => {
            let spot = crate::land::spot_of(b);
            let land = crate::land::parts_at(world, spot);
            (
                crate::land::q8(crate::land::surroundings(&land)),
                crate::land::q8(crate::land::health(world, spot, &land)),
            )
        }
        None => (1.0, 1.0),
    };
    let venue = lin(venue_d, balance::ACCESS_GOOD_M, balance::ACCESS_BAD_M * 1.3);
    // Power, water and sewers at home.
    let comfort = crate::services::home_comfort(world, home);
    let mut sum = 0.0;
    let members = h.citizens.clone();
    for &m in &members {
        let c = &world.citizens[m];
        let employment = if c.in_workforce() {
            if c.job.is_some() {
                1.0
            } else {
                (0.45 - 0.15 * c.unemployed_days as f32).max(0.0)
            }
        } else if c.retired || earners > 0 {
            0.9
        } else {
            0.3
        };
        let commute = if c.job.is_some() {
            if c.last_commute_s <= 0.0 {
                0.8
            } else {
                // Long in seconds, or long for the distance (their own
                // commute over its free-flow time), whichever is worse.
                lin(c.last_commute_s, balance::COMMUTE_OK_S, balance::HOPELESS_COMMUTE_S).min(lin(
                    commute_ratio(world, m),
                    balance::COMMUTE_RATIO_OK,
                    balance::COMMUTE_RATIO_BAD,
                ))
            }
        } else {
            0.85
        };
        let access = 0.35 * shop + 0.25 * venue + 0.2 * if ran_out { 0.0 } else { 1.0 } + 0.2 * (1.0 - c.leisure_need);
        let housing = if c.role == HouseholdRole::Dependant
            && c.stage == LifeStage::Adult
            && c.age_years() >= balance::MOVE_OUT_MIN_YEARS + 2
        {
            0.3
        } else {
            1.0
        } * comfort;
        let hp = &mut world.citizens[m].happiness;
        hp.employment = employment;
        hp.commute = commute;
        hp.affordability = afford;
        hp.access = access;
        hp.taxes = taxes;
        hp.finances = finances;
        hp.housing = housing;
        hp.surroundings = surroundings;
        hp.health = health;
        hp.recompute_total();
        sum += hp.total;
    }
    let h = &mut world.households[hid];
    h.happiness = if members.is_empty() {
        balance::HAPPINESS_START
    } else {
        sum / members.len() as f32
    };
}

/// A worker's last commute over its free-flow estimate (home to work) plus
/// `COMMUTE_RATIO_SLACK_S`, at least 1; 1 without a job or a commute yet.
pub fn commute_ratio(world: &World, id: CitizenId) -> f32 {
    let Some(c) = world.citizens.get(id) else { return 1.0 };
    let (Some(job), Some(h)) = (c.job, world.households.get(c.household)) else {
        return 1.0;
    };
    if c.last_commute_s <= 0.0 {
        return 1.0;
    }
    let free = crate::day::estimate_s(home_pos(world, h.home), home_pos(world, job.workplace));
    (c.last_commute_s / (free + balance::COMMUTE_RATIO_SLACK_S)).max(1.0)
}

/// Is every worker of the household fed up with their commute
/// (`balance::COMMUTE_FED_UP_BELOW`)? The first worker's job if so.
pub(super) fn fed_up_with_commute(world: &World, hid: HouseholdId) -> Option<BuildingId> {
    let h = &world.households[hid];
    let mut first = None;
    for &m in &h.citizens {
        let Some(c) = world.citizens.get(m) else { continue };
        let Some(job) = c.job else { continue };
        if c.last_commute_s <= 0.0 || c.happiness.commute >= balance::COMMUTE_FED_UP_BELOW {
            return None;
        }
        first.get_or_insert(job.workplace);
    }
    first
}

/// Driving members of a household who hold a car right now (tests).
pub fn cars_out(world: &World, hid: HouseholdId) -> usize {
    world.households.get(hid).map_or(0, |h| {
        h.citizens
            .iter()
            .filter(|&&m| world.citizens.get(m).is_some_and(|c| c.has_car))
            .count()
    })
}

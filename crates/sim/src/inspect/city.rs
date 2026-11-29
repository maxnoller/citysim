//! City-wide figures about people (ages, activities, money, trips today): gathered once a step into
//! `world.people.stats` (the one part of inspection that writes) and read by the interface.

use super::*;

/// Age bands of the pyramid, years: `0-9, 10-19, ..., 80-89, 90+`.
pub const AGE_BANDS: usize = 10;

/// Rent burden bands (rent / income): `<15 %, 15-30 %, 30-45 %, 45-60 %,
/// >=60 %` (no income counts as the last).
pub const BURDEN_BANDS: [f32; 4] = [0.15, 0.30, 0.45, 0.60];

/// Household money bands, dollars: `<0, 0-50, 50-150, 150-400, 400-1000,
/// >=1000`.
pub const MONEY_BANDS: [i64; 5] = [0, 50, 150, 400, 1000];

/// City-wide population statistics.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CityPeople {
    /// Tick these were computed.
    pub tick: u64,
    pub population: u32,
    pub households: u32,
    /// Citizens per life stage (`LifeStage::ALL` order).
    pub by_stage: [u32; 4],
    /// Citizens per 10-year age band ([`AGE_BANDS`]).
    pub age_pyramid: [u32; AGE_BANDS],
    /// Households per kind (`HouseholdKind::ALL` order).
    pub by_kind: [u32; 4],
    /// Employed citizens per job tier (`JobTier::ALL` order), and part-time
    /// (teens) among them.
    pub employed_by_tier: [u32; 3],
    pub part_time: u32,
    pub workforce: u32,
    pub employed: u32,
    pub retired: u32,
    pub homemakers: u32,
    /// Average happiness (`0..=1`) and of each component
    /// (`HappinessPart::ALL` order).
    pub avg_happiness: f32,
    /// (The body of a save holds the first seven; the rest travel in
    /// extension block 15.)
    #[serde(with = "crate::save::seven")]
    pub avg_parts: [f32; HappinessPart::COUNT],
    /// Citizens with happiness below `balance::UNHAPPY_BELOW`, and how many
    /// of them each part hurts most (`HappinessPart::ALL` order).
    pub unhappy: u32,
    #[serde(with = "crate::save::seven")]
    pub unhappy_reasons: [u32; HappinessPart::COUNT],
    /// Average household money, daily rent and rent burden (rent / daily
    /// income after tax, households with income).
    pub avg_money: f32,
    pub avg_rent: f32,
    pub avg_rent_burden: f32,
    /// Households per rent-burden band ([`BURDEN_BANDS`]) and money band
    /// ([`MONEY_BANDS`]).
    pub burden_hist: [u32; 5],
    pub money_hist: [u32; 6],
    /// Households cutting spending / with money below zero.
    pub austerity: u32,
    pub broke: u32,
    /// Average leisure need (`0..=1`).
    pub avg_leisure_need: f32,
}

impl CityPeople {
    /// The `n` most common reasons for unhappiness, most common first, with
    /// the number of unhappy citizens each (no allocation).
    pub fn top_reasons(&self, n: usize) -> impl Iterator<Item = (HappinessPart, u32)> + '_ {
        let mut order = HappinessPart::ALL;
        order.sort_by_key(|p| std::cmp::Reverse(self.unhappy_reasons[p.index()]));
        order
            .into_iter()
            .filter(|p| self.unhappy_reasons[p.index()] > 0)
            .take(n)
            .map(|p| (p, self.unhappy_reasons[p.index()]))
    }
}

/// Share of citizens in each activity right now (`Activity::ALL` order;
/// all zero in an empty city). Live.
pub fn activity_shares(world: &World) -> [f32; Activity::COUNT] {
    let c = &world.people.activity_counts;
    let total: u32 = c.iter().sum();
    let mut out = [0.0; Activity::COUNT];
    if total > 0 {
        for (o, &n) in out.iter_mut().zip(c) {
            *o = n as f32 / total as f32;
        }
    }
    out
}

/// Trips started today so far, per purpose (`TripPurpose::ALL` order).
pub fn trips_today(world: &World) -> &[u32; TripPurpose::COUNT] {
    &world.people.trips_today
}

/// City statistics being gathered, slice by slice (sums and counts).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StatsAcc {
    pub(super) stats: CityPeople,
    #[serde(with = "crate::save::seven")]
    pub(super) parts: [f64; HappinessPart::COUNT],
    pub(super) happy: f64,
    pub(super) need: f64,
    pub(super) money: f64,
    pub(super) rent: f64,
    pub(super) burden: f64,
    pub(super) with_income: u32,
    pub(super) households: u32,
}

impl StatsAcc {
    /// The parts beyond the save body's seven (extension block 15).
    pub(crate) fn extra_parts(&self) -> &[f64] {
        &self.parts[7..]
    }

    pub(crate) fn set_extra_parts(&mut self, v: &[f64]) {
        for (o, &x) in self.parts[7..].iter_mut().zip(v) {
            *o = x;
        }
    }
}

/// Add the citizens and households of slots `i % n == k` to `a`.
pub(super) fn accumulate(world: &World, a: &mut StatsAcc, k: usize, n: usize) {
    let s = &mut a.stats;
    let mut i = k;
    while i < world.citizens.slot_count() {
        if let Some(id) = world.citizens.key_at(i) {
            let c = &world.citizens[id];
            s.population += 1;
            s.by_stage[c.stage.index()] += 1;
            s.age_pyramid[(c.age_years() / 10).min(AGE_BANDS as u32 - 1) as usize] += 1;
            if let Some(j) = c.job {
                s.employed += 1;
                s.employed_by_tier[j.tier.index()] += 1;
                s.part_time += u32::from(j.part_time);
            }
            s.retired += u32::from(c.retired);
            s.homemakers += u32::from(c.homemaker);
            let h = &c.happiness;
            a.happy += h.total as f64;
            for p in HappinessPart::ALL {
                a.parts[p.index()] += h.part(p) as f64;
            }
            if h.total < balance::UNHAPPY_BELOW {
                s.unhappy += 1;
                if let Some(p) = h.worst() {
                    s.unhappy_reasons[p.index()] += 1;
                }
            }
            a.need += c.leisure_need as f64;
        }
        i += n;
    }
    let mut i = k;
    while i < world.households.slot_count() {
        if let Some(hid) = world.households.key_at(i) {
            let h = &world.households[hid];
            i += n;
            if h.citizens.is_empty() {
                continue;
            }
            a.households += 1;
            s.by_kind[h.kind.index()] += 1;
            a.money += h.money as f64;
            a.rent += h.rent as f64;
            let income = crate::life::daily_income(world, hid);
            let band = if income > 0 {
                let b = h.rent as f32 / income as f32;
                a.burden += b as f64;
                a.with_income += 1;
                BURDEN_BANDS.iter().filter(|&&x| b >= x).count()
            } else {
                BURDEN_BANDS.len()
            };
            s.burden_hist[band] += 1;
            let mband = if h.money < 0 {
                0
            } else {
                MONEY_BANDS.iter().filter(|&&x| h.money >= x).count()
            };
            s.money_hist[mband] += 1;
            s.austerity += u32::from(h.austerity);
            s.broke += u32::from(h.money < 0);
        } else {
            i += n;
        }
    }
}

/// Averages from the sums.
pub(super) fn finish(world: &World, a: StatsAcc) -> CityPeople {
    let mut s = a.stats;
    s.tick = world.time.tick;
    s.households = world.households.len() as u32;
    s.workforce = world.people.workforce;
    if s.population > 0 {
        let n = s.population as f64;
        s.avg_happiness = (a.happy / n) as f32;
        for (x, p) in s.avg_parts.iter_mut().zip(a.parts) {
            *x = (p / n) as f32;
        }
        s.avg_leisure_need = (a.need / n) as f32;
    } else {
        s.avg_happiness = balance::HAPPINESS_START;
        s.avg_parts = [balance::HAPPINESS_START; HappinessPart::COUNT];
    }
    if a.households > 0 {
        s.avg_money = (a.money / a.households as f64) as f32;
        s.avg_rent = (a.rent / a.households as f64) as f32;
    }
    if a.with_income > 0 {
        s.avg_rent_burden = (a.burden / a.with_income as f64) as f32;
    }
    s
}

/// Gather one slice of the city statistics; publish them when the sweep
/// is complete (every `balance::PEOPLE_STATS_INTERVAL_TICKS`).
pub(crate) fn gather(world: &mut World) {
    let k = world.time.tick % balance::PEOPLE_STATS_INTERVAL_TICKS;
    let n = balance::PEOPLE_STATS_CHUNKS;
    if k >= n {
        return;
    }
    if k == 0 {
        world.people.stats_acc = StatsAcc::default();
    }
    let mut a = std::mem::take(&mut world.people.stats_acc);
    accumulate(world, &mut a, k as usize, n as usize);
    if k + 1 == n {
        world.people.stats = finish(world, a);
    } else {
        world.people.stats_acc = a;
    }
}

/// Recompute [`CityPeople`] at once.
pub(crate) fn refresh(world: &mut World) {
    let mut a = StatsAcc::default();
    accumulate(world, &mut a, 0, 1);
    world.people.stats = finish(world, a);
}

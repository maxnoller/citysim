//! Households: the people who live together in one home and share its
//! money, goods and cars.
//!
//! * Households arrive through the highway stub while there is free housing
//!   and the city is attractive (`arrivals`): single adults, couples,
//!   families with children and seniors, in a mix that follows jobs,
//!   rents and happiness. Their home is reserved on arrival at the city edge
//!   and they drive in together.
//! * Each household has its members ([`Household::citizens`]), money, a
//!   daily rent, a stock of goods and one or two cars. Wages, pensions, rent
//!   and tax are booked at midnight (`life`), shopping when it happens
//!   (`day`).
//! * A household leaves the city when it cannot pay its way, when a
//!   member's commute is hopeless again and again, when it has been unhappy
//!   for days, in a debt crisis, or when its home is removed.
//!
//! The household-level fields (`job`, `members`, `state`, `vehicle`, ...)
//! are derived from the citizens (see each field).

use serde::{Deserialize, Serialize};
use slotmap::new_key_type;

use crate::citizens::{Activity, Citizen, CitizenId, HouseholdRole, LifeEvent, LifeStage, Location, TravelMode};
use crate::derived::rect_center;
use crate::people::{self, habit};
use crate::traffic::{self, Place, TripPurpose};
use crate::{BuildingId, VehicleId, World, Zone, balance};

mod arrivals;
mod leaving;
mod legacy;
mod members;
pub(crate) use arrivals::*;
pub(crate) use leaving::*;
pub(crate) use legacy::*;
pub(crate) use members::*;

new_key_type! {
    /// Stable id of a [`Household`].
    pub struct HouseholdId;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HouseholdState {
    /// At home (also: about to leave, waiting for the car to start).
    #[default]
    AtHome,
    /// Driving (or waiting to drive) to work.
    CommutingToWork,
    AtWork,
    /// Driving home, or moving in from the highway.
    CommutingHome,
}

/// Kind of household, from its members (updated whenever they change).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub enum HouseholdKind {
    /// One adult.
    #[default]
    Single,
    /// Two (or more) adults, no children.
    Couple,
    /// Adults with children or teens (also grown-up children still at home
    /// while there are younger ones).
    Family,
    /// Only seniors.
    Seniors,
}

impl HouseholdKind {
    pub const ALL: [HouseholdKind; 4] = [
        HouseholdKind::Single,
        HouseholdKind::Couple,
        HouseholdKind::Family,
        HouseholdKind::Seniors,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Kind for a household of `adults` (18-64), `seniors` and `young`
    /// (children and teens) members.
    pub fn of(adults: u8, seniors: u8, young: u8) -> HouseholdKind {
        if young > 0 {
            HouseholdKind::Family
        } else if adults == 0 && seniors > 0 {
            HouseholdKind::Seniors
        } else if adults + seniors <= 1 {
            HouseholdKind::Single
        } else {
            HouseholdKind::Couple
        }
    }
}

/// Money in and out of a household, whole dollars (all amounts positive
/// except `transfers`). The household's money always equals `opening +
/// wages + pensions + transfers - tax - rent - shopping - leisure` of its
/// lifetime ledger (`Household::ledger`), checked by
/// `World::check_sim_invariants`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ledger {
    /// Money brought along on arrival (lifetime ledger only).
    pub opening: i64,
    /// Gross wages of its workers.
    pub wages: i64,
    /// Pensions of its seniors (not taxed).
    pub pensions: i64,
    /// Money from (+) or to (-) other households: a grown-up child moving
    /// out takes a share along, a couple pools its savings.
    pub transfers: i64,
    /// Residential tax taken from the wages (goes to the city).
    pub tax: i64,
    pub rent: i64,
    /// Goods bought in shops.
    pub shopping: i64,
    /// Nights out.
    pub leisure: i64,
}

impl Ledger {
    /// Income minus spending.
    pub fn net(&self) -> i64 {
        self.opening + self.wages + self.pensions + self.transfers - self.tax - self.rent - self.shopping - self.leisure
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Household {
    pub home: BuildingId,
    /// Workplace of its first employed member (in `citizens` order), if
    /// anyone works. Every member's own job is `Citizen::job`.
    pub job: Option<BuildingId>,
    /// People in the household (`citizens.len()`).
    pub members: u8,
    /// Where its primary member is (the first with a job, else the first):
    /// at home, commuting, at work.
    pub state: HouseholdState,
    /// A car of the household on the road, if any (driven by a member;
    /// with two cars out, the first member's). Each member's trip:
    /// `Citizen::location`.
    pub vehicle: Option<VehicleId>,
    /// Stable random number.
    #[serde(default)]
    pub seed: u32,
    /// Consecutive midnights in which nobody in the household had a job
    /// although someone wanted one.
    #[serde(default)]
    pub unemployed_days: u8,
    /// Longest current streak of hopeless commutes among its members.
    #[serde(default)]
    pub hopeless_commutes: u8,
    /// Duration of the last commute of any member, vehicle seconds (0 =
    /// none yet).
    #[serde(default)]
    pub last_commute_s: f32,
    /// Day a member last set off to work.
    #[serde(default)]
    pub last_work_day: u32,
    // ----------------------------------------------- citizens ----
    /// Kind, from the members.
    pub kind: HouseholdKind,
    /// Members, oldest household role first (heads, then dependants).
    pub citizens: Vec<CitizenId>,
    /// Money, whole dollars. May go negative briefly (see `broke_days`).
    pub money: i64,
    /// Rent per day for the current home, dollars (from the home's level,
    /// the household size and the housing market; updated at midnight).
    pub rent: i64,
    /// Goods at home, units (one unit = one person-day of goods).
    pub goods: f32,
    /// Cars owned (1 or 2).
    pub cars: u8,
    /// Member on a shopping trip right now (only one goes at a time).
    pub shopper: Option<CitizenId>,
    /// Money is short: buys only essentials and skips nights out.
    pub austerity: bool,
    /// Consecutive midnights with money below zero.
    pub broke_days: u8,
    /// Consecutive midnights with average happiness below
    /// `balance::UNHAPPY_LEAVE_BELOW`.
    pub unhappy_days: u8,
    /// Average happiness of its members (updated at midnight).
    pub happiness: f32,
    /// Lifetime money flows (see [`Ledger`]).
    pub ledger: Ledger,
    /// Money flows of yesterday (booked at the last midnight, plus
    /// shopping and leisure of that day).
    pub yesterday: Ledger,
    /// Money flows so far today (shopping, leisure).
    pub today: Ledger,
    /// Day the household arrived (or formed).
    pub arrived_day: u32,
}

impl Household {
    /// A household with the given home and nobody in it yet (members are
    /// added with `add_member`).
    pub(crate) fn empty(home: BuildingId, seed: u32, money: i64, day: u32) -> Household {
        Household {
            home,
            job: None,
            members: 0,
            state: HouseholdState::AtHome,
            vehicle: None,
            seed,
            unemployed_days: 0,
            hopeless_commutes: 0,
            last_commute_s: 0.0,
            last_work_day: 0,
            kind: HouseholdKind::Single,
            citizens: Vec::new(),
            money,
            rent: 0,
            goods: 0.0,
            cars: 1,
            shopper: None,
            austerity: false,
            broke_days: 0,
            unhappy_days: 0,
            happiness: balance::HAPPINESS_START,
            ledger: Ledger {
                opening: money,
                ..Ledger::default()
            },
            yesterday: Ledger::default(),
            today: Ledger::default(),
            arrived_day: day,
        }
    }

    /// A household of `members` people living at `home`, written as a legacy
    /// household (tools, tests): it has no citizens yet; the population model
    /// generates them (and money, goods, cars) at the next step or load.
    pub fn without_citizens(home: BuildingId, members: u8, seed: u32) -> Household {
        let mut h = Household::empty(home, seed, 0, 0);
        h.members = members;
        h
    }

    /// Cars not taken out by a member right now.
    pub fn free_cars(&self, world: &World) -> u8 {
        let out = self
            .citizens
            .iter()
            .filter(|&&id| world.citizens.get(id).is_some_and(|c| c.has_car))
            .count() as u8;
        self.cars.saturating_sub(out)
    }
}

/// Can a building be reached from the highway?
pub(crate) fn connected(world: &World, f: crate::Footprint) -> bool {
    crate::growth::footprint_connected(world, f)
}

pub(crate) fn place_of(world: &World, b: BuildingId) -> Option<Place> {
    world.buildings.get(b).map(|b| Place::At(rect_center(b.footprint)))
}

// --------------------------------------------------------------- tick ----

/// Per-tick population logic.
pub(crate) fn tick(world: &mut World) {
    // Reachability checks below need the road index of the current roads
    // (a loaded world starts without it).
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    if world.people.known_households != world.households.len() {
        adopt(world);
    }
    use crate::prof::span;
    {
        let _p = span("households.night");
        crate::life::night(world);
    }
    if world.time.tick.is_multiple_of(balance::JOB_MATCH_INTERVAL_TICKS) {
        let _p = span("households.jobs");
        crate::life::match_jobs(world);
    }
    {
        let _p = span("households.arrivals");
        arrivals(world);
    }
    {
        let _p = span("households.day");
        crate::day::tick(world);
    }
    let _p = span("households.gather");
    crate::inspect::gather(world);
    // Nobody left to commute: the average describes a city that is gone.
    // Forget it (0 = no data) so it cannot pin demand at the bottom with no
    // commute ever finishing to correct it.
    if world.households.is_empty() {
        world.traffic.avg_commute_s = 0.0;
        world.traffic.delay_factor = 0.0;
    }
}

//! Aggregate numbers for the HUD.

use serde::{Deserialize, Serialize};

use crate::{Business, World, Zone, balance};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Stats {
    /// Residents (citizens; sum of household members).
    pub population: u32,
    /// Job places (capacity of commercial + industrial buildings).
    pub jobs: u32,
    /// Citizens with a job (adults, and teens with a part-time job): the
    /// number of filled job places.
    pub employed: u32,
    /// Households living in the city (including those still driving in).
    pub households: u32,
    /// Buildings of all kinds.
    pub buildings: u32,
    /// Cars on the road right now.
    pub vehicles_on_road: u32,
    /// Road cells, highway stub included.
    pub road_cells: u32,
    /// Workers without a job: `workforce - employed`.
    #[serde(default)]
    pub unemployed: u32,
    /// Unemployment rate, `unemployed / workforce` (0 when nobody lives in
    /// town), `0.0..=1.0`.
    #[serde(default)]
    pub unemployment: f32,
    /// Places for residents in all buildings' homes.
    #[serde(default)]
    pub residential_capacity: u32,
    /// Job places by tax line (shop floors and offices; industry).
    #[serde(default)]
    pub commercial_jobs: u32,
    #[serde(default)]
    pub industrial_jobs: u32,
    /// Buildings by the zone they grew on `[residential, commercial,
    /// industrial]`.
    #[serde(default)]
    pub buildings_by_kind: [u32; 3],
    /// Town-centre buildings (`Zone::Mixed`; not in `buildings_by_kind`,
    /// whose layout the save keeps; recounted on load).
    #[serde(skip)]
    pub buildings_mixed: u32,
    /// Houses (`Zone::Houses`; not in `buildings_by_kind`, recounted on
    /// load).
    #[serde(skip)]
    pub buildings_houses: u32,
    /// Buildings the player placed (`services`; not in `buildings_by_kind`,
    /// recounted on load).
    #[serde(skip)]
    pub buildings_placed: u32,
    /// Moving average of car commute durations, vehicle seconds (at 1x
    /// equal to real seconds).
    #[serde(default)]
    pub avg_commute_s: f32,
    /// Mean speed of the cars on the road, m/s (0 when there are none).
    #[serde(default)]
    pub avg_speed: f32,
    /// Trips waiting for their car to start.
    #[serde(default)]
    pub waiting_departures: u32,
    /// Segments with a direction over 80 % of capacity.
    #[serde(default)]
    pub congested_segments: u32,
    /// `congested_segments` / all segments, `0.0..=1.0`.
    #[serde(default)]
    pub congestion_share: f32,
    /// Avenue cells (pieces), included in `road_cells`.
    pub avenue_cells: u32,
    /// The workforce: citizens who want a job (adults 18-64 except
    /// stay-at-home parents, and teens with a part-time job; children and
    /// retirees are not in it). `employed + unemployed == workforce`.
    /// (Not stored in saves; restored on load.)
    #[serde(skip)]
    pub workforce: u32,
    /// Job places nobody fills: `jobs - employed`.
    /// (Not stored in saves; restored on load.)
    #[serde(skip)]
    pub vacant_jobs: u32,
}

/// The float fields are never NaN.
impl Eq for Stats {}

/// `(population, employed, workforce)` from the citizens (and, by member
/// count and job, from legacy households that have no citizens yet).
pub(crate) fn labour(world: &World) -> (u32, u32, u32) {
    let (mut pop, mut jobs, mut wf) = (0, 0, 0);
    if world.people.known_households != world.households.len() || world.citizens.is_empty() {
        for h in world.households.values().filter(|h| h.citizens.is_empty()) {
            pop += h.members as u32;
            wf += 1;
            jobs += u32::from(h.job.is_some());
        }
    }
    (
        world.citizens.len() as u32 + pop,
        world.people.wage_counts.iter().map(|&(_, n)| n).sum::<u32>() + jobs,
        world.people.workforce + wf,
    )
}

/// What `stats::update` counts over the buildings (derived, kept in
/// `world.cache` by the buildings version).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct BuildingSums {
    placed: u32,
    /// The placed buildings (their staff places follow their funding: summed
    /// each time).
    placed_ids: Vec<crate::BuildingId>,
    mixed: u32,
    houses: u32,
    by_kind: [u32; 3],
    homes: u32,
    commercial: u32,
    industrial: u32,
}

fn building_sums(world: &World) -> BuildingSums {
    let mut s = BuildingSums::default();
    for (id, b) in world.buildings.iter() {
        if b.is_placed() {
            s.placed += 1;
            s.placed_ids.push(id);
            continue;
        }
        match b.zone {
            Zone::Mixed => s.mixed += 1,
            Zone::Houses => s.houses += 1,
            z => s.by_kind[crate::derived::zone_index(z)] += 1,
        }
        for u in b.uses.iter() {
            match u.kind.business() {
                None => s.homes += u.capacity,
                Some(Business::Commercial) => s.commercial += u.capacity,
                Some(Business::Industrial) => s.industrial += u.capacity,
            }
        }
    }
    s
}

/// Recompute what can be derived cheaply from state.
pub(crate) fn update(world: &mut World) {
    let road_cells = world.cache.road_cells(&world.roads, world.versions.roads);
    let avenue_cells = world.cache.avenue_cells(&world.roads, world.versions.roads);
    let mut s = Stats {
        road_cells,
        avenue_cells,
        buildings: world.buildings.len() as u32,
        households: world.households.len() as u32,
        vehicles_on_road: world.vehicles.len() as u32,
        avg_commute_s: world.traffic.avg_commute_s,
        avg_speed: world.traffic.avg_speed,
        waiting_departures: world.traffic.pending.len() as u32,
        ..Stats::default()
    };
    // (Counted again only when the buildings changed.)
    if world
        .cache
        .building_sums
        .as_ref()
        .is_none_or(|(v, _)| *v != world.versions.buildings)
    {
        world.cache.building_sums = Some((world.versions.buildings, building_sums(world)));
    }
    let sums = &world.cache.building_sums.as_ref().expect("just counted").1;
    s.buildings_placed = sums.placed;
    s.buildings_mixed = sums.mixed;
    s.buildings_houses = sums.houses;
    s.buildings_by_kind = sums.by_kind;
    s.residential_capacity = sums.homes;
    s.commercial_jobs = sums.commercial;
    s.industrial_jobs = sums.industrial;
    // The city's own staff (placed buildings): jobs, neither trade.
    let public: u32 = sums
        .placed_ids
        .iter()
        .filter_map(|&id| world.buildings.get(id))
        .map(|b| b.uses.jobs())
        .sum();
    s.jobs = s.commercial_jobs + s.industrial_jobs + public;
    (s.population, s.employed, s.workforce) = labour(world);
    s.unemployed = s.workforce.saturating_sub(s.employed);
    s.vacant_jobs = s.jobs.saturating_sub(s.employed);
    s.unemployment = if s.workforce > 0 {
        s.unemployed as f32 / s.workforce as f32
    } else {
        0.0
    };
    // Counted by the traffic tick if the roads are as they were then.
    s.congested_segments = match world.cache.jammed {
        Some((v, n)) if v == world.versions.roads => n,
        _ => world
            .roads
            .segments
            .values()
            .filter(|seg| seg.congestion() > balance::JAMMED_CONGESTION)
            .count() as u32,
    };
    s.congestion_share = world.traffic.congestion_share;
    world.stats = s;
}

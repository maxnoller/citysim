//! Save / load.
//!
//! Format: `b"CSIM"`, format version (u32 LE), postcard body of the
//! [`World`], then optionally an extension block (postcard, starts with its
//! own version number).
//!
//! Version 7 (zoning on strips bent along curved roads, blocks six rows
//! deep: the body is laid out as version 6, the bent lattices travel in
//! extension block 4; block 5 adds the traffic losses of every booked day)
//! is written now. Version 6 (citizens, household money
//! and goods, the population bookkeeping; the 16-minute day, people bound
//! to their cars, trips that name their buildings, party and cargo) loads
//! with the same body; its zoning blocks are made again the current way
//! (`blocks::renew_all`). Version 5 was the
//! unreleased first citizens layout and does not load. Older saves still
//! load (their clock keeps its time of day on the longer day):
//!
//! * Version 4 (avenues, lanes, junction control, fiscal state) decodes into
//!   the frozen types in [`v4`] (grid layouts in [`frozen`]).
//! * Version 3 (the first saves) decodes into the frozen types in [`v3`] and
//!   is upgraded (vehicles on lane 0, junctions on `Auto`, second-row
//!   buildings merged into the lot in front where possible).
//!
//! Households from both get plausible citizens, money, goods and cars
//! generated on load (`households::adopt`): the member count, home and job
//! are kept (the job goes to the first adult), a car on the road gets its
//! household's worker as driver, shops start with full shelves.
//!
//! The extension block carries state added without changing the body's
//! layout: those fields are `#[serde(skip)]` in the World's types and travel
//! in the block (each block version wraps the one before). Saves written
//! before a block existed load with defaults for it, and older builds read
//! newer saves of the same format version too (postcard ignores trailing
//! bytes).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Budget, BuildingId, World};

mod check;
pub mod frozen;
pub mod v3;
pub mod v4;

pub use check::{Corruption, Damage, SavePart};

pub const MAGIC: &[u8; 4] = b"CSIM";
/// Bump when the World layout changes incompatibly.
pub const FORMAT_VERSION: u32 = 7;
/// Versions between the oldest loadable and this one that do not load
/// (5: the unreleased first citizens layout).
const UNLOADABLE_VERSIONS: [u32; 1] = [5];
/// Oldest version that still loads.
pub const OLDEST_LOADABLE_VERSION: u32 = 3;
/// Version of the extension block after the body (see the module docs).
/// 6: people on foot; 7: version 6 plus the roundabouts.
/// 8: version 7 plus buildings of several uses and the use each job is for;
/// 9: version 8 plus the town centre and trips by mode; 10: version 9 plus
/// where the roads changed since the walkers found their way; 11: version 10
/// plus building forms and the houses zone; 12: version 11 plus narrow and
/// pedestrian streets and squares; 13: version 12 plus the household cars,
/// where they stand and the car trips under way; 14: version 13 plus the
/// vehicles' classes and the cars people at zebras look at next; 16:
/// version 14 plus the city services (placed buildings, who lacks what,
/// water in towers, the day's bill). (15 is not written by this build.)
/// 17: version 16 plus the fields (air, noise, ground, land value) and the
/// happiness parts that come from them. 18: version 17 plus which lattices
/// are block grids and how their bands join (a load used to find them
/// again from the blocks, which a running town can differ from). 19:
/// version 18 plus which roads keep the reserve of saves from before road
/// widths (absent: all of them). 20: version 19 plus public transport (stops,
/// lines, their vehicles and riders, the day's fares and costs). 21: version
/// 20 plus fire, police and health (calls, runs, patients, damage, ruins,
/// crime, the stations' records) and their budget lines. 22: version 21 plus
/// refuse (when streets were emptied, rounds, landfills and bunkers). 23:
/// version 22 plus the map's size (written for maps larger than the standard
/// one only by the builds before schools). 24: version 23 plus schools
/// (pupils and their places, the days' figures).
pub const EXTENSION_VERSION: u32 = 24;

/// Every field of a [`Budget`], including those its own serde skips.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct BudgetRecord {
    residential_tax: i64,
    commercial_tax: i64,
    industrial_tax: i64,
    road_upkeep: i64,
    services: i64,
}

impl From<Budget> for BudgetRecord {
    fn from(b: Budget) -> Self {
        BudgetRecord {
            residential_tax: b.residential_tax,
            commercial_tax: b.commercial_tax,
            industrial_tax: b.industrial_tax,
            road_upkeep: b.road_upkeep,
            services: b.services,
        }
    }
}

impl From<BudgetRecord> for Budget {
    fn from(b: BudgetRecord) -> Self {
        Budget {
            residential_tax: b.residential_tax,
            commercial_tax: b.commercial_tax,
            industrial_tax: b.industrial_tax,
            road_upkeep: b.road_upkeep,
            services: b.services,
            services_income: 0,
            transit_fares: 0,
            transit_costs: 0,
        }
    }
}

/// Extension block, version 1. Append new fields only in a new version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV1 {
    /// `Economy::last_day`.
    last_day: BudgetRecord,
    /// `DaySummary::budget` of every `Economy::history` entry, in order.
    day_budgets: Vec<BudgetRecord>,
    /// `BuildingMeta::unreachable_since` of every building that has one.
    unreachable_since: Vec<(BuildingId, u64)>,
}

impl ExtensionV1 {
    pub(crate) fn of(w: &World) -> ExtensionV1 {
        ExtensionV1 {
            last_day: w.economy.last_day.into(),
            day_budgets: w.economy.history.iter().map(|d| d.budget.into()).collect(),
            unreachable_since: w
                .buildings
                .keys()
                .filter_map(|id| Some((id, w.growth.meta.get(id)?.unreachable_since?)))
                .collect(),
        }
    }

    pub(crate) fn restore(self, w: &mut World) {
        w.economy.last_day = self.last_day.into();
        for (d, b) in w.economy.history.iter_mut().zip(self.day_budgets) {
            d.budget = b.into();
        }
        for (id, t) in self.unreachable_since {
            if w.buildings.contains_key(id) {
                w.growth.meta.entry(id).unreachable_since = Some(t);
            }
        }
    }
}

/// Extension block, version 2: version 1 plus the junctions' minor-road
/// counters (`JunctionState::minor_*`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV2 {
    v1: ExtensionV1,
    junction_minor: Vec<(crate::NodeId, [u16; 3])>,
}

impl ExtensionV2 {
    pub(crate) fn of(w: &World) -> ExtensionV2 {
        ExtensionV2 {
            v1: ExtensionV1::of(w),
            junction_minor: w
                .traffic
                .junction_states
                .iter()
                .filter(|(_, j)| j.minor_minute > 0 || j.minor_peak_today > 0 || j.minor_peak_yesterday > 0)
                .map(|(n, j)| (n, [j.minor_minute, j.minor_peak_today, j.minor_peak_yesterday]))
                .collect(),
        }
    }

    pub(crate) fn restore(self, w: &mut World) {
        self.v1.restore(w);
        for (n, [m, t, y]) in self.junction_minor {
            if let Some(j) = w.traffic.junction_states.get_mut(n) {
                j.minor_minute = m;
                j.minor_peak_today = t;
                j.minor_peak_yesterday = y;
            }
        }
    }
}

/// Extension block, version 3: version 2 plus the traffic losses
/// (`Economy::traffic_today`, `last_day_traffic`), the journey times and
/// the households that gave up on their commute (`People::trip_times_*`,
/// `commute_moves_*`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV3 {
    v2: ExtensionV2,
    traffic_today: crate::economy::TrafficLoss,
    last_day_traffic: crate::economy::TrafficLoss,
    trip_times: [crate::people::TripTimes; 2],
    commute_moves: [crate::people::CommuteMoves; 2],
}

impl ExtensionV3 {
    pub(crate) fn of(w: &World) -> ExtensionV3 {
        ExtensionV3 {
            v2: ExtensionV2::of(w),
            traffic_today: w.economy.traffic_today,
            last_day_traffic: w.economy.last_day_traffic,
            trip_times: [w.people.trip_times_today, w.people.trip_times_yesterday],
            commute_moves: [w.people.commute_moves_today, w.people.commute_moves_yesterday],
        }
    }

    pub(crate) fn restore(self, w: &mut World) {
        self.v2.restore(w);
        w.economy.traffic_today = self.traffic_today;
        w.economy.last_day_traffic = self.last_day_traffic;
        [w.people.trip_times_today, w.people.trip_times_yesterday] = self.trip_times;
        [w.people.commute_moves_today, w.people.commute_moves_yesterday] = self.commute_moves;
    }
}

/// Extension block, version 4: version 3 plus the bent lattices of
/// curved roads (`Lattice::strip`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV4 {
    v3: ExtensionV3,
    strips: Vec<(u16, crate::zoning::Strip)>,
}

impl ExtensionV4 {
    pub(crate) fn of(w: &World) -> ExtensionV4 {
        ExtensionV4 {
            v3: ExtensionV3::of(w),
            strips: w
                .zoning
                .lattices()
                .filter_map(|(id, l)| Some((id.0, l.strip.clone()?)))
                .collect(),
        }
    }

    pub(crate) fn restore(self, w: &mut World) {
        self.v3.restore(w);
        for (id, st) in self.strips {
            if let Some(Some(l)) = w.zoning.lattices.get_mut(id as usize) {
                l.strip = Some(st);
                w.zoning.index.0.clear();
            }
        }
    }
}

/// Extension block, version 5: version 4 plus what traffic cost the city
/// on every booked day (`DaySummary::traffic` of each `Economy::history`
/// entry, in order) and the money credited ahead of today's booking
/// (`Economy::advanced_today`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV5 {
    v4: ExtensionV4,
    day_traffic: Vec<Option<crate::economy::TrafficLoss>>,
    /// `Economy::advanced_today`.
    advanced_today: i64,
}

impl ExtensionV5 {
    pub(crate) fn of(w: &World) -> ExtensionV5 {
        ExtensionV5 {
            v4: ExtensionV4::of(w),
            day_traffic: w.economy.history.iter().map(|d| d.traffic).collect(),
            advanced_today: w.economy.advanced_today,
        }
    }

    pub(crate) fn restore(self, w: &mut World) {
        self.v4.restore(w);
        for (d, t) in w.economy.history.iter_mut().zip(self.day_traffic) {
            d.traffic = t;
        }
        w.economy.advanced_today = self.advanced_today;
    }
}

/// Extension block, version 6: version 5 plus people on foot (the walkers
/// under way, the crossings' turn-taking timers by crossing, the day's
/// walking counts).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV6 {
    v5: ExtensionV5,
    walkers: Vec<(crate::CitizenId, crate::walk::Walker)>,
    timers: Vec<(crate::walk::CrossingKey, crate::walk::CrossTimers)>,
    stats: crate::walk::WalkStats,
    /// `walk::Walking::routes_for`.
    routes_for: u64,
}

impl ExtensionV6 {
    pub(crate) fn of(w: &World) -> ExtensionV6 {
        let net = &w.walking.net;
        ExtensionV6 {
            v5: ExtensionV5::of(w),
            walkers: w.walking.walkers.iter().map(|(k, v)| (*k, v.clone())).collect(),
            timers: net
                .crossings()
                .filter_map(|(i, c)| Some((c.key, *w.walking.timers.get(i as usize)?)))
                .filter(|(_, t)| *t != crate::walk::CrossTimers::default())
                .collect(),
            stats: w.walking.stats.clone(),
            routes_for: w.walking.routes_for,
        }
    }
}

/// Extension block, version 7: version 6 plus the roundabouts (node and
/// size; their geometry is rebuilt) and yesterday's roundabout upkeep.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV7 {
    v6: ExtensionV6,
    rings: Vec<(crate::NodeId, crate::roundabout::RoundaboutSize)>,
    roundabout_upkeep: [i64; 2],
}

impl ExtensionV7 {
    pub(crate) fn of(w: &World) -> ExtensionV7 {
        ExtensionV7 {
            v6: ExtensionV6::of(w),
            rings: w
                .traffic
                .junction_states
                .iter()
                .filter_map(|(n, j)| Some((n, j.ring?)))
                .collect(),
            roundabout_upkeep: [
                w.economy.last_day_costs.roundabouts,
                w.economy.last_day_costs.roundabout_count as i64,
            ],
        }
    }

    /// Everything but the walkers (they follow once the network is made
    /// for the roads and rings): returns their block.
    pub(crate) fn restore(mut self, w: &mut World) -> ExtensionV6 {
        std::mem::take(&mut self.v6.v5).restore(w);
        w.economy.last_day_costs.roundabouts = self.roundabout_upkeep[0];
        w.economy.last_day_costs.roundabout_count = self.roundabout_upkeep[1] as u32;
        crate::roundabout::restore(w, &self.rings);
        self.v6
    }
}

/// Extension block, version 8: version 7 plus the uses of buildings that
/// hold more than the body records (several uses, or a use other than
/// their zone's), and the use each worker works for where the workplace
/// has more than one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV8 {
    v7: ExtensionV7,
    uses: Vec<(BuildingId, crate::Uses)>,
    jobs: Vec<(crate::CitizenId, crate::Use)>,
}

impl ExtensionV8 {
    pub(crate) fn of(w: &World) -> ExtensionV8 {
        ExtensionV8 {
            v7: ExtensionV7::of(w),
            uses: w
                .buildings
                .iter()
                .filter_map(|(id, b)| Some((id, b.uses_beyond_body()?)))
                .collect(),
            jobs: w
                .citizens
                .iter()
                .filter_map(|(id, c)| {
                    let j = c.job?;
                    (Some(j.work) != default_work(w, j.workplace)).then_some((id, j.work))
                })
                .collect(),
        }
    }

    /// As version 7 (returns the walkers' block); uses before jobs.
    pub(crate) fn restore(self, w: &mut World) -> ExtensionV6 {
        for (id, u) in self.uses {
            if let Some(b) = w.buildings.get_mut(id) {
                b.uses = u;
            }
        }
        set_default_work(w);
        for (id, u) in self.jobs {
            if let Some(j) = w.citizens.get_mut(id).and_then(|c| c.job.as_mut()) {
                j.work = u;
            }
        }
        self.v7.restore(w)
    }
}

/// Extension block, version 9: version 8 plus the town centre (the cells and
/// buildings of `Zone::Mixed`, which the body writes as residential, and its
/// pending growth) and today's and yesterday's trips by mode.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV9 {
    v8: ExtensionV8,
    mixed_cells: Vec<crate::zoning::CellRef>,
    mixed_buildings: Vec<BuildingId>,
    acc_mixed: f32,
    modes: [[u32; 4]; 2],
}

impl ExtensionV9 {
    pub(crate) fn of(w: &World) -> ExtensionV9 {
        ExtensionV9 {
            v8: ExtensionV8::of(w),
            mixed_cells: w
                .zoning
                .cells()
                .filter(|(_, x)| x.zone == Some(crate::Zone::Mixed))
                .map(|(c, _)| c)
                .collect(),
            mixed_buildings: w
                .buildings
                .iter()
                .filter(|(_, b)| b.zone == crate::Zone::Mixed)
                .map(|(id, _)| id)
                .collect(),
            acc_mixed: w.growth.acc_mixed,
            modes: [w.people.modes_today, w.people.modes_yesterday],
        }
    }

    /// The town centre first (block 8's uses refer to its buildings), then
    /// as version 8.
    pub(crate) fn restore(self, w: &mut World) -> ExtensionV6 {
        for c in self.mixed_cells {
            if let Some(x) = w.zoning.cell_mut(c) {
                x.zone = Some(crate::Zone::Mixed);
            }
        }
        for id in self.mixed_buildings {
            if let Some(b) = w.buildings.get_mut(id) {
                b.zone = crate::Zone::Mixed;
            }
        }
        w.growth.acc_mixed = self.acc_mixed;
        [w.people.modes_today, w.people.modes_yesterday] = self.modes;
        self.v8.restore(w)
    }
}

/// Extension block, version 11: version 10 plus the forms of buildings
/// (detached, semi-detached, terrace, row, corner) that differ from what
/// their zone and level imply, and the houses zone (low-density housing).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV11 {
    v10: ExtensionV10,
    forms: Vec<(BuildingId, crate::Form)>,
    /// Houses (low-density housing): cells and buildings the body writes as
    /// town housing, and their pending growth.
    houses_cells: Vec<crate::zoning::CellRef>,
    houses_buildings: Vec<BuildingId>,
    acc_houses: f32,
}

impl ExtensionV11 {
    pub(crate) fn of(w: &World) -> ExtensionV11 {
        ExtensionV11 {
            v10: ExtensionV10::of(w),
            forms: w
                .buildings
                .iter()
                .filter(|(_, b)| b.form != crate::buildings::default_form(b.zone, b.level))
                .map(|(id, b)| (id, b.form))
                .collect(),
            houses_cells: w
                .zoning
                .cells()
                .filter(|(_, x)| x.zone == Some(crate::Zone::Houses))
                .map(|(c, _)| c)
                .collect(),
            houses_buildings: w
                .buildings
                .iter()
                .filter(|(_, b)| b.zone == crate::Zone::Houses)
                .map(|(id, _)| id)
                .collect(),
            acc_houses: w.growth.acc_houses,
        }
    }

    /// As version 10 (the walkers' block, and where the roads changed since
    /// they found their way into `redo`).
    pub(crate) fn restore(self, w: &mut World, redo: &mut Option<Vec<([f32; 2], [f32; 2])>>) -> ExtensionV6 {
        *redo = self.v10.walk_redo;
        let walking = self.v10.v9.restore(w);
        for c in self.houses_cells {
            if let Some(x) = w.zoning.cell_mut(c) {
                x.zone = Some(crate::Zone::Houses);
            }
        }
        for id in self.houses_buildings {
            if let Some(b) = w.buildings.get_mut(id) {
                b.zone = crate::Zone::Houses;
            }
        }
        w.growth.acc_houses = self.acc_houses;
        set_default_forms(w);
        for (id, f) in self.forms {
            if let Some(b) = w.buildings.get_mut(id) {
                b.form = f;
            }
        }
        walking
    }
}

/// Every building's form as its zone and level imply (saves before forms,
/// and the buildings block 10 does not list).
fn set_default_forms(w: &mut World) {
    for b in w.buildings.values_mut() {
        b.form = crate::buildings::default_form(b.zone, b.level);
    }
}

/// Extension block, version 12: version 11 plus the road kinds the body
/// writes as streets (narrow and pedestrian streets), by segment, as the
/// kind's index, and the cells of squares (written as residential).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV12 {
    v11: ExtensionV11,
    kinds: Vec<(crate::SegmentId, u8)>,
    squares: Vec<crate::zoning::CellRef>,
}

impl ExtensionV12 {
    pub(crate) fn of(w: &World) -> ExtensionV12 {
        use crate::RoadKind;
        ExtensionV12 {
            v11: ExtensionV11::of(w),
            kinds: w
                .roads
                .segments
                .iter()
                .filter_map(|(id, seg)| match seg.kind {
                    RoadKind::Narrow => Some((id, 3)),
                    RoadKind::Pedestrian => Some((id, 4)),
                    RoadKind::Ramp => Some((id, 5)),
                    _ => None,
                })
                .collect(),
            squares: w
                .zoning
                .cells()
                .filter(|(_, x)| x.zone == Some(crate::Zone::Square))
                .map(|(c, _)| c)
                .collect(),
        }
    }

    pub(crate) fn restore(self, w: &mut World, redo: &mut Option<Vec<([f32; 2], [f32; 2])>>) -> ExtensionV6 {
        use crate::RoadKind;
        for (id, k) in self.kinds {
            let kind = match k {
                3 => RoadKind::Narrow,
                4 => RoadKind::Pedestrian,
                5 => RoadKind::Ramp,
                _ => continue,
            };
            if let Some(seg) = w.roads.segments.get_mut(id)
                && seg.kind == RoadKind::Street
            {
                // Speed and capacity were saved as this kind's.
                seg.kind = kind;
            }
        }
        for c in self.squares {
            if let Some(x) = w.zoning.cell_mut(c) {
                x.zone = Some(crate::Zone::Square);
            }
        }
        // The junctions' arms name their road's kind.
        let roads = &w.roads;
        for j in w.traffic.junction_states.values_mut() {
            for a in &mut j.arms {
                if let Some(seg) = roads.segments.get(a.segment) {
                    a.kind = seg.kind;
                }
            }
        }
        self.v11.restore(w, redo)
    }
}

/// The use a worker of `workplace` works for when the save does not say:
/// its first workplace use.
fn default_work(w: &World, workplace: BuildingId) -> Option<crate::Use> {
    w.buildings.get(workplace)?.uses.work().next().map(|s| s.kind)
}

/// Every job's use as a save without block 8 implies.
fn set_default_work(w: &mut World) {
    let ids: Vec<crate::CitizenId> = w.citizens.keys().collect();
    for id in ids {
        let Some(j) = w.citizens[id].job else { continue };
        if let Some(u) = default_work(w, j.workplace)
            && let Some(job) = w.citizens[id].job.as_mut()
        {
            job.work = u;
        }
    }
}

/// Extension block, version 10: version 9 plus `walk::Walking::redo`
/// (where the roads changed since the walkers' routes were found), so a
/// world saved between a road edit and the next step finds the same
/// walkers' ways again as the one that was not saved.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV10 {
    v9: ExtensionV9,
    walk_redo: Option<Vec<([f32; 2], [f32; 2])>>,
}

impl ExtensionV10 {
    pub(crate) fn of(w: &World) -> ExtensionV10 {
        ExtensionV10 {
            v9: ExtensionV9::of(w),
            walk_redo: w.walking.redo.clone(),
        }
    }
}

/// Extension block, version 13: version 12 plus parking (every household car,
/// where it stands, the car trips drawn on the map under way, the counts).
/// Saves without it get their cars parked near home on the first step.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV13 {
    v12: ExtensionV12,
    parking: crate::parking::ParkingSave,
}

impl ExtensionV13 {
    pub(crate) fn of(w: &World) -> ExtensionV13 {
        ExtensionV13 {
            v12: ExtensionV12::of(w),
            parking: crate::parking::ParkingSave::of(w),
        }
    }
}

/// Extension block, version 14: version 13 plus the class of every vehicle
/// on the road (`traffic::VehicleClass`), and the cars people at zebras
/// look at next (`Derived::walk_lanes`, `walk_boxed`: where the cars were
/// when the last tick began, so a loaded world's walkers see what the
/// running one's would).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV14 {
    v13: ExtensionV13,
    classes: Vec<(crate::VehicleId, crate::VehicleClass)>,
    walk_lanes: Vec<(u32, crate::VehicleId)>,
    walk_boxed: Vec<(u32, crate::VehicleId)>,
}

impl ExtensionV14 {
    pub(crate) fn of(w: &World) -> ExtensionV14 {
        ExtensionV14 {
            v13: ExtensionV13::of(w),
            classes: w.vehicles.iter().map(|(id, v)| (id, v.class)).collect(),
            walk_lanes: w.cache.walk_lanes.clone(),
            walk_boxed: w.cache.walk_boxed.clone(),
        }
    }

    /// The classes and the zebras' cars (the rest is block 13's).
    fn restore_own(self, w: &mut World) {
        for (id, class) in self.classes {
            if let Some(v) = w.vehicles.get_mut(id) {
                v.class = class;
            }
        }
        // (Sorted by segment slot, as the walkers search them; cars no
        // longer there are skipped when read.)
        let sorted = |v: &[(u32, crate::VehicleId)]| v.windows(2).all(|p| p[0].0 <= p[1].0);
        if sorted(&self.walk_lanes) && sorted(&self.walk_boxed) {
            w.cache.walk_lanes = self.walk_lanes;
            w.cache.walk_boxed = self.walk_boxed;
        }
    }
}

/// Extension block, version 16: version 14 plus the city services
/// (`services::ServicesSave`: which buildings are placed and their funding,
/// what each building lacks and how long, water in towers, providers'
/// output, the networks at the last sharing-out, the day's bill, the
/// river), and the services' budget lines (`ServiceLines`) of yesterday
/// and of every booked day. Saves without it are cities with the highway
/// connection and no placed buildings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV16 {
    v14: ExtensionV14,
    services: crate::services::ServicesSave,
    last_day_lines: crate::economy::ServiceLines,
    day_lines: Vec<crate::economy::ServiceLines>,
}

impl ExtensionV16 {
    pub(crate) fn of(w: &World) -> ExtensionV16 {
        ExtensionV16 {
            v14: ExtensionV14::of(w),
            services: crate::services::ServicesSave::of(w),
            last_day_lines: w.economy.last_day_costs.lines,
            day_lines: w.economy.history.iter().map(|d| d.lines).collect(),
        }
    }

    /// The services' part (the rest is block 14's).
    fn restore_own(self, w: &mut World) {
        self.services.restore(w);
        w.economy.last_day_costs.lines = self.last_day_lines;
        w.economy.last_day.services_income = self.last_day_lines.export;
        for (d, l) in w.economy.history.iter_mut().zip(self.day_lines) {
            d.lines = l;
            d.budget.services_income = l.export;
        }
    }
}

/// Extension block, version 17: version 16 plus the fields (`fields::Fields`:
/// air, noise, ground pollution and land value, the air being made and the
/// sources of this cycle and the next), every citizen's happiness with
/// their surroundings and health (in citizen slot order, as bytes of
/// 1/250), and the city statistics' parts beyond the body's seven.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV17 {
    v16: ExtensionV16,
    fields: crate::fields::Fields,
    happiness: Vec<[u8; 2]>,
    avg_parts: Vec<f32>,
    unhappy_reasons: Vec<u32>,
    acc_parts: Vec<f64>,
}

/// A happiness part as the block keeps it.
fn part_byte(v: f32) -> u8 {
    libm::roundf(v.clamp(0.0, 1.0) * 250.0) as u8
}

impl ExtensionV17 {
    pub(crate) fn of(w: &World) -> ExtensionV17 {
        let s = &w.people.stats;
        ExtensionV17 {
            v16: ExtensionV16::of(w),
            fields: w.fields.clone(),
            happiness: w
                .citizens
                .values()
                .map(|c| [part_byte(c.happiness.surroundings), part_byte(c.happiness.health)])
                .collect(),
            avg_parts: s.avg_parts[7..].to_vec(),
            unhappy_reasons: s.unhappy_reasons[7..].to_vec(),
            acc_parts: w.people.stats_acc.extra_parts().to_vec(),
        }
    }

    /// The fields and the happiness parts (the rest is block 16's).
    fn restore_own(self, w: &mut World) {
        w.fields = self.fields;
        if self.happiness.len() == w.citizens.len() {
            for (c, [s, h]) in w.citizens.values_mut().zip(self.happiness) {
                c.happiness.surroundings = s as f32 / 250.0;
                c.happiness.health = h as f32 / 250.0;
            }
        }
        let st = &mut w.people.stats;
        for (o, v) in st.avg_parts[7..].iter_mut().zip(self.avg_parts) {
            *o = v;
        }
        for (o, v) in st.unhappy_reasons[7..].iter_mut().zip(self.unhappy_reasons) {
            *o = v;
        }
        w.people.stats_acc.set_extra_parts(&self.acc_parts);
    }
}

/// Extension block, version 18: version 17 plus the block grids
/// (`Zoning::face_lattices`) and how their bands join
/// (`Zoning::band_links`). Older saves find them again from the blocks
/// (`blocks::derive_faces`), which is right for every grid that still has
/// blocks; a running town also keeps the grid of a block whose roads have
/// gone while buildings stand on it, for when the roads come back (#118).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV18 {
    v17: ExtensionV17,
    face_lattices: Vec<u16>,
    band_links: Vec<(u16, crate::zoning::BandLink)>,
}

impl ExtensionV18 {
    pub(crate) fn of(w: &World) -> ExtensionV18 {
        ExtensionV18 {
            v17: ExtensionV17::of(w),
            face_lattices: w.zoning.face_lattices.iter().map(|l| l.0).collect(),
            band_links: w.zoning.band_links.iter().map(|(l, b)| (l.0, *b)).collect(),
        }
    }

    /// The block grids (the rest is block 17's).
    fn restore_own(self, w: &mut World) {
        use crate::zoning::LatticeId;
        w.zoning.face_lattices = self.face_lattices.into_iter().map(LatticeId).collect();
        w.zoning.band_links = self.band_links.into_iter().map(|(l, b)| (LatticeId(l), b)).collect();
    }
}

/// Extension block, version 19: version 18 plus the roads laid out under
/// the reserve of saves from before road widths
/// (`RoadSegment::legacy_reserve`). A save without it is such a save: every
/// road keeps that reserve, so the town loads with the lots it had.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV19 {
    v18: ExtensionV18,
    legacy_reserve: Vec<crate::SegmentId>,
}

impl ExtensionV19 {
    pub(crate) fn of(w: &World) -> ExtensionV19 {
        ExtensionV19 {
            v18: ExtensionV18::of(w),
            legacy_reserve: w
                .roads
                .segments
                .iter()
                .filter(|(_, s)| s.legacy_reserve)
                .map(|(id, _)| id)
                .collect(),
        }
    }

    /// The roads' reserves (the rest is block 18's).
    fn restore_own(self, w: &mut World) {
        for seg in w.roads.segments.values_mut() {
            seg.legacy_reserve = false;
        }
        for s in self.legacy_reserve {
            if let Some(seg) = w.roads.segments.get_mut(s) {
                seg.legacy_reserve = true;
            }
        }
    }
}

/// Extension block, version 20: version 19 plus public transport
/// (`transit::Transit`: stops, lines, the line vehicles and the riders), the
/// riders' journeys as they are (the body writes a ride as a trip without a
/// car arriving when due: the citizen, when it arrives, the vehicle they
/// are on), and the transit budget lines of yesterday and of every booked
/// day. Saves without it are cities without lines.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV20 {
    v19: ExtensionV19,
    transit: crate::transit::Transit,
    rides: Vec<(crate::CitizenId, Option<u64>, Option<crate::VehicleId>)>,
    last_day: crate::economy::TransitLines,
    days: Vec<crate::economy::TransitLines>,
}

impl ExtensionV20 {
    pub(crate) fn of(w: &World) -> ExtensionV20 {
        ExtensionV20 {
            v19: ExtensionV19::of(w),
            transit: w.transit.clone(),
            rides: w
                .citizens
                .iter()
                .filter_map(|(id, c)| match c.location {
                    crate::Location::Travelling(j) if j.mode == crate::TravelMode::Transit => {
                        Some((id, j.arrive_tick, j.vehicle))
                    }
                    _ => None,
                })
                .collect(),
            last_day: w.economy.last_day_costs.transit,
            days: w.economy.history.iter().map(|d| d.transit).collect(),
        }
    }

    /// Public transport (the rest is block 19's).
    fn restore_own(self, w: &mut World) {
        w.transit = self.transit;
        w.transit.cache.clear();
        for (id, arrive, vehicle) in self.rides {
            if let Some(c) = w.citizens.get_mut(id)
                && let crate::Location::Travelling(j) = &mut c.location
            {
                j.mode = crate::TravelMode::Transit;
                j.arrive_tick = arrive;
                j.vehicle = vehicle;
            }
        }
        let fix = |b: &mut crate::Budget, l: &crate::economy::TransitLines| {
            b.transit_fares = l.fares;
            b.transit_costs = l.costs();
        };
        w.economy.last_day_costs.transit = self.last_day;
        fix(&mut w.economy.last_day, &self.last_day);
        for (d, l) in w.economy.history.iter_mut().zip(self.days) {
            d.transit = l;
            fix(&mut d.budget, &l);
        }
    }
}

/// Extension block, version 21: version 20 plus fire, police and health
/// (`services::civic::CivicSave`: open calls, runs, patients, damaged
/// buildings, ruins, crime, the stations' records, the grace period), the
/// budget lines of the services that came later (`ServiceLines::civic`) of
/// yesterday and of every booked day. Saves without it are towns with no
/// stations, in a grace period of `CIVIC_GRACE_DAYS` from their load.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV21 {
    v20: ExtensionV20,
    civic: crate::services::civic::CivicSave,
    last_day_lines: [i64; 5],
    day_lines: Vec<[i64; 5]>,
}

impl ExtensionV21 {
    pub(crate) fn of(w: &World) -> ExtensionV21 {
        ExtensionV21 {
            v20: ExtensionV20::of(w),
            civic: crate::services::civic::CivicSave::of(w),
            last_day_lines: w.economy.last_day_costs.lines.civic,
            day_lines: w.economy.history.iter().map(|d| d.lines.civic).collect(),
        }
    }

    /// Its own part (the rest is block 20's).
    fn restore_own(self, w: &mut World) {
        self.civic.restore(w);
        w.economy.last_day_costs.lines.civic = self.last_day_lines;
        for (d, l) in w.economy.history.iter_mut().zip(self.day_lines) {
            d.lines.civic = l;
        }
    }
}

/// Extension block, version 22: version 21 plus refuse
/// (`services::waste::WasteSave`: when each street was emptied, when the
/// service began, rounds under way, what landfills hold and bunkers wait to
/// burn, what tips took today, the grid of overdue refuse, today's and
/// yesterday's figures). A save without it: refuse from its load on.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV22 {
    v21: ExtensionV21,
    waste: crate::services::waste::WasteSave,
}

impl ExtensionV22 {
    pub(crate) fn of(w: &World) -> ExtensionV22 {
        ExtensionV22 {
            v21: ExtensionV21::of(w),
            waste: crate::services::waste::WasteSave::of(w),
        }
    }
}

/// Extension block, version 23: version 22 plus the map's size, cells a
/// side (`World::map`). The builds before schools wrote it for maps larger
/// than the standard one only (a save of the standard map kept block 22); a
/// save without it is of the standard map.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV23 {
    v22: ExtensionV22,
    map_cells: i32,
}

impl ExtensionV23 {
    pub(crate) fn of(w: &World) -> ExtensionV23 {
        ExtensionV23 {
            v22: ExtensionV22::of(w),
            map_cells: w.map.cells(),
        }
    }
}

/// Extension block, version 24: version 23 plus schools
/// (`services::education::SchoolsSave`: every pupil's school, level, days
/// attended; today's and yesterday's figures). Citizens' education is in the
/// body. A save without it: no pupils, and its people get the education
/// newcomers bring.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExtensionV24 {
    v23: ExtensionV23,
    schools: crate::services::education::SchoolsSave,
}

impl ExtensionV24 {
    pub(crate) fn of(w: &World) -> ExtensionV24 {
        ExtensionV24 {
            v23: ExtensionV23::of(w),
            schools: crate::services::education::SchoolsSave::of(w),
        }
    }
}

/// The grace period of a town without fire, police and health, ticks.
fn civic_grace_ticks() -> u64 {
    crate::balance::CIVIC_GRACE_DAYS as u64 * crate::balance::TICKS_PER_DAY as u64
}

/// The map a save's extension block (`rest`, after the body) says, read
/// before anything else is checked: the standard map without block 23.
fn map_of(rest: &[u8]) -> Result<crate::MapSize, Corruption> {
    let Ok((v @ (23u32 | 24), b)) = postcard::take_from_bytes::<u32>(rest) else {
        return Ok(crate::MapSize::STANDARD);
    };
    let part = SavePart::Extension(v);
    let e = if v == 24 {
        postcard::from_bytes::<ExtensionV24>(b).map(|e| e.v23)
    } else {
        postcard::from_bytes::<ExtensionV23>(b)
    }
    .map_err(|e| Corruption::new(part, Damage::Unreadable, e.to_string()))?;
    crate::MapSize::new(e.map_cells).ok_or_else(|| {
        Corruption::new(
            part,
            Damage::Roads,
            format!("a map of {} cells a side, which no build makes", e.map_cells),
        )
    })
}

/// Everything of a block of version 17 (returns the walkers' block).
fn restore_v17(mut e: ExtensionV17, w: &mut World, walk_redo: &mut Option<Vec<([f32; 2], [f32; 2])>>) -> ExtensionV6 {
    let v16 = std::mem::take(&mut e.v16);
    let walking = restore_v16(v16, w, walk_redo);
    e.restore_own(w);
    walking
}

/// Everything of a block of version 16 (returns the walkers' block).
fn restore_v16(e: ExtensionV16, w: &mut World, walk_redo: &mut Option<Vec<([f32; 2], [f32; 2])>>) -> ExtensionV6 {
    let ExtensionV16 {
        v14,
        services,
        last_day_lines,
        day_lines,
    } = e;
    let walking = restore_v14(v14, w, walk_redo);
    ExtensionV16 {
        v14: ExtensionV14::default(),
        services,
        last_day_lines,
        day_lines,
    }
    .restore_own(w);
    walking
}

/// Everything of a block of version 14 (returns the walkers' block).
fn restore_v14(e: ExtensionV14, w: &mut World, walk_redo: &mut Option<Vec<([f32; 2], [f32; 2])>>) -> ExtensionV6 {
    let ExtensionV14 {
        v13,
        classes,
        walk_lanes,
        walk_boxed,
    } = e;
    let walking = v13.v12.restore(w, walk_redo);
    v13.parking.restore(w);
    ExtensionV14 {
        v13: ExtensionV13::default(),
        classes,
        walk_lanes,
        walk_boxed,
    }
    .restore_own(w);
    walking
}

/// Saves from before vehicle classes: each vehicle on the road gets the
/// class its trip would get now.
fn restore_classes(w: &mut World) {
    let ids: Vec<crate::VehicleId> = w.vehicles.keys().collect();
    for id in ids {
        let class = match w.traffic.trips.get(id) {
            Some(t) => {
                crate::traffic::class_for(w, t.purpose, t.from, t.to, t.citizen.or(t.owner), w.vehicles[id].seed)
            }
            None => crate::VehicleClass::Car,
        };
        w.vehicles[id].class = class;
    }
}

/// Blocks before version 5 kept the traffic loss of the last booked day
/// only (`Economy::last_day_traffic`): it goes to that day, the days
/// before stay empty.
fn restore_last_day_traffic(w: &mut World) {
    let t = w.economy.last_day_traffic;
    if let Some(d) = w.economy.history.last_mut()
        && t != crate::economy::TrafficLoss::default()
    {
        d.traffic = Some(t);
    }
}

/// Derived fields that are not stored at all, recomputed exactly as
/// `stats::update` computes them.
fn restore_derived(w: &mut World) {
    let (_, _, workforce) = crate::stats::labour(w);
    let mixed = w.buildings.values().filter(|b| b.zone == crate::Zone::Mixed).count() as u32;
    let houses = w.buildings.values().filter(|b| b.zone == crate::Zone::Houses).count() as u32;
    let placed = w.buildings.values().filter(|b| b.is_placed()).count() as u32;
    let s = &mut w.stats;
    s.buildings_placed = placed;
    s.buildings_mixed = mixed;
    s.buildings_houses = houses;
    s.workforce = workforce;
    s.vacant_jobs = s.jobs.saturating_sub(s.employed);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// Not a CitySim save.
    BadMagic,
    UnsupportedVersion(u32),
    /// A damaged file: which part, what is wrong ([`Corruption`]).
    Corrupt(Corruption),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::BadMagic => write!(f, "not a CitySim save file"),
            LoadError::UnsupportedVersion(v) => write!(f, "unsupported save version {v}"),
            LoadError::Corrupt(e) => write!(f, "damaged save: {e}"),
        }
    }
}

impl From<Corruption> for LoadError {
    fn from(c: Corruption) -> LoadError {
        LoadError::Corrupt(c)
    }
}

impl std::error::Error for LoadError {}

pub(crate) fn save(world: &World) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 * 1024);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    let body = postcard::to_stdvec(world).expect("World is always serialisable");
    out.extend_from_slice(&body);
    let ext = postcard::to_stdvec(&(EXTENSION_VERSION, ExtensionV24::of(world))).expect("serialisable");
    out.extend_from_slice(&ext);
    out
}

/// A save of `w` as format `format` (6 or 7, which share the body) with
/// extension block version `ext` (1 to [`EXTENSION_VERSION`], 0 for none):
/// the files earlier builds wrote, for tests that load them.
#[doc(hidden)]
pub fn save_with_extension(w: &World, format: u32, ext: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 * 1024);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&postcard::to_stdvec(w).expect("World is always serialisable"));
    let block = match ext {
        0 => None,
        1 => postcard::to_stdvec(&(1u32, ExtensionV1::of(w))).ok(),
        2 => postcard::to_stdvec(&(2u32, ExtensionV2::of(w))).ok(),
        3 => postcard::to_stdvec(&(3u32, ExtensionV3::of(w))).ok(),
        4 => postcard::to_stdvec(&(4u32, ExtensionV4::of(w))).ok(),
        5 => postcard::to_stdvec(&(5u32, ExtensionV5::of(w))).ok(),
        6 => postcard::to_stdvec(&(6u32, ExtensionV6::of(w))).ok(),
        7 => postcard::to_stdvec(&(7u32, ExtensionV7::of(w))).ok(),
        8 => postcard::to_stdvec(&(8u32, ExtensionV8::of(w))).ok(),
        9 => postcard::to_stdvec(&(9u32, ExtensionV9::of(w))).ok(),
        10 => postcard::to_stdvec(&(10u32, ExtensionV10::of(w))).ok(),
        11 => postcard::to_stdvec(&(11u32, ExtensionV11::of(w))).ok(),
        12 => postcard::to_stdvec(&(12u32, ExtensionV12::of(w))).ok(),
        13 => postcard::to_stdvec(&(13u32, ExtensionV13::of(w))).ok(),
        14 | 15 => postcard::to_stdvec(&(14u32, ExtensionV14::of(w))).ok(),
        16 => postcard::to_stdvec(&(16u32, ExtensionV16::of(w))).ok(),
        17 => postcard::to_stdvec(&(17u32, ExtensionV17::of(w))).ok(),
        18 => postcard::to_stdvec(&(18u32, ExtensionV18::of(w))).ok(),
        19 => postcard::to_stdvec(&(19u32, ExtensionV19::of(w))).ok(),
        20 => postcard::to_stdvec(&(20u32, ExtensionV20::of(w))).ok(),
        21 => postcard::to_stdvec(&(21u32, ExtensionV21::of(w))).ok(),
        22 => postcard::to_stdvec(&(22u32, ExtensionV22::of(w))).ok(),
        23 => postcard::to_stdvec(&(23u32, ExtensionV23::of(w))).ok(),
        _ => postcard::to_stdvec(&(EXTENSION_VERSION, ExtensionV24::of(w))).ok(),
    };
    out.extend_from_slice(&block.unwrap_or_default());
    out
}

/// Where the extension block starts in a save of format 6 or 7 (the length
/// of magic, version and body), for tests that damage the block.
#[doc(hidden)]
pub fn body_end(bytes: &[u8]) -> Option<usize> {
    let rest = bytes.get(8..)?;
    let (_, tail): (World, &[u8]) = postcard::take_from_bytes(rest).ok()?;
    Some(bytes.len() - tail.len())
}

/// The world as a save file holds it: the body decoded (formats 3 and 4
/// through their frozen types) and nothing a load re-derives or checks,
/// for tests that compare a town before and after loading.
#[doc(hidden)]
pub fn as_written(bytes: &[u8]) -> Result<World, LoadError> {
    if bytes.len() < 8 || &bytes[..4] != MAGIC {
        return Err(LoadError::BadMagic);
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    let corrupt = |e: postcard::Error| Corruption::new(SavePart::Body, Damage::Unreadable, e.to_string());
    Ok(match version {
        3 => postcard::take_from_bytes::<v3::WorldV3>(&bytes[8..])
            .map_err(corrupt)?
            .0
            .upgrade(),
        4 => postcard::take_from_bytes::<v4::WorldV4>(&bytes[8..])
            .map_err(corrupt)?
            .0
            .upgrade(),
        6 | 7 => {
            let (mut w, rest) = postcard::take_from_bytes::<World>(&bytes[8..]).map_err(corrupt)?;
            // The bent lattices travel in the block (4 on).
            for (id, st) in written_strips(rest).unwrap_or_default() {
                if let Some(Some(l)) = w.zoning.lattices.get_mut(id as usize) {
                    l.strip = Some(st);
                }
            }
            w.zoning.index.0.clear();
            w
        }
        v => return Err(LoadError::UnsupportedVersion(v)),
    })
}

/// The strips an extension block holds (blocks 4 on).
fn written_strips(rest: &[u8]) -> Option<Vec<(u16, crate::zoning::Strip)>> {
    let (v, b): (u32, &[u8]) = postcard::take_from_bytes(rest).ok()?;
    let e4 = match v {
        4 => postcard::from_bytes::<ExtensionV4>(b).ok()?,
        5 => postcard::from_bytes::<ExtensionV5>(b).ok()?.v4,
        6 => postcard::from_bytes::<ExtensionV6>(b).ok()?.v5.v4,
        7 => postcard::from_bytes::<ExtensionV7>(b).ok()?.v6.v5.v4,
        8 => postcard::from_bytes::<ExtensionV8>(b).ok()?.v7.v6.v5.v4,
        9 => postcard::from_bytes::<ExtensionV9>(b).ok()?.v8.v7.v6.v5.v4,
        10 => postcard::from_bytes::<ExtensionV10>(b).ok()?.v9.v8.v7.v6.v5.v4,
        11 => postcard::from_bytes::<ExtensionV11>(b).ok()?.v10.v9.v8.v7.v6.v5.v4,
        12 => postcard::from_bytes::<ExtensionV12>(b).ok()?.v11.v10.v9.v8.v7.v6.v5.v4,
        13 => {
            postcard::from_bytes::<ExtensionV13>(b)
                .ok()?
                .v12
                .v11
                .v10
                .v9
                .v8
                .v7
                .v6
                .v5
                .v4
        }
        14 => {
            postcard::from_bytes::<ExtensionV14>(b)
                .ok()?
                .v13
                .v12
                .v11
                .v10
                .v9
                .v8
                .v7
                .v6
                .v5
                .v4
        }
        16 => {
            postcard::from_bytes::<ExtensionV16>(b)
                .ok()?
                .v14
                .v13
                .v12
                .v11
                .v10
                .v9
                .v8
                .v7
                .v6
                .v5
                .v4
        }
        17 => {
            postcard::from_bytes::<ExtensionV17>(b)
                .ok()?
                .v16
                .v14
                .v13
                .v12
                .v11
                .v10
                .v9
                .v8
                .v7
                .v6
                .v5
                .v4
        }
        18..=24 => {
            let e = match v {
                24 => postcard::from_bytes::<ExtensionV24>(b).ok()?.v23.v22.v21.v20.v19.v18,
                23 => postcard::from_bytes::<ExtensionV23>(b).ok()?.v22.v21.v20.v19.v18,
                22 => postcard::from_bytes::<ExtensionV22>(b).ok()?.v21.v20.v19.v18,
                21 => postcard::from_bytes::<ExtensionV21>(b).ok()?.v20.v19.v18,
                20 => postcard::from_bytes::<ExtensionV20>(b).ok()?.v19.v18,
                19 => postcard::from_bytes::<ExtensionV19>(b).ok()?.v18,
                _ => postcard::from_bytes::<ExtensionV18>(b).ok()?,
            };
            e.v17.v16.v14.v13.v12.v11.v10.v9.v8.v7.v6.v5.v4
        }
        _ => return None,
    };
    Some(e4.strips)
}

/// What a load did to fit an older save to today's rules (all zero and
/// `false` for a save of this build, which loads as it was saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    /// The file's format version and extension block (0: none).
    pub format: u32,
    pub block: u32,
    /// Roads whose zoning blocks were laid out again (a format-6 save, or a
    /// format-7 save from before block grids): zones moved onto the new
    /// cells.
    pub roads_rezoned: usize,
    /// Buildings moved onto the lots of the new cells under their front.
    pub buildings_moved: u32,
    /// Buildings no new lot fitted: they stand where they stood.
    pub buildings_kept: u32,
    /// Format-3 buildings in a second row merged into the lot in front.
    pub buildings_merged: u32,
    /// Empty buildings of a newer build's catalogue (read through an older
    /// block) taken down.
    pub buildings_removed: u32,
    /// Residents, money, goods and cars generated for households of a
    /// format older than 5.
    pub people_generated: bool,
    /// Vehicles given the class their trip would choose (a block older than
    /// 14).
    pub classes_given: bool,
    /// People on foot the file holds no walker for, their walk timed off
    /// screen.
    pub walks_timed: u32,
}

impl LoadReport {
    /// Did the load change anything the file holds?
    pub fn changed(&self) -> bool {
        *self
            != LoadReport {
                format: self.format,
                block: self.block,
                ..LoadReport::default()
            }
    }

    /// What was done, in a few words for the player (`None`: nothing).
    pub fn summary(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if self.roads_rezoned > 0 {
            let mut s = format!("zoning laid out again along {} roads", self.roads_rezoned);
            if self.buildings_moved > 0 {
                s += &format!(", {} buildings moved onto the new lots", self.buildings_moved);
            }
            parts.push(s);
        }
        if self.buildings_merged > 0 {
            parts.push(format!(
                "{} back-row buildings joined to the lot in front",
                self.buildings_merged
            ));
        }
        if self.buildings_removed > 0 {
            parts.push(format!(
                "{} empty buildings of a newer version taken down",
                self.buildings_removed
            ));
        }
        if self.people_generated {
            parts.push("residents, money and cars filled in".into());
        }
        if parts.is_empty() {
            return None;
        }
        Some(format!("Saved by an older version: {}.", parts.join("; ")))
    }
}

pub(crate) fn load(bytes: &[u8]) -> Result<World, LoadError> {
    load_reporting(bytes).map(|(w, _)| w)
}

pub(crate) fn load_reporting(bytes: &[u8]) -> Result<(World, LoadReport), LoadError> {
    if bytes.len() < 8 || &bytes[..4] != MAGIC {
        return Err(LoadError::BadMagic);
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if !(OLDEST_LOADABLE_VERSION..=FORMAT_VERSION).contains(&version) || UNLOADABLE_VERSIONS.contains(&version) {
        return Err(LoadError::UnsupportedVersion(version));
    }
    let _p = crate::prof::span("load");
    let mut report = LoadReport {
        format: version,
        ..LoadReport::default()
    };
    let corrupt = |e: postcard::Error| Corruption::new(SavePart::Body, Damage::Unreadable, e.to_string());
    let decode = crate::prof::span("load.decode");
    let (mut world, rest): (World, &[u8]) = match version {
        3 => {
            let (old, rest): (v3::WorldV3, &[u8]) = postcard::take_from_bytes(&bytes[8..]).map_err(corrupt)?;
            (old.upgrade(), rest)
        }
        4 => {
            let (old, rest): (v4::WorldV4, &[u8]) = postcard::take_from_bytes(&bytes[8..]).map_err(corrupt)?;
            (old.upgrade(), rest)
        }
        _ => postcard::take_from_bytes(&bytes[8..]).map_err(corrupt)?,
    };
    drop(decode);
    // The map's size first (block 23): every check below is against it.
    world.set_map(map_of(rest)?);
    // Every road keeps the reserve of saves from before road widths unless
    // block 18 says otherwise.
    for seg in world.roads.segments.values_mut() {
        seg.legacy_reserve = true;
    }
    {
        let _p = crate::prof::span("load.check");
        check::structure(&world, version)?;
    }
    // Jobs are for their workplace's first use unless block 8 says more.
    set_default_work(&mut world);
    let ext = crate::prof::span("load.extension");
    let mut walking: Option<ExtensionV6> = None;
    let mut walk_redo: Option<Vec<([f32; 2], [f32; 2])>> = None;
    let mut classes = false;
    let mut had_services = false;
    let mut grids = false;
    let mut had_civic = false;
    let mut had_waste = false;
    let mut had_schools = false;
    if !rest.is_empty() {
        let (ext_version, rest): (u32, &[u8]) = postcard::take_from_bytes(rest)
            .map_err(|e| Corruption::new(SavePart::Extension(0), Damage::Unreadable, e.to_string()))?;
        report.block = ext_version;
        // A newer block than this build knows: keep the defaults.
        let part = SavePart::Extension(ext_version);
        let bad = |e: postcard::Error| Corruption::new(part, Damage::Unreadable, e.to_string());
        if (1..=EXTENSION_VERSION).contains(&ext_version) {
            check_extension(&world, ext_version, rest, part)?;
        }
        match ext_version {
            1 => postcard::from_bytes::<ExtensionV1>(rest)
                .map_err(bad)?
                .restore(&mut world),
            2 => postcard::from_bytes::<ExtensionV2>(rest)
                .map_err(bad)?
                .restore(&mut world),
            3 => {
                postcard::from_bytes::<ExtensionV3>(rest)
                    .map_err(bad)?
                    .restore(&mut world);
                restore_last_day_traffic(&mut world);
            }
            4 => {
                postcard::from_bytes::<ExtensionV4>(rest)
                    .map_err(bad)?
                    .restore(&mut world);
                restore_last_day_traffic(&mut world);
            }
            5 => postcard::from_bytes::<ExtensionV5>(rest)
                .map_err(bad)?
                .restore(&mut world),
            6 => {
                let mut e = postcard::from_bytes::<ExtensionV6>(rest).map_err(bad)?;
                std::mem::take(&mut e.v5).restore(&mut world);
                walking = Some(e);
            }
            7 => {
                let e = postcard::from_bytes::<ExtensionV7>(rest).map_err(bad)?;
                walking = Some(e.restore(&mut world));
            }
            8 => {
                let e = postcard::from_bytes::<ExtensionV8>(rest).map_err(bad)?;
                walking = Some(e.restore(&mut world));
            }
            9 => {
                let e = postcard::from_bytes::<ExtensionV9>(rest).map_err(bad)?;
                walking = Some(e.restore(&mut world));
                set_default_forms(&mut world);
            }
            10 => {
                let e = postcard::from_bytes::<ExtensionV10>(rest).map_err(bad)?;
                walk_redo = e.walk_redo;
                walking = Some(e.v9.restore(&mut world));
                set_default_forms(&mut world);
            }
            11 => {
                let e = postcard::from_bytes::<ExtensionV11>(rest).map_err(bad)?;
                walking = Some(e.restore(&mut world, &mut walk_redo));
            }
            12 => {
                let e = postcard::from_bytes::<ExtensionV12>(rest).map_err(bad)?;
                walking = Some(e.restore(&mut world, &mut walk_redo));
            }
            13 => {
                let e = postcard::from_bytes::<ExtensionV13>(rest).map_err(bad)?;
                walking = Some(e.v12.restore(&mut world, &mut walk_redo));
                e.parking.restore(&mut world);
            }
            14 => {
                let e = postcard::from_bytes::<ExtensionV14>(rest).map_err(bad)?;
                walking = Some(restore_v14(e, &mut world, &mut walk_redo));
                classes = true;
            }
            16 => {
                let e = postcard::from_bytes::<ExtensionV16>(rest).map_err(bad)?;
                walking = Some(restore_v16(e, &mut world, &mut walk_redo));
                classes = true;
                had_services = true;
            }
            17 => {
                let e = postcard::from_bytes::<ExtensionV17>(rest).map_err(bad)?;
                walking = Some(restore_v17(e, &mut world, &mut walk_redo));
                classes = true;
                had_services = true;
            }
            18 => {
                let mut e = postcard::from_bytes::<ExtensionV18>(rest).map_err(bad)?;
                let v17 = std::mem::take(&mut e.v17);
                walking = Some(restore_v17(v17, &mut world, &mut walk_redo));
                e.restore_own(&mut world);
                classes = true;
                had_services = true;
                grids = true;
            }
            19 => {
                let mut e = postcard::from_bytes::<ExtensionV19>(rest).map_err(bad)?;
                let mut v18 = std::mem::take(&mut e.v18);
                let v17 = std::mem::take(&mut v18.v17);
                walking = Some(restore_v17(v17, &mut world, &mut walk_redo));
                v18.restore_own(&mut world);
                e.restore_own(&mut world);
                classes = true;
                had_services = true;
                grids = true;
            }
            20 => {
                let mut e = postcard::from_bytes::<ExtensionV20>(rest).map_err(bad)?;
                let mut v19 = std::mem::take(&mut e.v19);
                let mut v18 = std::mem::take(&mut v19.v18);
                let v17 = std::mem::take(&mut v18.v17);
                walking = Some(restore_v17(v17, &mut world, &mut walk_redo));
                v18.restore_own(&mut world);
                v19.restore_own(&mut world);
                e.restore_own(&mut world);
                classes = true;
                had_services = true;
                grids = true;
            }
            21 => {
                let mut e = postcard::from_bytes::<ExtensionV21>(rest).map_err(bad)?;
                let mut v20 = std::mem::take(&mut e.v20);
                let mut v19 = std::mem::take(&mut v20.v19);
                let mut v18 = std::mem::take(&mut v19.v18);
                let v17 = std::mem::take(&mut v18.v17);
                walking = Some(restore_v17(v17, &mut world, &mut walk_redo));
                v18.restore_own(&mut world);
                v19.restore_own(&mut world);
                v20.restore_own(&mut world);
                e.restore_own(&mut world);
                classes = true;
                had_services = true;
                grids = true;
                had_civic = true;
            }
            22..=24 => {
                let (mut e, schools) = match ext_version {
                    24 => {
                        let x = postcard::from_bytes::<ExtensionV24>(rest).map_err(bad)?;
                        (x.v23.v22, Some(x.schools))
                    }
                    23 => (postcard::from_bytes::<ExtensionV23>(rest).map_err(bad)?.v22, None),
                    _ => (postcard::from_bytes::<ExtensionV22>(rest).map_err(bad)?, None),
                };
                let mut v21 = std::mem::take(&mut e.v21);
                let mut v20 = std::mem::take(&mut v21.v20);
                let mut v19 = std::mem::take(&mut v20.v19);
                let mut v18 = std::mem::take(&mut v19.v18);
                let v17 = std::mem::take(&mut v18.v17);
                walking = Some(restore_v17(v17, &mut world, &mut walk_redo));
                v18.restore_own(&mut world);
                v19.restore_own(&mut world);
                v20.restore_own(&mut world);
                v21.restore_own(&mut world);
                e.waste.restore(&mut world);
                if let Some(x) = schools {
                    x.restore(&mut world);
                    had_schools = true;
                }
                classes = true;
                had_services = true;
                grids = true;
                had_civic = true;
                had_waste = true;
            }
            _ => {}
        }
    }
    // (What the blocks put back keeps the map too.)
    let map = world.map;
    world.set_map(map);
    if !classes {
        restore_classes(&mut world);
        report.classes_given = !world.vehicles.is_empty();
    }
    // A town saved before fire, police and health: a grace period from now.
    if !had_civic {
        world.services.civic.grace_until = world.time.tick.saturating_add(civic_grace_ticks());
    }
    crate::services::refresh_carers(&mut world);
    // A town saved before refuse: its bins fill from now.
    if !had_waste {
        world.services.waste.epoch = world.time.tick;
    }
    // A town saved before schools: its people bring their education.
    if !had_schools {
        crate::services::education::educate_older_save(&mut world);
    }
    // A newer build's placed buildings read through an older block: empty
    // buildings no zone grows. The town is one without placed buildings.
    // (Formats 3 and 4: once their people are adopted, below.)
    if !had_services && version >= 5 {
        report.buildings_removed += remove_empty_buildings(&mut world);
    }
    drop(ext);
    {
        let _p = crate::prof::span("load.derived");
        restore_derived(&mut world);
        world.roads.refresh_tables();
    }
    {
        // Junctions saved before turn pockets: today's geometry. Then every
        // junction state made for these roads (formats 3 and 4 have none
        // yet), whatever the file holds besides: the walking network would
        // make them on its way, and a format-4 town without walkers, saved
        // again, must load as it was.
        let _p = crate::prof::span("load.junctions");
        crate::traffic::upgrade_junction_geometry(&mut world);
        crate::traffic::sync_junctions(&mut world);
    }
    {
        let _p = crate::prof::span("load.cache");
        world.cache.ensure_roads(&world.roads, world.versions.roads);
        world.cache.ensure_zoning(&world.zoning);
    }
    // Block grids (block 18 on): as saved. Older saves: found again, and
    // made where a save from before them has per-road lattices.
    let faces = crate::prof::span("load.faces");
    if version >= 7 && !grids {
        let r = crate::blocks::derive_faces(&mut world);
        if r.roads > 0 {
            world.cache.ensure_zoning(&world.zoning);
        }
        (report.roads_rezoned, report.buildings_moved, report.buildings_kept) = (r.roads, r.moved, r.left);
    }
    drop(faces);
    if version == 6 {
        // Zoning blocks of the version-6 kind (two rows, straight blocks
        // along curves): made again the current way; zones move onto the
        // new cells and buildings onto the new lots where they fit.
        let r = crate::blocks::renew_all(&mut world);
        world.cache.ensure_zoning(&world.zoning);
        (report.roads_rezoned, report.buildings_moved, report.buildings_kept) = (r.roads, r.moved, r.left);
    }
    if version == 3 {
        report.buildings_merged = crate::lots::convert_legacy_lots(&mut world);
    }
    if version < 5 {
        upgrade_people(&mut world);
        report.people_generated = true;
        if !had_services {
            report.buildings_removed += remove_empty_buildings(&mut world);
            crate::stats::update(&mut world);
        }
    }
    // People on foot: the network for these roads, then the walkers under
    // way (older saves: their walks stay timed off screen).
    if let Some(e) = walking {
        let _p = crate::prof::span("load.walking");
        crate::walk::restore(&mut world, e.walkers, e.timers, e.stats, e.routes_for);
    }
    // Walks on the map whose walker the file does not hold (a block older
    // than 6) are timed off screen.
    let lost: Vec<crate::CitizenId> = world
        .citizens
        .iter()
        .filter(|(id, c)| {
            matches!(c.location, crate::citizens::Location::Travelling(j)
                if j.mode == crate::citizens::TravelMode::Walking && j.arrive_tick.is_none())
                && crate::walk::walker_of(&world, *id).is_none()
        })
        .map(|(id, _)| id)
        .collect();
    report.walks_timed += lost.len() as u32;
    for id in lost {
        crate::day::continue_off_screen(&mut world, id);
    }
    // Drivers on foot to or from their car whose car trip the file does not
    // hold (a block older than 13): their walk dropped, timed off screen.
    let car_walks: Vec<crate::CitizenId> = world
        .citizens
        .iter()
        .filter(|(id, c)| {
            matches!(c.location, crate::citizens::Location::Travelling(j)
                if j.mode == crate::citizens::TravelMode::Driving && j.vehicle.is_none() && j.arrive_tick.is_none())
                && !world.traffic.pending.iter().any(|d| d.citizen == Some(*id))
                && !crate::parking::on_foot(&world, *id)
        })
        .map(|(id, _)| id)
        .collect();
    report.walks_timed += car_walks.len() as u32;
    for id in car_walks {
        world.walking.walkers.remove(&id);
        crate::day::continue_off_screen(&mut world, id);
    }
    // The walkers' pending ways: as saved, or nothing pending when they
    // were found on these roads (an older save between an edit and the
    // next step: all are found again).
    world.walking.redo = match walk_redo {
        Some(r) => Some(r),
        None if world.walking.routes_for == world.versions.roads => Some(Vec::new()),
        None => None,
    };
    {
        // Derived state built now rather than on the first step or edit
        // (the same content whenever it is built).
        let _p = crate::prof::span("load.warm");
        crate::traffic::remember_junction_inputs(&mut world);
        // The movements' arc tables first: everything after samples poses
        // along them.
        for j in world.traffic.junction_states.values_mut() {
            j.restore_caches();
        }
        crate::drive::ensure_tables(&mut world);
        // (The buildings' index: edits keep it from here.)
        crate::spatial::largest_lot(&world);
        // The tables of the junctions vehicles are in or coming to, worked
        // out now side by side (the first steps ask for them); every other
        // junction's the first time the driving step asks (most junctions
        // see few kinds of vehicle, many none for hours).
        let mut near: Vec<crate::NodeId> = Vec::new();
        for v in world.vehicles.values() {
            near.extend(v.junction.map(|jm| jm.node));
            if let Some(seg) = v.segment.and_then(|s| world.roads.segments.get(s)) {
                near.push(if v.forward { seg.b } else { seg.a });
            }
        }
        near.sort_unstable();
        near.dedup();
        crate::junction::warm_tables(&world.traffic.junction_states, &near);
    }
    {
        let _p = crate::prof::span("load.check_settled");
        check::settled(&world)?;
    }
    Ok((world, report))
}

/// Pending growth events of a zone kept in a block: a small count (a
/// non-finite one would stall the zone's growth for good).
fn growth_ok(acc: f32, part: SavePart) -> Result<(), Corruption> {
    if acc.is_finite() && (-1.0..=4.0).contains(&acc) {
        Ok(())
    } else {
        Err(Corruption::new(
            part,
            Damage::Unreadable,
            format!("pending growth {acc}"),
        ))
    }
}

/// The parts of an extension block that are put into the world as they
/// are (strips, rings, walkers), checked before they are.
fn check_extension(w: &World, version: u32, bytes: &[u8], part: SavePart) -> Result<(), Corruption> {
    let read = |e: postcard::Error| Corruption::new(part, Damage::Unreadable, e.to_string());
    let (strips, rings, walkers) = match version {
        4 => (
            postcard::from_bytes::<ExtensionV4>(bytes).map_err(read)?.strips,
            Vec::new(),
            Vec::new(),
        ),
        5 => (
            postcard::from_bytes::<ExtensionV5>(bytes).map_err(read)?.v4.strips,
            Vec::new(),
            Vec::new(),
        ),
        6 => {
            let e = postcard::from_bytes::<ExtensionV6>(bytes).map_err(read)?;
            (e.v5.v4.strips, Vec::new(), e.walkers)
        }
        7 => {
            let e = postcard::from_bytes::<ExtensionV7>(bytes).map_err(read)?;
            (e.v6.v5.v4.strips, e.rings, e.v6.walkers)
        }
        8 => {
            let e = postcard::from_bytes::<ExtensionV8>(bytes).map_err(read)?.v7;
            (e.v6.v5.v4.strips, e.rings, e.v6.walkers)
        }
        9 => {
            let e = postcard::from_bytes::<ExtensionV9>(bytes).map_err(read)?;
            growth_ok(e.acc_mixed, part)?;
            let e = e.v8.v7;
            (e.v6.v5.v4.strips, e.rings, e.v6.walkers)
        }
        10 => {
            let e = postcard::from_bytes::<ExtensionV10>(bytes).map_err(read)?;
            growth_ok(e.v9.acc_mixed, part)?;
            check::redo(w, &e.walk_redo, &e.v9.v8.v7.v6.walkers, part)?;
            let e = e.v9.v8.v7;
            (e.v6.v5.v4.strips, e.rings, e.v6.walkers)
        }
        16..=24 => {
            let e = if version >= 17 {
                let e = if version >= 18 {
                    let e = if version >= 19 {
                        let e = if version >= 20 {
                            let e = if version >= 21 {
                                let e = if version >= 22 {
                                    let e = match version {
                                        24 => {
                                            let x = postcard::from_bytes::<ExtensionV24>(bytes).map_err(read)?;
                                            check::schools(w, &x.schools, part)?;
                                            x.v23.v22
                                        }
                                        23 => postcard::from_bytes::<ExtensionV23>(bytes).map_err(read)?.v22,
                                        _ => postcard::from_bytes::<ExtensionV22>(bytes).map_err(read)?,
                                    };
                                    check::waste(w, &e.waste, part)?;
                                    e.v21
                                } else {
                                    postcard::from_bytes::<ExtensionV21>(bytes).map_err(read)?
                                };
                                check::civic(w, &e.civic, part)?;
                                e.v20
                            } else {
                                postcard::from_bytes::<ExtensionV20>(bytes).map_err(read)?
                            };
                            check::transit(w, &e.transit, &e.rides, part)?;
                            e.v19
                        } else {
                            postcard::from_bytes::<ExtensionV19>(bytes).map_err(read)?
                        };
                        check::legacy_reserve(w, &e.legacy_reserve, part)?;
                        e.v18
                    } else {
                        postcard::from_bytes::<ExtensionV18>(bytes).map_err(read)?
                    };
                    let strips = &e.v17.v16.v14.v13.v12.v11.v10.v9.v8.v7.v6.v5.v4.strips;
                    check::grids(w, strips, &e.face_lattices, &e.band_links, part)?;
                    e.v17
                } else {
                    postcard::from_bytes::<ExtensionV17>(bytes).map_err(read)?
                };
                check::fields(w, &e.fields, part)?;
                e.v16
            } else {
                postcard::from_bytes::<ExtensionV16>(bytes).map_err(read)?
            };
            check::services(w, &e.services, part)?;
            let e = e.v14.v13.v12.v11;
            growth_ok(e.acc_houses, part)?;
            let e = e.v10;
            growth_ok(e.v9.acc_mixed, part)?;
            check::redo(w, &e.walk_redo, &e.v9.v8.v7.v6.walkers, part)?;
            let e = e.v9.v8.v7;
            (e.v6.v5.v4.strips, e.rings, e.v6.walkers)
        }
        11..=14 => {
            let e = if version == 14 {
                postcard::from_bytes::<ExtensionV14>(bytes).map_err(read)?.v13.v12.v11
            } else if version == 13 {
                postcard::from_bytes::<ExtensionV13>(bytes).map_err(read)?.v12.v11
            } else if version == 12 {
                postcard::from_bytes::<ExtensionV12>(bytes).map_err(read)?.v11
            } else {
                postcard::from_bytes::<ExtensionV11>(bytes).map_err(read)?
            };
            growth_ok(e.acc_houses, part)?;
            let e = e.v10;
            growth_ok(e.v9.acc_mixed, part)?;
            check::redo(w, &e.walk_redo, &e.v9.v8.v7.v6.walkers, part)?;
            let e = e.v9.v8.v7;
            (e.v6.v5.v4.strips, e.rings, e.v6.walkers)
        }
        _ => return Ok(()),
    };
    check::strips(w, &strips, part)?;
    check::rings(w, &rings, part)?;
    check::walkers(w, &walkers, part)?;
    Ok(())
}

/// Buildings that hold nothing and are not placed (a placed building read
/// through a block older than the services'): removed.
fn remove_empty_buildings(world: &mut World) -> u32 {
    let empty: Vec<BuildingId> = world
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_none() && b.uses.iter().all(|u| u.capacity == 0))
        .map(|(id, _)| id)
        .collect();
    if !empty.is_empty() {
        crate::growth::remove_buildings(world, &empty);
    }
    empty.len() as u32
}

/// Older saves: give their households citizens, stock the shops, recompute
/// the statistics.
fn upgrade_people(w: &mut World) {
    // Households whose home is gone cannot be adopted.
    let homeless: Vec<crate::HouseholdId> = w
        .households
        .iter()
        .filter(|(_, h)| !w.buildings.contains_key(h.home))
        .map(|(id, _)| id)
        .collect();
    for h in homeless {
        w.households.remove(h);
    }
    for v in w.vehicles.values_mut() {
        if v.household.is_some_and(|h| !w.households.contains_key(h)) {
            v.household = None;
        }
    }
    for d in w.traffic.pending.iter_mut() {
        if d.household.is_some_and(|h| !w.households.contains_key(h)) {
            d.household = None;
        }
    }
    // Occupancy as the old households say (a damaged save may disagree).
    for b in w.buildings.values_mut() {
        for u in b.uses.iter_mut() {
            u.occupied = 0;
        }
    }
    let mut over = Vec::new();
    for (hid, h) in w.households.iter() {
        let b = &mut w.buildings[h.home];
        if !b.room_for(h.members as u32) || h.members == 0 {
            over.push(hid);
            continue;
        }
        b.enter_home(h.members as u32);
        if let Some(j) = h.job
            && let Some(jb) = w.buildings.get_mut(j)
            && let Some(work) = jb.uses.vacancy().map(|s| s.kind)
            && let Some(s) = jb.slot_mut(work)
        {
            s.occupied += 1;
        }
    }
    for hid in over {
        w.households.remove(hid);
    }
    for h in w.households.values_mut() {
        if h.job.is_some_and(|j| w.buildings.get(j).is_none_or(|b| !b.has_jobs())) {
            h.job = None;
        }
    }
    let shops: Vec<BuildingId> = w.buildings.keys().collect();
    for b in shops {
        crate::errands::stock_up(w, b);
    }
    w.cache.ensure_roads(&w.roads, w.versions.roads);
    w.cache.ensure_zoning(&w.zoning);
    crate::households::adopt(w);
    crate::inspect::refresh(w);
    crate::stats::update(w);
}

/// Arrays of the happiness parts, of which the save's body has always held
/// the first seven (`HappinessPart`): written and read as seven, the rest
/// left at their default (extension block 15 brings them).
pub(crate) mod seven {
    use serde::de::{Error, SeqAccess, Visitor};
    use serde::ser::SerializeTuple;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    const BODY: usize = 7;

    pub fn serialize<S: Serializer, T: Serialize, const N: usize>(v: &[T; N], s: S) -> Result<S::Ok, S::Error> {
        let mut t = s.serialize_tuple(BODY)?;
        for x in v.iter().take(BODY) {
            t.serialize_element(x)?;
        }
        t.end()
    }

    pub fn deserialize<'de, D, T, const N: usize>(d: D) -> Result<[T; N], D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de> + Default + Copy,
    {
        struct V<T, const N: usize>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de> + Default + Copy, const N: usize> Visitor<'de> for V<T, N> {
            type Value = [T; N];
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{BODY} values")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<[T; N], A::Error> {
                let mut out = [T::default(); N];
                for (k, o) in out.iter_mut().enumerate().take(BODY) {
                    *o = seq.next_element()?.ok_or_else(|| A::Error::invalid_length(k, &self))?;
                }
                Ok(out)
            }
        }
        d.deserialize_tuple(BODY, V::<T, N>(std::marker::PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Command, balance};

    /// A save written before the extension block existed: just the body.
    fn body_only(w: &World) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&postcard::to_stdvec(w).unwrap());
        out
    }

    fn town() -> World {
        let mut w = World::new(5);
        let cmd = Command::BuildRoad {
            from: Cell::new(11, 128),
            to: Cell::new(30, 128),
            kind: crate::RoadKind::Street,
        };
        w.apply(cmd).unwrap();
        w.apply(Command::SetZone {
            min: Cell::new(12, 126),
            max: Cell::new(30, 127),
            zone: Some(crate::Zone::Residential),
        })
        .unwrap();
        for _ in 0..balance::TICKS_PER_DAY + 10 {
            w.step();
        }
        w
    }

    #[test]
    fn saves_without_the_extension_block_still_load() {
        let w = town();
        assert!(w.economy.last_day.services > 0);
        let loaded = load(&body_only(&w)).unwrap();
        // Everything but the extension fields comes back.
        assert_eq!(loaded.economy.last_day.services, 0);
        assert_eq!(loaded.economy.history[0].budget, Budget::default());
        assert_eq!(loaded.stats, w.stats);
        assert_eq!(loaded.buildings, w.buildings);
        // And it keeps running.
        let mut loaded = loaded;
        for _ in 0..100 {
            loaded.step();
        }
        loaded.check_invariants().unwrap();
    }

    #[test]
    fn the_body_alone_is_a_version_3_save() {
        // What an older build reads: the body decodes on its own and the
        // extension block is just trailing bytes.
        let w = town();
        let bytes = save(&w);
        let body = body_only(&w);
        assert!(bytes.len() > body.len());
        assert_eq!(&bytes[..body.len()], &body[..]);
        let old: World = postcard::from_bytes(&bytes[8..]).unwrap();
        assert_eq!(old.buildings, w.buildings);
        assert_eq!(load(&bytes).unwrap(), w);
    }

    #[test]
    fn buildings_of_several_uses_round_trip_and_older_builds_read_the_use_of_their_zone() {
        use crate::{Use, UseSlot, Uses};
        let mut w = town();
        let id = w.buildings.keys().next().expect("a house");
        let homes = *w.buildings[id].uses.get(Use::Homes).expect("homes");
        // A shop floor under the flats (written by hand: the uses are what
        // this is about), with a worker of the town on it.
        w.buildings[id].uses = Uses::of(&[UseSlot::new(Use::Shops, 4), homes]);
        let worker = w
            .citizens
            .keys()
            .find(|&c| w.citizens[c].job.is_none() && w.citizens[c].drives());
        if let Some(c) = worker {
            let shift = crate::life::shift_for(&mut w, id, Use::Shops, false);
            crate::people::hire(&mut w, c, id, Use::Shops, shift);
        }
        let loaded = load(&save(&w)).unwrap();
        assert_eq!(loaded.buildings[id].uses, w.buildings[id].uses);
        assert_eq!(loaded, w);
        // An older build reads the body only: the homes of a building on
        // residential land, residents and all.
        let old: World = postcard::from_bytes(&body_only(&w)[8..]).unwrap();
        assert_eq!(old.buildings[id].uses, Uses::of(&[homes]));
        // A job at a workplace of one use needs no record.
        assert!(ExtensionV8::of(&loaded).jobs.is_empty());
        // The town centre: written as housing in the body, itself again
        // from block 9.
        let cell = w.buildings[id].cells().next().unwrap();
        w.buildings[id].zone = crate::Zone::Mixed;
        w.zoning.cell_mut(cell).unwrap().zone = Some(crate::Zone::Mixed);
        let loaded = load(&save(&w)).unwrap();
        assert_eq!(loaded.buildings[id].zone, crate::Zone::Mixed);
        assert_eq!(loaded.zoning.cell(cell).unwrap().zone, Some(crate::Zone::Mixed));
        let old: World = postcard::from_bytes(&body_only(&w)[8..]).unwrap();
        assert_eq!(old.buildings[id].zone, crate::Zone::Residential);
        assert_eq!(old.zoning.cell(cell).unwrap().zone, Some(crate::Zone::Residential));
    }

    #[test]
    fn fields_round_trip_and_damaged_fields_are_refused() {
        let w = town();
        assert!(w.fields.pieces().count() > 0);
        let loaded = load(&save(&w)).unwrap();
        assert!(loaded.fields == w.fields);
        // A piece cut short, then a grid of another size: refused, naming
        // the fields.
        for cut in [true, false] {
            let mut e = ExtensionV17::of(&w);
            if cut {
                let p = e.fields.pieces.iter_mut().flatten().next().unwrap();
                p.layers.truncate(10);
            } else {
                e.fields.side += 1;
            }
            let mut bytes = body_only(&w);
            bytes.extend_from_slice(&postcard::to_stdvec(&(17u32, e)).unwrap());
            match load(&bytes) {
                Err(LoadError::Corrupt(c)) => assert_eq!(c.kind, Damage::Fields, "{c}"),
                other => panic!("{:?}", other.map(|_| ())),
            }
        }
    }

    /// A square block drawn street by street (50 m, so on no whole cells:
    /// one grid between its kerbs), in an order whose first street is not
    /// the block's key, and a curve beside it.
    fn square_block() -> World {
        square_block_on(World::new(5))
    }

    /// [`square_block`] in a world laid out as saves before block 19 were
    /// (roads a row of cells wide).
    fn old_square_block() -> World {
        let mut w = World::new(5);
        w.use_old_reserves();
        square_block_on(w)
    }

    fn square_block_on(mut w: World) -> World {
        w.economy.money = i64::MAX / 4;
        let mut street = |a: [f32; 2], b: [f32; 2]| {
            w.apply(Command::BuildCurve {
                curve: crate::Curve::straight(a, b),
                kind: crate::RoadKind::Street,
            })
            .unwrap();
        };
        street([100.0, 1028.0], [130.0, 1028.0]);
        let c = [[130.0, 1018.0], [180.0, 1018.0], [180.0, 1068.0], [130.0, 1068.0]];
        for k in [0, 1, 3, 2] {
            street(c[k], c[(k + 1) % 4]);
        }
        w.apply(Command::BuildCurve {
            curve: crate::Curve::through_corner([180.0, 1040.0], [240.0, 1040.0], [240.0, 980.0]),
            kind: crate::RoadKind::Street,
        })
        .unwrap();
        w
    }

    /// Block 18 keeps which lattices are block grids, also one a load could
    /// not find from the blocks (a grid whose roads have gone while
    /// buildings stand on it, kept for when they come back), and refuses a
    /// damaged list. A block-17 save finds them from the blocks.
    #[test]
    fn block_grids_round_trip_and_damaged_grids_are_refused() {
        let w = square_block();
        assert!(!w.zoning.face_lattices.is_empty(), "the square is a block grid");
        assert!(load(&save(&w)).unwrap() == w);
        let old = old_square_block();
        assert!(load(&save_with_extension(&old, 7, 17)).unwrap() == old);
        // A grid no block is on any more: kept by block 18 only.
        let curve = w
            .zoning
            .lattices()
            .find(|(id, l)| l.is_strip() && !w.zoning.face_lattices.contains(id))
            .map(|(id, _)| id)
            .expect("the curve's strip");
        let mut kept = w.clone();
        kept.zoning.face_lattices.insert(curve);
        assert!(load(&save(&kept)).unwrap() == kept);
        // Damaged: the world grid, a lattice that is not there, a band
        // joined to no grid, a band of no rows.
        let link = |rows, next| crate::zoning::BandLink { prev: None, next, rows };
        let first = *w.zoning.face_lattices.first().unwrap();
        for (faces, links) in [
            (vec![0u16], vec![]),
            (vec![first.0, 999], vec![]),
            (
                vec![first.0],
                vec![(first.0, link(3, Some(crate::zoning::LatticeId(0))))],
            ),
            (vec![first.0], vec![(first.0, link(0, None))]),
        ] {
            let mut e = ExtensionV18::of(&w);
            e.face_lattices = faces;
            e.band_links = links;
            let mut bytes = body_only(&w);
            bytes.extend_from_slice(&postcard::to_stdvec(&(18u32, e)).unwrap());
            match load(&bytes) {
                Err(LoadError::Corrupt(c)) => assert_eq!(c.kind, Damage::Zoning, "{c}"),
                other => panic!("{:?}", other.map(|_| ())),
            }
        }
    }

    #[test]
    fn traffic_losses_are_kept_per_day() {
        let mut w = town();
        for _ in 0..balance::TICKS_PER_DAY {
            w.step();
        }
        assert_eq!(w.economy.history.len(), 2);
        assert!(w.economy.history.iter().all(|d| d.traffic.is_some()));
        assert_eq!(w.economy.history[1].traffic, Some(w.economy.last_day_traffic));
        let loaded = load(&save(&w)).unwrap();
        assert_eq!(loaded.economy.history, w.economy.history);
        // A block of version 4 kept yesterday's loss only: the last day
        // gets it, the days before stay empty.
        let mut old = body_only(&w);
        old.extend_from_slice(&postcard::to_stdvec(&(4u32, ExtensionV4::of(&w))).unwrap());
        let loaded = load(&old).unwrap();
        assert_eq!(loaded.economy.history[0].traffic, None);
        let last = loaded.economy.history[1].traffic;
        assert_eq!(
            last,
            (w.economy.last_day_traffic != Default::default()).then_some(w.economy.last_day_traffic)
        );
        assert_eq!(loaded.economy.history[1].budget, w.economy.history[1].budget);
    }
}

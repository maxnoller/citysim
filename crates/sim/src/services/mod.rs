//! City services and the buildings the player places by hand.
//!
//! # Placed buildings
//!
//! A placed building is a [`Building`] like any other (it holds its lot's
//! cells, it is drawn, picked, bulldozed and taken back by undo the same
//! way) with [`Building::placed`] set: which [`Facility`] of the
//! [`catalogue`] it is and how well it is funded. It stands on zone land
//! fronting a road (`Command::Place`, checked by [`place::plot`]), nothing
//! grows on its cells, and it does not give way to roads: a road drawn
//! through it is refused. Its zone is `Zone::Square` (nothing grows or
//! levels up there), its uses empty.
//!
//! # Capacity, coverage and need: one model
//!
//! A provider (a placed building with `Spec::provides`, or the city's
//! connection at the highway) serves consumers within its
//! [`Reach`](catalogue::Reach):
//!
//! * **by network** (power, water, sewage): every building whose road
//!   connection is on a road joined to the provider's. The providers of one
//!   network pool what they make; the consumers are served nearest first by
//!   road distance, so when supply runs short the buildings furthest from it
//!   go without first (`network`).
//! * by road distance and by area (fire, police, health, schools, parks):
//!   [`coverage_by_road`], [`coverage_by_area`], for the services still to
//!   come.
//! * parking spaces through `crate::parking` (car parks and garages).
//!
//! What a building needs, and what going without does, is decided in one
//! place: `effects` (growth stops, shops close, people leave, demand falls).
//! Networks are worked out again only when the roads or the placed
//! buildings change, consumers when the buildings change (both through the
//! version counters); every `balance`-like `ROUND_TICKS` the supply is shared
//! out again (demand follows the time of day).
//!
//! State travels in save extension block 16.

pub mod catalogue;
pub mod civic;
pub mod cover;
pub mod education;
mod effects;
pub mod fleet;
pub mod incidents;
mod network;
mod place;
pub mod waste;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use catalogue::{CATALOGUE, Facility, Group, RIVER_SITE_M, Reach, Service, Site, Spec};
pub use civic::{
    AtWork, CallState, Civic, CivicDay, CivicView, Incident, IncidentKind, Notice, NoticeKind, Ruin, Run, RunStage,
    RunView, Sick, StationLog, at_work, beds, calls, care_at, civic_view, crime_at, damaged, is_sick, run_of, runs_of,
    vehicles_of, vehicles_out,
};
pub(crate) use civic::{died, frailty, refresh_carers};
pub use cover::{cover_s, covered, response_to, segment_response};
pub(crate) use effects::{can_upgrade, home_comfort, open_for_customers};
pub use effects::{day_curve, demand_penalty, need, sun, water_curve, wind};
pub(crate) use fleet::{departed, departure_class, trip_ended};
pub(crate) use network::check as check_networks;
pub use place::{PlaceProblem, Plot, in_the_way, layout, plot, snap};
pub(crate) use place::{place, plan_place, snap_reach};

use crate::side::SideTable;
use crate::{Building, BuildingId, World};

/// Ticks between two sharings-out of supply (a quarter of an in-game hour
/// at 1x speed: 10 real seconds).
pub const ROUND_TICKS: u64 = 200;
/// The lowest and highest funding of a placed building, percent of its
/// normal budget: its capacity and its upkeep scale with it.
pub const FUNDING_MIN: u8 = 50;
pub const FUNDING_MAX: u8 = 150;

/// A placed building's own settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub facility: Facility,
    /// Percent of its normal budget (`FUNDING_MIN..=FUNDING_MAX`).
    pub funding: u8,
}

impl Placed {
    pub fn new(facility: Facility) -> Placed {
        Placed { facility, funding: 100 }
    }

    pub fn spec(&self) -> &'static Spec {
        self.facility.spec()
    }

    /// Funding as a share of the normal budget.
    pub fn share(&self) -> f32 {
        self.funding.clamp(FUNDING_MIN, FUNDING_MAX) as f32 / 100.0
    }

    /// Upkeep per day at this funding.
    pub fn upkeep(&self) -> i64 {
        (self.spec().upkeep as f32 * self.share()).round() as i64
    }
}

/// The networked services a building goes without (a bit per networked
/// [`Service`], and [`Lack::DIRTY_WATER`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Lack(pub u8);

impl Lack {
    /// The water it gets is drawn downstream of untreated sewage.
    pub const DIRTY_WATER: u8 = 1 << 7;

    /// Does it go without networked service `s`? (Never for a service that
    /// is not networked: those have no bit.)
    pub fn has(self, s: Service) -> bool {
        Service::NETWORKED.contains(&s) && self.0 & (1 << s.index()) != 0
    }

    /// (Networked services only; others are ignored.)
    pub fn set(&mut self, s: Service, on: bool) {
        if !Service::NETWORKED.contains(&s) {
            return;
        }
        if on {
            self.0 |= 1 << s.index();
        } else {
            self.0 &= !(1 << s.index());
        }
    }

    pub fn dirty_water(self) -> bool {
        self.0 & Self::DIRTY_WATER != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The networked services it lacks.
    pub fn services(self) -> impl Iterator<Item = Service> {
        Service::NETWORKED.into_iter().filter(move |&s| self.has(s))
    }
}

/// A building's supply: what it lacks now, and how long it went without
/// today and on the days before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Supply {
    pub lack: Lack,
    /// Rounds today it lacked each networked service.
    pub short_rounds: [u16; 3],
    /// Consecutive days it went short of each for at least a quarter of the
    /// day.
    pub short_days: [u8; 3],
}

/// One network (the roads joined to each other) of one service at the last
/// sharing-out.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NetworkStat {
    pub service: Option<Service>,
    /// Which network (component of the road graph) it is.
    #[serde(default)]
    pub network: u32,
    /// What its providers (and the highway connection) could give now.
    pub supply: f32,
    /// What its consumers want now.
    pub demand: f32,
    /// What they got.
    pub served: f32,
    /// Consumers, and those going without.
    pub consumers: u32,
    pub short: u32,
    /// Bought in through the highway connection, sold out through it.
    pub import: f32,
    pub export: f32,
    /// Water in its towers, and what they hold at most.
    pub stored: f32,
    pub store: f32,
    /// Placed providers on it.
    pub providers: u32,
    /// Does it reach the highway (the connection to the outside)?
    pub connected: bool,
    /// Share of its water drawn downstream of untreated sewage.
    pub dirty: f32,
}

/// What the services cost and earned today so far (booked at midnight).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Bill {
    /// Fuel burnt, dollars.
    pub fuel: f64,
    /// Bought through the highway connection, dollars, per networked
    /// service.
    pub import: [f64; 3],
    /// Power sold through it, dollars.
    pub export: f64,
}

/// What a placed provider makes now.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Output {
    /// What it could give now (its capacity at this funding, the wind, the
    /// sun, power to run it).
    pub available: f32,
    /// What its network takes from it.
    pub used: f32,
}

/// All service state (`world.services`; block 16 of the save).
#[derive(Debug, Clone, Default)]
pub struct Services {
    pub(crate) supply: SideTable<BuildingId, Supply>,
    /// Water held in each tower, cubic metres.
    pub stored: BTreeMap<BuildingId, f32>,
    /// What each placed provider makes at the last sharing-out.
    pub output: BTreeMap<BuildingId, Output>,
    /// Every network of every service at the last sharing-out.
    pub networks: Vec<NetworkStat>,
    pub today: Bill,
    /// Sharings-out today.
    pub rounds_today: u16,
    /// Share of the demand of each networked service not met at the last
    /// sharing-out (`effects::demand_penalty`).
    pub unmet: [f32; 3],
    /// Untreated sewage going into the river: `(y, m³/h)` per outfall.
    pub river: Vec<([f32; 2], f32)>,
    /// Bumped at every sharing-out (renderers re-read who lacks what).
    pub version: u64,
    pub(crate) net: network::Net,
    /// Fire, police and health: calls, runs, patients, damage, crime
    /// (`civic`; save block 21).
    pub civic: Civic,
    /// Refuse: when streets were emptied, rounds, tips (`waste`; save block
    /// 21).
    pub waste: waste::Waste,
    /// Schools: pupils and their places (`education`; save block 24).
    pub schools: education::Schools,
}

impl PartialEq for Services {
    fn eq(&self, o: &Self) -> bool {
        self.supply == o.supply
            && self.stored == o.stored
            && self.output == o.output
            && self.networks == o.networks
            && self.today == o.today
            && self.rounds_today == o.rounds_today
            && self.unmet == o.unmet
            && self.river == o.river
            && self.civic == o.civic
            && self.waste == o.waste
            && self.schools == o.schools
    }
}

impl Services {
    /// What `b` goes without now.
    pub fn lack(&self, b: BuildingId) -> Lack {
        self.supply.get(b).map_or(Lack::default(), |s| s.lack)
    }

    /// The buildings going without `s` now.
    pub fn short_of(&self, s: Service) -> impl Iterator<Item = BuildingId> + '_ {
        self.supply.iter().filter(move |(_, x)| x.lack.has(s)).map(|(k, _)| k)
    }

    /// Forget a building that went.
    pub(crate) fn forget(&mut self, b: BuildingId) {
        self.supply.remove(b);
        self.stored.remove(&b);
        self.output.remove(&b);
        self.civic.forget(b);
        self.waste.forget(b);
        self.schools.forget(b);
    }

    /// `b`'s supply record.
    pub fn supply_of(&self, b: BuildingId) -> Option<&Supply> {
        self.supply.get(b)
    }
}

/// Every sharing-out (`ROUND_TICKS`): networks up to date, supply shared.
pub(crate) fn tick(world: &mut World) {
    // (Half a round off the hour, so the sharing-out never falls on the
    // step that books the day.)
    if world.time.tick % ROUND_TICKS != ROUND_TICKS / 2 {
        return;
    }
    network::round(world);
}

/// Stations' reach up to date (the start of every step; cheap when nothing
/// changed).
pub(crate) fn ensure_cover(world: &mut World) {
    cover::ensure(world);
    cover::ensure_school_grid(world);
}

/// Calls, runs and patients (every tick; acts every
/// `INCIDENT_CHECK_TICKS`).
pub(crate) fn civic_tick(world: &mut World) {
    civic::tick(world);
    waste::tick(world);
}

/// Midnight, after the day's budget was booked: the day's shortages
/// counted, households that went without too long move away, the bill
/// starts again.
pub(crate) fn day_ended(world: &mut World) {
    effects::night(world);
    civic::day_ended(world);
    waste::day_ended(world);
    education::day_ended(world);
    let s = &mut world.services;
    s.today = Bill::default();
    s.rounds_today = 0;
}

/// Staff places of a placed building at its funding.
pub fn staff_places(p: Placed) -> u32 {
    libm::roundf(p.spec().staff as f32 * p.share()) as u32
}

/// A placed building's uses: its staff's places (offices that pay no
/// business tax).
pub(crate) fn staff_uses(p: Placed) -> crate::Uses {
    match staff_places(p) {
        0 => crate::Uses::default(),
        n => crate::Uses::one(crate::Use::Public, n),
    }
}

/// Is `b` a placed building (and which)?
pub fn placed(world: &World, b: BuildingId) -> Option<Placed> {
    world.buildings.get(b).and_then(|x| x.placed)
}

/// A placed building's figures for its panel.
#[derive(Debug, Clone, PartialEq)]
pub struct FacilityView {
    pub placed: Placed,
    pub spec: &'static Spec,
    pub output: Output,
    /// What it provides at full use, at this funding.
    pub capacity: f32,
    pub upkeep: i64,
    /// Water in it (towers).
    pub stored: f32,
    /// Parking: spaces taken, all.
    pub spaces: (u32, u32),
    /// What it goes without (a pump without power makes nothing).
    pub lack: Lack,
    /// Is its drive on a road?
    pub connected: bool,
}

/// The panel's figures for placed building `b`.
pub fn facility_view(world: &World, b: BuildingId) -> Option<FacilityView> {
    let placed = placed(world, b)?;
    let spec = placed.spec();
    let capacity = spec.provides.map_or(0.0, |(_, a)| a * placed.share());
    Some(FacilityView {
        placed,
        spec,
        output: world.services.output.get(&b).copied().unwrap_or_default(),
        capacity,
        upkeep: placed.upkeep(),
        stored: world.services.stored.get(&b).copied().unwrap_or(0.0),
        spaces: if placed.facility.is_parking() {
            crate::parking::lot_use(world, b)
        } else {
            (0, 0)
        },
        lack: world.services.lack(b),
        connected: world.services.net.linked(b),
    })
}

/// The city's totals for one networked service at the last sharing-out.
pub fn totals(world: &World, s: Service) -> NetworkStat {
    let mut t = NetworkStat {
        service: Some(s),
        ..Default::default()
    };
    for n in world.services.networks.iter().filter(|n| n.service == Some(s)) {
        t.supply += n.supply;
        t.demand += n.demand;
        t.served += n.served;
        t.consumers += n.consumers;
        t.short += n.short;
        t.import += n.import;
        t.export += n.export;
        t.stored += n.stored;
        t.store += n.store;
        t.providers += n.providers;
        t.connected |= n.connected;
        t.dirty = t.dirty.max(n.dirty);
    }
    t
}

/// The network of service `s` road `segment` belongs to, as it was at the last sharing-out (`None`: no provider
/// nor consumer on it). For the service maps.
pub fn road_network(world: &World, s: Service, segment: crate::SegmentId) -> Option<&NetworkStat> {
    let n = world.services.net.segment_network(world, segment)?;
    world
        .services
        .networks
        .iter()
        .find(|x| x.service == Some(s) && x.network == n)
}

/// What gives off smoke: each placed building with `Spec::pollution`, where it stands and how much at its output
/// now (0..`pollution`). The fields (`fields::sources`) count each one the same way as they sweep the buildings.
pub fn emitters(world: &World) -> Vec<([f32; 2], f32)> {
    world
        .buildings
        .iter()
        .filter_map(|(id, b)| {
            let p = b.placed?;
            let spec = p.spec();
            (spec.pollution > 0.0).then(|| {
                let o = world.services.output.get(&id).copied().unwrap_or_default();
                let share = spec.provides.map_or(0.0, |x| o.used / (x.1 * p.share()).max(1e-3));
                (b.center(), spec.pollution * share.clamp(0.0, 1.0))
            })
        })
        .collect()
}

/// Does `b` consume `s` (is it on that service's list)?
pub fn consumes(world: &World, b: BuildingId, s: Service) -> bool {
    world.buildings.get(b).is_some_and(|x| effects::consumes(x, s))
}

/// Is `b` served with `s` (in reach of a provider, and not going without)?
/// For land value and other rules that read coverage.
pub fn served(world: &World, b: BuildingId, s: Service) -> bool {
    !world.services.lack(b).has(s) && world.services.net.reaches(b, s)
}

/// The front of a building's lot at its drive (where its road connection
/// is): placed buildings by their catalogue entry, the rest at the middle.
pub fn drive_point(b: &Building) -> [f32; 2] {
    let t = b.placed.map_or(0.5, |p| p.spec().access);
    front_point(b, t)
}

/// The front of a building's lot at its door.
pub fn door_point(b: &Building) -> [f32; 2] {
    let t = b.placed.map_or(0.5, |p| p.spec().door);
    front_point(b, t)
}

/// A point on the front edge of `b`'s lot, `t` from its left (0) to its
/// right (1), seen from the road.
fn front_point(b: &Building, t: f32) -> [f32; 2] {
    // Corners: front-left, front-right (seen from inside looking out).
    let c = b.corners();
    // Seen from the road, left and right swap.
    let (l, r) = (c[1], c[0]);
    [l[0] + (r[0] - l[0]) * t, l[1] + (r[1] - l[1]) * t]
}

/// Coverage by road distance: is `p` within `reach` metres along the roads
/// of a provider's drive (`from`: each provider's road point, segment and
/// metres from its `a` end)? The model for fire, police, health and
/// schools.
pub fn coverage_by_road(world: &World, from: &[(crate::SegmentId, f32)], p: [f32; 2], reach: f32) -> bool {
    let Some(a) = world.cache.access_near(&world.roads, p) else {
        return false;
    };
    network::road_distance(world, from, (a.segment, a.from_a)).is_some_and(|d| d <= reach)
}

/// Coverage by area: is `p` within `reach` metres of a provider? The model
/// for parks.
pub fn coverage_by_area(providers: &[[f32; 2]], p: [f32; 2], reach: f32) -> bool {
    providers.iter().any(|&q| crate::geom::dist(p, q) <= reach)
}

/// A hook for land value: how well `b` is served, 0 (nothing) to 1 (every
/// networked service it needs), from the last sharing-out.
pub fn coverage(world: &World, b: BuildingId) -> f32 {
    let lack = world.services.lack(b);
    let missing = lack.services().count() as f32 + if lack.dirty_water() { 0.5 } else { 0.0 };
    (1.0 - missing / Service::NETWORKED.len() as f32).max(0.0)
}

/// Save extension block 16: everything above that is not derived.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ServicesSave {
    /// Placed buildings: id, facility index, funding.
    pub(crate) placed: Vec<(BuildingId, u16, u8)>,
    pub(crate) supply: Vec<(BuildingId, Supply)>,
    pub(crate) stored: Vec<(BuildingId, f32)>,
    pub(crate) output: Vec<(BuildingId, Output)>,
    pub(crate) networks: Vec<NetworkStat>,
    pub(crate) today: Bill,
    pub(crate) rounds_today: u16,
    pub(crate) unmet: [f32; 3],
    pub(crate) river: Vec<([f32; 2], f32)>,
}

impl ServicesSave {
    pub(crate) fn of(w: &World) -> ServicesSave {
        let s = &w.services;
        ServicesSave {
            placed: w
                .buildings
                .iter()
                .filter_map(|(id, b)| b.placed.map(|p| (id, p.facility.index() as u16, p.funding)))
                .collect(),
            supply: s.supply.iter().map(|(k, v)| (k, *v)).collect(),
            stored: s.stored.iter().map(|(&k, &v)| (k, v)).collect(),
            output: s.output.iter().map(|(&k, &v)| (k, v)).collect(),
            networks: s.networks.clone(),
            today: s.today,
            rounds_today: s.rounds_today,
            unmet: s.unmet,
            river: s.river.clone(),
        }
    }

    /// Put it into `w` (checked by `save::check::services` first).
    pub(crate) fn restore(self, w: &mut World) {
        for (id, f, funding) in self.placed {
            let Some(facility) = Facility::from_index(f as usize) else {
                continue;
            };
            if let Some(b) = w.buildings.get_mut(id) {
                let p = Placed { facility, funding };
                b.placed = Some(p);
                b.zone = crate::Zone::Square;
                b.form = crate::Form::Detached;
                // Its staff's places as saved; a save from before staff:
                // empty places.
                if !b.uses.has(crate::Use::Public) {
                    b.uses = staff_uses(p);
                }
            }
        }
        let s = &mut w.services;
        for (id, v) in self.supply {
            if w.buildings.contains_key(id) {
                s.supply.insert(id, v);
            }
        }
        s.stored = self
            .stored
            .into_iter()
            .filter(|(id, _)| w.buildings.contains_key(*id))
            .collect();
        s.output = self
            .output
            .into_iter()
            .filter(|(id, _)| w.buildings.contains_key(*id))
            .collect();
        s.networks = self.networks;
        s.today = self.today;
        s.rounds_today = self.rounds_today;
        s.unmet = self.unmet;
        s.river = self.river;
    }
}

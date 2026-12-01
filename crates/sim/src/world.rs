//! The [`World`]: all simulation state, plus the command/step entry points.

use crate::IdMap;
use serde::{Deserialize, Serialize};

use crate::citizens::{Citizen, CitizenId, Location};
use crate::command::{self, Command, CommandError, Outcome, Preview};
use crate::derived::Derived;
use crate::geom::Cell;
use crate::growth::GrowthState;
use crate::people::People;
use crate::roads::RoadKind;
use crate::traffic::TrafficState;
use crate::{
    Building, BuildingId, Demand, Economy, Household, HouseholdId, MapSize, Rng, RoadNetwork, SimTime, Stats, Vehicle,
    VehicleId, balance, demand, economy, growth, households, save, stats, traffic,
};

/// Change counters. Each is bumped whenever that part of the state changes,
/// so the renderer can rebuild meshes only when needed. They start at 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// Road graph (nodes / segments) changed.
    pub roads: u64,
    /// Any cell's zone or occupant changed.
    pub grid: u64,
    /// Buildings added, removed, or a drawn field changed (kind, footprint,
    /// level, facing, seed). Occupancy changes do not bump it.
    pub buildings: u64,
}

impl Default for Versions {
    fn default() -> Self {
        Versions {
            roads: 1,
            grid: 1,
            buildings: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub seed: u64,
    /// The only source of randomness in the sim.
    pub rng: Rng,
    pub time: SimTime,
    pub roads: RoadNetwork,
    pub buildings: IdMap<BuildingId, Building>,
    pub households: IdMap<HouseholdId, Household>,
    pub vehicles: IdMap<VehicleId, Vehicle>,
    pub economy: Economy,
    pub demand: Demand,
    pub stats: Stats,
    pub versions: Versions,
    /// Trips, junction state, re-plan queue (everything traffic needs
    /// besides `vehicles`).
    pub traffic: TrafficState,
    /// Growth accumulators and per-building bookkeeping.
    pub growth: GrowthState,
    /// Every resident. Each belongs to one of `households`.
    pub citizens: IdMap<CitizenId, Citizen>,
    /// Population bookkeeping: who lives and works where, counters, daily
    /// trip and life-event counts, city statistics (`people.stats`).
    pub people: People,
    /// Zone blocks, lattices and cells (see [`crate::zoning`]).
    pub zoning: crate::Zoning,
    /// People on foot: walkers, the walking network, crossing states (see
    /// [`crate::walk`]; walkers travel in save extension block 6).
    #[serde(skip)]
    pub walking: crate::walk::Walking,
    /// Household cars and where they stand, parking spaces, drawn car trips
    /// (see [`crate::parking`]; travels in save extension block 10).
    #[serde(skip)]
    pub parking: crate::parking::Parking,
    /// Air, noise and ground pollution and land value over the map (see
    /// [`crate::fields`]; travels in save extension block 15).
    #[serde(skip)]
    pub fields: crate::fields::Fields,
    /// City services: who lacks what, the networks, water in towers, the
    /// day's bill (see [`crate::services`]; travels in save extension block
    /// 16).
    #[serde(skip)]
    pub services: crate::services::Services,
    /// Public transport: stops, lines, their vehicles and riders (see
    /// [`crate::transit`]; travels in save extension block 20).
    #[serde(skip)]
    pub transit: crate::transit::Transit,
    /// The map's size (travels in save extension block 23; the standard map
    /// for every save before it). Set when the world is made, never changed.
    #[serde(skip)]
    pub map: MapSize,
    /// Lazily rebuilt indices derived from the state above. Not saved,
    /// ignored by `==`.
    #[serde(skip)]
    pub(crate) cache: Derived,
}

impl World {
    /// Empty map with a short highway stub entering at the middle of the
    /// west edge (cells `(0, 128)..=(11, 128)`); its outer node is
    /// `roads.entry`.
    /// Development tools (memory measurements): drop one part of the world,
    /// by name ([`Self::PARTS`], in an order each can be dropped after those
    /// before it), to see what it held under a counting allocator; the world
    /// is not to be used after. False for an unknown name.
    #[doc(hidden)]
    pub fn drop_part(&mut self, name: &str) -> bool {
        fn take<T: Default>(x: &mut T) {
            drop(std::mem::take(x));
        }
        match name {
            "junction tables (worked out)" => {
                for j in self.traffic.junction_states.values_mut() {
                    j.clear_after.pairs.forget();
                }
            }
            "driving lane tables" => take(&mut self.cache.lane_tables),
            "derived: connected land" => take(&mut self.cache.conn),
            "derived: road cells" => {
                take(&mut self.cache.cell_segs);
                take(&mut self.cache.seg_cells);
            }
            "derived: blocks' index" => take(&mut self.cache.block_ix),
            "derived: buildings' index" => take(&mut self.cache.buildings_ix),
            "derived: access memo" => take(&mut self.cache.access_memo),
            "derived: route tables" => {
                take(&mut self.cache.route_turns);
                take(&mut self.cache.route_bound);
                take(&mut self.cache.route_speeds);
                take(&mut self.cache.path);
            }
            "derived: junction inputs" => take(&mut self.cache.junction_inputs),
            "derived: change logs" => {
                take(&mut self.cache.changes);
                take(&mut self.cache.touched);
            }
            "derived: the rest" => take(&mut self.cache),
            "junctions" => take(&mut self.traffic.junction_states),
            "traffic: trips and the rest" => take(&mut self.traffic),
            "vehicles" => take(&mut self.vehicles),
            "walking network" => take(&mut self.walking.net),
            "walking: walkers and the rest" => take(&mut self.walking),
            "parking" => take(&mut self.parking),
            "citizens" => take(&mut self.citizens),
            "households" => take(&mut self.households),
            "people (statistics, records)" => take(&mut self.people),
            "buildings" => take(&mut self.buildings),
            "growth (building records)" => take(&mut self.growth),
            "zoning: blocks" => take(&mut self.zoning.blocks),
            "zoning: lattices and cells" => take(&mut self.zoning),
            "roads" => take(&mut self.roads),
            "fields" => take(&mut self.fields),
            "services" => take(&mut self.services),
            "transit" => take(&mut self.transit),
            _ => return false,
        }
        true
    }

    /// The parts [`Self::drop_part`] knows, in order.
    #[doc(hidden)]
    pub const PARTS: [&'static str; 28] = [
        "junction tables (worked out)",
        "driving lane tables",
        "derived: connected land",
        "derived: road cells",
        "derived: blocks' index",
        "derived: buildings' index",
        "derived: access memo",
        "derived: route tables",
        "derived: junction inputs",
        "derived: change logs",
        "derived: the rest",
        "junctions",
        "traffic: trips and the rest",
        "vehicles",
        "walking network",
        "walking: walkers and the rest",
        "parking",
        "citizens",
        "households",
        "people (statistics, records)",
        "buildings",
        "growth (building records)",
        "zoning: blocks",
        "zoning: lattices and cells",
        "roads",
        "fields",
        "services",
        "transit",
    ];

    /// Junction tables worked out, of those there can be (development
    /// tools).
    #[doc(hidden)]
    pub fn junction_tables_made(&self) -> (usize, usize) {
        let js = self
            .traffic
            .junction_states
            .values()
            .filter(|j| !j.clear_after.pairs.is_empty());
        js.fold((0, 0), |(m, n), j| (m + j.clear_after.pairs.made(), n + 9))
    }

    pub fn new(seed: u64) -> World {
        World::new_on(seed, MapSize::STANDARD)
    }

    /// [`World::new`] on a map of size `map` (the highway enters at the
    /// middle of its west edge).
    pub fn new_on(seed: u64, map: MapSize) -> World {
        let mut world = World {
            seed,
            rng: Rng::new(seed),
            time: SimTime::default(),
            roads: RoadNetwork::new(),
            buildings: IdMap::new(),
            households: IdMap::new(),
            vehicles: IdMap::new(),
            economy: Economy::default(),
            demand: Demand::default(),
            stats: Stats::default(),
            versions: Versions::default(),
            traffic: TrafficState::default(),
            growth: GrowthState::default(),
            citizens: IdMap::new(),
            people: People::default(),
            zoning: crate::Zoning::default(),
            walking: Default::default(),
            parking: Default::default(),
            fields: Default::default(),
            services: Default::default(),
            transit: Default::default(),
            map,
            cache: Derived::default(),
        };
        world.set_map(map);
        let start = world.highway_entry_cell();
        let end = start.offset(balance::HIGHWAY_STUB_CELLS - 1, 0);
        let a = world.roads.add_node(start.center());
        let b = world.roads.add_node(end.center());
        world.roads.add_segment(a, b, RoadKind::Highway);
        world.roads.entry = Some(a);
        crate::blocks::sync(&mut world);
        traffic::sync_junctions(&mut world);
        stats::update(&mut world);
        demand::refresh(&mut world);
        // A new town's first days: neighbours answer what it cannot yet.
        world.services.civic.grace_until =
            world.time.tick + balance::CIVIC_GRACE_DAYS as u64 * balance::TICKS_PER_DAY as u64;
        world
    }

    /// Lay this world's roads out as saves from before road widths did:
    /// every road, and every road built from now on, keeps
    /// [`crate::Reserve::LEGACY`] (half a cell each side, so a road on the
    /// cell lattice takes exactly one row). For tests of the world-grid
    /// rules and of the formats of older builds; not kept by a save.
    #[doc(hidden)]
    pub fn use_old_reserves(&mut self) {
        self.roads.old_reserves = true;
        for (s, seg) in self.roads.segments.iter_mut() {
            seg.legacy_reserve = true;
            if let Some(e) = self.zoning.built_for.get_mut(&s) {
                e.1 = u64::MAX;
            }
        }
        self.roads_edited();
    }

    /// Call after changing `roads` directly (tools, tests): bumps the road
    /// version and regenerates the zone blocks (buildings a road now covers
    /// are removed).
    pub fn roads_edited(&mut self) {
        self.versions.roads += 1;
        self.after_edit();
    }

    /// What follows every change to the roads, zoning or buildings, in
    /// this order: the zone blocks of changed roads are made again
    /// (buildings now under a road go), cars are re-anchored on the changed
    /// graph (trips that cannot go on end), then the HUD figures.
    fn after_edit(&mut self) {
        let _p = crate::prof::span("edit.after");
        // Cells may have come free (growth looks through its lists again).
        self.cache.none_free = [None; 6];
        {
            let _p = crate::prof::span("edit.blocks");
            self.sync_blocks();
        }
        let mut ended = Vec::new();
        {
            let _p = crate::prof::span("edit.sync_network");
            traffic::sync_network(self, &mut ended);
        }
        {
            let _p = crate::prof::span("edit.end_trips");
            crate::day::end_trips(self, ended);
        }
        let _p = crate::prof::span("edit.stats");
        stats::update(self);
    }

    /// Zone blocks follow the roads; buildings a road now covers are removed.
    fn sync_blocks(&mut self) {
        let doomed = crate::blocks::sync(self);
        if !doomed.is_empty() {
            growth::remove_buildings(self, &doomed);
        }
    }

    /// A copy of the parts of the world that commands read and change
    /// (roads, zoning, buildings, growth bookkeeping, money, the clock, the
    /// junctions),
    /// without people or traffic, so applying commands to it is cheap. For
    /// checking plans of several commands ahead: a command's preview and
    /// result on the copy are what they would be on this world. A field that
    /// commands start to read must be copied here too.
    pub fn command_scratch(&self) -> World {
        let mut w = World::new_on(self.seed, self.map);
        w.roads = self.roads.clone();
        w.zoning = self.zoning.clone();
        w.buildings = self.buildings.clone();
        w.growth = self.growth.clone();
        w.economy = self.economy.clone();
        // (Placing checks the milestones.)
        w.stats = self.stats.clone();
        // Junction settings and rings: ring land, ring fits and the undo
        // record of an action read them.
        w.traffic.junction_states = self.traffic.junction_states.clone();
        w.traffic.control_version = self.traffic.control_version;
        w.time = self.time.clone();
        w.versions = self.versions.clone();
        // The junctions as they are (a road edit may leave a roundabout too
        // little room; only the junctions it touches are built again).
        w.traffic.junction_states = self.traffic.junction_states.clone();
        w.cache.junction_inputs = self.cache.junction_inputs.clone();
        w.traffic.junctions_version = self.traffic.junctions_version;
        // Stops and lines (line commands read and change them; road edits move
        // them), without the people and vehicles on them.
        w.transit = self.transit.shapes();
        // Distinct from the fresh world's versions so its lazily built indices
        // are rebuilt for the copied roads and zoning.
        w.versions.roads += 1;
        w.versions.grid += 1;
        w.versions.buildings += 1;
        // (The zoning it was given is not the one its indices followed.)
        w.cache.forget_zoning();
        w.cache.buildings_ix.clear();
        w
    }

    /// Bring the road index and connectivity up to date (tools, tests).
    pub fn cache_roads(&mut self) {
        self.cache.ensure_roads(&self.roads, self.versions.roads);
    }

    /// Make the world's map `map` everywhere it is kept (a new world, a
    /// load before anything is checked).
    pub(crate) fn set_map(&mut self, map: MapSize) {
        self.map = map;
        self.roads.map = map;
        self.fields.map = map;
        self.cache.map = map;
    }

    /// Map-edge cell where the highway stub starts.
    pub fn highway_entry_cell(&self) -> Cell {
        self.map.highway_entry_cell()
    }

    /// Validate `cmd` and report its cost and affected cells, without
    /// changing anything. Ok exactly when `apply` would succeed.
    pub fn preview(&self, cmd: &Command) -> Result<Preview, CommandError> {
        let _p = crate::prof::span("preview");
        let plan = {
            let _p = crate::prof::span("preview.plan");
            command::plan(self, cmd)
        };
        let _p = crate::prof::span("preview.report");
        let mut preview = plan.map(|p| p.preview(self))?;
        preview.rings = self.rings_after(cmd, &preview);
        Ok(preview)
    }

    /// The roundabouts a road command would shrink or remove (it leaves them
    /// too little room): found by applying it to a scratch copy, only when a
    /// ring is near what it builds or removes.
    fn rings_after(&self, cmd: &Command, preview: &Preview) -> Vec<command::RoundaboutChange> {
        const NEAR_M: f32 = 150.0;
        if matches!(cmd, Command::SetRoundabout { .. }) {
            return Vec::new();
        }
        let curves: Vec<crate::Curve> = preview
            .pieces
            .iter()
            .map(|p| p.curve)
            .chain(preview.removed.iter().copied())
            .collect();
        let near = |c: [f32; 2]| {
            curves.iter().any(|k| {
                let (lo, hi) = k.bounds();
                c[0] > lo[0] - NEAR_M && c[0] < hi[0] + NEAR_M && c[1] > lo[1] - NEAR_M && c[1] < hi[1] + NEAR_M
            })
        };
        let any = self
            .traffic
            .junction_states
            .iter()
            .any(|(n, j)| j.ring.is_some() && self.roads.nodes.get(n).is_some_and(|x| near(x.pos)));
        if !any {
            return Vec::new();
        }
        let mut scratch = self.command_scratch();
        scratch.apply(cmd.clone()).map(|o| o.rings).unwrap_or_default()
    }

    /// Validate and execute `cmd`. On error nothing changes.
    pub fn apply(&mut self, cmd: Command) -> Result<Outcome, CommandError> {
        let _p = crate::prof::span("edit");
        let plan = {
            let _p = crate::prof::span("edit.plan");
            command::plan(self, &cmd)?
        };
        self.cache.ring_resizes.clear();
        let buildings_before = self.versions.buildings;
        let mut outcome = {
            let _p = crate::prof::span("edit.execute");
            command::execute(self, plan)
        };
        self.after_edit();
        if self.versions.buildings != buildings_before {
            // Placed buildings change only by commands (and loads).
            crate::services::refresh_carers(self);
        }
        if !matches!(cmd, Command::SetRoundabout { .. }) {
            outcome.rings = std::mem::take(&mut self.cache.ring_resizes);
        }
        if self.time.tick == 0 {
            // The clock never ran (a new game, paused from the start):
            // demand follows every command at once.
            demand::refresh(self);
        }
        Ok(outcome)
    }

    /// Advance exactly one fixed tick (1 / TICKS_PER_SECOND of sim time).
    pub fn step(&mut self) {
        use crate::prof::span;
        let _p = span("step");
        // Roads edited directly (tools, tests): their blocks follow.
        if self.zoning.roads_version != self.versions.roads {
            let _p = span("step.blocks");
            self.sync_blocks();
        }
        let new_day = self.time.advance();
        // Stations' reach for these roads and stations (growth and the
        // calls read it).
        crate::services::ensure_cover(self);
        {
            let _p = span("step.demand");
            demand::tick(self);
        }
        {
            let _p = span("step.growth");
            growth::tick(self);
        }
        if new_day {
            // Payday and the day's budget, before the night's life events.
            let _p = span("step.end_of_day");
            economy::end_of_day(self);
        }
        economy::hourly(self);
        {
            // Supply shared out on the service networks (every
            // `services::ROUND_TICKS`).
            let _p = span("step.services");
            crate::services::tick(self);
            crate::services::civic_tick(self);
        }
        {
            // Parking spaces and occupancy for these roads and buildings
            // (every trip below reads them).
            let _p = span("step.parking");
            crate::parking::ensure(self);
        }
        {
            let _p = span("step.households");
            households::tick(self);
        }
        {
            let _p = span("step.errands");
            crate::errands::tick(self);
        }
        {
            let _p = span("step.walk_prepare");
            crate::walk::prepare(self);
        }
        {
            let _p = span("step.traffic");
            traffic::tick(self);
        }
        {
            // Line vehicles at stops and leaving the depot, people giving up.
            let _p = span("step.transit");
            crate::transit::tick(self);
        }
        {
            let _p = span("step.walk");
            crate::walk::tick(self);
        }
        {
            let _p = span("step.parking_tick");
            crate::day::parking_tick(self);
        }
        // Air, noise, ground and land value: a slice of the map each tick.
        crate::fields::tick(self);
        let _p = span("step.stats");
        stats::update(self);
    }

    pub fn save(&self) -> Vec<u8> {
        save::save(self)
    }

    /// The world a save holds. A save of this build loads as the world
    /// that was saved (`load(save(w)) == w`); an older one is fitted to
    /// today's rules ([`World::load_with_report`] says how).
    pub fn load(bytes: &[u8]) -> Result<World, save::LoadError> {
        save::load(bytes)
    }

    /// [`World::load`], and what the load did to fit an older save to
    /// today's rules.
    pub fn load_with_report(bytes: &[u8]) -> Result<(World, save::LoadReport), save::LoadError> {
        save::load_reporting(bytes)
    }

    /// Check the simulation's own invariants (cheap enough for big worlds):
    /// households point at existing buildings and list their citizens, every
    /// citizen is in exactly one place, building occupancy equals what the
    /// citizens say, the population counters match a recount, household
    /// money matches its ledger, vehicles sit on existing segments within
    /// their length and point back at their household and driver.
    pub fn check_sim_invariants(&self) -> Result<(), String> {
        let mut occ: std::collections::BTreeMap<(BuildingId, crate::Use), u32> = Default::default();
        for (hid, h) in self.households.iter() {
            if !self.buildings.contains_key(h.home) {
                return Err(format!("{hid:?} has missing home"));
            }
            if h.citizens.is_empty() {
                // Legacy household not adopted yet (counts as before).
                *occ.entry((h.home, crate::Use::Homes)).or_default() += h.members as u32;
                if let Some(j) = h.job {
                    let work = self
                        .buildings
                        .get(j)
                        .and_then(|b| b.uses.work().next())
                        .map_or(crate::Use::Shops, |s| s.kind);
                    *occ.entry((j, work)).or_default() += 1;
                }
                continue;
            }
            if h.members as usize != h.citizens.len() {
                return Err(format!(
                    "{hid:?} members {} but {} citizens",
                    h.members,
                    h.citizens.len()
                ));
            }
            *occ.entry((h.home, crate::Use::Homes)).or_default() += h.citizens.len() as u32;
            for &c in &h.citizens {
                match self.citizens.get(c) {
                    Some(ci) if ci.household == hid => {}
                    _ => return Err(format!("{hid:?} lists {c:?} which is not its member")),
                }
                if let Some(j) = self.citizens[c].job {
                    *occ.entry((j.workplace, j.work)).or_default() += 1;
                }
            }
            if h.money != h.ledger.net() {
                return Err(format!("{hid:?} money {} but ledger says {}", h.money, h.ledger.net()));
            }
            let want_job = h
                .citizens
                .iter()
                .find_map(|&c| self.citizens[c].job.map(|j| j.workplace));
            if h.job != want_job {
                return Err(format!("{hid:?} job {:?} but members say {want_job:?}", h.job));
            }
            if let Some(v) = h.vehicle
                && self.vehicles.get(v).and_then(|v| v.household) != Some(hid)
            {
                return Err(format!("{hid:?} vehicle {v:?} does not point back"));
            }
            let out = h.citizens.iter().filter(|&&c| self.citizens[c].has_car).count();
            if out > h.cars as usize {
                return Err(format!("{hid:?} has {out} cars out of {}", h.cars));
            }
        }
        if self.households.len() != self.people.known_households {
            return Err("households changed behind the population model".into());
        }
        crate::people::check(self)?;
        // Every car in one place, never two on a space.
        crate::parking::check(self)?;
        crate::transit::check(self)?;
        for (cid, c) in self.citizens.iter() {
            if let Location::Travelling(j) = &c.location
                && j.mode == crate::citizens::TravelMode::Passenger
                && j.arrive_tick.is_none()
            {
                let ok = j.driver.and_then(|d| self.citizens.get(d)).is_some_and(|d| {
                    d.household == c.household
                        && matches!(d.location, Location::Travelling(dj) if dj.arrive_tick.is_none())
                });
                if !ok {
                    return Err(format!("{cid:?} rides with a driver who is not on the road"));
                }
            }
        }
        for (&(bid, u), &n) in &occ {
            if n > 0 && self.buildings.get(bid).is_none_or(|b| !b.uses.has(u)) {
                return Err(format!("{n} people in {u:?} of {bid:?}, which has no such use"));
            }
        }
        for (bid, b) in self.buildings.iter() {
            for s in b.uses.iter() {
                let want = occ.get(&(bid, s.kind)).copied().unwrap_or(0);
                if s.occupied != want {
                    return Err(format!(
                        "{bid:?} {:?} occupied {} but households say {want}",
                        s.kind, s.occupied
                    ));
                }
                if s.occupied > s.capacity {
                    return Err(format!("{bid:?} {:?} over capacity", s.kind));
                }
            }
            if b.has_customers()
                && let Some(p) = self.people.places.get(bid)
                && !(p.stock.is_finite() && p.stock >= 0.0)
            {
                return Err(format!("{bid:?} stock {}", p.stock));
            }
        }
        for (vid, v) in self.vehicles.iter() {
            let Some(seg) = v.segment.and_then(|s| self.roads.segments.get(s)) else {
                return Err(format!("{vid:?} not on an existing segment"));
            };
            if !(-0.01..=seg.length + 0.01).contains(&v.progress) || !v.pos[0].is_finite() {
                return Err(format!("{vid:?} progress {} outside 0..{}", v.progress, seg.length));
            }
            if let Some(h) = v.household
                && !self.households.contains_key(h)
            {
                return Err(format!("{vid:?} household {h:?} is gone"));
            }
            if let Some(t) = self.traffic.trips.get(vid)
                && t.citizen.is_none()
                && t.owner.is_some()
                && t.purpose != crate::TripPurpose::MoveOut
            {
                return Err(format!("{vid:?} drives on without its driver ({:?})", t.purpose));
            }
            if let Some(c) = self.traffic.trips.get(vid).and_then(|t| t.citizen) {
                let Some(ci) = self.citizens.get(c) else {
                    return Err(format!("{vid:?} driver {c:?} is gone"));
                };
                match &ci.location {
                    Location::Travelling(j) if j.vehicle == Some(vid) => {}
                    _ => return Err(format!("{vid:?} driver {c:?} is not in it")),
                }
            }
        }
        Ok(())
    }

    /// Check cross-structure invariants (road graph valid, blocks made for
    /// the current roads, cells consistent with blocks and buildings, every
    /// building on its own cells with road frontage). For tests / debug.
    pub fn check_invariants(&self) -> Result<(), String> {
        self.roads.validate()?;
        crate::zoning::check(self)
    }

    /// Check that the state kept up to date where edits changed it (rather
    /// than made again after each) is what making it again gives: the kerb
    /// spaces, lot spaces and occupancy, the land on connected roads, the
    /// walking network. For tests; costly.
    pub fn check_derived(&self) -> Result<(), String> {
        crate::parking::check_index(self)?;
        self.cache.check_zoning(&self.zoning)?;
        crate::drive::check_tables(self)?;
        crate::spatial::check_buildings(self)?;
        crate::services::check_networks(self)?;
        self.cache.check_candidates(&self.zoning)?;
        self.cache.block_ix.check(&self.zoning, self.map)?;
        let net = &self.walking.net;
        if net.is_built() && net.roads_version == self.versions.roads {
            net.same_as(&crate::walk::build(self, &net.squares))?;
        }
        Ok(())
    }

    /// The world-grid cell `c` as zoning sees it (for tools and tests).
    pub fn grid_view(&self) -> crate::grid::GridView<'_> {
        crate::grid::GridView::new(self)
    }
}

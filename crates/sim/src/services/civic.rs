//! Fire, police and health: the state of calls, runs, patients, damage and
//! crime (`world.services.civic`), the step that drives them, what the
//! interface reads, and its save block.
//!
//! * `cover`: how far each station's vehicles reach in time;
//! * `incidents`: fires, crime, illness and accidents drawn as events (a
//!   few random draws a check, never a pass over the buildings), and what
//!   an answer in time or too late does;
//! * `fleet`: the vehicles: a station's engine, police car or ambulance
//!   leaves on a call, drives through traffic with its lights on, works on
//!   the spot and drives back (`TripPurpose::Service`).

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::{Facility, Service, cover, fleet, incidents};
use crate::citizens::CitizenId;
use crate::traffic::{VehicleClass, VehicleId};
use crate::{BuildingId, World, balance};

/// What went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum IncidentKind {
    Fire,
    Crime,
    Illness,
    Accident,
}

impl IncidentKind {
    pub const ALL: [IncidentKind; 4] = [
        IncidentKind::Fire,
        IncidentKind::Crime,
        IncidentKind::Illness,
        IncidentKind::Accident,
    ];

    /// The service that answers it.
    pub fn service(self) -> Service {
        match self {
            IncidentKind::Fire => Service::Fire,
            IncidentKind::Crime => Service::Police,
            IncidentKind::Illness | IncidentKind::Accident => Service::Health,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Lower-case name for the interface.
    pub fn name(self) -> &'static str {
        match self {
            IncidentKind::Fire => "fire",
            IncidentKind::Crime => "break-in",
            IncidentKind::Illness => "medical emergency",
            IncidentKind::Accident => "accident at work",
        }
    }

    /// Seconds from the call within which an answer is in time.
    pub fn reach_s(self) -> f32 {
        match self {
            IncidentKind::Fire => balance::FIRE_REACH_S,
            IncidentKind::Crime => balance::CRIME_REACH_S,
            IncidentKind::Illness | IncidentKind::Accident => balance::MEDICAL_REACH_S,
        }
    }
}

/// Where a call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallState {
    /// No vehicle free yet (or no station): waiting.
    Waiting,
    /// A vehicle is on its way.
    Coming,
    /// The crew is at work on the spot.
    Working,
}

/// A call: something that went wrong at a building.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Incident {
    pub kind: IncidentKind,
    pub building: BuildingId,
    /// Where it is (the building's front).
    pub at: [f32; 2],
    /// The patient, for illness and accidents.
    pub citizen: Option<CitizenId>,
    pub started: u64,
    pub state: CallState,
    /// The run answering it.
    pub run: Option<u32>,
    /// Its deadline passed before anyone was there (a fire did its damage).
    pub late: bool,
}

/// What a run's vehicle is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunStage {
    /// On its way to the call (waiting to pull out, or driving).
    Out,
    /// At work on the spot until this tick.
    Working { until: u64 },
    /// On its way back to its station.
    Back,
    /// Its drive could not be made on the road (no way through, stuck too
    /// long, the road removed): it gets there off the map at `until`, then
    /// works (`back` false) or is home (`back` true).
    Away { until: u64, back: bool },
}

/// One vehicle out of its station.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub station: BuildingId,
    pub service: Service,
    pub class: VehicleClass,
    /// The call it answers (gone once the call is over).
    pub call: Option<u32>,
    pub target: BuildingId,
    pub stage: RunStage,
    /// When the leg under way was asked for (its trip is found by it).
    pub requested: u64,
    /// Its vehicle on the road, while it drives.
    pub vehicle: Option<VehicleId>,
    /// Tick of the call it left for, and the response estimated then.
    pub dispatched: u64,
    pub estimate_s: f32,
    /// The free-flow drive the estimate came from (what the run measures
    /// itself against), seconds.
    pub free_s: f32,
    /// A patient aboard (ambulances on the way back), and whether they
    /// were reached in time.
    pub patient: Option<CitizenId>,
    pub patient_in_time: bool,
}

/// A station's record.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StationLog {
    /// Calls answered, and of them in time; summed response, seconds.
    pub calls: u32,
    pub in_time: u32,
    pub response_s: f32,
    /// What its runs really took over the free-flow estimate (a moving
    /// average): the cover map is scaled by it.
    pub slowdown: f32,
    /// Calls answered today.
    pub today: u16,
}

impl Default for StationLog {
    fn default() -> StationLog {
        StationLog {
            calls: 0,
            in_time: 0,
            response_s: 0.0,
            slowdown: balance::COVER_SLOWDOWN_START,
            today: 0,
        }
    }
}

impl StationLog {
    /// Mean response of its calls, seconds.
    pub fn mean_response_s(&self) -> Option<f32> {
        (self.calls > 0).then(|| self.response_s / self.calls as f32)
    }
}

/// Someone ill or hurt.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sick {
    /// Stays home from work until this tick.
    pub until: u64,
    /// In a bed of this clinic or hospital until `bed_until`.
    pub bed: Option<BuildingId>,
    pub bed_until: u64,
    /// Was taken in in time.
    pub treated: bool,
}

/// What is left of a burnt-out building until something is built there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ruin {
    pub footprint: crate::Footprint,
    pub facing: crate::Facing,
    /// Its zone (`Zone::ALL` index: saves write zones in the body's form).
    pub zone_index: u8,
    pub form: crate::Form,
    pub level: u8,
    pub seed: u32,
    /// When it burnt out.
    pub tick: u64,
}

impl Ruin {
    /// The zone it stood on.
    pub fn zone(&self) -> crate::Zone {
        crate::Zone::ALL
            .get(self.zone_index as usize)
            .copied()
            .unwrap_or(crate::Zone::Residential)
    }
}

/// A day's calls (and the day before's).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CivicDay {
    /// Calls per kind (`IncidentKind::ALL` order), answered in time, and
    /// those nobody answered.
    pub calls: [u16; 4],
    pub in_time: [u16; 4],
    pub unanswered: [u16; 4],
    /// Buildings a fire damaged, and burnt out.
    pub damaged: u16,
    pub burnt: u16,
    /// Thieves caught.
    pub caught: u16,
    /// Patients treated in time, untreated, and who died untreated.
    pub treated: u16,
    pub untreated: u16,
    pub deaths: u16,
    /// Summed response, seconds, and responses, per emergency service
    /// (`Service::EMERGENCY` order).
    pub response_s: [f32; 3],
    pub responses: [u16; 3],
}

impl CivicDay {
    /// Mean response of service `s` that day, seconds.
    pub fn mean_response_s(&self, s: Service) -> Option<f32> {
        let k = s.emergency_index()?;
        (self.responses[k] > 0).then(|| self.response_s[k] / self.responses[k] as f32)
    }
}

/// What the interface tells the player about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// A call came in (fires only: the others are too many to tell).
    Alarm,
    /// Put out, caught, taken in: in time.
    InTime,
    /// A fire damaged a building.
    Damaged,
    /// A building burnt out.
    BurntOut,
    /// A patient was not taken in in time.
    Untreated,
    /// Nobody here could answer (no station, or none in reach).
    NoStation,
}

/// One notice (not saved: what the interface shows next).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Notice {
    pub tick: u64,
    pub kind: NoticeKind,
    pub incident: IncidentKind,
    pub building: BuildingId,
    pub at: [f32; 2],
}

/// All of it (`world.services.civic`; save block 21).
#[derive(Debug, Clone, Default)]
pub struct Civic {
    pub incidents: BTreeMap<u32, Incident>,
    pub runs: BTreeMap<u32, Run>,
    pub(crate) next_id: u32,
    pub stations: BTreeMap<BuildingId, StationLog>,
    pub sick: BTreeMap<CitizenId, Sick>,
    /// Buildings a fire damaged, and when.
    pub damaged: BTreeMap<BuildingId, u64>,
    pub ruins: Vec<Ruin>,
    /// Crime per cell of `CRIME_CELL_M` (fading by the day). Changed only
    /// through `incidents` and the night (the grid below follows it).
    pub crime: BTreeMap<(i16, i16), f32>,
    /// What `crime_at` reads: each cell's crime with its neighbours', over
    /// `CRIME_BAD` (derived from `crime`, never saved).
    pub(crate) crime_grid: Vec<f32>,
    /// Draws owed per kind (`incidents::draw`).
    pub(crate) owed: [f32; 4],
    /// Until this tick nothing is punished for want of cover.
    pub grace_until: u64,
    pub today: CivicDay,
    pub yesterday: CivicDay,
    /// Bumped when anything drawn changes (calls, runs at work, damage,
    /// ruins).
    pub version: u64,
    /// Not saved: the newest last (`NOTICES_KEPT`).
    pub notices: VecDeque<Notice>,
    pub(crate) cover: cover::Cover,
    /// The clinics and hospitals (`care_at`): found again whenever a
    /// command changes the buildings, and on load.
    pub(crate) carers: Vec<BuildingId>,
    /// Not saved: school catchments for land value (`cover::schools_at`).
    pub(crate) school_grid: cover::SchoolGrid,
}

impl PartialEq for Civic {
    fn eq(&self, o: &Self) -> bool {
        self.incidents == o.incidents
            && self.runs == o.runs
            && self.next_id == o.next_id
            && self.stations == o.stations
            && self.sick == o.sick
            && self.damaged == o.damaged
            && self.ruins == o.ruins
            && self.crime == o.crime
            && self.owed == o.owed
            && self.grace_until == o.grace_until
            && self.today == o.today
            && self.yesterday == o.yesterday
    }
}

impl Civic {
    pub(crate) fn id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    pub(crate) fn notice(&mut self, n: Notice) {
        self.notices.push_back(n);
        while self.notices.len() > balance::NOTICES_KEPT {
            self.notices.pop_front();
        }
    }

    /// Is the town still in its grace (nothing punished for want of cover)?
    pub fn in_grace(&self, now: u64) -> bool {
        now < self.grace_until
    }

    /// A building that went.
    pub(crate) fn forget(&mut self, b: BuildingId) {
        self.damaged.remove(&b);
        self.stations.remove(&b);
        if self.incidents.values().any(|i| i.building == b) {
            self.incidents.retain(|_, i| i.building != b);
            self.version += 1;
        }
        for s in self.sick.values_mut() {
            if s.bed == Some(b) {
                s.bed = None;
            }
        }
    }
}

/// Every tick: calls drawn and answered, vehicles sent and back, deadlines,
/// beds (every `INCIDENT_CHECK_TICKS`).
pub(crate) fn tick(world: &mut World) {
    if world.time.tick % balance::INCIDENT_CHECK_TICKS != 7 {
        return;
    }
    let _p = crate::prof::span("services.civic");
    cover::ensure(world);
    incidents::draw(world);
    incidents::deadlines(world);
    fleet::step(world);
    incidents::dispatch_waiting(world);
    incidents::beds(world);
}

/// Midnight: crime fades, damage is repaired, ruins go, the day's record.
pub(crate) fn day_ended(world: &mut World) {
    let c = &mut world.services.civic;
    for v in c.crime.values_mut() {
        *v *= balance::CRIME_DAY_KEEP;
    }
    c.crime.retain(|_, v| *v > 0.02);
    refresh_crime(c);
    let now = world.time.tick;
    let day = balance::TICKS_PER_DAY as u64;
    let before = c.damaged.len() + c.ruins.len();
    c.damaged
        .retain(|_, t| now.saturating_sub(*t) < day * balance::REPAIR_DAYS as u64);
    c.ruins
        .retain(|r| now.saturating_sub(r.tick) < day * balance::RUIN_DAYS as u64);
    // A ruin goes once something stands on its lot.
    let zoning = &world.zoning;
    c.ruins.retain(|r| {
        !r.footprint
            .cells()
            .any(|cell| zoning.cell(cell).is_some_and(|x| x.building.is_some()))
    });
    if c.damaged.len() + c.ruins.len() != before {
        c.version += 1;
    }
    for l in c.stations.values_mut() {
        l.today = 0;
    }
    c.yesterday = c.today;
    c.today = CivicDay::default();
}

/// Is citizen `c` ill (stays home from work)?
pub fn is_sick(world: &World, c: CitizenId) -> bool {
    world
        .services
        .civic
        .sick
        .get(&c)
        .is_some_and(|s| s.until > world.time.tick)
}

/// How much more likely `c` is to die tonight (an untreated patient).
pub(crate) fn frailty(world: &World, c: CitizenId) -> (f32, f32) {
    match world.services.civic.sick.get(&c) {
        Some(s) if !s.treated && s.until > world.time.tick && !world.services.civic.in_grace(world.time.tick) => {
            (balance::UNTREATED_FRAIL, balance::UNTREATED_DEATH_MIN)
        }
        _ => (1.0, 0.0),
    }
}

/// A citizen died: counted when they were an untreated patient.
pub(crate) fn died(world: &mut World, c: CitizenId) {
    let civic = &mut world.services.civic;
    if civic.sick.remove(&c).is_some_and(|s| !s.treated) {
        civic.today.deaths = civic.today.deaths.saturating_add(1);
    }
}

/// Cells per side of the crime grid: the standard map and a cell beyond
/// it, or as far as the crime goes on a larger one.
fn crime_side(c: &Civic) -> i32 {
    let least = libm::ceilf(crate::MAP_SIZE_M / balance::CRIME_CELL_M) as i32 + 2;
    c.crime.keys().fold(least, |n, &(i, j)| n.max(i32::from(i.max(j)) + 3))
}

/// The crime grid again from the crime per cell.
pub(crate) fn refresh_crime(c: &mut Civic) {
    let n = crime_side(c);
    c.crime_grid.clear();
    if c.crime.is_empty() {
        return;
    }
    c.crime_grid.resize((n * n) as usize, 0.0);
    for (&(i, j), &v) in &c.crime {
        for di in -1..=1 {
            for dj in -1..=1 {
                let (x, y) = (i as i32 + di + 1, j as i32 + dj + 1);
                if (0..n).contains(&x) && (0..n).contains(&y) {
                    let w = if di == 0 && dj == 0 { 1.0 } else { 0.35 };
                    c.crime_grid[(y * n + x) as usize] += w * v;
                }
            }
        }
    }
    for v in &mut c.crime_grid {
        *v = (*v / balance::CRIME_BAD).clamp(0.0, 1.0);
    }
}

/// Crime near `pos` (0 none .. 1 at `CRIME_BAD` and more): the land-value
/// hook.
pub fn crime_at(world: &World, pos: [f32; 2]) -> f32 {
    let g = &world.services.civic.crime_grid;
    if g.is_empty() {
        return 0.0;
    }
    let n = g.len().isqrt() as i32;
    // (Far off the map, as on a damaged save: none.)
    let k = |v: f32| (libm::floorf(v / balance::CRIME_CELL_M) as i32).saturating_add(1);
    let (x, y) = (k(pos[0]), k(pos[1]));
    if !(0..n).contains(&x) || !(0..n).contains(&y) {
        return 0.0;
    }
    g[(y * n + x) as usize]
}

/// Everyday care within reach of `pos` (0..1): clinics and hospitals by
/// area, at their funding (`land::health_care`).
pub fn care_at(world: &World, pos: [f32; 2]) -> f32 {
    let mut best: f32 = 0.0;
    for &id in &world.services.civic.carers {
        let Some(b) = world.buildings.get(id) else { continue };
        let Some(p) = b.placed else { continue };
        let reach = p.spec().care_m * p.share().min(1.0).sqrt();
        if reach <= 0.0 {
            continue;
        }
        let d = crate::geom::dist(pos, b.center());
        let full = reach * balance::CARE_FULL_SHARE;
        let v = if d <= full {
            1.0
        } else {
            (1.0 - (d - full) / (reach - full).max(1.0)).clamp(0.0, 1.0)
        };
        best = best.max(v);
    }
    best
}

/// Beds of clinic or hospital `b`: taken, all.
pub fn beds(world: &World, b: BuildingId) -> (u32, u32) {
    let all = world
        .buildings
        .get(b)
        .and_then(|x| x.placed)
        .map_or(0, |p| p.spec().beds as u32);
    let now = world.time.tick;
    let taken = world
        .services
        .civic
        .sick
        .values()
        .filter(|s| s.bed == Some(b) && s.bed_until > now)
        .count() as u32;
    (taken, all)
}

/// Vehicles of station `b` at its funding.
pub fn vehicles_of(world: &World, b: BuildingId) -> u32 {
    world.buildings.get(b).and_then(|x| x.placed).map_or(0, |p| {
        let n = p.spec().vehicles as f32;
        if n <= 0.0 {
            0
        } else {
            libm::roundf(n * p.share()).max(1.0) as u32
        }
    })
}

/// Vehicles of station `b` out on runs.
pub fn vehicles_out(world: &World, b: BuildingId) -> u32 {
    world.services.civic.runs.values().filter(|r| r.station == b).count() as u32
}

/// A vehicle at work on the spot, for drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtWork {
    pub class: VehicleClass,
    /// Where it stands (the kerb in front of the building) and which way it
    /// faces.
    pub pos: [f32; 2],
    pub dir: [f32; 2],
    pub kind: Option<IncidentKind>,
    pub run: u32,
}

/// The vehicles at work on the spot (off the road, at the kerb).
pub fn at_work(world: &World) -> Vec<AtWork> {
    let mut out = Vec::new();
    for (&id, r) in &world.services.civic.runs {
        if !matches!(r.stage, RunStage::Working { .. }) {
            continue;
        }
        let Some((seg, from_a)) = cover::target_point(world, r.target) else {
            continue;
        };
        let Some(s) = world.roads.segments.get(seg) else {
            continue;
        };
        let pose = s.curve.pose_at(from_a, s.kind.lane_offset_m(0) + 1.2);
        let kind = r
            .call
            .and_then(|c| world.services.civic.incidents.get(&c))
            .map(|i| i.kind);
        out.push(AtWork {
            class: r.class,
            pos: pose.pos,
            dir: pose.dir,
            kind,
            run: id,
        });
    }
    out
}

/// What a service vehicle on the road is doing, for its panel.
#[derive(Debug, Clone, PartialEq)]
pub struct RunView {
    pub run: u32,
    pub station: BuildingId,
    pub station_name: &'static str,
    pub service: Service,
    pub class: VehicleClass,
    pub stage: RunStage,
    pub target: BuildingId,
    pub kind: Option<IncidentKind>,
    /// Seconds since the call, and the estimate when it left.
    pub since_call_s: f32,
    pub estimate_s: f32,
    pub patient: Option<CitizenId>,
    /// Its lights are on.
    pub siren: bool,
}

/// The run vehicle `v` drives, if it is a service vehicle.
pub fn run_of(world: &World, v: VehicleId) -> Option<RunView> {
    let (&id, r) = world.services.civic.runs.iter().find(|(_, r)| r.vehicle == Some(v))?;
    Some(run_view(world, id, r))
}

fn run_view(world: &World, id: u32, r: &Run) -> RunView {
    let call = r.call.and_then(|c| world.services.civic.incidents.get(&c));
    RunView {
        run: id,
        station: r.station,
        station_name: world
            .buildings
            .get(r.station)
            .and_then(|b| b.placed)
            .map_or("station", |p| p.spec().name),
        service: r.service,
        class: r.class,
        stage: r.stage,
        target: r.target,
        kind: call.map(|c| c.kind),
        since_call_s: world.time.tick.saturating_sub(r.dispatched) as f32 / crate::TICKS_PER_SECOND as f32,
        estimate_s: r.estimate_s,
        patient: r.patient,
        siren: r.stage == RunStage::Out,
    }
}

/// Every run, for the facility panel and tests.
pub fn runs_of(world: &World, station: BuildingId) -> Vec<RunView> {
    world
        .services
        .civic
        .runs
        .iter()
        .filter(|(_, r)| r.station == station)
        .map(|(&id, r)| run_view(world, id, r))
        .collect()
}

/// The town's figures for the statistics.
#[derive(Debug, Clone, PartialEq)]
pub struct CivicView {
    pub today: CivicDay,
    pub yesterday: CivicDay,
    /// Calls open now per kind.
    pub open: [u32; 4],
    /// Stations per emergency service, vehicles, and out.
    pub stations: [u32; 3],
    pub vehicles: [u32; 3],
    pub out: [u32; 3],
    /// Beds taken, all; patients at home ill.
    pub beds: (u32, u32),
    pub sick: u32,
    pub damaged: u32,
    pub ruins: u32,
    /// Share of buildings (with uses) within each service's cover, of a
    /// sample (`COVER_SAMPLE` buildings).
    pub covered: [f32; 3],
    pub grace_days: f32,
}

/// Buildings sampled for the cover shares (`civic_view`).
pub const COVER_SAMPLE: usize = 400;

/// The town's figures (samples the buildings: call it at most every few
/// frames).
pub fn civic_view(world: &World) -> CivicView {
    let c = &world.services.civic;
    let mut open = [0u32; 4];
    for i in c.incidents.values() {
        open[i.kind.index()] += 1;
    }
    let (mut stations, mut vehicles, mut out) = ([0u32; 3], [0u32; 3], [0u32; 3]);
    let (mut taken, mut all) = (0, 0);
    for (id, b) in world.buildings.iter() {
        let Some(p) = b.placed else { continue };
        let Some(s) = p.facility.emergency() else { continue };
        let k = s.emergency_index().unwrap_or(0);
        stations[k] += 1;
        vehicles[k] += vehicles_of(world, id);
        out[k] += vehicles_out(world, id);
        if p.spec().beds > 0 {
            let (t, a) = beds(world, id);
            taken += t;
            all += a;
        }
    }
    let now = world.time.tick;
    let sick = c.sick.values().filter(|s| s.until > now).count() as u32;
    // A spread sample of the buildings with uses.
    let mut covered = [0.0f32; 3];
    let n = world.buildings.slot_count();
    let step = (n / COVER_SAMPLE).max(1);
    let mut seen = 0u32;
    let mut hit = [0u32; 3];
    let mut k = 0;
    while k < n {
        if let Some(id) = world.buildings.key_at(k)
            && world.buildings[id].placed.is_none()
            && !world.buildings[id].uses.is_empty()
        {
            seen += 1;
            for (i, s) in Service::EMERGENCY.into_iter().enumerate() {
                if cover::covered(world, s, id) {
                    hit[i] += 1;
                }
            }
        }
        k += step;
    }
    if seen > 0 {
        for i in 0..3 {
            covered[i] = hit[i] as f32 / seen as f32;
        }
    }
    CivicView {
        today: c.today,
        yesterday: c.yesterday,
        open,
        stations,
        vehicles,
        out,
        beds: (taken, all),
        sick,
        damaged: c.damaged.len() as u32,
        ruins: c.ruins.len() as u32,
        covered,
        grace_days: c.grace_until.saturating_sub(now) as f32 / balance::TICKS_PER_DAY as f32,
    }
}

/// The open calls, for the map.
pub fn calls(world: &World) -> impl Iterator<Item = (u32, &Incident)> + '_ {
    world.services.civic.incidents.iter().map(|(&k, v)| (k, v))
}

/// Was building `b` damaged by a fire (and when)?
pub fn damaged(world: &World, b: BuildingId) -> Option<u64> {
    world.services.civic.damaged.get(&b).copied()
}

/// Is `f` a station that sends vehicles?
pub fn is_station(f: Facility) -> bool {
    f.emergency().is_some()
}

/// Save block 21's part: everything above that is not derived.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct CivicSave {
    pub(crate) incidents: Vec<(u32, Incident)>,
    pub(crate) runs: Vec<(u32, Run)>,
    pub(crate) next_id: u32,
    pub(crate) stations: Vec<(BuildingId, StationLog)>,
    pub(crate) sick: Vec<(CitizenId, Sick)>,
    pub(crate) damaged: Vec<(BuildingId, u64)>,
    pub(crate) ruins: Vec<Ruin>,
    pub(crate) crime: Vec<((i16, i16), f32)>,
    pub(crate) owed: [f32; 4],
    pub(crate) grace_until: u64,
    pub(crate) today: CivicDay,
    pub(crate) yesterday: CivicDay,
}

impl CivicSave {
    pub(crate) fn of(w: &World) -> CivicSave {
        let c = &w.services.civic;
        CivicSave {
            incidents: c.incidents.iter().map(|(&k, v)| (k, v.clone())).collect(),
            runs: c.runs.iter().map(|(&k, v)| (k, v.clone())).collect(),
            next_id: c.next_id,
            stations: c.stations.iter().map(|(&k, &v)| (k, v)).collect(),
            sick: c.sick.iter().map(|(&k, &v)| (k, v)).collect(),
            damaged: c.damaged.iter().map(|(&k, &v)| (k, v)).collect(),
            ruins: c.ruins.clone(),
            crime: c.crime.iter().map(|(&k, &v)| (k, v)).collect(),
            owed: c.owed,
            grace_until: c.grace_until,
            today: c.today,
            yesterday: c.yesterday,
        }
    }

    /// Put it into `w` (checked by `save::check` first): the runs' trips
    /// and departures get their purpose back, their vehicles their lights.
    pub(crate) fn restore(self, w: &mut World) {
        let c = &mut w.services.civic;
        c.incidents = self.incidents.into_iter().collect();
        c.runs = self.runs.into_iter().collect();
        c.next_id = self.next_id;
        c.stations = self.stations.into_iter().collect();
        c.sick = self.sick.into_iter().collect();
        c.damaged = self.damaged.into_iter().collect();
        c.ruins = self.ruins;
        c.crime = self.crime.into_iter().collect();
        refresh_crime(c);
        c.owed = self.owed;
        c.grace_until = self.grace_until;
        c.today = self.today;
        c.yesterday = self.yesterday;
        fleet::restore_trips(w);
        refresh_carers(w);
    }
}

/// The clinics and hospitals (for `care_at`), found again when the placed
/// buildings change.
pub(crate) fn refresh_carers(w: &mut World) {
    w.services.civic.carers = w
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|p| p.spec().care_m > 0.0))
        .map(|(id, _)| id)
        .collect();
}

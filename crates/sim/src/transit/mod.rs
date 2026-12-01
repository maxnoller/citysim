//! Public transport: lines the player draws over the roads, stops on the kerb, a depot, buses and trams as real
//! vehicles in traffic, and the people who ride them.
//!
//! * **Stops** ([`Stop`]) stand on a road at a point (re-found on the road after a road edit); a line calls at a
//!   stop on the side of the road its direction of travel has (traffic drives on the right), so a stop served both
//!   ways has a pole on each kerb. Where the street has a parking lane at the stop and the player asked for one,
//!   the bus pulls into a bay there; else it stops in its lane and the cars behind wait. Kerb parking keeps clear of
//!   every stop.
//! * **Lines** ([`Line`]): the stops in order, closed into a loop or run there and back, a number, a colour, a fleet
//!   (12 m buses, 18 m articulated ones or 30 m trams), how many vehicles and the fare. Its plan ([`LinePlan`]) is worked out
//!   when the line or the roads under it change and kept: the calls (each stop with the direction it is served
//!   in), the route of every leg between calls along the roads and the timetable's run times. A road edit re-plans
//!   only the lines whose legs or stops it touched (`roads_changed`); a leg without a way is cut and the player is
//!   told where ([`Notice`]).
//! * **Vehicles** ([`Bus`]): ordinary `Vehicle`s of class `Bus` or `ArticBus` in `world.vehicles`, driven by the
//!   same rules as every car, with a trip to the next stop. They leave the depot one at a time until the line has
//!   its number, pull in at each stop, open the doors for a time that grows with the people getting on and off,
//!   wait when well ahead of the timetable, and go on; in traffic they get late and bunch.
//! * **Trams** run the same lines on track ([`track`]): laid along a road piece in the street (sharing a lane with
//!   cars) or on a reserved strip in an avenue's middle (cars keep off it), from a tram depot, with priority at
//!   signals. A tram line's legs keep to track; lifting track under one re-plans or cuts it.
//! * **Riders** ([`Rider`]): a citizen who chose the ride (`day::mode`, through [`offer`]) walks to the stop (on
//!   the map, or timed like any walk out of the drawn share), waits in the stop's queue, boards the first vehicle of
//!   their line with room, gets off at their stop (changes once at most) and walks on. A full vehicle leaves people
//!   behind; someone who waited too long gives up and goes on off the map.
//!
//! The state is saved in extension block 20 (`save`); the body writes a rider's trip as one without a car and a bus
//! as a delivery van, so an older build reads a city without lines.

use serde::{Deserialize, Serialize};
use slotmap::new_key_type;

use crate::citizens::CitizenId;
use crate::idmap::IdMap;
use crate::side::SideTable;
use crate::traffic::{VehicleClass, VehicleId};
use crate::{BuildingId, SegmentId, World, balance};

mod bus;
mod choose;
mod lines;
mod ride;
mod route;
mod table;
mod track;
mod undo;
mod view;

pub use bus::*;
pub use choose::*;
pub use lines::*;
pub use ride::*;
pub(crate) use route::*;
pub use table::Cover;
pub use track::*;
pub use undo::TransitBack;
pub(crate) use undo::*;
pub use view::*;

new_key_type! {
    /// Stable id of a [`Stop`].
    pub struct StopId;
    /// Stable id of a [`Line`].
    pub struct LineId;
}

/// What a line runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Fleet {
    /// A 12 m single-deck bus.
    #[default]
    Bus,
    /// An 18 m articulated bus.
    Articulated,
    /// A 30 m tram, on track only.
    Tram,
}

impl Fleet {
    pub const ALL: [Fleet; 3] = [Fleet::Bus, Fleet::Articulated, Fleet::Tram];

    fn index(self) -> usize {
        self as usize
    }

    /// The vehicle class it drives as.
    pub fn class(self) -> VehicleClass {
        match self {
            Fleet::Bus => VehicleClass::Bus,
            Fleet::Articulated => VehicleClass::ArticBus,
            Fleet::Tram => VehicleClass::Tram,
        }
    }

    /// People aboard at most (`balance::FLEET_CAPACITY`).
    pub fn capacity(self) -> u16 {
        balance::FLEET_CAPACITY[self.index()]
    }

    /// Dollars an in-game hour in service.
    pub fn cost_per_hour(self) -> f32 {
        balance::FLEET_COST_PER_HOUR[self.index()]
    }

    /// Dollars for one more vehicle.
    pub fn price(self) -> i64 {
        balance::FLEET_PRICE[self.index()]
    }

    /// Lower-case name for the interface.
    pub fn name(self) -> &'static str {
        match self {
            Fleet::Bus => "bus",
            Fleet::Articulated => "articulated bus",
            Fleet::Tram => "tram",
        }
    }

    /// A tram (on track, from a tram depot).
    pub fn is_tram(self) -> bool {
        self == Fleet::Tram
    }

    /// May it run along road piece `s` of `kind`? Buses keep off pedestrian streets; trams run where there is
    /// track (pedestrian streets too).
    pub fn may_use(self, tracks: &Tracks, s: SegmentId, kind: crate::RoadKind) -> bool {
        match self {
            Fleet::Tram => tracks.contains_key(&s),
            _ => !kind.pedestrian(),
        }
    }

    /// The depot its vehicles come from.
    pub fn depot(self) -> crate::Facility {
        match self {
            Fleet::Tram => crate::Facility::TramDepot,
            _ => crate::Facility::BusDepot,
        }
    }
}

/// A stop: a point on a road where lines call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// Where it was put, on the road's centre line (sim metres): what it is found again by after a road edit.
    pub pos: [f32; 2],
    /// The road it is on and how far from its `a` end, metres.
    pub segment: SegmentId,
    pub from_a: f32,
    /// The player asked for a bay (used where the street has a parking lane at the stop: `bay_room`).
    pub bay: bool,
    /// Its name (`stop_name`).
    pub seed: u32,
    /// People waiting, those waiting longest first.
    pub queue: Vec<Waiting>,
}

/// Someone waiting at a stop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub who: CitizenId,
    /// Since when (tick).
    pub since: u64,
    /// The side of the road they wait on: for vehicles travelling `a -> b` (true) or `b -> a`.
    pub forward: bool,
}

/// A point of a line as the player drew it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum LinePoint {
    /// A stop it calls at.
    Stop(StopId),
    /// A point on a road it passes without stopping (to send it one way rather than another).
    Via([f32; 2]),
}

/// A line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Its number (unique among the lines).
    pub number: u16,
    /// Index into the interface's line colours.
    pub colour: u8,
    /// The stops and via points in the order drawn.
    pub points: Vec<LinePoint>,
    /// Back to the first stop after the last (a loop), or back the same way (there and back).
    pub looped: bool,
    /// Vehicles it runs.
    pub vehicles: u8,
    /// Fare, cents.
    pub fare: u16,
    pub fleet: Fleet,
    /// The calls, routes and timetable (worked out on change, kept).
    pub plan: LinePlan,
    /// Today's and yesterday's figures.
    pub today: LineDay,
    pub yesterday: LineDay,
    /// When the last vehicle left the depot for it (tick).
    pub dispatched: u64,
}

impl Line {
    /// The stops in drawn order.
    pub fn stops(&self) -> impl Iterator<Item = StopId> + '_ {
        self.points.iter().filter_map(|p| match p {
            LinePoint::Stop(s) => Some(*s),
            LinePoint::Via(_) => None,
        })
    }

    /// Seconds between two vehicles by the timetable (`None`: no vehicles, or no plan).
    pub fn headway_s(&self) -> Option<f32> {
        (self.vehicles > 0 && self.plan.cycle_s > 0.0 && self.plan.cut.is_empty())
            .then(|| self.plan.cycle_s / self.vehicles as f32)
    }
}

/// A call: a stop, and the direction it is served in (`a -> b` of its road when `forward`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub stop: StopId,
    pub forward: bool,
}

/// The way from one call to the next.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Leg {
    /// Segments after the call's own, the last one being the next call's (empty: the next call is further along
    /// the same road).
    pub route: Vec<SegmentId>,
    /// Metres from call to call.
    pub length: f32,
    /// Seconds the timetable allows for the drive.
    pub run_s: f32,
}

/// A line's calls, routes and timetable.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LinePlan {
    /// The calls of one round, in order; after the last comes the first again.
    pub calls: Vec<Call>,
    /// `legs[i]` runs from `calls[i]` to the next.
    pub legs: Vec<Leg>,
    /// Legs without a way (the line does not run while there are any).
    pub cut: Vec<u16>,
    /// Seconds from the first call to each call by the timetable, and for the whole round.
    pub at_s: Vec<f32>,
    pub cycle_s: f32,
}

impl LinePlan {
    /// The call after `i`.
    pub fn next(&self, i: u16) -> u16 {
        if self.calls.is_empty() {
            0
        } else {
            ((i as usize + 1) % self.calls.len()) as u16
        }
    }

    /// Timetable seconds from call `i` to call `j` going forward round the line.
    pub fn ride_s(&self, i: u16, j: u16) -> f32 {
        let (a, b) = (
            self.at_s.get(i as usize).copied().unwrap_or(0.0),
            self.at_s.get(j as usize).copied().unwrap_or(0.0),
        );
        if b > a { b - a } else { b - a + self.cycle_s }
    }

    /// Metres of the whole round.
    pub fn length(&self) -> f32 {
        self.legs.iter().map(|l| l.length).sum()
    }
}

/// A line's figures for one day.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LineDay {
    /// People who boarded.
    pub riders: u32,
    /// Fares taken, dollars.
    pub fares: f32,
    /// Running cost, dollars (vehicle hours in service).
    pub cost: f32,
    /// Most people aboard one vehicle on leaving a stop.
    pub peak_load: u16,
    /// The call it was at (`u16::MAX`: none yet).
    pub peak_call: u16,
    /// Seconds late at stops (summed) and stops counted (early counts as on time).
    pub late_s: f32,
    pub late_n: u32,
    /// People left behind by a full vehicle, and who gave up waiting.
    pub left_behind: u32,
    pub gave_up: u32,
}

impl LineDay {
    /// Mean lateness at stops, seconds.
    pub fn lateness_s(&self) -> f32 {
        if self.late_n == 0 {
            0.0
        } else {
            self.late_s / self.late_n as f32
        }
    }
}

/// A transit vehicle's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BusState {
    /// From the depot to its first stop.
    ToLine,
    /// On its way to a call.
    Running,
    /// At a call, doors open (or waiting for its time) until `Bus::until`.
    AtStop,
    /// Back to the depot (the line has fewer vehicles now, or is gone).
    ToDepot,
}

/// Someone aboard.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aboard {
    pub who: CitizenId,
    /// The call they get off at.
    pub alight: u16,
}

/// A line's vehicle (beside its `Vehicle`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    pub line: LineId,
    /// The call it is heading for or standing at.
    pub call: u16,
    pub state: BusState,
    pub aboard: Vec<Aboard>,
    /// At a stop: until when (tick).
    pub until: u64,
    /// When the timetable has it at `call` (tick).
    pub due: u64,
    /// In a bay at the stop (out of the lane).
    pub in_bay: bool,
    /// The depot it came from (and goes back to).
    pub depot: Option<BuildingId>,
    /// When it last left a stop (tick).
    pub left: u64,
}

/// What a rider is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RideStage {
    /// Walking to the stop of the current leg.
    ToStop,
    /// In the stop's queue.
    Waiting,
    /// Aboard this vehicle.
    Riding(VehicleId),
    /// Walking from the last stop to the door.
    FromStop,
}

/// One ride of a trip: a line from one call to another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RideLeg {
    pub line: LineId,
    pub board: u16,
    pub alight: u16,
}

/// A citizen on a trip by public transport.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rider {
    pub to: BuildingId,
    /// One ride, or two with a change.
    pub legs: Vec<RideLeg>,
    /// The ride under way (index into `legs`).
    pub leg: u8,
    pub stage: RideStage,
    /// When the current stage began (tick).
    pub since: u64,
    /// The stop whose queue they are in (while waiting).
    pub at: Option<StopId>,
}

impl Rider {
    pub fn current(&self) -> Option<RideLeg> {
        self.legs.get(self.leg as usize).copied()
    }
}

/// Something the player should hear about the lines (the interface shows each once).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub line: LineId,
    pub number: u16,
    /// Where it happened.
    pub at: [f32; 2],
    pub what: NoticeKind,
    pub tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeKind {
    /// A road edit cut the line here and no other way was found: it stops running until mended.
    Cut,
    /// A road edit cut the line and it was rerouted.
    Rerouted,
    /// A stop's road was taken away: the stop is gone from the line.
    StopLost,
    /// The line is running again.
    Mended,
    /// No depot to send vehicles from.
    NoDepot,
}

/// Figures over all lines for a day.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TransitDay {
    /// Trips a ride was on offer for (both ends near a stop of a running line), and those made by public transport
    /// (decided), boardings, fares, running cost (dollars).
    pub offered: u32,
    pub trips: u32,
    pub boardings: u32,
    pub fares: f32,
    pub running: f32,
    /// Trips given up at a stop.
    pub gave_up: u32,
    /// Door-to-door seconds of trips that ended, and how many.
    pub ride_s: f64,
    pub rides: u32,
    /// Calls a vehicle reached off its stop's road (sent another way round a road edit): nobody got on or off.
    pub missed: u32,
}

/// All public transport state (see the module docs). Saved in extension block 20.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Transit {
    pub stops: IdMap<StopId, Stop>,
    pub lines: IdMap<LineId, Line>,
    pub buses: SideTable<VehicleId, Bus>,
    pub riders: SideTable<CitizenId, Rider>,
    /// Workers whose last trip to work was a ride (they plan their departure by it).
    pub commuters: SideTable<CitizenId, ()>,
    /// Tram track by road piece (`track`).
    pub tracks: Tracks,
    /// Bumped whenever a stop, a line or track changes (renderers, the trip tables).
    pub version: u64,
    pub today: TransitDay,
    pub yesterday: TransitDay,
    /// What the player should hear, newest last (at most `NOTICES_KEPT`).
    pub notices: Vec<Notice>,
    /// Derived tables (not saved, ignored by `==`).
    #[serde(skip)]
    pub(crate) cache: table::Cache,
}

/// Notices kept.
pub const NOTICES_KEPT: usize = 32;

impl Transit {
    /// Is `v` a line's vehicle?
    pub fn is_bus(&self, v: VehicleId) -> bool {
        self.buses.get(v).is_some()
    }

    /// Nothing to do: no lines (and so no vehicles or riders).
    pub fn is_idle(&self) -> bool {
        self.lines.is_empty() && self.buses.values().next().is_none() && self.riders.values().next().is_none()
    }

    /// The stops and lines without the people and vehicles on them (the planner's copy of the world).
    pub fn shapes(&self) -> Transit {
        let mut t = Transit {
            stops: self.stops.clone(),
            lines: self.lines.clone(),
            tracks: self.tracks.clone(),
            version: self.version,
            ..Transit::default()
        };
        for s in t.stops.values_mut() {
            s.queue.clear();
        }
        t
    }

    pub(crate) fn notice(&mut self, n: Notice) {
        self.notices.push(n);
        if self.notices.len() > NOTICES_KEPT {
            self.notices.remove(0);
        }
    }
}

/// A stop's name, from its seed and the roads near it (stable: the same stop keeps its name).
pub fn stop_name(world: &World, s: StopId) -> String {
    let Some(stop) = world.transit.stops.get(s) else {
        return String::from("Stop");
    };
    view::name_of(world, stop)
}

/// One tick of public transport, after the traffic: vehicles that reached a stop, vehicles leaving the depot,
/// people giving up, the day's figures.
pub(crate) fn tick(world: &mut World) {
    if world.time.tick_of_day == 0 {
        let t = &mut world.transit;
        t.yesterday = std::mem::take(&mut t.today);
        for l in t.lines.values_mut() {
            l.yesterday = std::mem::take(&mut l.today);
            l.today.peak_call = u16::MAX;
        }
    }
    if world.transit.lines.is_empty() && world.transit.buses.values().next().is_none() {
        return;
    }
    bus::tick(world);
}

/// The riders, queues, loads and vehicles hold together (`World::check_sim_invariants`): every rider is a citizen
/// on a ride on the map and every such citizen a rider; everyone in a queue is a rider waiting there, everyone aboard
/// a rider riding that vehicle (and the other way round); every line vehicle is on the road with a trip.
pub fn check(world: &World) -> Result<(), String> {
    use crate::citizens::{Location, TravelMode};
    track::check_tracks(world)?;
    let t = &world.transit;
    for (c, r) in t.riders.iter() {
        let ok = world.citizens.get(c).is_some_and(|x| {
            matches!(x.location, Location::Travelling(j) if j.mode == TravelMode::Transit && j.arrive_tick.is_none())
        });
        if !ok {
            return Err(format!("rider {c:?} is not on a ride"));
        }
        for l in &r.legs {
            let calls = t.lines.get(l.line).map_or(0, |x| x.plan.calls.len());
            if l.board as usize >= calls || l.alight as usize >= calls {
                return Err(format!("rider {c:?}: a leg's call is not in its line's plan"));
            }
        }
        match r.stage {
            RideStage::Waiting => {
                let at = r.at.and_then(|s| t.stops.get(s));
                if !at.is_some_and(|s| s.queue.iter().any(|w| w.who == c)) {
                    return Err(format!("rider {c:?} waits but is in no queue"));
                }
            }
            RideStage::Riding(v) if !t.buses.get(v).is_some_and(|b| b.aboard.iter().any(|a| a.who == c)) => {
                return Err(format!("rider {c:?} rides {v:?} but is not aboard"));
            }
            _ => {}
        }
    }
    for (c, x) in world.citizens.iter() {
        if let Location::Travelling(j) = x.location
            && j.mode == TravelMode::Transit
            && j.arrive_tick.is_none()
            && t.riders.get(c).is_none()
        {
            return Err(format!("{c:?} is on a ride on the map but no rider"));
        }
    }
    for (s, st) in t.stops.iter() {
        for w in &st.queue {
            if !t
                .riders
                .get(w.who)
                .is_some_and(|r| r.stage == RideStage::Waiting && r.at == Some(s))
            {
                return Err(format!("{:?} in the queue at {s:?} is not waiting", w.who));
            }
        }
    }
    for (v, b) in t.buses.iter() {
        if !world.vehicles.contains_key(v) || world.traffic.trips.get(v).is_none() {
            return Err(format!("line vehicle {v:?} is not on the road"));
        }
        for a in &b.aboard {
            if !t.riders.get(a.who).is_some_and(|r| r.stage == RideStage::Riding(v)) {
                return Err(format!("{:?} aboard {v:?} is not riding it", a.who));
            }
        }
    }
    Ok(())
}

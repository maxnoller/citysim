//! `citysim_sim` — the headless, deterministic city simulation.
//!
//! All game state and rules live here. There is no Bevy dependency: the game
//! crate owns a [`World`], sends it [`Command`]s, calls [`World::step`] on a
//! fixed timestep and draws what it reads from the World's public fields.
//!
//! # People
//!
//! Every resident is a [`Citizen`] in a [`Household`]: an age on a
//! compressed calendar (`balance::DAYS_PER_YEAR` days a year), a life stage,
//! maybe a job of their own (workplace, wage by tier, shift), what they are
//! doing and where they are (inside a building, or on a trip: in a car drawn
//! on the road, waiting for it, on foot on the pavements, or off screen), a
//! leisure need, happiness with its components and a short journal.
//! Households hold the members, money, rent, goods and one or two cars.
//! The rules: `day` (each citizen's
//! day: work shifts, shopping, leisure, sleep; their trips), `life`
//! (payday, ageing, births, moving out, couples, deaths, happiness, leaving,
//! the job search), `households` (arrivals by household type, leaving),
//! `errands` (goods deliveries driven by shop sales), `people`
//! (bookkeeping). Read API for the interface: [`inspect`]. Some fields
//! (`Household::job`, `Stats::population`, `Stats::workforce`, the budget)
//! are derived from the citizens.
//!
//! Coordinates: the map is `World::map` ([`MapSize`]: [`MAP_CELLS`] x
//! [`MAP_CELLS`] cells for the standard map, up to 1,536) cells of
//! [`CELL_SIZE`] metres. Sim space is 2D in metres; the centre of cell
//! `(x, y)` is `((x + 0.5) * CELL_SIZE, (y + 0.5) * CELL_SIZE)`.

// No `unwrap` in the simulation's own code: a failure that can happen is an
// error or an `expect` naming the invariant it relies on (tests may unwrap).
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

pub mod balance;
pub(crate) mod blocks;
pub(crate) mod build;
mod buildings;
pub mod capacity;
pub mod changes;
pub mod citizens;
pub mod command;
mod connected;
pub mod curve;
pub(crate) mod day;
pub mod demand;
pub mod derived;
pub mod drive;
pub mod economy;
mod errands;
pub mod faces;
pub mod fields;
pub mod geom;
mod grid;
pub mod growth;
pub mod households;
mod idmap;
pub mod inspect;
pub mod junction;
pub mod land;
pub mod life;
pub mod lots;
pub mod parking;
mod path;
pub mod people;
pub mod prof;
mod restore;
mod rng;
mod roads;
pub mod roundabout;
pub mod save;
pub mod scenarios;
pub mod services;
mod side;
mod spatial;
mod stats;
mod time;
pub mod traffic;
pub mod transit;
mod undo;
pub mod walk;
mod world;
pub mod zoning;

#[cfg(test)]
mod tests;

pub use buildings::{Building, BuildingId, Business, Facing, Footprint, Form, MAX_USES, Use, UseSlot, Uses};
pub use citizens::{
    Activity, Citizen, CitizenId, Education, Happiness, HappinessPart, HouseholdRole, Job, JobTier, JournalEntry,
    Journey, LifeEvent, LifeStage, Location, Shift, TravelMode,
};
pub use command::{
    Command, CommandError, JunctionChange, NodeChange, Outcome, PieceChange, PlannedNode, PlannedPiece, Preview,
};
pub use curve::{Curve, Pose};
pub use demand::{Demand, JoblessReason, JobsView};
pub use derived::Access;
pub use economy::{
    Attendance, Budget, DaySummary, Economy, FiscalReason, FiscalState, FiscalStatus, Receipts, RunningCosts,
    TrafficLoss,
};
pub use geom::{Cell, CellRect, MapSize};
pub use grid::{CellData, GridView, Occupant, Zone};
pub use growth::{BuildingMeta, GrowthState};
pub use households::{Household, HouseholdId, HouseholdKind, HouseholdState, Ledger};
pub use idmap::IdMap;
pub use inspect::{CityPeople, TripReason};
pub use junction::{
    ApproachView, Aspect, JunctionControl, JunctionSetting, JunctionState, JunctionView, SignalStage, Turn,
};
pub use people::{CommuteMoves, LifeCounts, People, PeopleDay, PlacePeople, TripTimes};
pub use restore::{BuildingRecord, RestoreProblem};
pub use rng::Rng;
pub use roads::{NodeId, Reserve, RoadKind, RoadNetwork, RoadNode, RoadSegment, SegmentId};
pub use roundabout::{RingProblem, RoundaboutSize};
pub use save::LoadError;
pub use services::{Facility, Placed, Service};
pub use side::SideTable;
pub use stats::Stats;
pub use time::SimTime;
pub use traffic::{Departure, JunctionMove, Place, TrafficState, Trip, TripPurpose, Vehicle, VehicleClass, VehicleId};
pub use transit::{Fleet, LineId, StopId, Transit, TransitCommand};
pub use undo::{EditRecord, UndoProblem};
pub use world::{Versions, World};
pub use zoning::{Block, Blocked, CellRef, Lattice, LatticeId, Side, ZoneCell, Zoning};

/// Cells per side of the standard map ([`MapSize::STANDARD`]; a world's own
/// size is `World::map`).
pub const MAP_CELLS: i32 = 256;
/// Edge length of one cell in metres.
pub const CELL_SIZE: f32 = 8.0;
/// Fixed simulation ticks per real second at 1x speed.
pub const TICKS_PER_SECOND: u32 = 20;
/// Edge length of the standard map in metres (a world's own:
/// `World::map.size_m()`).
pub const MAP_SIZE_M: f32 = MAP_CELLS as f32 * CELL_SIZE;

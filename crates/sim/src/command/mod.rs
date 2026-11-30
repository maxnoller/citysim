//! Player commands: validation, cost, preview and execution.
//!
//! Every command goes through [`plan`], which validates against the current
//! state without mutating it. `World::preview` returns the plan's summary;
//! `World::apply` executes the plan. So `preview(c).is_ok()` exactly when
//! `apply(c)` would succeed, and both report the same cost and cells.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::build::{self, Part, RoadPlan};
use crate::curve::Curve;
use crate::geom::{Cell, CellRect};
use crate::grid::Zone;
use crate::junction::{JunctionControl, JunctionSetting};
use crate::roads::{NodeId, RoadKind, RoadNetwork, SegmentId};
use crate::zoning::CellRef;
use crate::{BuildingId, World, balance, geom};

mod execute;
mod plan;
pub(crate) use execute::*;
pub(crate) use plan::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Shorthand: a straight road of `kind` between two cell centres
    /// (horizontal, vertical or 45°). Pieces already built as another kind
    /// are changed in place: a street becomes an avenue for the price
    /// difference, an avenue becomes a street for free (no refund). The
    /// highway stub never changes. `kind` must be buildable
    /// (`RoadKind::BUILDABLE`).
    BuildRoad { from: Cell, to: Cell, kind: RoadKind },
    /// A road of `kind` along `curve` (sim metres), anywhere on the map. An
    /// end within `balance::SNAP_NODE_M` of a node joins it; an end on an
    /// existing road splits it into a T; every crossing with an existing
    /// road becomes a junction splitting both. A straight curve laid exactly
    /// along an existing straight road changes that stretch's kind like
    /// `BuildRoad`. Refused (with the position) when too short, too tight
    /// for the kind, making arms closer than `MIN_ARM_ANGLE_DEG`, running
    /// along or too close beside another road, crossing itself, a building
    /// in the way, off the map, or not affordable. Priced by metre.
    BuildCurve { curve: Curve, kind: RoadKind },
    /// Change the kind of the part of `segment` from `from_m` to `to_m`
    /// metres from its `a` node (`0..=length` for all of it; the segment is
    /// split at interior ends). Upgrades cost the price difference by metre,
    /// downgrades are free.
    SetRoadKind {
        segment: SegmentId,
        from_m: f32,
        to_m: f32,
        kind: RoadKind,
    },
    /// Remove the part of `segment` from `from_m` to `to_m` metres from its
    /// `a` node (`0..=length` for all of it). Never refused for money.
    RemoveRoad { segment: SegmentId, from_m: f32, to_m: f32 },
    /// Remove several parts at once (`(segment, from_m, to_m)` each, as
    /// `RemoveRoad`; at most one part per segment): one change of the
    /// roads, so the zoning, junctions and indices follow once (undo of a
    /// large road takes it away in a few of these instead of one command
    /// per segment). Refused when a segment is missing or listed twice, or
    /// is the highway. Never refused for money.
    RemoveRoads { parts: Vec<(SegmentId, f32, f32)> },
    /// Shorthand: remove road pieces touching cells in the rectangle, and
    /// buildings overlapping it. The highway stub is not removable. Allowed
    /// without the money for it (the cost then pushes money negative), so a
    /// city in debt can still demolish roads to cut upkeep.
    Bulldoze { min: Cell, max: Cell },
    /// Remove everything in a convex quad (sim metres, either winding): the
    /// parts of roads whose centre line runs inside it and the buildings
    /// overlapping it. Never refused for money.
    BulldozeArea { quad: [[f32; 2]; 4] },
    /// Shorthand: zone (or with `None`, unzone) the eligible cells whose
    /// centre lies in the rectangle of world cells.
    SetZone { min: Cell, max: Cell, zone: Option<Zone> },
    /// Zone (or unzone) every eligible cell whose centre lies inside a
    /// convex quad (sim metres, either winding).
    ZoneArea { quad: [[f32; 2]; 4], zone: Option<Zone> },
    /// Zone (or unzone) these cells (those that are eligible).
    ZoneCells { cells: Vec<CellRef>, zone: Option<Zone> },
    /// Fraction in `0.0..=balance::MAX_TAX_RATE`.
    SetTaxRate(f32),
    /// Choose how the junction at this cell's centre (a node with three or
    /// more arms) is controlled. `Auto` lets the sim decide.
    SetJunctionControl { cell: Cell, control: JunctionSetting },
    /// The same for a junction node anywhere.
    SetNodeControl { node: NodeId, control: JunctionSetting },
    /// Put a demolished building back from the record taken before the
    /// demolition (`World::building_record`; the interface's undo): the
    /// same building with its households and staff, as far as they have
    /// not settled elsewhere, and the demolition cost refunded. Refused
    /// (`CannotRestore`) when the lot has changed. See [`crate::BuildingRecord`].
    RestoreBuilding(Box<crate::restore::BuildingRecord>),
    /// Make the junction at `node` a roundabout of `size`, or (`None`) an
    /// ordinary junction again (its control setting as before). The roads
    /// stay; the arms end at the ring. Buildings on the ring's land are
    /// taken down (`Preview::buildings`, the bulldozer's price is part of
    /// `cost`), zone cells under it are blocked. Refused with
    /// `CommandError::Roundabout` and the reason when that size does not
    /// fit (see `roundabout::fit`). Priced by size
    /// (`balance::ROUNDABOUT_COST`); a change of size pays the new size,
    /// taking a roundabout away refunds nothing and is never refused for
    /// money.
    SetRoundabout {
        node: NodeId,
        size: Option<crate::roundabout::RoundaboutSize>,
    },
    /// A road command (`BuildRoad`, `BuildCurve`, `SetRoadKind`) that clears
    /// its way: the buildings standing in the reserve the road needs
    /// (`RoadKind::reserve_half_width_m`, measured as the refusal measures
    /// it) that give way to roads (`Building::gives_way_to_roads`: every
    /// grown building) are taken down with it, as the bulldozer would
    /// (residents leave, staff lose the job, the lot's cells under the road
    /// lose their zone), and paid for at the bulldozer's price
    /// (`Preview::demolition_cost`, part of `cost`). `Preview::buildings`
    /// lists them. Refused as the inner command is for everything else,
    /// and with `BuildingInTheWay` for a building that does not give way;
    /// any other inner command is refused (`NotARoadCommand`). The inner
    /// commands alone are unchanged: a building in the way refuses them.
    Clearing(Box<Command>),
    /// Give back a payment of `amount` that a road command (`BuildRoad`,
    /// `BuildCurve`, `SetRoadKind`, `Clearing`) made at `tick` for its road
    /// (`Preview::road_cost`), once: the interface's undo sends it after
    /// taking the road back. The session's latest
    /// `economy::RECEIPTS_KEPT` payments are kept (never saved); refused
    /// (`NoSuchReceipt`) for any other.
    Refund { tick: u64, amount: i64 },
    /// Take an action back exactly (the interface's undo; see
    /// [`crate::EditRecord`]): roads, junction settings and rings, land,
    /// buildings with their people, and money as before the action.
    /// Refused (`CannotUndo`) when the roads are no longer as the action
    /// left them. `Preview::buildings`: buildings grown since on the
    /// action's land, which go; `cost`: minus what the action cost.
    Undo(Box<crate::undo::EditRecord>),
    /// Place a building of the catalogue (`services::CATALOGUE`) on the lot
    /// laid out from front cell `cell` with its front towards `facing`
    /// (`services::plot` says where it may stand; `services::snap` is the
    /// placing tool's choice). Paid at its price. Refused with
    /// `CannotPlace` and the reason (`services::PlaceProblem`), or
    /// `InsufficientFunds`. `Preview::placed` is its footprint,
    /// `zone_cells` its cells. A placed building does not give way to roads;
    /// the bulldozer takes it down (no refund).
    Place {
        facility: crate::services::Facility,
        cell: CellRef,
        facing: crate::Facing,
    },
    /// Fund placed building `building` at `percent` of its normal budget
    /// (`services::FUNDING_MIN..=FUNDING_MAX`): its capacity and upkeep
    /// scale with it.
    SetFunding { building: BuildingId, percent: u8 },
    /// Lines and stops (`transit::TransitCommand`).
    Transit(crate::transit::TransitCommand),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CommandError {
    /// A cell (or the whole rectangle) lies outside the map.
    OutOfBounds,
    /// Road start and end are the same cell.
    ZeroLength,
    /// `BuildRoad`: not horizontal, vertical or exactly diagonal.
    NotStraight,
    /// A building stands on this cell of the road.
    BlockedByBuilding(Cell),
    /// No longer produced (crossing diagonals now make a junction); kept so
    /// matches on old variants still compile.
    DiagonalCrossing(Cell),
    InsufficientFunds {
        cost: i64,
        money: i64,
    },
    InvalidTaxRate(f32),
    /// The road kind cannot be built by the player (the highway).
    InvalidRoadKind(RoadKind),
    /// No junction (node with three or more arms) at this cell.
    NotAJunction(Cell),
    /// A road (or a piece it would leave between two nodes) shorter than
    /// `min` metres, at `at`.
    TooShort {
        at: [f32; 2],
        length: f32,
        min: f32,
    },
    /// Curve radius `radius` at `at` is below the kind's minimum.
    TooTight {
        at: [f32; 2],
        radius: f32,
        min: f32,
    },
    /// Two arms at the node `at` would meet at `degrees`, below the
    /// minimum.
    SharpAngle {
        at: [f32; 2],
        degrees: f32,
        min: f32,
    },
    /// Runs along or too close beside an existing road (or a node) at `at`.
    TooClose {
        at: [f32; 2],
    },
    /// The curve crosses itself at `at`.
    SelfCrossing {
        at: [f32; 2],
    },
    /// A building stands in the way at `at`.
    BuildingInTheWay {
        at: [f32; 2],
        building: BuildingId,
    },
    /// The point `at` is off the map.
    OffMap {
        at: [f32; 2],
    },
    /// The segment does not exist (or the range is empty).
    NoSuchRoad,
    /// No junction at that node.
    NotANode,
    /// A node would get `arms` arms, more than `balance::MAX_NODE_ARMS`.
    TooManyArms {
        at: [f32; 2],
        arms: u8,
    },
    /// `RestoreBuilding`: the building cannot be put back, and why.
    CannotRestore(crate::restore::RestoreProblem),
    /// `SetRoundabout`: why that roundabout does not fit there.
    Roundabout(crate::roundabout::RingProblem),
    /// `Clearing` around a command that does not build or change a road.
    NotARoadCommand,
    /// `Refund`: no such payment (refunded already, too old, or from
    /// before the game was loaded).
    NoSuchReceipt,
    /// `Undo`: the action cannot be taken back, and why.
    CannotUndo(crate::undo::UndoProblem),
    /// `Place`, `SetFunding`: why not.
    CannotPlace(crate::services::PlaceProblem),
    Transit(crate::transit::LineProblem),
}

impl CommandError {
    /// Where the problem is, sim metres, when it has a place.
    pub fn at(&self) -> Option<[f32; 2]> {
        match *self {
            CommandError::BlockedByBuilding(c) | CommandError::DiagonalCrossing(c) | CommandError::NotAJunction(c) => {
                Some(c.center())
            }
            CommandError::TooShort { at, .. }
            | CommandError::TooTight { at, .. }
            | CommandError::SharpAngle { at, .. }
            | CommandError::TooClose { at }
            | CommandError::SelfCrossing { at }
            | CommandError::BuildingInTheWay { at, .. }
            | CommandError::OffMap { at }
            | CommandError::TooManyArms { at, .. } => Some(at),
            CommandError::Roundabout(p) => p.at(),
            CommandError::CannotPlace(p) => p.at(),
            CommandError::Transit(p) => p.at(),
            _ => None,
        }
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::OutOfBounds => write!(f, "outside the map"),
            CommandError::ZeroLength => write!(f, "road needs two different cells"),
            CommandError::NotStraight => write!(f, "roads must be straight or 45 degrees"),
            CommandError::BlockedByBuilding(c) => write!(f, "building in the way at ({}, {})", c.x, c.y),
            CommandError::DiagonalCrossing(c) => write!(f, "diagonal roads cannot cross near ({}, {})", c.x, c.y),
            CommandError::InsufficientFunds { cost, money } => write!(f, "costs ${cost}, you have ${money}"),
            CommandError::InvalidTaxRate(r) => write!(f, "tax rate {r} out of range"),
            CommandError::InvalidRoadKind(k) => write!(f, "{k:?} roads cannot be built"),
            CommandError::NotAJunction(c) => write!(f, "no junction at ({}, {})", c.x, c.y),
            CommandError::TooShort { length, min, .. } => {
                write!(f, "too short: {length:.1} m, roads need at least {min:.0} m")
            }
            CommandError::TooTight { radius, min, .. } => {
                write!(f, "curve too tight: radius {radius:.0} m, this road needs {min:.0} m")
            }
            CommandError::SharpAngle { degrees, min, .. } => {
                write!(f, "roads meet at {degrees:.0}°, at least {min:.0}° needed")
            }
            CommandError::TooClose { .. } => write!(f, "too close to another road"),
            CommandError::SelfCrossing { .. } => write!(f, "the road crosses itself"),
            CommandError::BuildingInTheWay { .. } => write!(f, "a building is in the way"),
            CommandError::OffMap { .. } => write!(f, "outside the map"),
            CommandError::NoSuchRoad => write!(f, "no such road"),
            CommandError::NotANode => write!(f, "no junction there"),
            CommandError::TooManyArms { arms, .. } => write!(f, "{arms} roads cannot meet at one junction"),
            CommandError::CannotRestore(p) => write!(f, "cannot put the building back: {p}"),
            CommandError::Roundabout(p) => write!(f, "{p}"),
            CommandError::NotARoadCommand => write!(f, "only roads clear their way"),
            CommandError::NoSuchReceipt => write!(f, "nothing to refund"),
            CommandError::CannotUndo(p) => write!(f, "cannot undo: {p}"),
            CommandError::CannotPlace(p) => write!(f, "{p}"),
            CommandError::Transit(p) => write!(f, "{p}"),
        }
    }
}

impl std::error::Error for CommandError {}

/// What a command would do. Returned by `World::preview`; `World::apply`
/// returns the same ([`Outcome`]).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Preview {
    /// Money that will be spent.
    pub cost: i64,
    /// World-grid cells the command affects: for `BuildRoad` every cell of
    /// the line, for zoning the world cells of the cells that get (un)zoned,
    /// for bulldoze the cells cleared, for junction control the junction's
    /// cell.
    pub cells: Vec<Cell>,
    /// Roads: new road length in cells (`length_m / CELL_SIZE`, rounded).
    pub new_pieces: u32,
    /// Roads: changed road length in cells, to a pricier kind.
    pub upgraded: u32,
    /// Roads: changed road length in cells, to a cheaper kind (no refund).
    pub downgraded: u32,
    /// Junction control: what changes.
    pub junction: Option<JunctionChange>,
    /// `SetRoundabout`: what changes.
    pub roundabout: Option<RoundaboutChange>,
    /// Roads: the pieces built or changed, as they will be (split at every
    /// node they will have).
    pub pieces: Vec<PlannedPiece>,
    /// Roads: the nodes the command makes or joins.
    pub nodes: Vec<PlannedNode>,
    /// Roads: metres of new road.
    pub length_m: f32,
    /// Removal: the road parts removed.
    pub removed: Vec<Curve>,
    /// Removal, and roads clearing their way (`Command::Clearing`):
    /// buildings demolished, in id order.
    pub buildings: Vec<BuildingId>,
    /// Roads clearing their way and roundabouts: the part of `cost` that
    /// pays for taking down `buildings` (the bulldozer's price).
    pub demolition_cost: i64,
    /// Road commands and `SetRoundabout`: the part of `cost` paid for road
    /// or ring (the rest is `demolition_cost`); `Command::Refund` can give
    /// it back.
    pub road_cost: i64,
    /// Zoning: the cells that get (un)zoned.
    pub zone_cells: Vec<CellRef>,
    /// Road commands: roundabouts the edit leaves too little room, rebuilt
    /// at the largest size that still fits (`after`) or turned back into
    /// ordinary junctions (`after: None`; their land goes back to zoning).
    #[serde(default)]
    pub rings: Vec<RoundaboutChange>,
    /// Roads clearing their way: buildings that stay because only their
    /// yard is in the way, with the shorter lot they keep, in id order.
    pub shortened: Vec<(BuildingId, crate::Footprint)>,
    /// `Place`: the footprint of the building placed.
    #[serde(default)]
    pub placed: Option<crate::Footprint>,
    /// A line drawn (`TransitCommand::SetLine`): its way and stops.
    #[serde(default)]
    pub line: Option<crate::transit::LinePreview>,
}

/// One road piece of a [`Preview`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlannedPiece {
    pub curve: Curve,
    pub kind: RoadKind,
    pub change: PieceChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PieceChange {
    New,
    /// An existing piece becomes a pricier kind.
    Upgrade,
    /// An existing piece becomes a cheaper kind.
    Downgrade,
}

/// A node a road command makes or uses.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlannedNode {
    pub pos: [f32; 2],
    pub change: NodeChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodeChange {
    /// A new dead end.
    End,
    /// Joins an existing node (a new arm).
    Join,
    /// Splits an existing road into a T.
    Split,
    /// A crossing with an existing road (both split).
    Crossing,
}

/// Effect of `Command::SetJunctionControl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JunctionChange {
    pub node: NodeId,
    pub setting_before: JunctionSetting,
    pub setting_after: JunctionSetting,
    pub control_before: JunctionControl,
    pub control_after: JunctionControl,
}

/// Effect of `Command::SetRoundabout`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RoundaboutChange {
    pub node: NodeId,
    pub before: Option<crate::roundabout::RoundaboutSize>,
    pub after: Option<crate::roundabout::RoundaboutSize>,
}

/// What a command did. Returned by `World::apply`; equals the preview.
pub type Outcome = Preview;

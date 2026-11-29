//! Junctions: geometry, movements, control (traffic lights, priority or a
//! roundabout) and signal timing. Pure functions of the road graph plus a
//! small serialised state per junction; vehicles (`traffic`) ask it who may
//! enter.
//!
//! # Geometry
//!
//! Every node has one *arm* per attached segment, in `node.segments` order.
//! An arm's stop line sits `setback` metres from the node (0 at dead ends
//! and straight continuations), so a junction of wide roads has a box of
//! real size. Traffic drives on the right: in sim space the right of a
//! travel direction `d` is `(-d.y, d.x)`; lane 0 is the kerb lane.
//!
//! A *movement* is a path through the box from one in-lane to one out-lane
//! (a quadratic curve between the two lane points, control point where the
//! lane lines meet). Two movements *conflict* when their paths cross,
//! merge into the same out-lane, or come within `MOVEMENT_CLEARANCE_M` of
//! each other (`NEIGHBOUR_CLEARANCE_M` for neighbouring lanes of one
//! approach); movements from the same in-lane follow each other instead.
//! The crossing test is topological: the in- and out-lane points lie
//! around the node, and two paths cross exactly when their end points
//! interleave around it (U-turns conflict with everything). No
//! trigonometry, so it is the same on every machine.
//!
//! # Control
//!
//! Every node with three or more arms has a [`JunctionControl`]:
//! * `Signal`: traffic lights with a phase plan built from the geometry
//!   (opposite approaches share a phase; a protected left phase for
//!   approaches with turn pockets, `POCKET_LEFT_PHASES`), actuated timing
//!   (phases skip when nobody waits, end early when their approaches empty,
//!   extend while a queue still discharges), and fixed cycle offsets along
//!   avenues so a platoon meets green lights.
//! * `Priority`: the major road (higher class, then the straight-through
//!   pair) has right of way; the others give way and enter on a gap.
//! * `Roundabout`: a junction with a ring (`JunctionState::ring`, built
//!   with `Command::SetRoundabout`); entering traffic gives way to the ring.
//!
//! `JunctionSetting::Auto` picks signals where avenues (or an avenue and
//! the highway) meet and where a junction was busy yesterday (vehicles let
//! in plus vehicles still queued in its busiest minute); elsewhere
//! priority, so streets joining or crossing an avenue give way to it until
//! the junction gets busy.
//! The player overrides it per junction with `Command::SetJunctionControl`.

use serde::{Deserialize, Serialize};

use crate::curve::{ArcTable, Curve};
use crate::roads::{NodeId, RoadKind, RoadNetwork, SegmentId};
use crate::{Cell, TICKS_PER_SECOND, World, balance, geom};

mod control;
mod geometry;
mod pocket;
mod shape;
mod signal;
mod view;
pub(crate) use control::*;
pub use geometry::*;
pub use pocket::*;
pub use shape::*;
pub use signal::*;
pub use view::*;

/// How a junction is controlled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum JunctionControl {
    /// Traffic lights.
    Signal,
    /// Stop / give-way signs: the minor roads yield to the major road.
    #[default]
    Priority,
    /// A roundabout (`JunctionState::ring`): entering traffic gives way to
    /// the ring. Saved as `Priority` in the body (the ring itself travels
    /// in the extension block).
    Roundabout,
}

/// The body of a save stores a roundabout's control as `Priority` (older
/// builds read it; the ring is restored from the extension block).
fn control_in_body<S: serde::Serializer>(c: &JunctionControl, s: S) -> Result<S::Ok, S::Error> {
    match c {
        JunctionControl::Roundabout => JunctionControl::Priority.serialize(s),
        other => other.serialize(s),
    }
}

/// What the player asked for at a junction (`Command::SetJunctionControl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum JunctionSetting {
    /// The sim decides (signals where an avenue meets or the junction is
    /// busy, priority otherwise).
    #[default]
    Auto,
    Signal,
    Priority,
}

/// What a traffic light shows to one approach (or one movement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Aspect {
    Green,
    Yellow,
    Red,
}

/// Kind of a movement through a junction, as seen by the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Turn {
    Straight,
    Right,
    /// Crosses oncoming traffic.
    Left,
    /// Back the way it came (dead ends, or when nothing else works).
    UTurn,
}

/// Everything the sim keeps per junction (node with three or more arms;
/// nodes with fewer arms keep geometry only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionState {
    /// Player override.
    pub setting: JunctionSetting,
    /// Control in force.
    #[serde(serialize_with = "control_in_body")]
    pub control: JunctionControl,
    /// Arms in `node.segments` order.
    pub arms: Vec<Arm>,
    pub movements: Vec<Movement>,
    /// Bit `j` of `conflicts[i]`: movements `i` and `j` cross or merge.
    pub conflicts: Vec<u128>,
    /// For conflicting movements `i`, `j`: how far along `i` (metres, the
    /// car's centre) a car must be before it no longer blocks `j` (it is
    /// past where their paths meet). Derived from the movements; rebuilt
    /// when empty (not saved).
    #[serde(skip)]
    pub clear_after: ClearTable,
    pub plan: Option<SignalPlan>,
    pub signal: SignalState,
    /// Vehicles stopped or crawling on each approach (by arm).
    pub queue: Vec<u16>,
    /// Vehicles that entered the box in the current minute of vehicle
    /// time, and the busiest minute today / yesterday (auto control: the
    /// vehicles let in during a minute plus those still queued at its end).
    pub entered_minute: u16,
    pub peak_minute_today: u16,
    pub peak_minute_yesterday: u16,
    /// Auto control decided at the last midnight: was it busy?
    pub busy: bool,
    /// Junctions with a major road: the minor approaches' demand, counted
    /// like `entered_minute` / `peak_minute_*` (vehicles from minor arms let
    /// in during a minute plus those still queued on them at its end). Auto
    /// control signalises such a junction on this, not on the major road's
    /// own traffic. Saved in the extension block (`save`).
    #[serde(skip)]
    pub minor_minute: u16,
    #[serde(skip)]
    pub minor_peak_today: u16,
    #[serde(skip)]
    pub minor_peak_yesterday: u16,
    /// Tick from which the box is clear of the last vehicle let in.
    pub clear_at: u64,
    /// Arm whose straight line was served last, and vehicles let through
    /// since (interim priority rule).
    pub last_served: u8,
    pub phase_count: u16,
    /// A roundabout of this size (`Command::SetRoundabout`); `setting` is
    /// what the junction goes back to without it. Saved in the extension
    /// block (`save`).
    #[serde(skip)]
    pub ring: Option<crate::roundabout::RoundaboutSize>,
    /// The ring's geometry and tables (derived from `ring` and the roads).
    #[serde(skip)]
    pub ring_geom: RingCache,
}

/// [`JunctionState::ring_geom`]: derived, rebuilt with the junction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RingCache(pub Option<std::sync::Arc<crate::roundabout::Ring>>);

/// [`JunctionState::clear_after`]: a cache of the movements' geometry
/// (always equal for comparisons; empty until first used after a load).
#[derive(Debug, Clone, Default)]
pub struct ClearTable(pub(crate) Vec<f32>);

impl PartialEq for ClearTable {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl JunctionState {
    /// Build the caches a loaded state lacks: each movement's arc table
    /// (without it every pose along the movement builds the table again)
    /// and [`JunctionState::clear_after`].
    pub(crate) fn restore_caches(&mut self) {
        for m in &mut self.movements {
            m.restore_arc();
        }
        self.ensure_clear();
    }

    /// Fill [`JunctionState::clear_after`] if it is empty.
    pub(crate) fn ensure_clear(&mut self) {
        if self.clear_after.0.is_empty() && !self.movements.is_empty() {
            self.clear_after = ClearTable(build_clear(&self.movements, &self.conflicts));
        }
    }

    /// Does a car on movement `o`, `dist` metres along it, block a car
    /// that wants to enter on movement `m`? (They conflict and it has not
    /// passed where their paths meet.)
    pub fn blocks(&self, o: usize, dist: f32, m: usize) -> bool {
        if !self.conflict(o, m) {
            return false;
        }
        let n = self.movements.len().min(128);
        match self.clear_after.0.get(o * n + m) {
            Some(&c) => dist < c,
            None => true,
        }
    }

    /// Index of the arm for segment `s`.
    pub fn arm_of(&self, s: SegmentId) -> Option<usize> {
        self.arms.iter().position(|a| a.segment == s)
    }

    /// Movements from arm `from` (any lane) to arm `to`.
    pub fn movements_between(&self, from: usize, to: usize) -> impl Iterator<Item = (usize, &Movement)> + '_ {
        self.movements
            .iter()
            .enumerate()
            .filter(move |(_, m)| m.from_arm as usize == from && m.to_arm as usize == to)
    }

    /// The movement from `from` lane `lane` to arm `to`, or the nearest
    /// lane's movement when that lane has none.
    pub fn movement(&self, from: usize, lane: u8, to: usize) -> Option<usize> {
        let mut best: Option<(u8, usize)> = None;
        for (i, m) in self.movements_between(from, to) {
            let d = m.from_lane.abs_diff(lane);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, i));
            }
        }
        best.map(|b| b.1)
    }

    pub fn conflict(&self, a: usize, b: usize) -> bool {
        a < 128 && b < 128 && self.conflicts.get(a).is_some_and(|c| c >> b & 1 == 1)
    }

    /// Aspect shown to movement `m` right now (`None` without signals).
    pub fn movement_aspect(&self, m: usize) -> Option<Aspect> {
        let plan = self.plan.as_ref().filter(|_| self.control == JunctionControl::Signal)?;
        let mv = self.movements.get(m)?;
        let phase = plan.phases.get(self.signal.phase as usize)?;
        let in_phase = phase_allows(phase, mv);
        Some(match (in_phase, self.signal.stage) {
            (true, SignalStage::Green) => Aspect::Green,
            (true, SignalStage::Yellow) => Aspect::Yellow,
            _ => Aspect::Red,
        })
    }

    /// Does the current green phase protect movement `m` (no need to yield
    /// to oncoming traffic)? False when permissive or not green.
    pub fn protected(&self, m: usize) -> bool {
        let Some(plan) = self.plan.as_ref() else { return false };
        let Some(mv) = self.movements.get(m) else { return false };
        let Some(phase) = plan.phases.get(self.signal.phase as usize) else {
            return false;
        };
        phase_allows(phase, mv) && (phase.left_only || !matches!(mv.turn, Turn::Left | Turn::UTurn))
    }
}

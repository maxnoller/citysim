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

impl Serialize for JunctionState {
    /// The fields in their order, as a derived impl writes them, with the
    /// conflicts as [`JunctionState::conflict_bits`] gives them.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename = "JunctionState")]
        struct Body<'a> {
            setting: &'a JunctionSetting,
            #[serde(serialize_with = "control_ref_in_body")]
            control: &'a JunctionControl,
            arms: &'a Vec<Arm>,
            movements: &'a Vec<Movement>,
            conflicts: &'a [u128],
            plan: &'a Option<SignalPlan>,
            signal: &'a SignalState,
            queue: &'a Vec<u16>,
            entered_minute: u16,
            peak_minute_today: u16,
            peak_minute_yesterday: u16,
            busy: bool,
            clear_at: u64,
            last_served: u8,
            phase_count: u16,
        }
        fn control_ref_in_body<S: serde::Serializer>(c: &&JunctionControl, s: S) -> Result<S::Ok, S::Error> {
            control_in_body(c, s)
        }
        Body {
            setting: &self.setting,
            control: &self.control,
            arms: &self.arms,
            movements: &self.movements,
            conflicts: &self.conflict_bits(),
            plan: &self.plan,
            signal: &self.signal,
            queue: &self.queue,
            entered_minute: self.entered_minute,
            peak_minute_today: self.peak_minute_today,
            peak_minute_yesterday: self.peak_minute_yesterday,
            busy: self.busy,
            clear_at: self.clear_at,
            last_served: self.last_served,
            phase_count: self.phase_count,
        }
        .serialize(s)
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
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct JunctionState {
    /// Player override.
    pub setting: JunctionSetting,
    /// Control in force.
    #[serde(serialize_with = "control_in_body")]
    pub control: JunctionControl,
    /// Arms in `node.segments` order.
    pub arms: Vec<Arm>,
    pub movements: Vec<Movement>,
    /// Bit `j` of `conflicts[i]`: movements `i` and `j` cross or merge, as
    /// saved or set by hand. Where the tables are worked out from the
    /// movements (`clear_after.pairs` due: every junction but a roundabout
    /// or one without movements) it is empty and the bits are those of the
    /// car table, worked out when first needed (`conflict`,
    /// `conflict_bits`; a save writes them).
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

/// The set-back of each in-lane's stop line: the furthest the wait limit
/// of any movement long vehicles make asks (`build_wait_limits`), at most
/// `MAX_STOP_SETBACK_M`.
pub(crate) fn lane_holds(lanes: &[(u8, u8)], limits: &[f32], makes: &[bool]) -> Vec<f32> {
    (0..lanes.len())
        .map(|li| {
            (0..makes.len())
                .filter(|&m| makes[m])
                .filter_map(|m| limits.get(m * lanes.len() + li))
                .fold(balance::STOP_LINE_M, |a, &b| a.max(b.min(balance::MAX_STOP_SETBACK_M)))
        })
        .collect()
}

/// Does the limit of any movement long vehicles do not make go beyond its
/// lane's set-back stop line?
pub(crate) fn sweeps_beyond(lanes: &[(u8, u8)], limits: &[f32], holds: &[f32], makes: &[bool]) -> bool {
    let n = lanes.len();
    n > 0
        && limits
            .iter()
            .enumerate()
            .any(|(i, &x)| !makes.get(i / n).copied().unwrap_or(true) && x > holds[i % n])
}

/// [`JunctionState::clear_after`]: a cache of the movements' geometry
/// (always equal for comparisons; empty until first used after a load):
/// for conflicting movements `i`, `j` (index `i * n + j`) how far along `i`
/// a car must be before it no longer blocks `j`, between cars and where a
/// long vehicle is one of the two (with that case's conflicts).
#[derive(Debug, Clone, Default)]
pub struct ClearTable {
    /// By the table tiers of the two vehicles (`drive::Body::tier`, the one
    /// on the first movement times 3 plus the other's): conflict bits and
    /// clear distances (`car` is tier 0 against tier 0).
    pub(crate) pairs: Pairs,
    /// `build_wait_limits`: the in-lanes and how far back their waiting
    /// vehicles keep while a long vehicle is on each movement.
    pub(crate) wait_lanes: Vec<(u8, u8)>,
    pub(crate) wait_limits: Vec<f32>,
    /// Per in-lane of `wait_lanes`: the furthest any movement's limit asks
    /// (`lane_hold`).
    pub(crate) lane_holds: Vec<f32>,
    /// Per movement: long vehicles make it (`build_wait_limits`; the
    /// set-back stop lines are laid out for these).
    pub(crate) long_makes: Vec<bool>,
    /// Some other movement's limit goes beyond the set-back stop line
    /// (`JunctionState::sweep_hold`).
    pub(crate) sweep_holds: bool,
    /// The movements by arms: those from arm `a` to arm `b`, in movement
    /// order, are `pair_moves[pair_start[a * arms + b]..pair_start[a * arms +
    /// b + 1]]` (`movements_between`). Built for `indexed` movements and
    /// `index_arms` arms (empty, or for other ones: not used).
    pub(crate) pair_start: Vec<u32>,
    pub(crate) pair_moves: Vec<u16>,
    pub(crate) indexed: usize,
    pub(crate) index_arms: usize,
    /// `lane_hold` by arm and lane (`arm * HOLD_LANES + lane`), when built.
    pub(crate) hold_at: Vec<f32>,
}

/// Work out the tables of the junctions at `nodes` now ([`Pairs::get`] of each), on as many
/// threads as the machine has (each table is a function of its junction's
/// movements alone, so which thread works it out changes nothing).
pub(crate) fn warm_tables(states: &crate::side::SideTable<NodeId, JunctionState>, nodes: &[NodeId]) {
    let all: Vec<&JunctionState> = nodes
        .iter()
        .filter_map(|&n| states.get(n))
        .filter(|j| !j.clear_after.pairs.is_empty())
        .collect();
    let warm = |js: &[&JunctionState]| {
        for j in js {
            for k in 0..9 {
                let _ = j.clear_after.pairs.get(&j.movements, k);
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    if threads <= 1 || all.len() < 32 {
        warm(&all);
        return;
    }
    let per = all.len().div_ceil(threads);
    std::thread::scope(|s| {
        for part in all.chunks(per) {
            s.spawn(move || warm(part));
        }
    });
}

/// [`ClearTable::pairs`]: the nine tables of [`build_tables`], each worked
/// out the first time it is asked for (`tier_tables`: a pair of tiers and
/// its mirror together). Absent until [`Pairs::due`]: then the readers fall
/// back to the saved conflicts, as for a roundabout.
#[derive(Debug, Clone, Default)]
pub struct Pairs {
    due: bool,
    /// Which arms are a pedestrian street's way (`build_tables`).
    ways: Vec<bool>,
    tables: [std::sync::OnceLock<TierTable>; 9],
}

impl Pairs {
    /// Tables to be worked out from the movements when asked for.
    pub(crate) fn due(ways: Vec<bool>) -> Pairs {
        Pairs {
            due: true,
            ways,
            tables: Default::default(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.due
    }

    /// Forget the tables worked out (they are worked out again when asked
    /// for: development tools measuring what they hold).
    pub(crate) fn forget(&mut self) {
        self.tables = Default::default();
    }

    /// How many of the nine tables are worked out.
    pub(crate) fn made(&self) -> usize {
        self.tables.iter().filter(|t| t.get().is_some()).count()
    }

    /// Table `k` (`tier of the first movement * 3 + the other's`) for
    /// `movements` (those the tables are for: always the same ones).
    pub(crate) fn get(&self, movements: &[Movement], k: usize) -> Option<&TierTable> {
        if !self.due || k >= 9 {
            return None;
        }
        if let Some(t) = self.tables[k].get() {
            return Some(t);
        }
        let (ta, tb) = ((k / 3) as u8, (k % 3) as u8);
        let (lo, hi) = (ta.min(tb), ta.max(tb));
        let (x, y) = tier_tables(movements, &self.ways, lo, hi);
        let _ = self.tables[(hi * 3 + lo) as usize].set(y);
        let _ = self.tables[(lo * 3 + hi) as usize].set(x);
        self.tables[k].get()
    }
}

/// The movements between two arms, in movement order
/// ([`JunctionState::movements_between`]): from the index, or by a scan
/// of all of them where there is none.
pub struct MovesBetween<'a> {
    movements: &'a [Movement],
    list: Option<std::slice::Iter<'a, u16>>,
    next: usize,
    from: usize,
    to: usize,
}

impl<'a> Iterator for MovesBetween<'a> {
    type Item = (usize, &'a Movement);

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(list) = &mut self.list {
            let &i = list.next()?;
            return Some((i as usize, &self.movements[i as usize]));
        }
        while let Some(m) = self.movements.get(self.next) {
            let i = self.next;
            self.next += 1;
            if m.from_arm as usize == self.from && m.to_arm as usize == self.to {
                return Some((i, m));
            }
        }
        None
    }
}

/// Lanes per arm in [`ClearTable::hold_at`] (beyond: looked up).
const HOLD_LANES: usize = 4;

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

    /// Fill [`JunctionState::clear_after`] (and the car conflicts it goes
    /// with) if it is empty.
    pub(crate) fn ensure_clear(&mut self) {
        if self.clear_after.pairs.is_empty() && !self.movements.is_empty() && self.ring.is_none() {
            // The conflicts follow the movements (as built, not as saved).
            let ways: Vec<bool> = self.arms.iter().map(|a| a.kind.pedestrian()).collect();
            self.clear_after.pairs = Pairs::due(ways);
            self.conflicts = Vec::new();
        }
        self.ensure_waits();
    }

    /// Fill the set-back stop lines of [`JunctionState::clear_after`] if
    /// they are not there (cheap beside the pair tables; read for every
    /// lane's front car), and the index of movements by arms.
    pub(crate) fn ensure_waits(&mut self) {
        let t = &mut self.clear_after;
        if t.lane_holds.is_empty() && !self.movements.is_empty() && self.ring.is_none() {
            let (wait_lanes, wait_limits, makes) = build_wait_limits(&self.movements, &self.arms);
            t.lane_holds = lane_holds(&wait_lanes, &wait_limits, &makes);
            t.sweep_holds = sweeps_beyond(&wait_lanes, &wait_limits, &t.lane_holds, &makes);
            t.long_makes = makes;
            t.wait_lanes = wait_lanes;
            t.wait_limits = wait_limits;
            t.hold_at.clear();
        }
        self.ensure_index();
    }

    /// Build the index of [`ClearTable`] (movements by arms, set-back lines
    /// by lane) if it is not there for these movements. Lookups give the
    /// same answers with or without it.
    pub(crate) fn ensure_index(&mut self) {
        let (arms, n) = (self.arms.len(), self.movements.len());
        let t = &mut self.clear_after;
        if !(t.indexed == n && t.index_arms == arms && t.pair_start.len() == arms * arms + 1)
            && n > 0
            && n <= u16::MAX as usize
        {
            let mut start = vec![0u32; arms * arms + 1];
            for m in &self.movements {
                let k = m.from_arm as usize * arms + m.to_arm as usize;
                if k < arms * arms {
                    start[k + 1] += 1;
                }
            }
            for k in 0..arms * arms {
                start[k + 1] += start[k];
            }
            let mut fill = start.clone();
            let mut moves = vec![0u16; start[arms * arms] as usize];
            for (i, m) in self.movements.iter().enumerate() {
                let k = m.from_arm as usize * arms + m.to_arm as usize;
                if k < arms * arms {
                    moves[fill[k] as usize] = i as u16;
                    fill[k] += 1;
                }
            }
            t.pair_start = start;
            t.pair_moves = moves;
            t.indexed = n;
            t.index_arms = arms;
            t.hold_at.clear();
        }
        if t.hold_at.is_empty() && arms > 0 {
            let mut at = vec![balance::STOP_LINE_M; arms * HOLD_LANES];
            for (li, &(a, l)) in t.wait_lanes.iter().enumerate() {
                let k = a as usize * HOLD_LANES + l as usize;
                // The first entry for a lane, as `position` finds it.
                if (l as usize) < HOLD_LANES
                    && k < at.len()
                    && t.wait_lanes[..li].iter().all(|&x| x != (a, l))
                    && let Some(&h) = t.lane_holds.get(li)
                {
                    at[k] = h;
                }
            }
            t.hold_at = at;
        }
    }

    /// Does a vehicle on movement `o`, `dist` metres along it, block one
    /// that wants to enter on movement `m`? (They conflict and it has not
    /// passed where their bodies could meet.) `to`, `tm`: their table tiers
    /// (`drive::Body::tier`).
    pub fn blocks(&self, o: usize, dist: f32, m: usize, to: u8, tm: u8) -> bool {
        if !self.conflict_for(o, m, to, tm) {
            return false;
        }
        let n = self.movements.len().min(128);
        let Some((_, clear)) = self
            .clear_after
            .pairs
            .get(&self.movements, to.min(2) as usize * 3 + tm.min(2) as usize)
        else {
            return true;
        };
        match clear.get(o * n + m) {
            Some(&c) => dist < c,
            None => true,
        }
    }

    /// Do movements `a` and `b` conflict for vehicles of table tiers `ta`
    /// and `tb` on them?
    pub fn conflict_for(&self, a: usize, b: usize, ta: u8, tb: u8) -> bool {
        match self
            .clear_after
            .pairs
            .get(&self.movements, ta.min(2) as usize * 3 + tb.min(2) as usize)
        {
            Some((bits, _)) => a < 128 && b < 128 && bits.get(a).is_some_and(|c| c >> b & 1 == 1),
            None => self.conflict(a, b),
        }
    }

    /// How far behind its stop line the front of a vehicle waiting in lane
    /// `lane` of arm `arm` stands: further back than usual where a long
    /// vehicle's turn sweeps across the usual spot (a set-back stop line).
    pub fn lane_hold(&self, arm: u8, lane: u8) -> f32 {
        let t = &self.clear_after;
        if (lane as usize) < HOLD_LANES
            && t.hold_at.len() == self.arms.len() * HOLD_LANES
            && let Some(&h) = t.hold_at.get(arm as usize * HOLD_LANES + lane as usize)
        {
            return h;
        }
        t.wait_lanes
            .iter()
            .position(|&l| l == (arm, lane))
            .and_then(|li| t.lane_holds.get(li).copied())
            .unwrap_or(balance::STOP_LINE_M)
    }

    /// How far behind its stop line the front of a vehicle waiting in lane
    /// `lane` of arm `arm` must stay while a long vehicle is on movement `m`
    /// (0: as usual).
    pub fn wait_limit(&self, m: usize, arm: u8, lane: u8) -> f32 {
        let t = &self.clear_after;
        let Some(li) = t.wait_lanes.iter().position(|&l| l == (arm, lane)) else {
            return 0.0;
        };
        t.wait_limits.get(m * t.wait_lanes.len() + li).copied().unwrap_or(0.0)
    }

    /// How far behind its stop line the front of a vehicle waiting in lane
    /// `lane` of arm `arm` must stay while a long vehicle is on movement `m`
    /// beyond the set-back line, when long vehicles do not make it (a lorry
    /// that could not leave its lane; 0: no further than the line).
    pub fn sweep_hold(&self, m: usize, arm: u8, lane: u8) -> f32 {
        if !self.clear_after.sweep_holds || self.clear_after.long_makes.get(m).copied().unwrap_or(true) {
            return 0.0;
        }
        let x = self.wait_limit(m, arm, lane);
        if x > self.lane_hold(arm, lane) { x } else { 0.0 }
    }

    /// Does any long vehicle's movement here need cars to wait beyond the
    /// set-back stop lines (`sweep_hold`)?
    pub(crate) fn has_sweep_holds(&self) -> bool {
        self.clear_after.sweep_holds
    }

    /// Index of the arm for segment `s`.
    pub fn arm_of(&self, s: SegmentId) -> Option<usize> {
        self.arms.iter().position(|a| a.segment == s)
    }

    /// The index's list of the movements from arm `from` to arm `to` (in
    /// movement order), if the index is built for these movements.
    fn indexed_between(&self, from: usize, to: usize) -> Option<&[u16]> {
        let t = &self.clear_after;
        let arms = self.arms.len();
        let ok = t.indexed == self.movements.len()
            && t.index_arms == arms
            && t.pair_start.len() == arms * arms + 1
            && from < arms
            && to < arms;
        ok.then(|| {
            let k = from * arms + to;
            &t.pair_moves[t.pair_start[k] as usize..t.pair_start[k + 1] as usize]
        })
    }

    /// Movements from arm `from` (any lane) to arm `to`.
    pub fn movements_between(&self, from: usize, to: usize) -> MovesBetween<'_> {
        MovesBetween {
            movements: &self.movements,
            list: self.indexed_between(from, to).map(|l| l.iter()),
            next: 0,
            from,
            to,
        }
    }

    /// The movement from `from` lane `lane` to arm `to`, or the nearest
    /// lane's movement when that lane has none.
    pub fn movement(&self, from: usize, lane: u8, to: usize) -> Option<usize> {
        let mut best: Option<(u8, usize)> = None;
        if let Some(list) = self.indexed_between(from, to) {
            for &i in list {
                let d = self.movements[i as usize].from_lane.abs_diff(lane);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, i as usize));
                }
            }
            return best.map(|b| b.1);
        }
        for (i, m) in self.movements_between(from, to) {
            let d = m.from_lane.abs_diff(lane);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, i));
            }
        }
        best.map(|b| b.1)
    }

    pub fn conflict(&self, a: usize, b: usize) -> bool {
        let bits = match self.clear_after.pairs.get(&self.movements, 0) {
            Some((bits, _)) => bits.as_slice(),
            None => self.conflicts.as_slice(),
        };
        a < 128 && b < 128 && bits.get(a).is_some_and(|c| c >> b & 1 == 1)
    }

    /// The conflict bits (see [`JunctionState::conflicts`]).
    pub fn conflict_bits(&self) -> std::borrow::Cow<'_, [u128]> {
        match self.clear_after.pairs.get(&self.movements, 0) {
            Some((bits, _)) => std::borrow::Cow::Borrowed(bits.as_slice()),
            None => std::borrow::Cow::Borrowed(self.conflicts.as_slice()),
        }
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

//! Vehicles, pathfinding and congestion. Uses only the road graph.
//!
//! Model (see `balance` for the numbers):
//! * A trip starts at the road point nearest its origin building (or at the
//!   highway entry) and ends at the road point nearest its destination. The
//!   route is an A* path whose edge cost is the current travel time.
//! * Each segment direction has `RoadKind::lane_count` lanes (one on a
//!   street, two on avenues and the highway, plus an avenue's turn pockets).
//!   Cars accelerate towards the segment's speed limit and keep a time
//!   headway plus a minimum gap to the car ahead, so queues form and are
//!   visible; the volume-delay curve of a lane's load / capacity is a
//!   routing estimate only.
//! * Junction entry follows movement conflicts and the junction's control
//!   (signals, priority, a roundabout): see `drive` and `junction`. A car
//!   only enters a junction if its out-lane has room beyond it.
//! * Road edits: vehicles are re-anchored by position, broken routes are
//!   re-planned (budgeted per tick), cars whose road vanished are removed and
//!   their people finish the trip off screen.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use slotmap::new_key_type;

use crate::citizens::{CitizenId, Location, TravelMode};
use crate::derived::{Access, access_pos};
use crate::idmap::key_index;
use crate::junction::{self, JunctionState, Turn};
use crate::path::{self, Target};
use crate::roads::RoadSegment;
use crate::side::SideTable;
use crate::{BuildingId, HouseholdId, NodeId, RoadNetwork, SegmentId, TICKS_PER_SECOND, World, balance, geom};

mod class;
mod debug;
mod depart;
mod loads;
mod routing;
mod share;
mod sync;
pub use class::*;
pub use debug::*;
use depart::*;
use loads::*;
pub use routing::*;
pub use share::*;
pub(crate) use sync::*;

new_key_type! {
    /// Stable id of a [`Vehicle`].
    pub struct VehicleId;
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Vehicle {
    /// Position in sim metres, on the segment centre line (renderers offset
    /// to the driving lane using `heading` and `lane`, see
    /// `RoadKind::lane_offset_m`). Inside a junction (`junction` is
    /// `Some`) it is the exact point on the turn path, lane offset included.
    pub pos: [f32; 2],
    /// Heading in radians, `atan2(dy, dx)` in sim space.
    pub heading: f32,
    /// Segment currently driven on.
    pub segment: Option<SegmentId>,
    /// Metres travelled along `segment` from the node it entered by
    /// (`0..=segment.length`; from `a` if `forward`, else from `b`).
    pub progress: f32,
    /// True when driving from the segment's `a` node towards `b`.
    pub forward: bool,
    /// Current speed, m/s.
    pub speed: f32,
    /// Remaining segments after the current one. The last one is the
    /// segment the destination lies on (the car stops part-way along it).
    pub route: Vec<SegmentId>,
    /// Last node the trip passes (where it enters its final segment), or
    /// `None` when the whole trip stays on one segment.
    pub destination: Option<NodeId>,
    pub household: Option<HouseholdId>,
    /// Stable random number for purely visual variation.
    #[serde(default)]
    pub seed: u32,
    /// Lane on the current segment direction: 0 is the kerb-side (right)
    /// lane, 1 the next one left (avenues and the highway have two).
    pub lane: u8,
    /// Lateral position still to cover after a lane change, in lanes
    /// (+1: the car came from the lane to its left, -1: from the right);
    /// eases to 0 over about a second. Renderers add it to `lane`.
    pub lane_shift: f32,
    /// Set while the car is inside a junction box.
    pub junction: Option<JunctionMove>,
    /// Slowing down (brake lights).
    pub braking: bool,
    /// Allowed into the junction ahead at the last tick (cars that must
    /// give way yield to it).
    pub go: bool,
    /// What it is (chosen with the trip; saved in the extension block).
    #[serde(skip)]
    pub class: VehicleClass,
    /// A service vehicle out to a call with its lights on: other cars make
    /// way, signals give it the green (`drive`). Restored from the
    /// services' runs on load.
    #[serde(skip)]
    pub siren: bool,
}

impl Vehicle {
    /// Standing (or crawling) still.
    pub fn stopped(&self) -> bool {
        self.speed < balance::WAIT_SPEED
    }
}

/// A vehicle's way through a junction box. While it is set, the vehicle's
/// `segment` / `progress` stay at the end of the segment it left; `pos` and
/// `heading` follow the movement's curve
/// (`junction::JunctionState::movements[movement]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JunctionMove {
    pub node: NodeId,
    /// Segment the vehicle came from and the one it turns into.
    pub from: SegmentId,
    pub to: SegmentId,
    /// Direction it will drive `to` in (`a -> b`).
    pub to_forward: bool,
    /// Index into the junction's `movements`.
    pub movement: u16,
    pub turn: Turn,
    pub from_lane: u8,
    pub to_lane: u8,
    /// Metres travelled along the turn so far, and its length.
    pub distance: f32,
    pub length: f32,
}

/// Why a car is on the road.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PurposeBody", into = "PurposeBody")]
pub enum TripPurpose {
    ToWork,
    ToHome,
    /// Newcomer driving in from the highway to their new home.
    MoveIn,
    /// Household that left town driving out to the highway.
    MoveOut,
    /// Shopping run between a home (or workplace) and a shop, both ways.
    Shopping,
    /// Goods delivery: industry to shop, or to / from the highway. Renderers
    /// may draw these as trucks (look up `world.traffic.trips`).
    Goods,
    /// A night out: to a leisure venue (any commercial building) and back.
    Leisure,
    /// A city service's vehicle on a run (`services::fleet`: a fire engine,
    /// a police car, an ambulance out to a call or back to its station).
    /// Not one of the people's purposes counted per purpose ([`Self::ALL`],
    /// [`Self::COUNT`]). Saves write it as `MoveOut` (an older build reads
    /// an anonymous car leaving town); the services' block says which trips
    /// are runs.
    Service,
}

/// [`TripPurpose`] as saves write it: the purposes of format 6 and 7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum PurposeBody {
    ToWork,
    ToHome,
    MoveIn,
    MoveOut,
    Shopping,
    Goods,
    Leisure,
}

impl From<TripPurpose> for PurposeBody {
    fn from(p: TripPurpose) -> PurposeBody {
        match p {
            TripPurpose::ToWork => PurposeBody::ToWork,
            TripPurpose::ToHome => PurposeBody::ToHome,
            TripPurpose::MoveIn => PurposeBody::MoveIn,
            TripPurpose::MoveOut | TripPurpose::Service => PurposeBody::MoveOut,
            TripPurpose::Shopping => PurposeBody::Shopping,
            TripPurpose::Goods => PurposeBody::Goods,
            TripPurpose::Leisure => PurposeBody::Leisure,
        }
    }
}

impl From<PurposeBody> for TripPurpose {
    fn from(p: PurposeBody) -> TripPurpose {
        match p {
            PurposeBody::ToWork => TripPurpose::ToWork,
            PurposeBody::ToHome => TripPurpose::ToHome,
            PurposeBody::MoveIn => TripPurpose::MoveIn,
            PurposeBody::MoveOut => TripPurpose::MoveOut,
            PurposeBody::Shopping => TripPurpose::Shopping,
            PurposeBody::Goods => TripPurpose::Goods,
            PurposeBody::Leisure => TripPurpose::Leisure,
        }
    }
}

impl TripPurpose {
    /// The people's and goods purposes (not `Service`).
    pub const ALL: [TripPurpose; 7] = [
        TripPurpose::ToWork,
        TripPurpose::ToHome,
        TripPurpose::MoveIn,
        TripPurpose::MoveOut,
        TripPurpose::Shopping,
        TripPurpose::Goods,
        TripPurpose::Leisure,
    ];
    pub const COUNT: usize = 7;

    /// Index into per-purpose arrays (`ALL` order). `Service` has none
    /// (`COUNT`): check [`Self::is_service`] before indexing.
    pub fn index(self) -> usize {
        self as usize
    }

    /// A city service's run.
    pub fn is_service(self) -> bool {
        self == TripPurpose::Service
    }
}

/// Where a trip starts or ends.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Place {
    /// The outer end of the highway stub.
    Entry,
    /// The road point nearest to this position (a building centre), metres.
    At([f32; 2]),
}

/// Per-vehicle trip data kept beside [`Vehicle`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trip {
    pub purpose: TripPurpose,
    pub to: Place,
    /// Resolved destination on the network.
    pub dest: Option<Access>,
    /// Tick the trip was requested (commute time counts from here).
    pub requested_tick: u64,
    /// Consecutive ticks below `WAIT_SPEED`.
    pub wait_ticks: u32,
    /// Route is broken; the car waits at the end of its segment for a new one.
    pub needs_route: bool,
    /// In the re-plan queue.
    pub queued: bool,
    /// The citizen driving (none for trucks and for cars of households
    /// leaving the city, see `party`). The people in a car stay in it from
    /// departure to arrival. Passengers: `inspect::occupants`.
    pub citizen: Option<CitizenId>,
    /// The citizen whose trip this car draws (the driver; stays set if the
    /// driver leaves the city mid-trip, for their commute statistics).
    pub owner: Option<CitizenId>,
    /// Where the trip started.
    pub from: Place,
    /// Buildings at the two ends (`None`: the highway entry, or a building
    /// that has since been removed is still named here; check it exists).
    pub from_building: Option<BuildingId>,
    pub to_building: Option<BuildingId>,
    /// People aboard who are no longer citizens (a household moving out of
    /// the city drives away with this many). 0 for citizens' trips (count
    /// them with `inspect::occupants`) and trucks.
    pub party: u8,
    /// Goods aboard a truck, units (0 for cars).
    pub cargo: f32,
    /// Tick the car pulled out onto the road.
    pub started_tick: u64,
}

/// A trip waiting for its car to be put on the road.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Departure {
    pub household: Option<HouseholdId>,
    /// The citizen who will drive.
    pub citizen: Option<CitizenId>,
    pub purpose: TripPurpose,
    pub from: Place,
    pub to: Place,
    pub requested_tick: u64,
    /// See [`Trip::from_building`], [`Trip::to_building`], [`Trip::party`],
    /// [`Trip::cargo`].
    pub from_building: Option<BuildingId>,
    pub to_building: Option<BuildingId>,
    pub party: u8,
    pub cargo: f32,
}

impl Departure {
    /// A trip of `purpose` between two places, requested now.
    pub(crate) fn new(world: &World, purpose: TripPurpose, from: Place, to: Place) -> Departure {
        Departure {
            household: None,
            citizen: None,
            purpose,
            from,
            to,
            requested_tick: world.time.tick,
            from_building: None,
            to_building: None,
            party: 0,
            cargo: 0.0,
        }
    }
}

/// How a trip ended, reported to the household.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TripEnd {
    /// Reached the destination after this many vehicle seconds.
    Arrived(f32),
    /// Gave up after being stuck (or deadlocked in a junction box): removed;
    /// its people go on off screen from where it stood, and the commute
    /// counts as hopeless.
    GaveUp(f32),
    /// The car was removed by a road edit; the trip completes off screen.
    Vanished,
    /// No route exists between origin and destination.
    NoRoute,
    /// The car could not start in time; the trip happens off screen.
    Cancelled,
}

/// A finished trip, reported to the population model.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ended {
    pub household: Option<HouseholdId>,
    pub citizen: Option<CitizenId>,
    pub owner: Option<CitizenId>,
    pub purpose: TripPurpose,
    pub end: TripEnd,
    pub to: Place,
    pub to_building: Option<BuildingId>,
    /// Where the car was when the trip ended (its people go on from there
    /// when it was taken off the road).
    pub at: Option<[f32; 2]>,
    /// The vehicle, when it was on the road; where the trip began and when
    /// it was asked for (a service run is found by them).
    pub vehicle: Option<VehicleId>,
    pub from_building: Option<BuildingId>,
    pub requested_tick: u64,
}

/// All traffic state that is not on the vehicles themselves.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TrafficState {
    pub trips: SideTable<VehicleId, Trip>,
    /// Geometry, control and signal state per node (see `junction`).
    /// Rebuilt when the road graph changes; settings and signal timers
    /// survive edits that keep a junction's arms.
    pub junction_states: SideTable<NodeId, JunctionState>,
    /// `versions.roads` the junction states were built for.
    pub junctions_version: u64,
    /// Trips waiting for a car to start (path budget or blocked driveway).
    pub pending: VecDeque<Departure>,
    /// Vehicles waiting for a new route.
    pub replan: VecDeque<VehicleId>,
    /// `versions.roads` the vehicles were last checked against.
    pub roads_version: u64,
    /// Moving average of completed car commutes (to and from work, on the
    /// road), door to door, vehicle seconds.
    pub avg_commute_s: f32,
    /// Mean speed of the cars on the road that are moving this tick
    /// (faster than `balance::WAIT_SPEED`), m/s. Cars standing at a red
    /// light or in a queue are counted by `stopped_share` instead.
    pub avg_speed: f32,
    /// Most cars on the road at once today / yesterday.
    pub peak_today: u32,
    pub peak_yesterday: u32,
    /// Completed car trips today.
    pub trips_today: u32,
    /// Pending shopping / goods trips (`errands`).
    pub errand_acc: [f32; 2],
    /// Share of segments with a direction above 80 % of capacity, now and
    /// the highest today / yesterday.
    pub congestion_share: f32,
    pub peak_congestion_today: f32,
    pub peak_congestion_yesterday: f32,
    /// Gridlock breakers that fired (all time): a car stuck so long it was
    /// taken off the road, and junction deadlocks that had to be cleared.
    pub stuck_removed: u32,
    pub deadlocks_resolved: u32,
    /// Bumped whenever a junction's control changes (routing costs follow).
    pub control_version: u64,
    /// Share of the cars on the road standing (at a red light, in a queue,
    /// giving way) this tick.
    pub stopped_share: f32,
    /// Moving average of car trips' door-to-door time over their free-flow
    /// estimate (`day::estimate_s`), at least 1: what the roads do to every
    /// trip, on screen or off.
    pub delay_factor: f32,
}

pub(crate) const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;

pub(crate) fn secs_to_ticks(s: f32) -> u64 {
    (s * TICKS_PER_SECOND as f32).round() as u64
}

/// Per-tick vehicle movement and segment load bookkeeping.
pub(crate) fn tick(world: &mut World) {
    use crate::prof::span;
    let mut ended = Vec::new();
    {
        let _p = span("traffic.sync_network");
        sync_network(world, &mut ended);
    }
    if world.time.tick_of_day == 0 {
        world.traffic.peak_yesterday = world.traffic.peak_today;
        world.traffic.peak_today = 0;
        world.traffic.peak_congestion_yesterday = world.traffic.peak_congestion_today;
        world.traffic.peak_congestion_today = 0.0;
        world.traffic.trips_today = 0;
    }
    {
        let _p = span("traffic.drive");
        crate::drive::step(world, &mut ended);
    }
    let total = balance::PATH_EXPANSIONS_PER_TICK as i64;
    let mut budget = total;
    {
        let _p = span("traffic.replan");
        replan_some(world, &mut budget, &mut ended);
    }
    // Every road edit queues all cars for a re-plan; departures keep at
    // least half the budget so a busy editor cannot starve them.
    let mut budget = budget.max(total / 2);
    {
        let _p = span("traffic.depart");
        depart_some(world, &mut budget, &mut ended);
    }
    {
        let _p = span("traffic.loads");
        update_loads(world);
    }
    let _p = span("traffic.end_trips");
    crate::day::end_trips(world, ended);
}

#[cfg(test)]
mod junction_sync_tests {
    use crate::scenarios::GridPlayer;
    use crate::{World, Zone};

    /// `sync_junctions` rebuilds only junctions whose roads changed; a
    /// world that rebuilds every junction on every road change (the
    /// remembered inputs dropped before each step) must stay identical
    /// while a city grows by commands under traffic.
    #[test]
    fn incremental_junction_sync_equals_rebuilding_every_junction() {
        let mut a = World::new(11);
        let mut b = World::new(11);
        let mut pa = GridPlayer::new(&[Zone::Residential, Zone::Commercial, Zone::Industrial]);
        let mut pb = GridPlayer::new(&[Zone::Residential, Zone::Commercial, Zone::Industrial]);
        let mut edits = 0;
        while a.stats.population < 4_000 && a.time.day < 12 {
            let v = a.versions.roads;
            b.cache.junction_inputs = Default::default();
            b.cache.junction_dirty = None;
            pa.act(&mut a);
            pb.act(&mut b);
            if a.versions.roads != v {
                edits += 1;
                assert_eq!(a.traffic.junction_states, b.traffic.junction_states, "after an edit");
            }
            a.step();
            b.cache.junction_inputs = Default::default();
            b.cache.junction_dirty = None;
            b.step();
        }
        assert!(edits > 15, "{edits} road edits");
        assert_eq!(a.traffic.junction_states, b.traffic.junction_states);
        assert!(a == b, "the worlds drifted apart");
    }

    /// The same with roundabouts: a streets city grows with rings at its
    /// junctions, then a ring is taken away and set again, one of a ring's
    /// arms is removed (`RemoveRoads`), and a street is built close enough
    /// across another ring's arm to leave it no room.
    #[test]
    fn incremental_junction_sync_with_roundabouts() {
        use crate::roundabout::RoundaboutSize as R;
        use crate::{Command, Curve, RoadKind};
        let mut a = World::new(12);
        let mut b = World::new(12);
        let mut pa = GridPlayer::new(&[Zone::Residential, Zone::Commercial, Zone::Industrial]);
        let mut pb = GridPlayer::new(&[Zone::Residential, Zone::Commercial, Zone::Industrial]);
        let same = |a: &World, b: &World, what: &str| {
            assert_eq!(a.traffic.junction_states, b.traffic.junction_states, "{what}");
            let ring_of =
                |w: &World| -> Vec<_> { w.traffic.junction_states.iter().map(|(n, j)| (n, j.ring)).collect() };
            assert_eq!(ring_of(a), ring_of(b), "{what}");
        };
        let mut edits = 0;
        while a.stats.population < 2_500 && a.time.day < 8 {
            let v = a.versions.roads;
            b.cache.junction_inputs = Default::default();
            b.cache.junction_dirty = None;
            pa.act(&mut a);
            pb.act(&mut b);
            if a.time.tick % crate::balance::TICKS_PER_HOUR as u64 == 1 {
                crate::scenarios::add_roundabouts_of(&mut a, &[R::Medium], &[R::Small, R::Mini], 0);
                b.cache.junction_inputs = Default::default();
                b.cache.junction_dirty = None;
                crate::scenarios::add_roundabouts_of(&mut b, &[R::Medium], &[R::Small, R::Mini], 0);
            }
            if a.versions.roads != v {
                edits += 1;
                same(&a, &b, "after an edit");
            }
            a.step();
            b.cache.junction_inputs = Default::default();
            b.cache.junction_dirty = None;
            b.step();
        }
        let rings: Vec<crate::NodeId> = crate::junction::junction_nodes(&a)
            .filter(|&n| crate::roundabout::roundabout(&a, n).is_some())
            .collect();
        assert!(rings.len() >= 3, "{} rings", rings.len());
        let apply = |a: &mut World, b: &mut World, cmd: Command, what: &str| {
            a.economy.money += 1_000_000;
            b.economy.money += 1_000_000;
            let ra = a.apply(cmd.clone()).is_ok();
            b.cache.junction_inputs = Default::default();
            b.cache.junction_dirty = None;
            let rb = b.apply(cmd).is_ok();
            assert_eq!(ra, rb, "{what}");
            same(a, b, what);
            for _ in 0..200 {
                a.step();
                b.cache.junction_inputs = Default::default();
                b.cache.junction_dirty = None;
                b.step();
            }
            same(a, b, what);
        };
        // A ring taken away and set again.
        let n0 = rings[0];
        let size = crate::roundabout::roundabout(&a, n0).unwrap();
        apply(
            &mut a,
            &mut b,
            Command::SetRoundabout { node: n0, size: None },
            "ring removed",
        );
        assert!(crate::roundabout::roundabout(&a, n0).is_none());
        apply(
            &mut a,
            &mut b,
            Command::SetRoundabout {
                node: n0,
                size: Some(size),
            },
            "ring set again",
        );
        assert_eq!(crate::roundabout::roundabout(&a, n0), Some(size));
        // One arm of another ring removed.
        let n1 = rings[1];
        let s = a.roads.nodes[n1].segments[0];
        let len = a.roads.segments[s].length;
        apply(
            &mut a,
            &mut b,
            Command::RemoveRoads {
                parts: vec![(s, 0.0, len)],
            },
            "an arm removed",
        );
        // A street across an arm of a third ring, just beyond its give-way
        // line: no room left for the ring.
        let n2 = rings[2..]
            .iter()
            .copied()
            .find(|&n| a.roads.nodes.contains_key(n) && crate::roundabout::roundabout(&a, n).is_some())
            .expect("a third ring");
        let before = crate::roundabout::roundabout(&a, n2);
        let c = a.roads.nodes[n2].pos;
        let s = a.roads.nodes[n2].segments[0];
        let seg = &a.roads.segments[s];
        let d = crate::junction::setback(&a, n2, s) + 6.0;
        let p = seg.pose_dir(seg.a == n2, d, 0.0);
        let r = crate::junction::right_of(p.dir);
        let curve = Curve::straight(
            [p.pos[0] + r[0] * 30.0, p.pos[1] + r[1] * 30.0],
            [p.pos[0] - r[0] * 30.0, p.pos[1] - r[1] * 30.0],
        );
        let cmd = Command::Clearing(Box::new(Command::BuildCurve {
            curve,
            kind: RoadKind::Street,
        }));
        let preview = a.preview(&cmd);
        assert!(preview.is_ok(), "the street across the arm at {c:?}");
        apply(&mut a, &mut b, cmd, "a street close across an arm");
        let after = crate::roundabout::roundabout(&a, n2);
        assert!(
            after < before,
            "the ring at {c:?} had to shrink or go: {before:?} -> {after:?}"
        );
        assert!(
            preview.is_ok_and(|p| p.rings.iter().any(|r| r.node == n2 && r.after == after)),
            "the preview said so"
        );
        assert!(edits >= 8, "{edits} road edits");
        assert!(a == b, "the worlds drifted apart");
    }
}

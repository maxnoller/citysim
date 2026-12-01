//! Junctions and signals: control, timings, give-way rules and turn pockets.

/// Minimum / maximum green of a phase, seconds of vehicle time. A phase
/// ends early once nobody approaches on green (gap-out), never before its
/// minimum, and is skipped when nobody waits for it.
pub const SIGNAL_MIN_GREEN_S: f32 = 4.0;
pub const SIGNAL_MAIN_MAX_GREEN_S: f32 = 20.0;
pub const SIGNAL_SIDE_MAX_GREEN_S: f32 = 15.0;
/// Protected left-turn phases on multi-lane approaches. Off: in a grid of
/// short blocks the extra phases lengthen every cycle and queues spill back
/// into the junctions behind (measured: about a quarter more standing time
/// per trip in the avenue city); left turns are permissive and clear out
/// at the end of green instead.
pub const SIGNAL_LEFT_PHASES: bool = false;
/// Protected left-turn phase (avenues), when `SIGNAL_LEFT_PHASES`.
pub const SIGNAL_LEFT_MIN_GREEN_S: f32 = 4.0;
pub const SIGNAL_LEFT_MAX_GREEN_S: f32 = 8.0;
/// Yellow and all-red clearance, seconds.
pub const SIGNAL_YELLOW_S: f32 = 2.5;
pub const SIGNAL_ALL_RED_S: f32 = 1.0;
/// Does the all-red wait (up to three times as long) for the box to empty?
/// Off: cars let in on the next green yield to those still in the box
/// anyway.
pub const SIGNAL_ALL_RED_WAITS_FOR_BOX: bool = false;
/// A green is held only for vehicles that reach the line within this many
/// seconds (passage time); vehicles further back call their phase. (3 s,
/// within the 2-4 s actuated signals use: with vehicles of their real
/// lengths and lorries slower away from the line, 2.5 s ended greens with
/// a platoon still pulling up.)
pub const SIGNAL_PASSAGE_S: f32 = 3.0;
/// Queue-based gap-out: a through green whose approaches have at most
/// [`SIGNAL_DISCHARGED_CARS`] standing cars left ends (after its minimum)
/// when another approach has [`SIGNAL_SWITCH_QUEUE_CARS`] standing, even
/// if more cars are arriving.
pub const SIGNAL_DISCHARGED_CARS: u16 = 1;
/// (A car near the line slower than this, m/s, is still pulling away from
/// a queue: it holds the green whatever stands elsewhere.)
pub const SIGNAL_DISCHARGE_SPEED: f32 = 7.0;
/// (Nor while the cars within [`SIGNAL_DETECT_M`] of the line on its
/// through lanes, times this, are at least as many as those standing for
/// the other phase.)
pub const SIGNAL_SWITCH_RATIO: u32 = 2;
/// Signals that are not coordinated serve next the phase with the most
/// cars standing for it (left phases: the cars in the pockets), not the
/// next one in plan order; a phase whose front car has waited this long is
/// served first.
pub const SIGNAL_BY_QUEUE: bool = true;
pub const SIGNAL_STARVED_S: f32 = 60.0;
/// A car standing in a turn pocket counts this many times (a full pocket
/// spills into the inner lane and blocks it).
pub const SIGNAL_POCKET_WEIGHT: u32 = 3;
/// With this many cars in a pocket its left phase runs before its own
/// through phase (a full pocket spills into the inner lane).
pub const SIGNAL_LEFT_FIRST_CARS: u16 = 4;
pub const SIGNAL_SWITCH_QUEUE_CARS: u16 = 4;
/// Vehicles closer than this to the stop line call their phase, metres.
pub const SIGNAL_DETECT_M: f32 = 40.0;
/// Common cycle of coordinated signals along avenues, seconds ...
pub const SIGNAL_COORD_CYCLE_S: f32 = 60.0;
/// ... of which the avenue keeps at least this share once green ...
pub const SIGNAL_COORD_MAIN_SHARE: f32 = 0.5;
/// ... and offsets follow a platoon driving at this speed, m/s.
pub const SIGNAL_PROGRESSION_SPEED: f32 = 14.0;
/// Auto control turns an all-way junction (equal roads, no major one)
/// into signals when its busiest minute of vehicle time yesterday let in
/// plus left queued at least this many vehicles (about what an all-way
/// stop passes: signals every short block cost more than they bring
/// below it), and back below the lower number.
pub const AUTO_SIGNAL_PER_MINUTE: u16 = 30;
pub const AUTO_PRIORITY_PER_MINUTE: u16 = 18;
/// Junctions with a major road (an avenue through streets, a street
/// through a T): signals once the minor approaches' busiest minute (cars
/// from them let in plus those still queued) reaches this, back to
/// priority below the second (`junction::judge_busy`).
pub const AUTO_SIGNAL_MINOR_PER_MINUTE: u16 = 30;
pub const AUTO_PRIORITY_MINOR_PER_MINUTE: u16 = 18;

/// Route planning: fixed cost of passing a junction, seconds (prefers
/// straighter routes with fewer junctions).
pub const ROUTE_JUNCTION_COST_S: f32 = 1.5;
/// Route planning: expected wait at a junction by how the approach is
/// controlled, seconds (replaces `ROUTE_JUNCTION_COST_S` once junctions
/// are known): through on the major road, giving way, an all-way stop, a
/// signal's main road and its side roads. Makes trips prefer arterials.
pub const ROUTE_MAJOR_S: f32 = 0.5;
pub const ROUTE_GIVE_WAY_S: f32 = 4.0;
pub const ROUTE_ALL_WAY_S: f32 = 5.0;
pub const ROUTE_SIGNAL_MAIN_S: f32 = 3.0;
pub const ROUTE_SIGNAL_SIDE_S: f32 = 8.0;
/// Route planning: turning back the way the car came at a node, seconds
/// (only when nothing else works).
pub const ROUTE_UTURN_COST_S: f32 = 30.0;
/// Routing cost of turns on top of the approach's wait
/// (`drive::build_route_turns`): a left turn at a signal per oncoming lane
/// it must find gaps in (half that from a major road at a priority
/// junction; crossing or turning left out of a minor road per major lane),
/// a right turn.
pub const ROUTE_LEFT_PER_LANE_S: f32 = 8.0;
pub const ROUTE_RIGHT_S: f32 = 1.0;
/// Route planning: expected wait per car already on a segment direction
/// that ends at a junction, multiplied by that direction's congestion.
pub const ROUTE_QUEUE_COST_S: f32 = 2.0;

/// A car that reaches its destination on a one-lane street stands in the
/// lane this long before it is gone (parking, turning into a driveway):
/// everyone behind waits. On wider roads it pulls in at once. Seconds.
pub const PARK_DWELL_S: f32 = 0.0;
/// A car slower than this counts as waiting.
pub const WAIT_SPEED: f32 = 0.5;
/// A car that has been waiting this long looks for a new route.
pub const REPLAN_AFTER_WAIT_S: f32 = 10.0;
/// A car that has been waiting this long gives up: it is removed, its
/// people go on off screen from where it stood, and the commute counts as
/// hopeless (gridlock breaker).
pub const STUCK_REMOVE_AFTER_S: f32 = 60.0;
/// Path searches are budgeted: about this many node expansions per tick
/// (at least one search always runs). Others wait in the queue. Re-plans
/// go first; departures always get at least half of it.
pub const PATH_EXPANSIONS_PER_TICK: u32 = 2500;
/// At most this many waiting departures are tried per tick.
pub const DEPARTURES_PER_TICK: usize = 24;
/// Vehicle budget: at most this many cars on the road and waiting to start
/// at once (a 20,000-resident city at rush hour). A trip that would go over
/// it happens off screen, taking the estimated drive time.
pub const MAX_VEHICLES: usize = 2_500;
/// ... and at most this many per 1,000 residents (the same share in a
/// smaller city; never fewer than [`MIN_VEHICLE_BUDGET`]).
pub const VEHICLES_PER_1000: usize = 125;
pub const MIN_VEHICLE_BUDGET: usize = 150;
/// Share of citizens' car trips that are real cars on the road (the rest
/// happen off screen and take the delay the drawn cars measure,
/// `traffic::delay_factor`): all of them in a small town, falling to
/// `CAR_SHARE_LARGE` between `CAR_SHARE_FROM_POP` and `CAR_SHARE_TO_POP`
/// residents. A fixed share, whatever the traffic: the network carries the
/// cars of this share and the layout decides how well (see
/// `traffic::car_share`).
pub const CAR_SHARE_LARGE: f32 = 0.4;
pub const CAR_SHARE_FROM_POP: f32 = 1_500.0;
pub const CAR_SHARE_TO_POP: f32 = 5_000.0;
/// Lunches (midday trips to and from venues) are drawn at most at this
/// share, the big city's (`traffic::drawn_lunch`).
pub const LUNCH_CAR_SHARE: f32 = CAR_SHARE_LARGE;
/// Goods deliveries and exports driven as real trucks, as a share of the
/// car share (trucks make up about a tenth of the traffic).
pub const TRUCK_SHARE: f32 = 0.5;
/// Cap of a car trip's time over its free-flow estimate in the delay
/// factor (`TrafficState::delay_factor`).
pub const DELAY_FACTOR_MAX: f32 = 8.0;
/// A trip whose car could not start within this many seconds (blocked
/// driveway, saturated network) happens off screen instead and counts as a
/// hopeless commute.
pub const MAX_DEPARTURE_WAIT_S: f32 = 40.0;
/// A car only pulls out of a driveway if no car on that lane is within this
/// distance of the spot, metres.
pub const SPAWN_CLEARANCE_M: f32 = 6.0;
/// A car does not pull out when a standing car is less than this far ahead
/// of its driveway in its lane (a queue): it waits for the queue to move.
pub const SPAWN_QUEUE_M: f32 = 25.0;
/// How far from a building (centre) its road access point may be, cells.
pub const ACCESS_SEARCH_CELLS: i32 = 4;
/// Road access points remembered for places at most (`traffic::resolve_cached`;
/// forgotten all at once beyond it, and whenever the roads change).
pub const ACCESS_MEMO_MAX: usize = 200_000;

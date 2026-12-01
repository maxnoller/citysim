//! Vehicles and traffic: speeds, headways, lanes, car demand, routing and the vehicle budget.

/// Speed limit of ordinary streets, metres per second (40 km/h).
pub const STREET_SPEED_LIMIT: f32 = 11.1;
/// Speed limit of the highway stub, metres per second (100 km/h).
pub const HIGHWAY_SPEED_LIMIT: f32 = 27.8;
/// Speed limit of avenues, metres per second (60 km/h).
pub const AVENUE_SPEED_LIMIT: f32 = 16.7;
/// Lanes per direction.
pub const STREET_LANES: u8 = 1;
pub const HIGHWAY_LANES: u8 = 2;
pub const AVENUE_LANES: u8 = 2;
/// Road length one queued vehicle occupies, metres (used for capacity:
/// `capacity = length * lanes / VEHICLE_SPACING_M`). Slightly above
/// `MIN_GAP_M`, so a standing queue reads ~0.9-1.0 and "over 80 %" means
/// cars crawl below ~12 km/h.
pub const VEHICLE_SPACING_M: f32 = 6.0;

/// Distance between the centres of two stopped cars in a queue, metres (a
/// car and its bumper gap; other classes: their half lengths and the gap).
pub const MIN_GAP_M: f32 = super::CAR_BODY_M[0] + BUMPER_GAP_M;
/// Time headway drivers keep to the car ahead: allowed speed is
/// `(gap - MIN_GAP_M) / headway`. On avenues and the highway this one
/// (a queue discharges at about 0.6 cars/s per lane, an empty lane carries
/// about 0.7 at speed); on streets `STREET_FOLLOW_HEADWAY_S`.
pub const FOLLOW_HEADWAY_S: f32 = 1.1;
/// ... on streets: 2.75 m lanes lined with parked cars, driveways and
/// kerbside activity are driven with more distance (about 0.4 cars/s, 1,450
/// an hour, per lane from a queue: a street is a poor through road). A town
/// of streets only runs at 2.4-2.8 times free flow from 4,000 to 8,000
/// residents, twice the avenue city (#19); 2.2 s left it at 2.5 at 6,000
/// once households owned fewer cars.
pub const STREET_FOLLOW_HEADWAY_S: f32 = 2.7;
/// Acceleration of a car, m/s² (each class: `VEHICLE_ACCELERATION`).
pub const ACCELERATION: f32 = 3.5;
/// Acceleration by vehicle class (`traffic::VehicleClass` order), m/s²
/// (lorries about three quarters of a car's, a long lorry two thirds: town
/// distribution lorries, mostly part loaded).
/// Fire engines, police cars, ambulances and refuse lorries follow the buses
/// and trams.
pub const VEHICLE_ACCELERATION: [f32; 13] = [3.5, 3.5, 3.3, 3.0, 2.7, 2.4, 1.3, 1.1, 1.2, 2.4, 3.8, 3.0, 2.2];
/// Speed through turns and round rings by class, as a share of a car's.
pub const VEHICLE_TURN_SPEED: [f32; 13] = [1.0, 1.0, 1.0, 0.95, 0.9, 0.85, 0.75, 0.7, 0.7, 0.85, 1.05, 0.95, 0.8];
/// Room between a standing vehicle's front bumper and the rear of the one
/// ahead, metres (cars queue `MIN_GAP_M` centre to centre).
pub const BUMPER_GAP_M: f32 = 1.0;
/// Household cars by class (compact, car, estate): shares of households
/// whose car is each (a European town's car park: many compacts and
/// estates, fewer saloons and SUVs).
pub const PRIVATE_CAR_SHARES: [f32; 3] = [0.4, 0.3, 0.3];
/// Goods within town (industry to shop) go in a van this often, else in a
/// lorry (town deliveries are mostly vans).
pub const DELIVERY_VAN_SHARE: f32 = 0.5;
/// Goods to or from the highway: shares in a van and in a rigid lorry (the
/// rest in a long lorry).
pub const IMPORT_VAN_LORRY_SHARES: [f32; 2] = [0.3, 0.3];
/// Comfortable braking used towards stop lines and junctions, m/s².
pub const BRAKING: f32 = 4.0;
/// Speed at which cars turn at junctions (degree >= 3), m/s. Straight-on
/// traffic keeps its speed.
pub const JUNCTION_SPEED: f32 = 9.0;
/// A car waiting at a stop line stands with its front bumper this far
/// behind the line, metres (its centre half a body length further back:
/// `drive::stop_back_m`), so turning cars pass clear of its nose.
pub const STOP_LINE_M: f32 = 0.5;
/// A long vehicle entering a ring from an inner lane waits while a vehicle
/// in a lane to its right stands within this of the line (its body swings
/// over that lane as it turns in).
pub const RING_LONG_SWEEP_M: f32 = 12.0;
/// Per-driver speed variation: each car drives at `1 ± this` of the
/// allowed speed (from its seed).
pub const DRIVER_SPEED_VARIATION: f32 = 0.08;
/// Volume-delay curve of the routing estimate (`path::drive_time`): speed =
/// limit / (1 + A * x^B) with x = load / capacity of that direction. At
/// x = 1 a route counts a segment at half speed. Cars on the road are not
/// slowed by it (only by car following and the stop lines).
pub const VDF_ALPHA: f32 = 1.0;
pub const VDF_BETA: f32 = 2.0;

/// Platoons at priority junctions: cars from the arm last served (or the arm
/// opposite it) keep precedence among equals for up to this many cars
/// before the junction switches to the next driver.
pub const PHASE_MAX_CARS: u16 = 6;
/// Speed of a U-turn through a junction box, m/s.
pub const UTURN_SPEED: f32 = 3.0;
/// The front car of a lane decides whether it may enter the junction
/// ahead from this far (or its braking distance, if longer), metres.
pub const DECIDE_DISTANCE_M: f32 = 45.0;
/// How far ahead (seconds) a car about to enter a junction counts the room
/// a moving out-lane frees for it.
pub const EXIT_LOOKAHEAD_S: f32 = 2.0;
/// ... only when the out-lane still has storage for this many more cars
/// beyond everyone on it, heading for it and this car.
pub const EXIT_STORAGE_MARGIN_CARS: f32 = 1.0;
/// No lane changes and no cars pulling out of driveways this close behind
/// a junction box, metres (cars leaving the box need the room).
pub const NO_LANE_CHANGE_AFTER_BOX_M: f32 = 10.0;
/// All-way stops (crossings of equal roads): a car may only enter once it
/// stood at the line, i.e. slower than this (m/s) within this distance of
/// it (m).
pub const STOP_SIGN_SPEED: f32 = 1.0;
pub const STOP_SIGN_DISTANCE_M: f32 = 1.5;
/// ... after standing there this long, seconds (a real stop).
pub const STOP_DWELL_S: f32 = 1.0;
/// All-way stops: once the box is empty the next car sets off this much
/// later, seconds (looking both ways).
pub const ALL_WAY_REACTION_S: f32 = 1.2;
/// A car slower than this (m/s) that is in the wrong lane for its next turn
/// asks the car behind in the lane it needs to leave it a gap
/// (`MERGE_ROOM_M` more than a standing queue's spacing), unless it is
/// within `MERGE_MIN_LINE_M` of the stop line (it turns from where it is).
pub const MERGE_ASK_SPEED: f32 = 3.0;
pub const MERGE_ROOM_M: f32 = 1.2;
pub const MERGE_MIN_LINE_M: f32 = 8.0;
/// Critical gaps, seconds: a permissive left turn (and same-class cars)
/// leaves this much time to a conflicting car with precedence, a car on a
/// give-way approach this much to the major road.
pub const PERMISSIVE_GAP_S: f32 = 2.5;
pub const GIVE_WAY_GAP_S: f32 = 3.5;
/// Courtesy at a priority junction: a minor-road car that has stood this
/// long at its line goes as if it had priority while every conflicting car
/// with priority is slower than [`COURTESY_SPEED`] (a creeping queue lets
/// one in), seconds and m/s.
pub const COURTESY_WAIT_S: f32 = 20.0;
pub const COURTESY_SPEED: f32 = 4.0;
/// A car not moving inside a junction box for this long is taken off the
/// road (deadlock breaker; only road edits can cause it).
pub const BOX_DEADLOCK_S: f32 = 20.0;
/// A lane change takes this long (renderers ease `lane_shift` over it), s.
pub const LANE_CHANGE_S: f32 = 1.2;
/// Cars move into the lane their next turn needs within this distance of
/// the stop line, metres.
pub const LANE_PREPARE_M: f32 = 150.0;
/// Extra stop-line distance beyond the carriageways of the crossing roads,
/// metres: room for a pedestrian crossing and the kerb radius (junctions of
/// three or more roads).
pub const JUNCTION_MARGIN_M: f32 = 2.5;
/// The same for a bend (two roads meeting at an angle): kerb radius only.
pub const BEND_MARGIN_M: f32 = 0.5;
/// Two pieces of road meeting at a slight kink (turning by more than about
/// 1.8°: cosine below this) get a bend box sized to the kink.
pub const BEND_KINK_COS: f32 = 0.9995;
/// Two movements through a junction whose paths come closer than this
/// (centre lines, metres) conflict even when they do not cross: a car is
/// about 1.9 m wide, plus room so the bodies never brush.
pub const MOVEMENT_CLEARANCE_M: f32 = 2.6;
/// ... two movements from neighbouring lanes of one approach, which start
/// side by side like the lanes: closer than this (a car's width plus a
/// little) only where they really close in on each other.
pub const NEIGHBOUR_CLEARANCE_M: f32 = 2.2;
/// Turn pockets: before a junction an avenue approach gets a short
/// left-turn lane cut into its median (lane `RoadKind::pocket_lane`), as
/// long as `POCKET_MAX_M`, never shorter than `POCKET_MIN_M` (no pocket on
/// a block too short for it). When both ends of a segment have one, they
/// share the drivable length and leave `POCKET_GAP_M` of median between
/// them; a pocket alone leaves `NO_LANE_CHANGE_AFTER_BOX_M` plus 2 m
/// behind the box it follows. Left turners move into it from the inner
/// lane; one that finds it full waits at its entry, `POCKET_ENTRY_M` in,
/// so the queue spills back into the inner lane.
pub const POCKET_MAX_M: f32 = 60.0;
/// (Pockets longer than this only where they take at most half the
/// block's drivable length.)
pub const POCKET_LONG_M: f32 = 40.0;
pub const POCKET_MIN_M: f32 = 11.0;
pub const POCKET_GAP_M: f32 = 6.0;
pub const POCKET_ENTRY_M: f32 = 4.0;
/// Offset of the pocket lane's centre from the centre line (right of
/// travel), metres, and the avenue median's half-width (the pocket is cut
/// into it). Pockets are for cars and vans: a lorry beside a lorry in the
/// inner lane would not fit, so lorries turn left from the inner lane.
pub const POCKET_OFFSET_M: f32 = 0.0;
pub const AVENUE_MEDIAN_HALF_M: f32 = 1.0;
/// Signalled junctions give approaches with a turn pocket a protected left
/// phase (called by a left turner standing at the pocket's line; both
/// opposite pockets turn together), before the through phase.
pub const POCKET_LEFT_PHASES: bool = true;
/// ... called only once this many cars stand in the pocket (fewer clear
/// out permissively at the end of the through green).
pub const POCKET_CALL_CARS: u16 = 3;
/// Maximum greens at junctions whose approaches have pockets: the left
/// phase, and the main through phases (longer, so the left phase's lost
/// time is spread over more cars).
pub const POCKET_LEFT_MAX_GREEN_S: f32 = 14.0;
pub const POCKET_MAIN_MAX_GREEN_S: f32 = 40.0;
/// ... but no longer than this while one of its pockets is full.
pub const POCKET_FULL_MAX_GREEN_S: f32 = 30.0;
/// Right turns of the other road go during a left-arrow phase.
pub const RIGHT_TURN_OVERLAP: bool = true;
/// Routing: a left turn from a turn pocket costs this share of the usual
/// left-turn cost (`ROUTE_LEFT_PER_LANE_S`): it waits out of the way.
pub const ROUTE_POCKET_LEFT_SHARE: f32 = 0.5;
/// Length of the merge box where a road changes its number of lanes
/// without a junction (split between both sides of the node), metres.
pub const LANE_MERGE_TAPER_M: f32 = 14.0;

/// A segment direction counts as jammed above this load / capacity (the
/// statistics' jammed segments and the share of jammed roads).
pub const JAMMED_CONGESTION: f32 = 0.8;
/// Furthest a stop line is set back where a lorry's turn sweeps across the
/// usual waiting spot, metres.
pub const MAX_STOP_SETBACK_M: f32 = 6.0;

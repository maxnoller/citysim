//! Public transport: lines, stops, vehicles, fares, and how people weigh a ride against the car.
//!
//! Times are vehicle seconds (real time, like a drive): a line's headway, a wait at a stop and a ride are as long as
//! they look on screen, so they compare with a drive as in life.

/// People a vehicle carries, seated and standing, by fleet (`transit::Fleet`: a 12 m bus, an 18 m articulated
/// bus, a 30 m tram: three buses' worth).
pub const FLEET_CAPACITY: [u16; 3] = [80, 125, 240];
/// What a vehicle costs to run for an in-game hour in service (driver, fuel, wear), dollars, by fleet. A bus in
/// service all day costs about `24 *` this; the depot's upkeep is apart (`services::CATALOGUE`). (On the
/// compressed day a bus makes about one round of a line a day: costed by what it carries in that time, not by a
/// real bus's hours.)
pub const FLEET_COST_PER_HOUR: [f32; 3] = [3.0, 4.2, 6.6];
/// What a new vehicle costs when a line gets one more (refunded by undo, not when a line gives one back), dollars,
/// by fleet.
pub const FLEET_PRICE: [i64; 3] = [900, 1_300, 3_400];
/// What track costs to lay, dollars a metre (`transit::TrackKind`: in the street, a reserved strip with its kerbs
/// and grass). Lifting it is free and refunds nothing.
pub const TRACK_PRICE_PER_M: [f64; 2] = [45.0, 70.0];
/// What track costs to keep (the rails, the wire), dollars a metre a day, on the transit budget line.
pub const TRACK_UPKEEP_PER_M: f64 = 0.04;
/// Height of the contact wire over the rails, metres (the drawing; the pantograph reaches it).
pub const TRAM_WIRE_HEIGHT_M: f32 = 5.6;
/// A tram within detection of a signal: the green that serves it is held this much longer than the phase's
/// longest, seconds; a red against it ends as soon as the running phase's shortest green is over.
pub const TRAM_PRIORITY_EXTEND_S: f32 = 12.0;
/// What a stop costs to set up (a pole, a shelter, a timetable), dollars; a bay costs more.
pub const STOP_PRICE: i64 = 150;
pub const BAY_PRICE: i64 = 450;
/// What a line costs to open (its number, timetables), dollars.
pub const LINE_PRICE: i64 = 500;
/// A new line starts with vehicles enough for about this headway, seconds.
pub const NEW_LINE_HEADWAY_S: f32 = 120.0;
/// The fare a new line charges, cents (a single ticket: about 1.5 % of a day's wage).
pub const DEFAULT_FARE_CENTS: u16 = 150;
/// The highest fare a line may charge, cents.
pub const MAX_FARE_CENTS: u16 = 600;
/// The most vehicles one line may run.
pub const MAX_LINE_VEHICLES: u8 = 40;
/// The most stops one line may call at, and stops on the map.
pub const MAX_LINE_STOPS: usize = 60;
pub const MAX_STOPS: usize = 600;

/// How far apart two stops on the same road must be, metres (closer: the same stop).
pub const STOP_MERGE_M: f32 = 25.0;
/// How far a stop stands from a junction's stop line at least, metres (a bus at it is clear of the box, and the
/// stop is not inside the junction).
pub const STOP_CLEAR_M: f32 = 14.0;
/// How far from the pointer a stop finds its road, metres.
pub const STOP_SNAP_M: f32 = 30.0;

/// A stop's dwell: doors open and close (`DWELL_BASE_S`), then each person getting off or on takes this long
/// (`DWELL_PER_PERSON_S`; two doors at once). A stop where nobody gets on or off is passed with the doors shut.
pub const DWELL_BASE_S: f32 = 4.0;
pub const DWELL_PER_PERSON_S: f32 = 0.7;
/// The longest dwell, seconds (a crowd boards in parts: the rest waits for the next).
pub const DWELL_MAX_S: f32 = 40.0;
/// What a line's timetable allows at each stop beyond the drive (doors, people), seconds.
pub const SCHEDULE_STOP_S: f32 = 10.0;
/// The timetable's drive between stops: the speed limits' time times this (junctions, pulling in and out).
pub const SCHEDULE_DRIVE_FACTOR: f32 = 1.3;
/// A bus ahead of its timetable by more than this at a stop waits there for its time (keeps a line's buses
/// spread), seconds; it waits at most `HOLD_MAX_S`.
pub const HOLD_EARLY_S: f32 = 12.0;
pub const HOLD_MAX_S: f32 = 30.0;
/// A bus pulling out of a bay waits for a car this close behind it in the lane (cars let it out once it moves:
/// buses leaving a stop have priority), metres beyond its own length.
pub const BAY_PULL_OUT_M: f32 = 6.0;
/// Room a bay needs beyond the vehicle's length, metres (to pull in and out).
pub const BAY_EXTRA_M: f32 = 8.0;
/// Kerb parking stops this far either side of a stop's middle (the bus needs the kerb), metres, beyond half
/// the longest vehicle that calls there.
pub const STOP_KERB_CLEAR_M: f32 = 5.0;
/// Seconds a vehicle takes to leave the depot after the one before it (they go out one at a time).
pub const DEPOT_SPACING_S: f32 = 8.0;

/// Who rides: the walk to a stop and from it, at most, metres (as the crow flies; the walk is about
/// `OFFSCREEN_ROUTE_FACTOR` longer).
pub const STOP_WALK_MAX_M: f32 = 450.0;
/// How long the wait feels against the same time riding (people know the headway and come at random: they wait
/// half of it on average).
pub const WAIT_WEIGHT: f32 = 1.25;
/// How long a walk to or from a stop feels against riding.
pub const WALK_WEIGHT: f32 = 1.0;
/// A change of vehicle costs this much on top of the second wait, seconds.
pub const TRANSFER_PENALTY_S: f32 = 45.0;
/// Two stops this close count as one for a change (walked across), metres.
pub const TRANSFER_WALK_M: f32 = 120.0;
/// What a car trip costs its driver besides the time (fuel, wear), dollars per kilometre.
pub const CAR_COST_PER_KM: f32 = 0.6;
/// Seconds of travel a dollar is worth to people (a day's wage of about $110 over the hours worked).
pub const SECONDS_PER_DOLLAR: f32 = 45.0;
/// Finding a space and walking from it, besides the drive, seconds.
pub const CAR_PARK_S: f32 = 25.0;
/// How sharply people with a car choose between the car and a ride: the difference in felt time over which the
/// share of riders goes from about a quarter to three quarters, seconds (people differ: what they carry, where
/// they go on to, habit).
pub const CHOICE_SPREAD_S: f32 = 300.0;
/// What parking costs a driver at the end of a trip, dollars, by the destination's zone (`Zone` order:
/// residential, commercial, industrial, town centre, houses, squares): paid parking in the town centre and at the
/// shops and offices, a resident's permit in town.
pub const PARK_FEE: [f32; 6] = [0.3, 1.5, 0.0, 2.5, 0.0, 2.5];
/// A ride is chosen over the car at most this often even when it is much better (habit, carrying things).
pub const TRANSIT_SHARE_MAX: f32 = 0.85;
/// People without a car take the ride when it feels at most this much longer than the lift or the long way they
/// would have otherwise.
pub const CARLESS_RIDE_FACTOR: f32 = 2.0;
/// The longest ride anyone takes, door to door, seconds (a commute is hopeless from `HOPELESS_COMMUTE_S`).
pub const RIDE_MAX_S: f32 = 420.0;
/// People give up waiting at a stop after this many headways, and at least `GIVE_UP_MIN_S`, seconds.
pub const GIVE_UP_HEADWAYS: f32 = 4.0;
pub const GIVE_UP_MIN_S: f32 = 150.0;

/// Land within this many metres of a stop with service gains value (`land::Hooks::transit`), full near it.
pub const STOP_VALUE_M: f32 = 350.0;
/// A stop with a vehicle at least this often (headway, seconds) counts fully; a rarer one less.
pub const GOOD_HEADWAY_S: f32 = 120.0;

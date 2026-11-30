//! Fire, police and health: how far stations reach, how often things go
//! wrong, how long the vehicles work, and what an answer too late does. The
//! stations themselves (vehicles, beds, upkeep) are in `services::catalogue`.
//! Times in seconds are travel time (real seconds, as vehicles drive); times
//! in hours are the calendar's.

/// A station covers what its vehicles reach within this many seconds
/// (`services::cover`: road travel time at the speed limit, `COVER_NODE_S`
/// a junction, times what its runs measured).
pub const FIRE_COVER_S: f32 = 120.0;
pub const POLICE_COVER_S: f32 = 150.0;
pub const HEALTH_COVER_S: f32 = 180.0;
/// What a junction on the way costs a vehicle with its lights on, seconds.
pub const COVER_NODE_S: f32 = 2.5;
/// Stations look this far (seconds of driving) for what they could answer.
pub const COVER_SEARCH_S: f32 = 600.0;
/// What a station's runs are assumed to take over the free-flow estimate
/// before any was measured, and the bounds of what is measured.
pub const COVER_SLOWDOWN_START: f32 = 1.25;
pub const COVER_SLOWDOWN_RANGE: [f32; 2] = [0.8, 4.0];
/// Weight of each run in the measured slowdown (a moving average).
pub const COVER_SLOWDOWN_WEIGHT: f32 = 0.2;

/// A vehicle answering a call drives this much over the speed limit.
pub const SIREN_SPEED_FACTOR: f32 = 1.2;
/// Cars ahead in its lane within this many metres move over when the lane
/// beside them has room; signals within detection give its arm the green.
pub const SIREN_YIELD_M: f32 = 60.0;
/// A green that must end for a vehicle with its lights on lasts at least
/// this long, seconds.
pub const SIREN_MIN_GREEN_S: f32 = 3.0;
/// Seconds from the call to the vehicle leaving its station.
pub const TURNOUT_S: f32 = 8.0;

/// From the call, in time if the vehicle is there within this many
/// seconds: a fire is put out before it does damage, a thief is caught, a
/// patient is taken in in time.
pub const FIRE_REACH_S: f32 = 200.0;
pub const CRIME_REACH_S: f32 = 240.0;
pub const MEDICAL_REACH_S: f32 = 300.0;
/// A fire nobody reaches burns this long past its deadline, then goes out
/// by itself with the damage done.
pub const FIRE_BURN_S: f32 = 240.0;
/// How long the crew works on the spot, seconds.
pub const FIRE_WORK_S: f32 = 70.0;
pub const POLICE_WORK_S: f32 = 45.0;
pub const AMBULANCE_WORK_S: f32 = 35.0;
/// A call still unanswered after this long is given up (the caller makes
/// do), seconds.
pub const CALL_GIVE_UP_S: f32 = 900.0;

/// How often incidents are drawn, ticks.
pub const INCIDENT_CHECK_TICKS: u64 = 40;
/// Fires per building per day before its risk (age, height, works,
/// cover, pollution, a brown-out): `services::incidents::fire_risk`.
pub const FIRE_PER_BUILDING_DAY: f32 = 0.0010;
/// Crimes per resident per day before the risk at home (land value,
/// joblessness, density, police cover).
pub const CRIME_PER_RESIDENT_DAY: f32 = 0.0004;
/// Illnesses per resident per day before age, the air and ground at
/// home, dirty water and care nearby.
pub const ILLNESS_PER_RESIDENT_DAY: f32 = 0.0007;
/// Accidents per worker at work per day (works four times as often).
pub const ACCIDENT_PER_WORKER_DAY: f32 = 0.0001;

/// Crime per cell of `CRIME_CELL_M`: what one crime adds (caught, got
/// away), what is left of it after a day, and the level at which the land
/// loses `VALUE_CRIME` in full.
pub const CRIME_CELL_M: f32 = 64.0;
pub const CRIME_WEIGHT: [f32; 2] = [0.5, 1.0];
pub const CRIME_DAY_KEEP: f32 = 0.6;
pub const CRIME_BAD: f32 = 2.5;
pub const VALUE_CRIME: f32 = 0.12;

/// A patient in a bed stays this many in-game hours; sick people stay home
/// from work this long, treated and untreated.
pub const TREAT_H: f32 = 8.0;
pub const SICK_TREATED_H: f32 = 14.0;
pub const SICK_UNTREATED_H: f32 = 40.0;
/// An untreated patient's chance of dying in the night is their old-age
/// chance times this (and at least `UNTREATED_DEATH_MIN` for seniors).
pub const UNTREATED_FRAIL: f32 = 8.0;
pub const UNTREATED_DEATH_MIN: f32 = 0.08;
/// Care within a clinic's or hospital's area: full within this share of
/// its reach, none beyond it; how much it lowers illness.
pub const CARE_FULL_SHARE: f32 = 0.6;
pub const CARE_ILLNESS_CUT: f32 = 0.35;

/// A building a fire damaged is repaired after this many days; a second
/// fire nobody reached in time burns it out. A burnt-out building is taken
/// down; its ruin stands until something is built there, at most this many
/// days.
pub const REPAIR_DAYS: u32 = 2;
pub const RUIN_DAYS: u32 = 1;

/// The first days of a town, and of a town saved before these services:
/// neighbouring towns' brigades answer what nobody here can, and nothing is
/// damaged for want of cover.
pub const CIVIC_GRACE_DAYS: u32 = 3;

/// Notices kept for the interface.
pub const NOTICES_KEPT: usize = 32;

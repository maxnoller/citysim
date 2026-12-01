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

/// Refuse (`services::waste`): what a building puts out a day, tonnes, per
/// resident at home and per job place of a shop floor, offices, works and
/// the city's own staff, more per level (`WASTE_PER_LEVEL`).
pub const WASTE_T_PER_RESIDENT_DAY: f32 = 0.0012;
pub const WASTE_T_PER_SHOP_JOB_DAY: f32 = 0.002;
pub const WASTE_T_PER_OFFICE_JOB_DAY: f32 = 0.0008;
pub const WASTE_T_PER_INDUSTRY_JOB_DAY: f32 = 0.003;
pub const WASTE_T_PER_STAFF_DAY: f32 = 0.0005;
pub const WASTE_PER_LEVEL: f32 = 0.1;
/// A building's pile grows at most to this many days of its refuse.
pub const WASTE_PILE_CAP_DAYS: f32 = 6.0;
/// A depot's lorries go to streets they reach within this many seconds.
pub const WASTE_ROUND_S: f32 = 240.0;
/// How often depots look for a round to send, ticks.
pub const WASTE_CHECK_TICKS: u64 = 200;
/// A round: at most this many streets, each with at least this much
/// refuse waiting; a lorry carries this much.
pub const WASTE_STOPS: usize = 8;
/// At a stop the crew empties the bins of every street whose middle is
/// within this many metres of it.
pub const WASTE_STOP_AREA_M: f32 = 110.0;
pub const WASTE_STOP_MIN_T: f32 = 0.15;
pub const LORRY_T: f32 = 10.0;
/// Seconds at a stop: a start, and a little per building emptied.
pub const WASTE_STOP_S: f32 = 4.0;
pub const WASTE_PER_BIN_S: f32 = 0.3;
/// Seconds unloading at the tip.
pub const WASTE_UNLOAD_S: f32 = 25.0;
/// Without a tip the lorries take it to the highway: a neighbour's tip at
/// this price a tonne.
pub const WASTE_EXPORT_PRICE: f32 = 45.0;
/// Of what a recycling yard takes in, this share is not buried.
pub const RECYCLE_SHARE: f32 = 0.6;
/// Refuse counts as overdue once it has waited this many days (a round every
/// other day keeps a street clean).
pub const WASTE_OVERDUE_DAYS: f32 = 2.0;
/// Refuse overdue (beyond `WASTE_OVERDUE_DAYS` of it) per cell of `CRIME_CELL_M` at which
/// the land loses `VALUE_WASTE` in full and health suffers most.
pub const WASTE_BAD_T: f32 = 1.5;
pub const VALUE_WASTE: f32 = 0.08;
/// A home whose own refuse waits more than this many days: unhappy.
pub const WASTE_HOME_DAYS: f32 = 2.0;
pub const WASTE_COMFORT: f32 = 0.25;
/// Illness is this much likelier where refuse piles up in full.
pub const WASTE_ILLNESS: f32 = 0.8;
/// A landfill's ground pollution at full use, and how near it spoils the land
/// (as a works).
pub const GROUND_PER_LANDFILL: f32 = 3.0;

/// Schools (`services::education`). One in-game day is a year of age: ages
/// a school takes (`SCHOOL_AGES`, from and to, years) are days of a child's
/// life; it finishes a school after attending it `SCHOOL_DAYS` school days
/// (primary, secondary, college).
pub const SCHOOL_AGES: [[u32; 2]; 3] = [[6, 10], [11, 17], [18, 21]];
pub const SCHOOL_DAYS: [u16; 3] = [3, 4, 3];
/// A school's catchment: the homes within this many seconds by road
/// (primary, secondary; a college takes the whole town within its reach).
pub const SCHOOL_CATCHMENT_S: [f32; 3] = [120.0, 220.0, 600.0];
/// School hours (in-game hours): lessons begin at `SCHOOL_START_H` (for
/// each pupil up to `SCHOOL_START_SPREAD_H` later, by habit), and pupils
/// leave home by their expected trip before that, as workers do; lessons end
/// at `SCHOOL_END_H` (college an hour later); a pupil who has not set off by
/// `SCHOOL_LATE_H` stays home that day. Monday to Friday.
pub const SCHOOL_START_H: f32 = 8.0;
pub const SCHOOL_START_SPREAD_H: f32 = 0.5;
pub const SCHOOL_LATE_H: f32 = 9.5;
/// The longest trip to school a pupil plans for, in-game hours (a school a
/// few minutes away on foot is hours of the game's clock away, as a commute
/// is).
pub const SCHOOL_TRIP_MAX_H: f32 = 4.5;
pub const SCHOOL_END_H: f32 = 14.0;
/// Newcomers' education (adults): shares of none, primary, secondary,
/// higher.
pub const NEWCOMER_EDUCATION: [f32; 4] = [0.04, 0.16, 0.45, 0.35];
/// The college-educated take a basic job only after this many days out of
/// work (they leave it to commuters from outside), while the town's
/// unemployment is under `PICKY_UNEMPLOYMENT` (in a tight job market they
/// take what there is).
pub const PICKY_DAYS: u16 = 2;
pub const PICKY_UNEMPLOYMENT: f32 = 0.04;

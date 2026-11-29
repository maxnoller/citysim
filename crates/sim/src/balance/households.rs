//! Households: arrivals, members, cars and leaving.

/// Every this many ticks unemployed households look for jobs ...
pub const JOB_MATCH_INTERVAL_TICKS: u64 = 10;
/// ... at most this many per round ...
pub const JOB_MATCH_PER_ROUND: usize = 60;
/// ... each comparing this many random vacancies and taking the best by
/// wage and distance (`JOB_DIST_SCALE_M`).
pub const JOB_MATCH_SAMPLES: usize = 10;
/// Move-ins per in-game hour per household of free housing (fills new
/// houses within a few real minutes; 0.6 per hour of the earlier 4-minute
/// day, scaled by `DAY_SCALE`) ...
pub const MOVE_IN_FILL_PER_HOUR: f32 = 2.4;
/// ... at most this many per hour ...
pub const MOVE_IN_MAX_PER_HOUR: f32 = 480.0;
/// Newcomers arrive between these hours; at night at this share of the
/// mean rate (the day's total is unchanged).
pub const MOVE_IN_DAY_H: [f32; 2] = [6.0, 21.0];
pub const MOVE_IN_NIGHT_SHARE: f32 = 0.2;
/// ... and only while the city's attractiveness (residential demand
/// ignoring empty housing) is above this.
pub const MOVE_IN_MIN_DEMAND: f32 = -0.25;
/// A car commute longer than this (vehicle seconds, door to door: waiting
/// to pull out included) is hopeless ...
pub const HOPELESS_COMMUTE_S: f32 = 360.0;
/// ... and after this many hopeless commutes in a row the household leaves.
pub const HOPELESS_COMMUTES_TO_LEAVE: u8 = 3;
/// Leaving households drive out to the highway.
pub const MOVE_OUT_DRIVES: bool = true;

/// Household types arriving `[single, couple, family, seniors]` (relative
/// weights before the city's own pull; see `households::arrivals`). A new
/// town draws people of working age and young families; seniors are about
/// a tenth of newcomers, and their share grows as the town ages in place.
pub const ARRIVAL_WEIGHTS: [f32; 4] = [30.0, 24.0, 38.0, 8.0];
/// Free jobs per member of the workforce scale the working types by
/// `0.6 + this * free share` (0.6..1.4).
pub const ARRIVAL_JOBS_PULL: f32 = 4.0;
/// Age ranges (years) of arriving heads of household, skewed to the young
/// end: singles, couples, parents (their children are 0-17, mostly young),
/// seniors.
pub const ARRIVAL_SINGLE_YEARS: [u32; 2] = [19, 45];
pub const ARRIVAL_COUPLE_YEARS: [u32; 2] = [21, 50];
pub const ARRIVAL_PARENT_YEARS: [u32; 2] = [23, 45];
pub const ARRIVAL_SENIOR_YEARS: [u32; 2] = [63, 82];
/// Average size of an arriving household (sets the arrival rate per free
/// home place: 2.6 people per household keeps the rate the earlier
/// fixed-size households had).
pub const ARRIVAL_AVG_SIZE: f32 = 2.6;
/// Families arriving with one parent.
pub const SINGLE_PARENT_SHARE: f32 = 0.15;
/// Children of arriving families: 1, 2, 3 with these weights.
pub const FAMILY_CHILDREN_WEIGHTS: [f32; 3] = [30.0, 40.0, 30.0];
/// Senior households that are couples.
pub const SENIOR_COUPLE_SHARE: f32 = 0.5;
/// Car ownership by where a household lives `[no car, two cars]` (two only
/// with two drivers; the rest own one): the town centre, flats of a
/// perimeter block, terraces, houses (`households::car_district`). About
/// 0.7 cars a household in town and 1.4 at the edge, as in a German town
/// (0.35-0.45 cars a resident in its middle, 0.6 in its suburbs): fewer
/// where shops and work are a walk away.
pub const CAR_SHARES: [[f32; 2]; 4] = [[0.4, 0.05], [0.35, 0.1], [0.15, 0.2], [0.05, 0.45]];
/// Families with young children (under 13) where one parent stays at home
/// (out of the workforce, does the shopping) until the youngest is 13 ...
pub const HOMEMAKER_SHARE: f32 = 0.35;
/// ... and couples without young children where one partner does.
pub const STAY_AT_HOME_SHARE: f32 = 0.15;
/// Grown-up children living with their parents study (not in the
/// workforce) until this age.
pub const STUDENT_UNTIL_YEARS: u32 = 22;
/// Old saves: share of 1-2 member households without a job that become
/// seniors.
pub const LEGACY_SENIOR_SHARE: f32 = 0.25;
/// Old saves: savings of generated households, days of costs.
pub const LEGACY_SAVINGS_DAYS: f32 = 6.0;
/// The arrival rate scales with `1 + (avg happiness - neutral) * this`.
pub const ARRIVAL_HAPPINESS_WEIGHT: f32 = 1.5;

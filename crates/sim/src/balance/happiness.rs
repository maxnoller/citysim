//! Happiness and its parts.

/// Weights of the happiness components `[employment, commute,
/// affordability, access, taxes, finances, housing, surroundings, health]`.
/// The last two only take off (`HappinessPart::penalty_only`): their weight
/// times how far each falls short is subtracted from the mean of the rest.
/// (The commute weighs as much as having a job: a resident stuck in
/// traffic every day is clearly unhappy about it.)
pub const HAPPINESS_WEIGHTS: [f32; 9] = [0.22, 0.30, 0.16, 0.12, 0.08, 0.08, 0.04, 0.10, 0.06];
/// A worker's commute happiness is the worse of its length
/// (`COMMUTE_OK_S` .. `HOPELESS_COMMUTE_S`) and of how much longer than the
/// free-flow time it took them: fine up to `COMMUTE_RATIO_OK` times,
/// nothing left at `COMMUTE_RATIO_BAD` (their own trip, on screen or off,
/// over its free-flow time plus `COMMUTE_RATIO_SLACK_S`: one red light does
/// not make a short hop "slow").
pub const COMMUTE_RATIO_OK: f32 = 1.3;
pub const COMMUTE_RATIO_BAD: f32 = 3.0;
pub const COMMUTE_RATIO_SLACK_S: f32 = 15.0;
/// A household whose workers all have commute happiness below this at a
/// midnight is fed up with the traffic: with this chance it moves to a free
/// home nearer the first worker's job (at least `COMMUTE_MOVE_NEARER` times
/// as close), and failing that leaves the city.
pub const COMMUTE_FED_UP_BELOW: f32 = 0.25;
pub const COMMUTE_FED_UP_CHANCE: f32 = 0.2;
pub const COMMUTE_MOVE_NEARER: f32 = 0.7;
/// Happiness of a newcomer (and of every component before the first
/// midnight).
pub const HAPPINESS_START: f32 = 0.88;
/// City average at which demand and arrivals are neither pushed nor pulled.
pub const HAPPINESS_NEUTRAL: f32 = 0.88;
/// Residential demand per unit of average happiness above neutral.
pub const HAPPINESS_DEMAND_WEIGHT: f32 = 0.5;
/// A citizen below this counts as unhappy (city statistics).
pub const UNHAPPY_BELOW: f32 = 0.65;
/// A household whose average stays below this for this many midnights
/// leaves the city.
pub const UNHAPPY_LEAVE_BELOW: f32 = 0.45;
pub const UNHAPPY_LEAVE_DAYS: u8 = 2;
/// Rent burden (rent / income) that is fine / unbearable.
pub const RENT_BURDEN_OK: f32 = 0.25;
pub const RENT_BURDEN_BAD: f32 = 0.8;
/// Savings (days of costs) that feel safe.
pub const RESERVE_GOOD_DAYS: f32 = 5.0;
/// Distance to the nearest shop / venue that is fine / too far, metres.
pub const ACCESS_GOOD_M: f32 = 300.0;
pub const ACCESS_BAD_M: f32 = 1800.0;
/// A small (level-1) venue counts as this much farther for leisure access.
pub const ACCESS_SMALL_VENUE_M: f32 = 250.0;

/// City statistics (`people.stats`) are recomputed this often (ticks; 20
/// real seconds at 1x), gathered over the first [`PEOPLE_STATS_CHUNKS`]
/// ticks of each interval (a slice of the citizens each).
pub const PEOPLE_STATS_INTERVAL_TICKS: u64 = 400;
pub const PEOPLE_STATS_CHUNKS: u64 = 80;
/// The nightly household review is spread over this many ticks after
/// midnight (~3.6 in-game minutes, 2.4 real seconds at 1x).
pub const NIGHT_CHUNKS: u32 = 48;

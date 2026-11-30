//! Land: air, noise and ground pollution, and land value (`fields`, `land`).
//!
//! The fields live on a grid of `fields::FIELD_M` (16 m) cells, every cell
//! updated once per [`FIELD_CYCLE_TICKS`]. Emissions are per real second of
//! what they come from (a car on the road, a works on shift), like
//! everything that moves; the fields respond within a few real minutes.

/// Every field cell is updated once in this many ticks (15 real seconds at
/// 1x, three eighths of an in-game hour).
pub const FIELD_CYCLE_TICKS: u64 = 300;
/// Cars on the road are counted into the fields every this many ticks.
pub const FIELD_TRAFFIC_SAMPLE_TICKS: u64 = 20;

// ------------------------------------------------------------------ wind ----

/// The prevailing wind blows towards this heading (radians, sim axes: 0
/// blows from the west towards the east, +y is south on the map: 0.35 is
/// from the west-north-west towards the east-south-east; the map's west
/// edge, where the highway and the river are, is upwind most of the time).
pub const WIND_TOWARD_RAD: f32 = 0.35;
/// The wind's direction wanders round the prevailing one by up to about
/// this much (radians), slowly (periods of [`WIND_PERIODS_DAYS`]).
pub const WIND_SWING_RAD: f32 = 0.55;
pub const WIND_PERIODS_DAYS: [f32; 2] = [2.7, 6.1];
/// Wind speed, m/s: mean and swing.
pub const WIND_SPEED_MPS: [f32; 2] = [4.0, 1.6];

// ------------------------------------------------------------------- air ----

/// Air pollution is in index points (about µg/m³ of fine dust above the
/// country air): emitted per real second, carried by the wind, spread a
/// little to the neighbours, and settling out at this share per cycle
/// (with the wind's 40 m a cycle, a plume fades over about 500 m).
pub const AIR_SETTLE_PER_CYCLE: f32 = 0.118;
/// Share of a cell's air mixed with its neighbours' each cycle.
pub const AIR_SPREAD: f32 = 0.25;
/// Emission per car on the road (index points a real second per cell),
/// moving; a car standing in a queue emits [`AIR_IDLE_FACTOR`] times as much
/// (idling, stop and go).
pub const AIR_PER_CAR: f32 = 0.09;
pub const AIR_IDLE_FACTOR: f32 = 2.5;
/// Per worker on shift in a works, by level (cleaner works at the higher
/// level, per worker).
pub const AIR_PER_WORKER: [f32; 3] = [0.45, 0.32, 0.22];
/// Air that is clean / bad for the homes under it (index points).
pub const AIR_CLEAN: f32 = 6.0;
pub const AIR_BAD: f32 = 45.0;
/// A power station running flat out with `Spec::pollution` 1 (coal; gas
/// is 0.3, wind and sun nothing): its smoke (index points a real second),
/// what it puts into the ground each cycle, and its noise (dB(A) in its
/// cell), all in proportion to how hard it runs (`services::emitters`).
pub const AIR_PER_PLANT: f32 = 24.0;
pub const GROUND_PER_PLANT: f32 = 0.18;
pub const NOISE_PLANT_DB: f32 = 66.0;

// ----------------------------------------------------------------- noise ----

/// A car passing at [`NOISE_REF_SPEED_MPS`], dB(A) in its 16 m cell; louder
/// with speed (its sound energy with the square of the speed: +6 dB per
/// doubling), quieter
/// standing (counted at [`NOISE_MIN_SPEED_MPS`]).
pub const NOISE_CAR_DB: f32 = 66.0;
pub const NOISE_REF_SPEED_MPS: f32 = 13.9;
pub const NOISE_MIN_SPEED_MPS: f32 = 4.0;
/// A works with ten workers on shift; more workers, louder (energy).
pub const NOISE_WORKS_DB: f32 = 63.0;
/// A shop, café or bar with ten guests in the evening and at night
/// ([`NOISE_NIGHT_H`]); a lively square at night.
pub const NOISE_VENUE_DB: f32 = 58.0;
pub const NOISE_NIGHT_H: [f32; 2] = [19.0, 1.0];
/// Noise falls by this much per metre away from where it is made (on top
/// of being spread out: a busy avenue is down to a quiet street's level
/// about 150 m away in the open).
pub const NOISE_DB_PER_M: f32 = 0.11;
/// A fully built field cell (a row of buildings) takes this much off the
/// noise that passes it: a courtyard behind a closed block is quiet.
pub const NOISE_SCREEN_DB: f32 = 13.0;
/// The town's hum where nothing is near.
pub const NOISE_FLOOR_DB: f32 = 35.0;
/// Noise that is quiet / too loud for the homes in it (day-evening level).
pub const NOISE_QUIET_DB: f32 = 52.0;
pub const NOISE_LOUD_DB: f32 = 72.0;

// ---------------------------------------------------------------- ground ----

/// Ground pollution put down under a works per worker on shift each cycle
/// (points), and the share of it that goes each cycle: it builds up over
/// days and stays for weeks after the works has gone (half-life about 20
/// in-game days).
pub const GROUND_PER_WORKER: f32 = 0.00675;
pub const GROUND_DECAY_PER_CYCLE: f32 = 0.00054;
/// Ground that is fine / spoilt for homes on it (points).
pub const GROUND_OK: f32 = 3.0;
pub const GROUND_BAD: f32 = 30.0;

// ------------------------------------------------------------ the day ----

/// The day's levels the rules read (air, noise) follow the live ones by
/// this share each cycle (about half an in-game day to settle).
pub const FIELD_DAY_SHARE: f32 = 0.03;

// ------------------------------------------------------------ land value ----

/// How far each good thing reaches, metres (it counts fully on the spot,
/// nothing at this distance): parks and squares; shops, cafés and
/// bars; workplaces; the town centre and pedestrian streets; a works
/// (industry next door, the bad neighbour).
pub const REACH_GREEN_M: f32 = 260.0;
pub const REACH_SHOPS_M: f32 = 450.0;
pub const REACH_WORK_M: f32 = 700.0;
pub const REACH_CENTRE_M: f32 = 550.0;
pub const REACH_WORKS_M: f32 = 110.0;
/// ... buildings served with power and water (the utilities' coverage: a
/// street with its supply counts; a district without it does not).
pub const REACH_SERVED_M: f32 = 64.0;
/// A fouled river: untreated sewage let into it upstream (m³ an hour) that
/// fouls it fully, and what a fouled bank takes off land value instead of
/// what a clean one adds.
pub const RIVER_FOUL_M3H: f32 = 300.0;
pub const VALUE_FOUL: f32 = 0.10;
/// The river beyond the west edge of the map: a riverside counts fully,
/// nothing this far in.
pub const REACH_WATER_M: f32 = 320.0;
/// Land value (0..1) from its parts: a base, what raises it, what lowers it.
pub const VALUE_BASE: f32 = 0.22;
pub const VALUE_GREEN: f32 = 0.16;
pub const VALUE_WATER: f32 = 0.07;
pub const VALUE_SHOPS: f32 = 0.18;
pub const VALUE_WORK: f32 = 0.14;
pub const VALUE_CENTRE: f32 = 0.16;
/// What city services (power and water within reach), schools and public
/// transport add (`land::Hooks`; schools and transit not built yet).
pub const VALUE_SERVICES: f32 = 0.10;
pub const VALUE_SCHOOLS: f32 = 0.06;
pub const VALUE_TRANSIT: f32 = 0.08;
pub const VALUE_NOISE: f32 = 0.24;
pub const VALUE_AIR: f32 = 0.30;
pub const VALUE_GROUND: f32 = 0.15;
pub const VALUE_WORKS: f32 = 0.12;
/// Land value follows its parts by this share every other cycle (when it
/// is worked out), and its slow mean (to tell a district that is
/// declining) by [`VALUE_SLOW_SHARE`].
pub const VALUE_SHARE: f32 = 0.175;
pub const VALUE_SLOW_SHARE: f32 = 0.024;
/// Land whose value is this far below its slow mean is declining.
pub const VALUE_DECLINE: f32 = 0.04;
/// Land value of a new world (before the fields have run): the base.
pub const VALUE_UNKNOWN: f32 = VALUE_BASE;

// ------------------------------------------------- what land value does ----

/// How much shops and offices mind bad air and noise, against homes (1);
/// industry does not mind at all.
pub const ENV_WEIGHT_BUSINESS: f32 = 0.35;
/// Desirability a building needs to grow to level 2 and to level 3.
pub const LEVEL_NEEDS: [f32; 2] = [0.2, 0.36];
/// Growth looks at this many free lots and builds on the second when its
/// land is clearly (by [`GROWTH_CLEARLY_BETTER`]) more desirable; a full
/// building levels up only as far as its land allows ([`LEVEL_NEEDS`]).
pub const GROWTH_CHOICES: usize = 2;
pub const GROWTH_CLEARLY_BETTER: f32 = 0.1;
/// Rent and the business tax follow land value: times `RENT_LAND[0] +
/// RENT_LAND[1] * value` (about 1 at a middling value of 0.45).
pub const RENT_LAND: [f32; 2] = [0.66, 0.75];
pub const TAX_LAND: [f32; 2] = [0.9, 0.3];
/// Property tax on homes: this share of the rent, at the default tax rate.
pub const PROPERTY_TAX_OF_RENT: f32 = 0.03;
/// Newcomers choosing among homes count a home of no value as this much
/// worse than a perfect one (in homes' missing places).
pub const NEWCOMER_VALUE_WEIGHT: f32 = 0.8;
/// ... and each place a house would leave empty as this much worse.
pub const NEWCOMER_SPARE_ROOM_WEIGHT: f32 = 0.2;

// ------------------------------------------------------- health and mood ----

/// Happiness with the surroundings (air and noise at home) and health
/// (mostly the air), each `1 - weight * how bad`.
pub const SURROUNDINGS_NOISE: f32 = 0.6;
pub const SURROUNDINGS_AIR: f32 = 0.55;
pub const HEALTH_AIR: f32 = 0.8;
pub const HEALTH_GROUND: f32 = 0.35;
pub const HEALTH_NOISE: f32 = 0.2;
/// Poor health makes old age shorter: the yearly chance of dying is times
/// `1 + DEATH_HEALTH_FACTOR * (1 - health)`.
pub const DEATH_HEALTH_FACTOR: f32 = 1.5;

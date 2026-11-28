//! Life events: ageing, births, couples, moving out, deaths.

/// Births: a household with two adults, one of them aged
/// [`BIRTH_MIN_YEARS`]..=[`BIRTH_MAX_YEARS`], fewer than [`MAX_CHILDREN`]
/// children, room at home and money has a child with this chance per day.
pub const BIRTH_CHANCE_PER_DAY: f32 = 0.3;
pub const BIRTH_MIN_YEARS: u32 = 20;
/// A couple wanting a child in a full home moves to one with room whose
/// rent is at most this factor of its current one.
pub const ROOMIER_HOME_RENT_FACTOR: f32 = 1.3;
pub const BIRTH_MAX_YEARS: u32 = 42;
pub const MAX_CHILDREN: u32 = 4;
/// Couples put off having a child while city services are cut below this
/// level (debt).
pub const BIRTH_MIN_SERVICE_LEVEL: f32 = 0.8;
/// Grown-up children from this age move out with this chance per day when
/// a home is free (otherwise they stay and are unhappy about it).
pub const MOVE_OUT_MIN_YEARS: u32 = 19;
pub const MOVE_OUT_CHANCE_PER_DAY: f32 = 0.3;
/// Singles of these ages find a partner (a single within
/// [`COUPLE_MAX_AGE_GAP_YEARS`], among [`COUPLE_SAMPLES`] random
/// households) with this chance per day and move in together.
pub const COUPLE_CHANCE_PER_DAY: f32 = 0.06;
pub const COUPLE_MIN_YEARS: u32 = 20;
pub const COUPLE_MAX_YEARS: u32 = 50;
pub const COUPLE_MAX_AGE_GAP_YEARS: u32 = 12;
pub const COUPLE_SAMPLES: usize = 12;
/// Old age: from this age the yearly chance of dying is
/// `DEATH_RATE_AT_START * DEATH_RATE_GROWTH^(age - DEATH_FROM_YEARS)`; nobody
/// lives past [`MAX_AGE_YEARS`].
pub const DEATH_FROM_YEARS: u32 = 70;
pub const DEATH_RATE_AT_START: f32 = 0.015;
pub const DEATH_RATE_GROWTH: f32 = 1.11;
pub const MAX_AGE_YEARS: u32 = 104;

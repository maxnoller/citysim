//! The map: the highway stub, zoning blocks and lots.

/// Length of the highway stub in cells, entering from the west map edge.
pub const HIGHWAY_STUB_CELLS: i32 = 12;

// =============================================================== people ====
//
// Round 3: every resident is a citizen (see `citizens`, `day`, `life`).
//
// # The calendar
//
// A day is 16 real minutes at 1x. Ages run on a compressed calendar: one
// in-game day is a year ([`DAYS_PER_YEAR`]), so a 30-minute session at 2.5x
// (~5 days) spans about five years of life: babies are born, teens grow up,
// couples form, adults retire and the old die, but a typical resident
// still lives in the city for many sessions (a lifetime of 80 years is 80
// days, 21 hours of play at 1x). Chances "per day" below are per year.

/// In-game days per year of age.
pub const DAYS_PER_YEAR: u32 = 1;
/// Days in a week (shifts have two days off a week, staggered).
pub const DAYS_PER_WEEK: u32 = 7;
/// Ages (years) at which life stages start.
pub const TEEN_AGE_YEARS: u32 = 13;
pub const ADULT_AGE_YEARS: u32 = 18;
/// Retirement age.
pub const SENIOR_AGE_YEARS: u32 = 65;
/// Teens from this age may take a part-time job in a shop.
pub const TEEN_JOB_AGE_YEARS: u32 = 16;
/// Journal lines kept per citizen.
pub const JOURNAL_CAP: usize = 12;

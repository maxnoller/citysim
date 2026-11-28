//! Time: ticks, the length of a day and the calendar.

/// Length of an in-game day at 1x, real minutes.
pub const DAY_MINUTES: u32 = 16;
/// The day is this many times as long as the earlier 4-minute day; per-day
/// amounts and per-hour rates that set the city's pace are scaled by it
/// (see the module docs).
pub const DAY_SCALE: u32 = DAY_MINUTES / 4;
/// Ticks in one in-game day (16 real minutes at 1x).
pub const TICKS_PER_DAY: u32 = DAY_MINUTES * 60 * crate::TICKS_PER_SECOND;
/// Ticks in one in-game hour (40 real seconds at 1x).
pub const TICKS_PER_HOUR: u32 = TICKS_PER_DAY / 24;
/// Time of day a new game starts at, in ticks after midnight (09:00: a
/// new city opens on a bright morning).
pub const START_TICK_OF_DAY: u32 = TICKS_PER_DAY * 3 / 8;

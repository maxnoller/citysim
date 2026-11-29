//! Growth: buildings spawning, levelling up and being abandoned.

use super::*;

/// Growth runs every this many ticks.
pub const GROWTH_INTERVAL_TICKS: u64 = 10;
/// New buildings (or upgrades) per in-game hour at demand 1.0, per zone
/// `[residential, commercial, industrial, town centre]`. Scales linearly
/// with demand. (The earlier 4-minute day's `[5.0, 2.7, 2.8]` per hour,
/// scaled by `DAY_SCALE`: the same per real minute.)
pub const GROWTH_PER_HOUR: [f32; 4] = [20.0, 10.8, 11.2, 16.0];
/// Fraction of growth events that upgrade an existing full building
/// instead of building a new one (when both are possible).
pub const UPGRADE_SHARE: f32 = 0.2;
/// A building can upgrade once it is at least this full ...
pub const UPGRADE_MIN_FULL: f32 = 0.9;
/// ... and at least this old (ticks; 2 real minutes at 1x).
pub const UPGRADE_MIN_AGE_TICKS: u64 = TICKS_PER_DAY as u64 / 8;
/// Highest level per zone `[R, C, I, town centre]`.
pub const MAX_LEVEL: [u8; 4] = [3, 3, 2, 3];
/// Residents (R) or jobs (C, I) per footprint cell at levels 1, 2, 3.
/// (Every adult has a job of their own, ~0.6 workers per resident; job
/// buildings hold about a quarter more jobs than for ~0.45, so the city
/// needs no more land for its jobs.)
pub const CAPACITY_PER_CELL: [[u32; 3]; 3] = [[4, 9, 18], [4, 8, 13], [5, 10, 10]];
/// Residents per built cell of housing by form `[detached, semi-detached,
/// terrace, row, corner]` and level 1, 2, 3. Terraces and rows put more
/// homes on a metre of street; detached houses at the edge of town fewer
/// (at level 3 a block of flats in green space).
pub const HOMES_PER_CELL: [[u32; 3]; 5] = [[3, 6, 14], [4, 7, 14], [5, 9, 18], [5, 9, 18], [5, 9, 18]];
/// A new house is in town (a terrace) when at least `TOWN_NEIGHBOURS`
/// buildings stand within `TOWN_RADIUS_M` of it; else it is at the edge of
/// town (detached or semi-detached).
pub const TOWN_RADIUS_M: f32 = 48.0;
pub const TOWN_NEIGHBOURS: usize = 4;
/// ... and it is no farther from the centre of all buildings than this many
/// times their mean distance from it (the outskirts are detached).
pub const TOWN_EDGE_FACTOR: f32 = 1.45;
/// A town-centre building per footprint cell at levels 1, 2, 3, from the
/// street up: the ground floor's shop jobs, the offices of level 3 (one
/// floor), the flats above (residents). About the housing of a residential
/// building of the level less its ground floor, plus a shop floor.
pub const MIXED_SHOPS_PER_CELL: [u32; 3] = [3, 4, 4];
pub const MIXED_OFFICES_PER_CELL: [u32; 3] = [0, 0, 5];
pub const MIXED_HOMES_PER_CELL: [u32; 3] = [5, 10, 16];
/// Share (percent, by the building's seed) of town-centre buildings with
/// offices on the ground floor instead of a shop.
pub const MIXED_OFFICE_GROUND_PERCENT: u32 = 20;
/// Weights of residential and commercial demand in the town centre's
/// demand (it houses people and serves them).
pub const MIXED_DEMAND_WEIGHTS: [f32; 2] = [0.7, 0.3];
/// Chance (percent) that a new C / I / town-centre building tries a 2x2
/// footprint.
pub const BIG_FOOTPRINT_PERCENT: [u32; 4] = [0, 35, 60, 25];
/// A building empty at this many consecutive midnights is abandoned.
pub const ABANDON_EMPTY_DAYS: u8 = 2;
/// A building that has been continuously without road access to the
/// highway for this long (sim ticks, one in-game day: 16 real minutes at
/// 1x, 5⅓ at 3x) is abandoned. Reconnecting it at any point before that
/// resets the clock, so a player can cut a road and rebuild it.
pub const ABANDON_UNREACHABLE_GRACE_TICKS: u64 = TICKS_PER_DAY as u64;
/// Road access of every building is checked this often (ticks; one in-game
/// hour), so the grace period above ends within an hour of running out.
pub const REACHABILITY_CHECK_INTERVAL_TICKS: u64 = TICKS_PER_HOUR as u64;

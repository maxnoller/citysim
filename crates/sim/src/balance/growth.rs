//! Growth: buildings spawning, levelling up and being abandoned.

use super::*;

/// Growth runs every this many ticks.
pub const GROWTH_INTERVAL_TICKS: u64 = 10;
/// New buildings (or upgrades) per in-game hour at demand 1.0, per zone
/// `[housing, commercial, industrial, town centre, houses]` (houses grow
/// from the housing stream). Scales linearly with demand. Set so a town
/// grows by about as many residents and jobs an hour as it did when its
/// buildings held two to three times as many (`HOMES_PER_CELL`).
pub const GROWTH_PER_HOUR: [f32; 5] = [60.0, 22.0, 22.0, 48.0, 60.0];
/// Fraction of growth events that upgrade an existing full building
/// instead of building a new one (when both are possible).
pub const UPGRADE_SHARE: f32 = 0.2;
/// A building can upgrade once it is at least this full ...
pub const UPGRADE_MIN_FULL: f32 = 0.9;
/// ... and at least this old (ticks; 2 real minutes at 1x).
pub const UPGRADE_MIN_AGE_TICKS: u64 = TICKS_PER_DAY as u64 / 8;
/// Highest level per zone `[town housing, C, I, town centre, houses]`.
pub const MAX_LEVEL: [u8; 5] = [3, 3, 2, 3, 3];
/// Residents (R) or jobs (C, I) per built cell (8 m x 8 m of footprint)
/// at levels 1, 2, 3. Housing uses [`HOMES_PER_CELL`] by form; this row of
/// residents is only the town-housing default. Jobs follow what the models
/// show: a shop floor of one or two storeys (35-40 m² a job), offices of
/// four storeys at level 3 (25 m² a job); works of one or two halls (about
/// 12 m² a job: dense for a works, so a town needs no more industrial land
/// than about a quarter of its housing land).
pub const CAPACITY_PER_CELL: [[u32; 3]; 3] = [[2, 2, 5], [2, 4, 8], [3, 5, 5]];
/// Residents per built cell of housing by form `[detached, semi-detached,
/// terrace, row, corner]` and level 1, 2, 3, so that each form on the lot it
/// grows on is as dense as its European counterpart (net, per hectare of
/// lot): a level-3 row of a perimeter block (4-5 storeys, about 45 m² of
/// floor a resident) holds 10 residents on a lot one cell wide, about 450 a
/// hectare on a lot three or four rows deep with its courtyard (300-600);
/// terraces of 2-3 storeys 3-4 a house, 130-180 on such a lot, 100-130 on a
/// deeper one (80-150); a detached house or a semi-detached half one
/// household, 2-6 residents as it gets better and wider, 45-85 a hectare on
/// a garden lot five or six rows deep (30-60). A capacity is rounded to
/// whole residents (`growth::homes_on`). Houses (detached and
/// semi-detached) level up by becoming better houses, hardly more homes;
/// town housing puts more homes on a metre of street (terraces, then rows
/// of flats). `docs/simulation.md`, "Densities", has the table.
pub const HOMES_PER_CELL: [[f32; 3]; 5] = [
    [0.75, 1.0, 1.25],
    [0.75, 1.0, 1.25],
    [1.0, 1.25, 2.0],
    [1.0, 1.25, 4.5],
    [1.0, 1.25, 3.0],
];
/// Residents a house on land zoned for houses has room for at least: a
/// couple, however small its footprint.
pub const HOUSE_MIN_RESIDENTS: u32 = 2;
/// A town-centre building per footprint cell at levels 1, 2, 3, from the
/// street up: the ground floor's shop jobs, the offices of level 3 (one
/// floor), the flats above (residents: one floor at level 1, two at 2,
/// three or four at 3, as the models draw them).
pub const MIXED_SHOPS_PER_CELL: [u32; 3] = [2, 2, 2];
pub const MIXED_OFFICES_PER_CELL: [u32; 3] = [0, 0, 2];
pub const MIXED_HOMES_PER_CELL: [f32; 3] = [1.0, 2.0, 3.5];
/// Share (percent, by the building's seed) of town-centre buildings with
/// offices on the ground floor instead of a shop.
pub const MIXED_OFFICE_GROUND_PERCENT: u32 = 20;
/// Weights of residential and commercial demand in the town centre's
/// demand (it houses people and serves them).
pub const MIXED_DEMAND_WEIGHTS: [f32; 2] = [0.7, 0.3];
/// Chance (percent) that a new C / I / town-centre building tries a 2x2
/// footprint, and that a new house tries a lot two cells wide (a detached
/// house in its garden).
pub const BIG_FOOTPRINT_PERCENT: [u32; 5] = [0, 35, 60, 25, 50];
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

//! City services: the connection at the highway, sharing supply out, and
//! what going without does. The buildings themselves (sizes, prices,
//! upkeep, output) are in `services::catalogue`.

/// What the city's connection at the highway brings in at most, per
/// networked service `[power MW, water m³/h, sewage m³/h]`: enough for the
/// first few hundred residents, so a new town is not stuck in its first
/// hour.
pub const IMPORT_CAPACITY: [f32; 3] = [1.5, 14.0, 14.0];
/// What a unit-hour bought through it costs, dollars `[MWh, m³, m³]`
/// (dearer than making it: gas burns at 30 a megawatt-hour).
pub const IMPORT_PRICE: [f32; 3] = [65.0, 2.6, 2.2];
/// What a megawatt-hour of spare power sells for at the highway, and the
/// most the line takes.
pub const POWER_EXPORT_PRICE: f32 = 18.0;
pub const POWER_EXPORT_MAX: f32 = 20.0;
/// How fast a water tower fills or empties, m³/h.
pub const TOWER_RATE_M3H: f32 = 120.0;
/// Share of the water a building gets that goes back down the sewers.
pub const SEWAGE_SHARE: f32 = 0.9;
/// A day counts as short of a service for a building that went without it
/// for at least this share of the day's sharings-out.
pub const SHORT_DAY_SHARE: f32 = 0.25;
/// Households whose home was short of a service this many days in a row
/// may move away, each night with this chance.
pub const SHORT_LEAVE_DAYS: u8 = 2;
pub const SHORT_LEAVE_CHANCE: f32 = 0.3;
/// How much each missing service takes off a home's comfort (housing
/// happiness), `[power, water, sewage]`, and dirty water.
pub const LACK_COMFORT: [f32; 3] = [0.6, 0.7, 0.5];
pub const DIRTY_WATER_COMFORT: f32 = 0.4;
/// Demand lost per unit of the worst unmet share of a networked service.
pub const SHORTAGE_DEMAND_WEIGHT: f32 = 1.2;

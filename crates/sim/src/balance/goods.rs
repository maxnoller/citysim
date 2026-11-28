//! Goods: deliveries driven by shop sales, trucks.

/// Errand traffic is generated every this many ticks.
pub const ERRAND_INTERVAL_TICKS: u64 = 10;

/// Shelf space per shop job, units.
pub const SHOP_STOCK_PER_JOB: f32 = 30.0;
/// A shop orders a delivery when its stock falls below this share ...
pub const RESTOCK_BELOW: f32 = 0.5;
/// ... and a truck brings this many units.
pub const TRUCK_LOAD: f32 = 50.0;
/// Deliveries come from outside the city (through the highway) this often,
/// otherwise from the nearest of a few factories with workers.
pub const GOODS_IMPORT_SHARE: f32 = 0.1;
/// A delivery comes from the nearest of this many random factories.
pub const DELIVERY_SAMPLES: usize = 8;
/// Delivery trucks sent per errand round at most.
pub const DELIVERIES_PER_ROUND: usize = 8;
/// Industry ships goods out of the city: trucks per filled industrial job
/// per day (mostly 05:00-19:00; 0.03 per earlier 4-minute day, scaled by
/// `DAY_SCALE`).
pub const EXPORT_TRIPS_PER_INDUSTRIAL_JOB_PER_DAY: f32 = 0.12;

//! Demand for each zone and what moves it.

/// Demand is recomputed every this many ticks ...
pub const DEMAND_INTERVAL_TICKS: u64 = 20;
/// ... and moves this fraction of the way to the new target each time
/// (time constant ~ 7 real seconds at 1x; prevents wild swings).
pub const DEMAND_SMOOTHING: f32 = 0.12;
/// Residential demand of an empty city / of a balanced one.
pub const RES_BASE_DEMAND: f32 = 0.35;
/// Weight of (free jobs - unemployed) / households on residential demand.
pub const RES_JOBS_WEIGHT: f32 = 2.0;
/// Residential demand falls by this per unit of housing vacancy above
/// [`RES_VACANCY_OK`] (0.14 rather than 0.10, as newcomers leave a place
/// free in bigger homes for births,
/// [`RESERVE_FROM_CAPACITY`](super::RESERVE_FROM_CAPACITY)) (vacancy = empty
/// places / (capacity + 2 * `DEMAND_SMALL_CITY`)).
pub const RES_VACANCY_WEIGHT: f32 = 2.5;
pub const RES_VACANCY_OK: f32 = 0.14;
/// Commercial jobs (shops) wanted per member of the workforce (industry
/// wants [`INDUSTRY_PER_SHOP`] times as many): ~1.1 jobs per worker.
pub const SHOP_JOBS_PER_WORKER: f32 = 0.44;
/// Industrial jobs wanted per commercial job.
pub const INDUSTRY_PER_SHOP: f32 = 1.5;
/// Weight of the relative job shortfall on C / I demand.
pub const JOB_SHORTFALL_WEIGHT: f32 = 1.4;
/// Extra C / I demand per unit of unemployment rate (a quarter to each kind
/// of work, the other half by their shortfall of jobs, `demand::target`: 9 %
/// out of work with only industry short adds about 0.6 to industrial
/// demand).
pub const UNEMPLOYMENT_JOB_BOOST: f32 = 4.5;
/// `demand::jobs_view`: below this share of the workforce out of work
/// nothing is wrong; fewer free zoned cells of the short kind of work than
/// this counts as no land zoned.
pub const JOBLESS_OK: f32 = 0.03;
pub const JOBLESS_LAND_CELLS: u32 = 24;
/// C / I demand falls by this per unit of unfilled-job rate above
/// [`JOB_VACANCY_OK`].
pub const JOB_VACANCY_WEIGHT: f32 = 2.0;
pub const JOB_VACANCY_OK: f32 = 0.12;
/// Softens ratios in a tiny city (added to denominators).
pub const DEMAND_SMALL_CITY: f32 = 40.0;
/// Demand change per unit of tax rate above [`DEFAULT_TAX_RATE`](super::DEFAULT_TAX_RATE). At 30 %
/// tax all demand drops by ~0.8.
pub const TAX_DEMAND_SLOPE: f32 = 4.0;
/// Below the default rate demand rises only gently, by this per unit of
/// tax rate, and by at most [`LOW_TAX_DEMAND_MAX`]: zero tax is no growth
/// button (it is a fast way into debt).
pub const LOW_TAX_DEMAND_SLOPE: f32 = 1.0;
pub const LOW_TAX_DEMAND_MAX: f32 = 0.06;
/// Average car commutes on the road (`TrafficState::avg_commute_s`, the
/// drawn car share) longer than this (vehicle seconds) cut residential
/// demand ...
pub const COMMUTE_OK_S: f32 = 130.0;
/// The city's traffic (`traffic::delay_factor`, commutes over free-flow
/// time): up to `DELAY_OK_FACTOR` nobody minds; beyond it residential
/// demand drops by `DELAY_DEMAND_PER_UNIT` per unit. (Commute happiness
/// goes by each worker's own commute: `COMMUTE_OK_S` .. `HOPELESS_COMMUTE_S`
/// and `COMMUTE_RATIO_*`.)
pub const DELAY_OK_FACTOR: f32 = 2.5;
/// No rule reads this.
pub const DELAY_HOPELESS_FACTOR: f32 = 5.0;
pub const DELAY_DEMAND_PER_UNIT: f32 = 0.5;
/// ... by 1.0 per this many extra seconds.
pub const COMMUTE_DEMAND_SCALE_S: f32 = 180.0;

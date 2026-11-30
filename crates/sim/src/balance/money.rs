//! Money: the start, construction, upkeep, taxes, services, traffic losses, wages and rents.

//
// Targets (checked by the `headless` example and `tests/balance.rs`), over
// a game at 2.5x:
//
// * A sensible layout stays solvent however it is built. A town runs a
//   small deficit only on its first day while it is still empty, then a
//   clear and growing surplus. That holds for a whole two-district grid
//   laid on day one (`scenarios::prebuilt`), for a player who spends most
//   of the start money on a district on day one and then follows demand
//   (`GridPlayer::build_ahead`), and for one who builds block by block
//   (`GridPlayer`).
// * Construction is the big expense, and running costs grow faster than
//   the city (services cost more per resident in a bigger and denser city,
//   avenues and traffic lights cost upkeep), so money stays a constraint
//   for the whole game: the block-by-block player holds $20-40k before
//   5,000 residents, every sensible layout holds tens of thousands at
//   10,000 (enough for the next district or an avenue upgrade, not
//   hundreds of thousands), and the longest wait for money is a few real
//   minutes.
// * Traffic decides who comes out ahead: commuting time lost in jams
//   costs business tax (`TRAFFIC_OUTPUT_PER_S`, shown as
//   `economy::TrafficLoss`), jammed residents are unhappy, move nearer work
//   or leave, and newcomers stay away. A road hierarchy earns back its
//   extra construction and upkeep and its net keeps rising past 18,000
//   residents; the same blocks on streets only lose seven times as much
//   business tax to traffic at 10,000 residents (more than their net)
//   and net half as much a resident; one spine for everything
//   (`single_artery`) stalls near 1,300 residents with its traffic losses
//   as large as its net.
// * A network far bigger than its town needs (the pre-built `overbuilt`
//   mesh, ~9,000 cells) loses money every day.

/// Money at the start of a new game: the first 1,000 road cells (a European
/// town needs about 0.2 cells of road a resident, and a power station soon).
pub const STARTING_MONEY: i64 = 45_000;
/// Cost of one cell of newly built road (per cell-to-cell piece of length).
/// The main money sink: an expanding city spends most of its surplus here.
/// (A town of European densities needs about 0.2 cells of road a resident,
/// half as much again as the denser town before: the road a resident costs
/// stayed where it was.)
pub const ROAD_COST_PER_CELL: i64 = 45;
/// Cost of one cell of avenue (a hierarchy must be affordable to the player
/// who builds it). Upgrading a street to an avenue costs the difference;
/// downgrading is free (no refund).
pub const AVENUE_COST_PER_CELL: i64 = 52;
/// Cost per cell cleared by the bulldozer (road cell or building cell).
pub const BULLDOZE_COST_PER_CELL: i64 = 1;
/// Daily upkeep per road cell (charged at midnight; can push money negative).
/// Low enough that a sensible network built ahead of its town (2-3 road
/// cells per resident while it fills) is carried by the town after a day
/// or two; a mesh many times bigger than its town still sinks it.
/// ($1 per 4 real minutes.)
pub const ROAD_UPKEEP_PER_CELL_PER_DAY: i64 = 4;
/// Daily upkeep per avenue cell (four lanes, more to maintain).
pub const AVENUE_UPKEEP_PER_CELL_PER_DAY: i64 = 6;
/// Daily upkeep of a junction with traffic lights (power, maintenance),
/// part of road upkeep. Busy junctions get lights automatically, so a city
/// whose traffic needs many lights pays for them.
pub const SIGNAL_UPKEEP_PER_DAY: i64 = 80;
/// Daily cost of city services per resident (police, fire, schools...,
/// abstracted), charged at midnight with road upkeep. Keeps the margin per
/// resident moderate (residents and their jobs pay ~$9 a day in taxes at
/// the default rate), so a bigger city is not a money machine (together
/// with the gentle size term below).
pub const SERVICES_COST_PER_RESIDENT_PER_DAY: f32 = 3.6;
/// A bigger city needs more complex services (hospitals, a fire brigade
/// with ladders, transit, courts): each resident costs up to this much more
/// per day, `* pop² / (pop² + SERVICES_CITY_SIZE_POP²)`: little in a town
/// ($0.1 at 3,000 residents), $0.6 at 10,000, $1.1 at 20,000. Total
/// services therefore grow faster than the population, but a well-run
/// bigger city keeps netting more per day as it grows (a steeper term, 2.2
/// with half of it at 9,000, made net income fall beyond 8,000 residents).
pub const SERVICES_CITY_SIZE_PER_RESIDENT: f32 = 1.5;
/// Population at which half of [`SERVICES_CITY_SIZE_PER_RESIDENT`] applies.
pub const SERVICES_CITY_SIZE_POP: f32 = 12_000.0;
/// The cost of density: extra services per resident per day by the level
/// of their home `[1, 2, 3]` (apartment blocks need more fire cover,
/// policing and rubbish collection than houses).
pub const SERVICES_DENSITY_PER_RESIDENT: [f32; 3] = [0.0, 0.4, 1.0];

/// Traffic costs business: every commute's time beyond
/// `TRAFFIC_FREE_FACTOR` times its free-flow estimate (rush-hour traffic in
/// a city that works costs nothing) is output lost at
/// `TRAFFIC_OUTPUT_PER_S` dollars per vehicle second (about $64 an in-game
/// hour, 40 vehicle seconds, of one worker), and the business tax on it (tax rate times that)
/// is not paid, up to `TRAFFIC_LOSS_MAX_SHARE` of the day's business tax
/// (`economy::TrafficLoss`, taken off the commercial and industrial tax
/// lines).
pub const TRAFFIC_FREE_FACTOR: f32 = 2.0;
pub const TRAFFIC_OUTPUT_PER_S: f32 = 1.6;
pub const TRAFFIC_LOSS_MAX_SHARE: f32 = 0.7;

/// Debt: every midnight with money below zero cuts city services by this
/// share (services cost less, but all demand falls), down to
/// [`SERVICE_LEVEL_MIN`]; every midnight in the black restores this much.
pub const SERVICE_CUT_PER_DAY: f32 = 0.25;
pub const SERVICE_RECOVER_PER_DAY: f32 = 0.5;
pub const SERVICE_LEVEL_MIN: f32 = 0.3;
/// Demand lost per unit of missing services (residential; jobs half).
pub const SERVICE_DEMAND_WEIGHT: f32 = 1.6;
/// Demand lost while money is below zero (nobody invests in a broke city).
pub const DEBT_DEMAND_PENALTY: f32 = 0.15;
/// After this many midnights in debt the city is in crisis: each night
/// `(1 - service level) * CRISIS_LEAVE_SHARE_PER_DAY` of households leave.
pub const DEBT_CRISIS_DAYS: u16 = 2;
pub const CRISIS_LEAVE_SHARE_PER_DAY: f32 = 0.25;

/// Tax rate of a new game.
pub const DEFAULT_TAX_RATE: f32 = 0.09;
/// Highest tax rate `SetTaxRate` accepts (lowest is 0.0).
pub const MAX_TAX_RATE: f32 = 0.30;
/// Daily taxable value of one filled commercial job.
pub const COMMERCIAL_TAX_BASE_PER_JOB_PER_DAY: f32 = 68.0;
/// Daily taxable value of one filled industrial job.
pub const INDUSTRIAL_TAX_BASE_PER_JOB_PER_DAY: f32 = 56.0;

//
// Per day, whole dollars. A household's money is real: wages (and
// pensions) come in at midnight, the city's residential tax is taken from
// the wages, rent goes out at midnight, goods are paid for in the shop.
// The wages are set so that the residential tax per resident is about what
// the earlier flat per-resident tax was (~$14 of taxable value per resident
// per 4 real minutes). All amounts are scaled by [`DAY_SCALE`].

/// Daily wage by job tier `[basic, skilled, professional]`.
pub const WAGE_BY_TIER: [u32; 3] = [92, 112, 132];
/// Daily wage of a teen's part-time job.
pub const PART_TIME_WAGE: u32 = 36;
/// Daily pension of a retiree (not taxed).
pub const PENSION_PER_DAY: i64 = 60;
/// Daily rent per resident place by the home's level `[1, 2, 3]`.
pub const RENT_PER_PLACE: [f32; 3] = [12.0, 14.4, 16.8];
/// Rents rise with residential demand: `* (1 + this * demand)`.
pub const RENT_MARKET_WEIGHT: f32 = 0.2;
/// Goods used per day by a person / a child, units.
pub const GOODS_PER_PERSON_PER_DAY: f32 = 1.0;
pub const GOODS_PER_CHILD_PER_DAY: f32 = 0.6;
/// Price of one unit of goods, dollars.
pub const GOODS_PRICE: f32 = 8.0;
/// A night out costs each adult this much.
pub const LEISURE_COST: i64 = 12;
/// Savings of an arriving household: this many days of rent and goods,
/// plus up to one more (random). Without income they last about two days.
pub const ARRIVAL_SAVINGS_DAYS: f32 = 1.0;
/// Goods an arriving household brings along, days.
pub const ARRIVAL_GOODS_DAYS: f32 = 2.0;
/// Money below this many days of costs: spending is cut (essentials only,
/// no nights out).
pub const AUSTERITY_BELOW_DAYS: f32 = 2.0;
/// A broke household moves to a home whose rent is below this share of
/// its current one; finding none, it leaves.
pub const CHEAPER_HOME_FACTOR: f32 = 0.85;
/// A household broke at this many midnights in a row (money below zero,
/// or below a day's costs with no income) leaves; on the first it looks for
/// a cheaper home.
pub const BROKE_LEAVE_DAYS: u8 = 2;
/// Newcomers leave one place free in homes of at least this many places,
/// for births and moves within the city.
pub const RESERVE_FROM_CAPACITY: u32 = 8;
/// Homes compared when looking for a home.
pub const HOME_SEARCH_SAMPLES: usize = 12;
/// A grown-up child moving out takes this share of the household's money.
pub const MOVE_OUT_MONEY_SHARE: f32 = 0.25;

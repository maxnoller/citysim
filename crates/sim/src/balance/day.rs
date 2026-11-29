//! A citizen's day: shifts, sleep, shopping, leisure, lunch, walks and their trips.

/// Citizens think in this many rotating buckets: each tick one bucket
/// checks whether its citizens' activities are over (a decision comes at
/// most this many ticks late).
pub const THINK_BUCKETS: u64 = 10;
/// Waking and bedtime (hours), +- [`SLEEP_SPREAD_H`] personal.
pub const WAKE_H: f32 = 6.5;
pub const BED_H: f32 = 22.5;
pub const SLEEP_SPREAD_H: f32 = 1.0;
/// Someone staying in at home looks again after this long.
pub const HOME_RECHECK_H: f32 = 1.0;
/// Shops are visited between these hours ...
pub const SHOP_OPEN_H: f32 = 8.0;
pub const SHOP_CLOSE_H: f32 = 19.5;
/// Nobody sets off shopping who would arrive later than this before
/// closing, hours; a shopper whose car arrives after closing finds the shop
/// shut and goes home; a visit ends at closing time.
pub const SHOP_LAST_ENTRY_BEFORE_CLOSE_H: f32 = 0.25;
/// ... when the household has less than this many days of goods; the
/// shopper buys up to [`BUY_UP_TO_DAYS`] (essentials only in austerity).
pub const SHOP_BELOW_DAYS: f32 = 1.0;
/// (Each adult has a usual shopping time between [`SHOP_OPEN_H`] and an
/// hour before [`SHOP_CLOSE_H`].)
pub const BUY_UP_TO_DAYS: f32 = 3.0;
pub const AUSTERITY_BUY_DAYS: f32 = 1.2;
/// Shopping needs this much free time before the next shift, hours, and
/// takes this long in the shop.
pub const SHOP_FREE_H: f32 = 2.0;
pub const SHOP_DURATION_H: f32 = 0.75;
/// Every destination search (`day::destination`) compares this many
/// acceptable places, drawing at most `DESTINATION_DRAWS_PER_SAMPLE` times as
/// many at random (full homes, shut shops and places cut off from the
/// highway are drawn and passed over).
pub const DESTINATION_DRAWS_PER_SAMPLE: usize = 3;
/// A trip within one building (down from the flat to the shop or the
/// office below) is walked, off the map, in this many seconds.
pub const DOWNSTAIRS_S: f32 = 40.0;
/// Shops compared when choosing one; a shop without all that is wanted
/// counts as this much farther, metres.
pub const SHOP_SAMPLES: usize = 6;
pub const SHOP_SHORT_STOCK_M: f32 = 600.0;
/// A shop on a square or a pedestrian street counts as this much nearer
/// (`day::on_a_plaza`), metres; a venue there restores the need this many
/// times as well when choosing one.
pub const PLAZA_SHOP_M: f32 = 120.0;
pub const PLAZA_VENUE_FACTOR: f32 = 1.5;
/// Leisure need grows by this per hour awake (1.5x at work) and falls by
/// [`LEISURE_HOME_RESTORE_PER_HOUR`] less at home; a night out restores
/// [`LEISURE_RESTORE_PER_HOUR`] by venue level `[1, 2, 3]`.
pub const LEISURE_NEED_PER_HOUR: f32 = 0.009;
pub const LEISURE_NEED_WORK_FACTOR: f32 = 1.5;
pub const LEISURE_HOME_RESTORE_PER_HOUR: f32 = 0.0055;
pub const LEISURE_RESTORE_PER_HOUR: [f32; 3] = [0.2, 0.3, 0.4];
/// Citizens go out when their need is above this, between these hours,
/// with at least [`LEISURE_FREE_H`] before their next shift.
pub const LEISURE_GO_NEED: f32 = 0.55;
/// Each citizen has a usual time to go out between [`LEISURE_OPEN_H`] and
/// two hours before [`LEISURE_CLOSE_H`]; above this need they go earlier.
pub const LEISURE_URGENT_NEED: f32 = 0.85;
pub const LEISURE_OPEN_H: f32 = 10.0;
pub const LEISURE_CLOSE_H: f32 = 19.0;
/// Venues close at this hour: nights out end then at the latest, and
/// nobody sets off who would not have at least [`LEISURE_DURATION_H`] there
/// before it.
pub const LEISURE_LAST_H: f32 = 21.0;
pub const LEISURE_FREE_H: f32 = 4.0;
/// Nights out are planned to be home by this hour in today's traffic
/// (`traffic::delay_factor` on the drive both ways): nobody sets off who
/// would not make it with a full visit, and a visit ends in time for it
/// (it lasts at least a quarter of an hour).
pub const LEISURE_HOME_BY_H: f32 = 22.0;
/// A night out lasts this long plus up to the spread (personal), hours.
pub const LEISURE_DURATION_H: f32 = 1.25;
pub const LEISURE_DURATION_SPREAD_H: f32 = 1.0;
/// Venues compared when choosing one; a venue's score is its restoration
/// rate over `1 + distance / this`.
pub const LEISURE_SAMPLES: usize = 6;
pub const LEISURE_DIST_SCALE_M: f32 = 400.0;
/// The same for a midday visit (lunch nearby).
pub const MIDDAY_DIST_SCALE_M: f32 = 150.0;
/// The middle of the day: someone at home with the day free (no shift
/// before [`MIDDAY_FREE_H`] hours from now: a day off, or no job) goes out
/// for lunch on a share of days ([`MIDDAY_OUT_SHARE`]), setting off at a
/// personal time in `MIDDAY_OUT_H` (an hour's window: one look at home falls
/// in it, `HOME_RECHECK_H`), to a venue chosen like a night out; the visit
/// lasts [`MIDDAY_VISIT_H`] plus up to [`MIDDAY_VISIT_SPREAD_H`]. Children
/// at home come along.
pub const MIDDAY_OUT_H: [f32; 2] = [10.0, 13.0];
pub const MIDDAY_FREE_H: f32 = 4.0;
pub const MIDDAY_OUT_SHARE: f32 = 0.25;
pub const MIDDAY_VISIT_H: f32 = 0.75;
pub const MIDDAY_VISIT_SPREAD_H: f32 = 0.5;
/// Lunch breaks: on a share of days ([`LUNCH_BREAK_SHARE`], per worker and
/// day) a worker whose shift runs over the middle of the day leaves work at
/// a personal time in `LUNCH_BREAK_H` for the nearest of a few venues
/// (`LUNCH_SAMPLES`; not their own workplace) at most [`LUNCH_MAX_TRIP_H`]
/// away, stays [`LUNCH_BREAK_VISIT_H`] and goes back to work (only with
/// the car they came in, or on foot; the shift's end is unchanged). Not
/// when less than [`LUNCH_MIN_LEFT_H`] of the shift would be left.
pub const LUNCH_BREAK_SHARE: f32 = 0.3;
/// Lunch out gives way to slow roads: with commutes taking up to the first
/// value times their free-flow time (`traffic::delay_factor`) everyone who
/// would go out for lunch (or take a lunch break out) does; from the second
/// nobody does; linear between. A town whose roads are already slow is not
/// loaded further at midday (in a small town every trip is a real car).
pub const LUNCH_DELAY: [f32; 2] = [2.0, 3.0];
pub const LUNCH_BREAK_H: [f32; 2] = [11.0, 12.5];
pub const LUNCH_BREAK_VISIT_H: f32 = 0.5;
pub const LUNCH_MAX_TRIP_H: f32 = 0.75;
pub const LUNCH_MIN_LEFT_H: f32 = 2.0;
pub const LUNCH_SAMPLES: usize = 6;
/// A visit to a venue that starts before this hour is a midday visit (its
/// length above; later ones are nights out).
pub const MIDDAY_VISIT_BEFORE_H: f32 = 15.5;
/// Off-screen trips: straight-line distance times this, at this speed
/// (m/s), plus a fixed time (s).
pub const OFFSCREEN_ROUTE_FACTOR: f32 = 1.3;
pub const OFFSCREEN_SPEED: f32 = 10.0;
pub const OFFSCREEN_BASE_S: f32 = 6.0;
/// Off-screen trips take their estimated drive time (vehicle seconds) times
/// this in ticks of vehicle time: exactly as long as the drive on the road
/// would (compressed into calendar time, a trip on screen and one off
/// screen would take wildly different times).
pub const OFFSCREEN_CALENDAR_FACTOR: f32 = 1.0;
/// Who walks: a route along the pavements of up to `WALK_NEAR_M` is walked
/// by `WALK_SHARE_NEAR` of the people making it, the share falling by `1/e`
/// every `WALK_DECAY_M` beyond, nobody beyond `WALK_MAX_M`
/// (`walk::walk_share`); commutes by `WALK_COMMUTE_FACTOR` of that (people
/// with a car mostly drive to work). Older people walk `WALK_SENIOR_RANGE`
/// of these distances.
pub const WALK_MAX_M: f32 = 650.0;
pub const WALK_NEAR_M: f32 = 120.0;
pub const WALK_SHARE_NEAR: f32 = 0.95;
pub const WALK_DECAY_M: f32 = 200.0;
pub const WALK_COMMUTE_FACTOR: f32 = 1.0;
/// Nobody walks a way that takes longer than this many in-game hours at
/// their pace (people walk in real time like the cars drive: 4 h is about
/// 160 s, some 280 m), to work `WALK_COMMUTE_MAX_H`.
pub const WALK_MAX_H: f32 = 4.0;
pub const WALK_COMMUTE_MAX_H: f32 = 3.0;
pub const WALK_SENIOR_RANGE: f32 = 0.7;
/// A worker's lunch on foot: venues within this straight-line distance,
/// at most `LUNCH_WALK_MAX_TRIP_H` in-game hours away on foot.
pub const WALK_LUNCH_MAX_M: f32 = 260.0;
pub const LUNCH_WALK_MAX_TRIP_H: f32 = 1.5;
/// A walk to a venue for leisure takes at most this many in-game hours.
pub const WALK_TRIP_MAX_H: f32 = WALK_MAX_H;
/// Walking pace of an adult, m/s (vehicles move in real time, so do
/// people; a few blocks take a couple of in-game hours, like a drive across
/// town), varied by `WALK_SPEED_SPREAD` per person, and by stage of life
/// (`WALK_STAGE_FACTOR`: children, teens, adults, seniors). A party walks
/// at its slowest member's pace.
pub const WALK_SPEED: f32 = 1.75;
pub const WALK_SPEED_SPREAD: f32 = 0.1;
pub const WALK_STAGE_FACTOR: [f32; 4] = [0.82, 1.04, 1.0, 0.78];
/// Pavement widths beside the carriageway (streets, avenues), metres;
/// people walk along their middle. Highways have none.
pub const STREET_PAVEMENT_M: f32 = 1.25;
pub const AVENUE_PAVEMENT_M: f32 = 1.5;
/// Where people walk across the pavement: a personal offset between these,
/// metres to the right of its middle line (`walk::base_offset`).
pub const WALK_OFFSET_M: [f32; 2] = [-0.35, 0.42];
/// People waiting at a kerb stand side by side across the crossing's width,
/// `KERB_SLOT_ACROSS` abreast `KERB_SLOT_GAP_M` apart, further arrivals a
/// row `KERB_ROW_M` further back (those waiting longest at the front), at
/// most `KERB_ROWS` deep (the pavement), then further along the kerb.
pub const KERB_SLOT_ACROSS: usize = 3;
/// On a zebra people keep this far inside its edges (those who waited
/// further along the kerb walk in at an angle).
pub const ZEBRA_EDGE_M: f32 = 0.4;
pub const KERB_ROWS: usize = 3;
pub const KERB_SLOT_GAP_M: f32 = 0.55;
pub const KERB_ROW_M: f32 = 0.5;
/// Zebra crossings at junctions: from `ZEBRA_INSET_M` to `ZEBRA_INSET_M +
/// ZEBRA_WIDTH_M` inside the stop line (in the junction margin), only on
/// arms whose stop line stands at least `ZEBRA_WIDTH_M + 1` from the node.
pub const ZEBRA_INSET_M: f32 = 0.4;
pub const ZEBRA_WIDTH_M: f32 = 1.75;
/// Mid-block crossings on stretches of road between stop lines at least
/// this long, one per `MIDBLOCK_SPACING_M` (evenly spaced).
pub const MIDBLOCK_MIN_M: f32 = 150.0;
pub const MIDBLOCK_SPACING_M: f32 = 130.0;
/// Route choice: a crossing costs this many metres of pavement (people
/// do not cross back and forth for nothing).
pub const WALK_CROSSING_COST_M: f32 = 8.0;
/// A building without a known model steps people out at the middle of its
/// lot's front edge, this far inside the lot (see `walk::doors`).
pub const DOOR_INSET_M: f32 = 1.5;
/// People walked in full on the map per 1,000 residents (and at least
/// `MIN_WALKERS`, at most `MAX_WALKERS`); beyond it walks are timed off
/// screen as before.
pub const WALKERS_PER_1000: usize = 300;
pub const MIN_WALKERS: usize = 200;
pub const MAX_WALKERS: usize = 8_000;
/// Crossings without signals: people step onto the zebra in a group (later
/// arrivals join within `PED_GROUP_S` of the first); once a car has stood
/// waiting for the crossing `CAR_PATIENCE_S`, people let the cars go for
/// `CAR_TURN_S` before they step on again.
pub const PED_GROUP_S: f32 = 2.0;
/// Without signals people let a moving car that would reach the zebra
/// before they are across pass first, for up to `PED_PATIENCE_S` (then
/// they step out and it stops, if it can).
pub const PED_PATIENCE_S: f32 = 40.0;
/// Crossing a main road without signals (the major road of a give-way
/// junction, a mid-block zebra): people wait for a gap long enough to
/// cross before the next car arrives, for up to this many seconds.
pub const PED_MAIN_PATIENCE_S: f32 = 40.0;
/// At signals people step onto the zebra only in the first this many
/// seconds of the green that lets them cross (the walk light; then it
/// flashes and the turning cars have the rest of the green).
pub const WALK_INTERVAL_S: f32 = 6.0;
pub const CAR_PATIENCE_S: f32 = 3.0;
pub const CAR_TURN_S: f32 = 6.0;
/// A car that cannot stop short of a zebra: its braking distance plus this
/// margin (people never step in front of it).
pub const PED_SAFETY_M: f32 = 1.5;
/// A trip made off screen takes at most this many in-game hours in a city
/// whose traffic is fine, longer in proportion as it gets worse
/// (`* max(1, delay_factor / DELAY_OK_FACTOR)`): nobody's trip takes most
/// of a day unless the roads are gridlocked.
pub const OFFSCREEN_MAX_TRIP_H: f32 = 2.5;
/// Without a free car a trip takes this many times as long (stands in for
/// lifts, buses and long walks: transit is not modelled, short trips are
/// walked).
pub const CARLESS_TIME_FACTOR: f32 = 1.8;
/// Car-sharing: a member taking the household's last car gives a lift to a
/// member leaving for work within this many hours to a workplace within
/// this distance of theirs.
pub const CARSHARE_WINDOW_H: f32 = 1.5;
pub const CARSHARE_RADIUS_M: f32 = 800.0;

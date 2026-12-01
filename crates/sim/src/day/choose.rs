//! The three choices behind every trip, each made in one place:
//!
//! * **Where to go** ([`destination`]): one sampler for homes, shops,
//!   venues and the workshops goods come from. It draws buildings at random
//!   from the pool of the use asked for, keeps those that exist, are
//!   reached from the highway and are not excluded, and takes the one the
//!   caller's cost likes best among the first few acceptable ones.
//! * **How to travel** ([`mode`]): on foot when the way is short enough
//!   for this person, else by car when they have one with them or a free
//!   one at home, else off the map without a car (slower). Public
//!   transport and parking plug in here: a mode between walking and the
//!   car, and the car's door-to-door time.
//! * **When a trip off the map arrives** ([`offmap_s`], [`offmap_arrival`]):
//!   the free-flow time of the mode, in today's traffic for anything on
//!   the roads, capped; for a trip that left the map part-way, the rest of
//!   the way from where it is, or else the whole way less the time already
//!   under way.

use super::*;
use crate::Building;

// ---------------------------------------------------------- where to go ----

/// The buildings a destination is drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pool {
    /// Buildings with homes.
    Homes,
    /// Buildings with a shop floor (shops, cafés: also the venues).
    Shops,
    /// Buildings that make goods.
    Workshops,
}

fn pool(world: &World, p: Pool) -> &[BuildingId] {
    match p {
        Pool::Homes => &world.cache.homes,
        Pool::Shops => &world.cache.shops,
        Pool::Workshops => &world.cache.factories,
    }
}

/// One rule for every search for a place. Buildings are drawn at random
/// from `from`'s pool until `samples` acceptable ones were seen (at most
/// `balance::DESTINATION_DRAWS_PER_SAMPLE` draws each): acceptable means it
/// exists, is not `exclude`, is reached from the highway and `cost` gives it
/// a cost. The lowest cost wins (the first drawn on a tie); a cost at or
/// below `enough` ends the search at once.
pub(crate) fn destination(
    world: &mut World,
    from: Pool,
    samples: usize,
    exclude: Option<BuildingId>,
    enough: f32,
    mut cost: impl FnMut(&World, BuildingId, &Building) -> Option<f32>,
) -> Option<BuildingId> {
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    world.cache.ensure_places(&world.buildings, world.versions.buildings);
    let n = pool(world, from).len();
    if n == 0 || samples == 0 {
        return None;
    }
    let mut best: Option<(f32, BuildingId)> = None;
    let mut seen = 0;
    for _ in 0..samples * balance::DESTINATION_DRAWS_PER_SAMPLE {
        let i = world.rng.below(n as u32) as usize;
        let b = pool(world, from)[i];
        if Some(b) == exclude {
            continue;
        }
        let Some(bb) = world.buildings.get(b) else { continue };
        if !crate::households::connected(world, bb.footprint) {
            continue;
        }
        // A shop without power is shut.
        if matches!(from, Pool::Shops) && !crate::services::open_for_customers(world, b) {
            continue;
        }
        let Some(c) = cost(world, b, bb) else { continue };
        if best.is_none_or(|x| c < x.0) {
            best = Some((c, b));
        }
        seen += 1;
        if c <= enough || seen >= samples {
            break;
        }
    }
    best.map(|b| b.1)
}

/// Does building `b` face a square or stand on a pedestrian street (shops
/// and cafés there draw more customers)? Looks across the road in front
/// and to both sides of the lot for square land, and at the road the
/// building is reached by.
pub(crate) fn on_a_plaza(world: &World, b: &Building) -> bool {
    let f = b.front_dir();
    let r = [-f[1], f[0]];
    let (w, d) = b.size();
    let half_w = w as f32 * crate::CELL_SIZE * 0.5;
    let half_d = d as f32 * crate::CELL_SIZE * 0.5;
    let c = b.center();
    let at = |a: f32, s: f32| [c[0] + f[0] * a + r[0] * s, c[1] + f[1] * a + r[1] * s];
    let probes = [
        at(half_d + crate::CELL_SIZE * 1.5, 0.0),
        at(half_d - crate::CELL_SIZE * 0.5, half_w + crate::CELL_SIZE * 0.5),
        at(half_d - crate::CELL_SIZE * 0.5, -half_w - crate::CELL_SIZE * 0.5),
    ];
    let square = probes.iter().any(|&p| {
        world
            .zoning
            .cell_at(p)
            .and_then(|c| world.zoning.cell(c))
            .is_some_and(|x| x.zone == Some(crate::Zone::Square))
    });
    square
        || world
            .cache
            .access_near(&world.roads, at(half_d, 0.0))
            .and_then(|a| world.roads.segments.get(a.segment))
            .is_some_and(|s| s.kind.pedestrian())
}

/// [`on_a_plaza`] for every shop floor, kept while the zones and the roads
/// stay as they are and the building does (`Derived::plazas`: shoppers and
/// people going out weigh a few shops each, tick after tick).
fn ensure_plazas(world: &mut World) {
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    world.cache.ensure_places(&world.buildings, world.versions.buildings);
    let key = (world.zoning.zones_version, world.versions.roads);
    let bv = world.versions.buildings;
    let mut c = std::mem::take(&mut world.cache.plazas);
    if c.key == Some((key, bv)) {
        world.cache.plazas = c;
        return;
    }
    if c.key.is_none_or(|k| k.0 != key) {
        c.table = Default::default();
    }
    c.table.retain_keys(|b| world.buildings.contains_key(b));
    for &id in &world.cache.shops {
        let Some(b) = world.buildings.get(id) else { continue };
        let sig = plaza_sig(b);
        if c.table.get(id).is_none_or(|e| e.0 != sig) {
            c.table.insert(id, (sig, on_a_plaza(world, b)));
        }
    }
    c.key = Some((key, bv));
    world.cache.plazas = c;
}

/// What [`on_a_plaza`] reads of the building itself.
fn plaza_sig(b: &Building) -> [u32; 5] {
    let c = b.center();
    let (w, d) = b.size();
    [
        c[0].to_bits(),
        c[1].to_bits(),
        b.rotation().to_bits(),
        w as u32,
        d as u32,
    ]
}

/// [`on_a_plaza`], from `Derived::plazas` when it is there ([`ensure_plazas`]).
fn plaza_of(world: &World, id: BuildingId, b: &Building) -> bool {
    match world.cache.plazas.table.get(id) {
        Some(e) if e.0 == plaza_sig(b) => e.1,
        _ => on_a_plaza(world, b),
    }
}

/// Nearest of a few open shops with goods, preferring one that has all
/// that is wanted (and one on a square or a pedestrian street).
pub(crate) fn pick_shop(world: &mut World, from: [f32; 2], want: f32) -> Option<BuildingId> {
    ensure_plazas(world);
    destination(world, Pool::Shops, balance::SHOP_SAMPLES, None, f32::MIN, |w, b, bb| {
        let p = w.people.places.get(b)?;
        if p.staff_present == 0 || p.stock < 1.0 {
            return None;
        }
        let short = if p.stock < want {
            balance::SHOP_SHORT_STOCK_M
        } else {
            0.0
        };
        let plaza = if plaza_of(w, b, bb) { balance::PLAZA_SHOP_M } else { 0.0 };
        Some(geom::dist(from, rect_center(bb.footprint)) + short - plaza)
    })
}

/// How well a venue restores the leisure need, per hour.
pub(crate) fn restore_rate(level: u8) -> f32 {
    balance::LEISURE_RESTORE_PER_HOUR[(level.clamp(1, 3) - 1) as usize]
}

/// Best of a few open venues by restoration over travel (a midday visit
/// stays nearer, `MIDDAY_DIST_SCALE_M`).
pub(crate) fn pick_venue(world: &mut World, from: [f32; 2]) -> Option<BuildingId> {
    let scale = if midday_visit(world.time.hour()) {
        balance::MIDDAY_DIST_SCALE_M
    } else {
        balance::LEISURE_DIST_SCALE_M
    };
    ensure_plazas(world);
    destination(
        world,
        Pool::Shops,
        balance::LEISURE_SAMPLES,
        None,
        f32::MIN,
        |w, b, bb| {
            if w.people.places.get(b)?.staff_present == 0 {
                return None;
            }
            let d = geom::dist(from, rect_center(bb.footprint));
            let plaza = if plaza_of(w, b, bb) {
                balance::PLAZA_VENUE_FACTOR
            } else {
                1.0
            };
            Some(-restore_rate(bb.level) * plaza / (1.0 + d / scale))
        },
    )
}

/// Lunch out of work: the nearest of a few open venues other than the
/// workplace (on foot, only those within `WALK_LUNCH_MAX_M`).
pub(crate) fn pick_lunch(world: &mut World, work: BuildingId, on_foot: bool) -> Option<BuildingId> {
    let from = pos_of(world, Some(work));
    destination(
        world,
        Pool::Shops,
        balance::LUNCH_SAMPLES,
        Some(work),
        f32::MIN,
        |w, b, bb| {
            if w.people.places.get(b)?.staff_present == 0 {
                return None;
            }
            let d = geom::dist(from, rect_center(bb.footprint));
            (!on_foot || d <= balance::WALK_LUNCH_MAX_M).then_some(d)
        },
    )
}

/// A workshop with workers near `to` that a delivery comes from.
pub(crate) fn pick_supplier(world: &mut World, to: [f32; 2]) -> Option<BuildingId> {
    destination(
        world,
        Pool::Workshops,
        balance::DELIVERY_SAMPLES,
        None,
        f32::MIN,
        |_, _, bb| (bb.uses.occupied(crate::Use::Industry) > 0).then(|| geom::dist(rect_center(bb.footprint), to)),
    )
}

/// A home with room for `n` more, by `cost` (lower is better; `None`
/// refuses it), excluding `exclude`. A house (`Building::one_household`)
/// is free only when nobody lives in it.
pub(crate) fn pick_home(
    world: &mut World,
    n: u32,
    exclude: Option<BuildingId>,
    enough: f32,
    mut cost: impl FnMut(&World, BuildingId, &Building) -> Option<f32>,
) -> Option<BuildingId> {
    destination(
        world,
        Pool::Homes,
        balance::HOME_SEARCH_SAMPLES,
        exclude,
        enough,
        |w, b, bb| {
            // A house is one household's: only an empty one is free.
            if !bb.room_for(n) || (bb.one_household() && bb.residents() > 0) {
                return None;
            }
            cost(w, b, bb)
        },
    )
}

// ------------------------------------------------------- how to travel ----

/// A trip to be made: who, from where, to where, why, and who comes along.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ask<'a> {
    pub id: CitizenId,
    pub from: Option<BuildingId>,
    pub to: BuildingId,
    pub purpose: TripPurpose,
    pub passengers: &'a [CitizenId],
}

/// How a trip is made, and how long it takes door to door at free flow
/// (vehicle seconds; on foot at the party's pace).
#[derive(Debug, Clone)]
pub(crate) struct Choice {
    pub mode: TravelMode,
    /// The way along the pavements, when walked.
    pub walk: Option<crate::walk::Route>,
    pub free_s: f32,
    /// The ride, by public transport.
    pub ride: Option<Box<crate::transit::Offer>>,
}

/// One rule for how a citizen travels.
pub(crate) fn mode(world: &mut World, a: &Ask<'_>) -> Choice {
    let c = &world.citizens[a.id];
    let hid = c.household;
    let at_home = a.from == Some(world.households[hid].home);
    let car_with_them = c.has_car && c.drives();
    // Downstairs: the shop under the flat, the office below it.
    if a.from == Some(a.to) {
        return Choice {
            mode: TravelMode::Walking,
            walk: None,
            free_s: balance::DOWNSTAIRS_S,
            ride: None,
        };
    }
    // On foot when the way is short enough; a worker's lunch may be walked
    // though the car is at work.
    let lunch_break = a.purpose == TripPurpose::Leisure && on_shift(world, a.id).is_some();
    // Parking's part: nobody walks to their car to drive somewhere about as
    // far away as the car itself.
    let may_drive = car_with_them || (c.drives() && at_home && world.households[hid].free_cars(world) > 0);
    let car_as_far = may_drive
        && a.from.zip(world.buildings.get(a.to)).is_some_and(|(f, b)| {
            let door = crate::walk::door(b);
            world.buildings.get(f).is_some_and(|fb| {
                crate::parking::car_walk(world, a.id, a.from)
                    .is_some_and(|c| c + balance::CAR_AS_FAR_M >= geom::dist(crate::walk::door(fb), door))
            })
        });
    if (!car_with_them || lunch_break || car_as_far)
        && let Some(r) = walk_choice(world, a.id, a.from, a.to, a.purpose, car_as_far)
    {
        let mut pace = crate::walk::pace(world, a.id);
        for &p in a.passengers {
            pace = pace.min(crate::walk::pace(world, p));
        }
        return Choice {
            mode: TravelMode::Walking,
            free_s: r.len / pace,
            walk: Some(r),
            ride: None,
        };
    }
    let (fp, tp) = (pos_of(world, a.from), pos_of(world, Some(a.to)));
    // A ride, between walking and the car: alone (children travel with an
    // adult by car or on foot), from a building.
    if !world.transit.lines.is_empty()
        && a.passengers.is_empty()
        && a.from.is_some()
        && world.citizens[a.id].stage != LifeStage::Child
    {
        let pace = crate::walk::pace(world, a.id);
        let o = crate::transit::offer(world, fp, tp, pace);
        if o.is_some() {
            world.transit.today.offered += 1;
        }
        if let Some(o) = o
            && crate::transit::takes(world, a.id, a.purpose, may_drive, &o, fp, tp, a.to)
        {
            return Choice {
                mode: TravelMode::Transit,
                walk: None,
                free_s: o.time_s,
                ride: Some(Box::new(o)),
            };
        }
    }
    let mode = if may_drive {
        TravelMode::Driving
    } else {
        TravelMode::NoCar
    };
    Choice {
        mode,
        walk: None,
        free_s: free_s(mode, fp, tp, crate::walk::pace(world, a.id)),
        ride: None,
    }
}

/// Free-flow door-to-door time of `mode` between two points, vehicle
/// seconds (on foot at `pace`, by the straight-line estimate).
pub(crate) fn free_s(mode: TravelMode, from: [f32; 2], to: [f32; 2], pace: f32) -> f32 {
    match mode {
        TravelMode::Walking => geom::dist(from, to) * balance::OFFSCREEN_ROUTE_FACTOR / pace,
        TravelMode::NoCar | TravelMode::Transit => estimate_s(from, to) * balance::CARLESS_TIME_FACTOR,
        TravelMode::Driving | TravelMode::Passenger => estimate_s(from, to),
    }
}

/// Walk this trip? A route along the pavements no longer than this
/// citizen walks, and the person's draw for it below the share that walks
/// that far (a habit for commutes, a daily choice otherwise).
pub(super) fn walk_choice(
    world: &mut World,
    id: CitizenId,
    from: Option<BuildingId>,
    to: BuildingId,
    purpose: TripPurpose,
    // Walked whatever today's draw (the car stands about as far away).
    sure: bool,
) -> Option<crate::walk::Route> {
    let from = from?;
    let (a, b) = (world.buildings.get(from)?, world.buildings.get(to)?);
    let who = crate::idmap::key_index(world.citizens[id].household) as u64;
    let d = geom::dist(crate::walk::door_for(a, who), crate::walk::door_for(b, who));
    let rule = walk_rule(world, id, purpose)?;
    if d > rule.max_m || !(sure || rule.accepts(0.0)) {
        return None;
    }
    let route = crate::walk::route_between(world, from, to, who, rule.max_m)?;
    (sure || rule.accepts(route.len)).then_some(route)
}

/// Would this citizen walk a way of about `len` metres for `purpose`? The
/// same rule as [`walk_choice`] on an estimated length (for planning
/// ahead, without a route).
pub(crate) fn would_walk(world: &World, id: CitizenId, purpose: TripPurpose, len: f32) -> bool {
    walk_rule(world, id, purpose).is_some_and(|r| len <= r.max_m && r.accepts(len))
}

/// How far a citizen walks for a purpose today, and their draw for it.
struct WalkRule {
    draw: f32,
    factor: f32,
    senior: bool,
    max_m: f32,
}

impl WalkRule {
    fn accepts(&self, len: f32) -> bool {
        self.draw < self.factor * crate::walk::walk_share(len, self.senior)
    }
}

fn walk_rule(world: &World, id: CitizenId, purpose: TripPurpose) -> Option<WalkRule> {
    let c = &world.citizens[id];
    let commute = matches!(purpose, TripPurpose::ToWork | TripPurpose::ToHome);
    // Pupils walk to school and home alone (`services::education`), as far
    // as any walk.
    let pupil = commute && world.services.schools.pupils.contains_key(&id);
    if c.stage == LifeStage::Child && !pupil {
        return None;
    }
    let senior = c.stage == LifeStage::Senior;
    let draw = if commute {
        habit(c.seed, 0x3A1F)
    } else {
        daily(c.seed, world.time.day, 0x3A20 + purpose.index() as u64)
    };
    // Not further than they walk in `WALK_MAX_H` (lunch is not worth a long
    // walk).
    let hours = if pupil {
        balance::WALK_MAX_H
    } else if commute {
        balance::WALK_COMMUTE_MAX_H
    } else if purpose == TripPurpose::Leisure && midday_visit(world.time.hour()) {
        balance::LUNCH_WALK_MAX_TRIP_H
    } else {
        balance::WALK_MAX_H
    };
    let range = balance::WALK_MAX_M * if senior { balance::WALK_SENIOR_RANGE } else { 1.0 };
    let pace_m = hours * HOUR as f32 / TICKS_PER_SECOND as f32 * crate::walk::pace(world, id);
    Some(WalkRule {
        draw,
        factor: if commute { balance::WALK_COMMUTE_FACTOR } else { 1.0 },
        senior,
        max_m: range.min(pace_m),
    })
}

// ---------------------------------------------- when an off-map trip arrives ----

/// One rule for how long a trip off the map takes, vehicle seconds, from
/// its free-flow time `free_s` by `mode`: on foot as walked; anything on the
/// roads (by car, or without one) in today's traffic
/// (`traffic::delay_factor`), at most `OFFSCREEN_MAX_TRIP_H`, longer in
/// proportion when traffic is bad.
pub(crate) fn offmap_s(world: &World, mode: TravelMode, free_s: f32) -> f32 {
    if mode == TravelMode::Walking {
        return free_s;
    }
    let tps = TICKS_PER_SECOND as f32;
    let delay = traffic::delay_factor(world);
    let cap_s = balance::OFFSCREEN_MAX_TRIP_H * balance::TICKS_PER_HOUR as f32 / tps
        * (delay / balance::DELAY_OK_FACTOR).max(1.0);
    (free_s * delay).min(cap_s)
}

/// When a trip of citizen `id` by `mode` towards `to`, under way since
/// `departed`, arrives off the map: the rest of the way from `at` when it is
/// known (where the car was taken off, where the walker stands), else the
/// whole way from `from` less the time already under way. Never before the
/// next tick.
pub(crate) fn offmap_arrival(
    world: &World,
    id: CitizenId,
    mode: TravelMode,
    at: Option<[f32; 2]>,
    from: [f32; 2],
    to: [f32; 2],
    departed: u64,
) -> u64 {
    let now = world.time.tick;
    let pace = crate::walk::pace(world, id);
    let left = match at {
        Some(p) => secs_to_ticks(offmap_s(world, mode, free_s(mode, p, to, pace))),
        None => {
            let whole = secs_to_ticks(offmap_s(world, mode, free_s(mode, from, to, pace)));
            whole.saturating_sub(now.saturating_sub(departed))
        }
    };
    now + left.max(1)
}

//! Refuse: what buildings put out, the rounds that collect it, the tips that
//! take it, and what uncollected refuse does.
//!
//! **Piles, never swept.** A building puts out refuse by its uses and level
//! (`rate`, tonnes a day). Nothing counts it tick by tick: its pile is its
//! rate times the time since its street was last emptied (`seg_last`, by road
//! segment), since it was built or since the service began (`epoch`), at most
//! `WASTE_PILE_CAP_DAYS` of it.
//!
//! **Rounds.** Every `WASTE_CHECK_TICKS` a depot with a free lorry looks at the
//! streets its lorries reach in `WASTE_ROUND_S` (its reach is worked out as the
//! stations' are, `cover`) and, if enough waits, sends a lorry (a real vehicle,
//! `VehicleClass::RefuseLorry`, on `TripPurpose::Service` legs) to up to
//! `WASTE_STOPS` of the fullest, nearest next. At each it empties the bins of
//! the street; full, or done, it drives to the nearest tip that takes refuse
//! (an incinerator with room in its day, else a landfill not yet full; with no
//! tip, out to the highway where a neighbour takes it at
//! `WASTE_EXPORT_PRICE` a tonne), unloads and drives home. A recycling yard
//! takes `RECYCLE_SHARE` of what reaches a tip off the burial, up to what it
//! takes in a day.
//!
//! **What uncollected refuse does** (`effects`): every hour, refuse overdue
//! (waiting more than `WASTE_OVERDUE_DAYS`) is counted per cell of `CRIME_CELL_M` (`grid`): it
//! lowers the land value around it (`land::Hooks::waste`) and makes illness
//! likelier; a home whose own refuse waits longer than `WASTE_HOME_DAYS` is
//! unhappy.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Facility, Service, cover};
use crate::roads::SegmentId;
use crate::traffic::{Departure, Ended, Place, TripEnd, TripPurpose, VehicleId};
use crate::{Building, BuildingId, Use, World, balance};

/// Where a round's lorry is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RoundStage {
    /// Driving to stop `k` of its list.
    ToStop(u8),
    /// Emptying bins at stop `k` until this tick.
    Collecting { stop: u8, until: u64 },
    /// Driving to its tip (`None`: out to the highway).
    ToTip(Option<BuildingId>),
    /// Unloading until this tick.
    Unloading { tip: Option<BuildingId>, until: u64 },
    /// Driving home to its depot.
    Home,
    /// A leg the road could not carry, made off the map: there at `until`.
    Away { until: u64, then: AwayThen },
}

/// What a leg off the map ends in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AwayThen {
    Stop(u8),
    Tip,
    Home,
}

/// One lorry out on a round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub depot: BuildingId,
    /// The streets of the round, in order.
    pub stops: Vec<SegmentId>,
    pub stage: RoundStage,
    /// Tonnes aboard.
    pub load: f32,
    /// When the leg under way was asked for (its trip is found by it).
    pub requested: u64,
    pub vehicle: Option<VehicleId>,
    pub started: u64,
    /// Where it is between legs (the last stop's road point).
    pub at: [f32; 2],
}

/// A day of refuse.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WasteDay {
    /// Tonnes collected, buried, burnt, recycled, taken out of town.
    pub collected: f32,
    pub buried: f32,
    pub burnt: f32,
    pub recycled: f32,
    pub exported: f32,
    /// What taking it out cost, dollars.
    pub export_cost: f32,
    pub rounds: u16,
}

/// All refuse state (`world.services.waste`; save block 21).
#[derive(Debug, Clone, Default)]
pub struct Waste {
    /// When each street was last emptied.
    pub seg_last: BTreeMap<SegmentId, u64>,
    /// When the service began (a new town: its start; an older save: its
    /// load).
    pub epoch: u64,
    pub rounds: BTreeMap<u32, Round>,
    pub(crate) next_id: u32,
    /// Tonnes in each landfill, and waiting in each incinerator's bunker.
    pub filled: BTreeMap<BuildingId, f32>,
    pub bunker: BTreeMap<BuildingId, f32>,
    /// Tonnes each tip took today (its day's room).
    pub taken: BTreeMap<BuildingId, f32>,
    /// Overdue refuse per cell of `CRIME_CELL_M` (every hour).
    pub grid: BTreeMap<(i16, i16), f32>,
    pub today: WasteDay,
    pub yesterday: WasteDay,
    /// Bumped when piles were emptied or the grid changed (renderers).
    pub version: u64,
    /// Not saved: the buildings on each street (in id order), the street of
    /// each, and where the change log was when they were last brought up to
    /// date (`ensure_streets`).
    by_seg: BTreeMap<SegmentId, Vec<BuildingId>>,
    seg_of: BTreeMap<BuildingId, SegmentId>,
    by_seg_cursor: Option<crate::changes::ChangeCursor>,
}

impl PartialEq for Waste {
    fn eq(&self, o: &Self) -> bool {
        self.seg_last == o.seg_last
            && self.epoch == o.epoch
            && self.rounds == o.rounds
            && self.next_id == o.next_id
            && self.filled == o.filled
            && self.bunker == o.bunker
            && self.taken == o.taken
            && self.grid == o.grid
            && self.today == o.today
            && self.yesterday == o.yesterday
    }
}

impl Waste {
    pub(crate) fn forget(&mut self, b: BuildingId) {
        self.filled.remove(&b);
        self.bunker.remove(&b);
        self.taken.remove(&b);
    }
}

/// Tonnes a day building `b` puts out.
pub fn rate(b: &Building) -> f32 {
    let mut t = 0.0;
    for u in b.uses.iter() {
        t += match u.kind {
            Use::Homes => balance::WASTE_T_PER_RESIDENT_DAY * u.occupied as f32,
            Use::Shops => balance::WASTE_T_PER_SHOP_JOB_DAY * u.capacity as f32,
            Use::Offices => balance::WASTE_T_PER_OFFICE_JOB_DAY * u.capacity as f32,
            Use::Industry => balance::WASTE_T_PER_INDUSTRY_JOB_DAY * u.capacity as f32,
            Use::Public => balance::WASTE_T_PER_STAFF_DAY * u.occupied as f32,
        };
    }
    t * (1.0 + balance::WASTE_PER_LEVEL * (b.level.max(1) - 1) as f32)
}

/// The street building `b`'s bins are emptied from.
fn street_of(world: &World, b: BuildingId) -> Option<SegmentId> {
    cover::target_point(world, b).map(|x| x.0)
}

/// Days of refuse waiting at `b`.
pub fn days_waiting(world: &World, b: BuildingId) -> f32 {
    let Some(bb) = world.buildings.get(b) else { return 0.0 };
    let w = &world.services.waste;
    let last = street_of(world, b)
        .and_then(|s| w.seg_last.get(&s).copied())
        .unwrap_or(0)
        .max(bb.created_tick)
        .max(w.epoch);
    let days = world.time.tick.saturating_sub(last) as f32 / balance::TICKS_PER_DAY as f32;
    days.min(balance::WASTE_PILE_CAP_DAYS)
}

/// Tonnes of refuse waiting at `b` (its pile).
pub fn pile(world: &World, b: BuildingId) -> f32 {
    world
        .buildings
        .get(b)
        .map_or(0.0, |bb| rate(bb) * days_waiting(world, b))
}

/// A landfill's fill, 0..1.
pub fn fill_share(world: &World, b: BuildingId) -> f32 {
    let holds = world
        .buildings
        .get(b)
        .and_then(|x| x.placed)
        .map_or(0.0, |p| p.spec().holds);
    if holds <= 0.0 {
        return 0.0;
    }
    (world.services.waste.filled.get(&b).copied().unwrap_or(0.0) / holds).clamp(0.0, 1.0)
}

/// The buildings on each street, found again when the roads or buildings
/// changed (never per tick).
fn ensure_streets(world: &mut World) {
    use crate::changes::Dirty;
    let mut cursor = world.services.waste.by_seg_cursor.unwrap_or_default();
    let [roads, _, buildings] = world.changes_since(&mut cursor);
    let built = world.services.waste.by_seg_cursor.is_some();
    world.services.waste.by_seg_cursor = Some(cursor);
    // (A pure function of the roads and the buildings, so a loaded world
    // finds the same as the running one whenever it looks: a road change
    // redoes it all, a building change the buildings round it.)
    let areas = match (&roads, buildings) {
        (Dirty::Clean, Dirty::Clean) if built => return,
        (Dirty::Clean, Dirty::Areas(a)) if built => Some(a),
        _ => None,
    };
    let eligible = |b: &Building| b.placed.is_none() && !b.uses.is_empty();
    let Some(areas) = areas else {
        let mut by: BTreeMap<SegmentId, Vec<BuildingId>> = BTreeMap::new();
        let mut seg_of = BTreeMap::new();
        for (id, b) in world.buildings.iter() {
            if !eligible(b) {
                continue;
            }
            if let Some(s) = street_of(world, id) {
                by.entry(s).or_default().push(id);
                seg_of.insert(id, s);
            }
        }
        for v in by.values_mut() {
            v.sort_unstable();
        }
        let w = &mut world.services.waste;
        w.by_seg = by;
        w.seg_of = seg_of;
        return;
    };
    // Buildings gone, and those near a change found again.
    let pad = 2.0 * crate::CELL_SIZE;
    let near = |p: [f32; 2]| {
        areas
            .iter()
            .any(|a| p[0] >= a.0[0] - pad && p[0] <= a.1[0] + pad && p[1] >= a.0[1] - pad && p[1] <= a.1[1] + pad)
    };
    let mut again: Vec<(BuildingId, Option<SegmentId>)> = Vec::new();
    for &id in world.services.waste.seg_of.keys() {
        if !world.buildings.contains_key(id) {
            again.push((id, None));
        }
    }
    for (id, b) in world.buildings.iter() {
        if near(b.center()) || near(super::drive_point(b)) {
            let s = if eligible(b) { street_of(world, id) } else { None };
            again.push((id, s));
        }
    }
    let w = &mut world.services.waste;
    for (id, s) in again {
        let was = w.seg_of.get(&id).copied();
        if was == s {
            continue;
        }
        if let Some(old) = was
            && let Some(v) = w.by_seg.get_mut(&old)
        {
            v.retain(|&x| x != id);
            if v.is_empty() {
                w.by_seg.remove(&old);
            }
        }
        match s {
            Some(new) => {
                let v = w.by_seg.entry(new).or_default();
                let at = v.binary_search(&id).unwrap_or_else(|i| i);
                v.insert(at, id);
                w.seg_of.insert(id, new);
            }
            None => {
                w.seg_of.remove(&id);
            }
        }
    }
}

/// Is the street index (kept up to date by the change log) what a fresh
/// look at every building finds? (Tests.)
#[doc(hidden)]
pub fn street_index_is_fresh(world: &mut World) -> bool {
    ensure_streets(world);
    let mut fresh: BTreeMap<SegmentId, Vec<BuildingId>> = BTreeMap::new();
    for (id, b) in world.buildings.iter() {
        if b.placed.is_none()
            && !b.uses.is_empty()
            && let Some(s) = street_of(world, id)
        {
            fresh.entry(s).or_default().push(id);
        }
    }
    for v in fresh.values_mut() {
        v.sort_unstable();
    }
    fresh == world.services.waste.by_seg
}

/// Tonnes waiting on street `s`.
fn street_pile(world: &World, s: SegmentId) -> f32 {
    world
        .services
        .waste
        .by_seg
        .get(&s)
        .map_or(0.0, |v| v.iter().map(|&b| pile(world, b)).sum())
}

/// The middle of street `s`.
fn street_point(world: &World, s: SegmentId) -> Option<[f32; 2]> {
    let seg = world.roads.segments.get(s)?;
    Some(seg.curve.pose_at(seg.length * 0.5, 0.0).pos)
}

fn ticks(s: f32) -> u64 {
    (s.max(0.0) * crate::TICKS_PER_SECOND as f32).round() as u64
}

/// Lorries of a depot at its funding, and out.
pub fn lorries(world: &World, depot: BuildingId) -> (u32, u32) {
    let all = super::civic::vehicles_of(world, depot);
    let out = world
        .services
        .waste
        .rounds
        .values()
        .filter(|r| r.depot == depot)
        .count() as u32;
    (out, all)
}

/// Every tick: rounds sent, lorries at their stops and tips, the hour's
/// grid, the incinerators' fires.
pub(crate) fn tick(world: &mut World) {
    let now = world.time.tick;
    // (Every tick, not only when rounds are sent: a lorry at its stop after a
    // load reads the streets' bins too; nothing to do unless the roads or
    // buildings changed.)
    if !world.services.waste.rounds.is_empty() || now % balance::WASTE_CHECK_TICKS == 13 {
        ensure_streets(world);
    }
    if now % balance::WASTE_CHECK_TICKS == 13 {
        let _p = crate::prof::span("services.waste");
        send_rounds(world);
    }
    if now % balance::INCIDENT_CHECK_TICKS == 9 {
        step_rounds(world);
    }
    if now % balance::TICKS_PER_HOUR as u64 == 37 {
        let _p = crate::prof::span("services.waste_hour");
        ensure_streets(world);
        hourly(world);
    }
}

/// Depots with a free lorry and refuse waiting in reach send a round.
fn send_rounds(world: &mut World) {
    let depots: Vec<BuildingId> = world
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|p| p.facility.is_depot()))
        .map(|(id, _)| id)
        .collect();
    for depot in depots {
        let (out, all) = lorries(world, depot);
        if out >= all {
            continue;
        }
        // The fullest streets in reach.
        let mut cands: Vec<(f32, SegmentId)> = Vec::new();
        for &s in world.services.waste.by_seg.keys() {
            let Some(seg) = world.roads.segments.get(s) else {
                continue;
            };
            let Some(t) = cover::response_from(world, depot, (s, seg.length * 0.5)) else {
                continue;
            };
            if t > balance::WASTE_ROUND_S {
                continue;
            }
            // Not a street another lorry is on its way to.
            if world
                .services
                .waste
                .rounds
                .values()
                .any(|r| r.stops.contains(&s) && !matches!(r.stage, RoundStage::Home | RoundStage::ToTip(_)))
            {
                continue;
            }
            let p = street_pile(world, s);
            if p >= balance::WASTE_STOP_MIN_T {
                cands.push((p, s));
            }
        }
        if cands.is_empty() {
            continue;
        }
        cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        cands.truncate(balance::WASTE_STOPS);
        let total: f32 = cands.iter().map(|c| c.0).sum();
        if total < balance::LORRY_T * 0.25 && out > 0 {
            continue;
        }
        // Nearest next, from the depot.
        let Some(start) = world.buildings.get(depot).map(super::drive_point) else {
            continue;
        };
        let mut left: Vec<SegmentId> = cands.into_iter().map(|c| c.1).collect();
        let mut stops = Vec::new();
        let mut at = start;
        while !left.is_empty() {
            let (k, _) = left
                .iter()
                .enumerate()
                .map(|(k, &s)| {
                    (
                        k,
                        street_point(world, s).map_or(f32::INFINITY, |p| crate::geom::dist(p, at)),
                    )
                })
                .fold((0, f32::INFINITY), |b, x| if x.1 < b.1 { x } else { b });
            let s = left.remove(k);
            at = street_point(world, s).unwrap_or(at);
            stops.push(s);
        }
        let first = stops[0];
        let Some(to) = street_point(world, first) else { continue };
        let now = world.time.tick;
        let mut d = Departure::new(world, TripPurpose::Service, Place::At(start), Place::At(to));
        d.from_building = Some(depot);
        world.traffic.pending.push_front(d);
        let w = &mut world.services.waste;
        w.next_id = w.next_id.wrapping_add(1).max(1);
        let id = w.next_id;
        w.rounds.insert(
            id,
            Round {
                depot,
                stops,
                stage: RoundStage::ToStop(0),
                load: 0.0,
                requested: now,
                vehicle: None,
                started: now,
                at: start,
            },
        );
        w.today.rounds = w.today.rounds.saturating_add(1);
        w.version += 1;
    }
}

/// Ask for the next leg of round `id`, from where it is to `to`.
fn leg(world: &mut World, id: u32, to: Place, to_building: Option<BuildingId>) {
    let Some(r) = world.services.waste.rounds.get(&id) else {
        return;
    };
    let (depot, at) = (r.depot, r.at);
    let mut d = Departure::new(world, TripPurpose::Service, Place::At(at), to);
    d.from_building = Some(depot);
    d.to_building = to_building;
    let t = d.requested_tick;
    world.traffic.pending.push_front(d);
    if let Some(r) = world.services.waste.rounds.get_mut(&id) {
        r.requested = t;
        r.vehicle = None;
    }
}

/// The round a departure or a trip that ended is for.
fn round_of(world: &World, vehicle: Option<VehicleId>, requested: u64, from: Option<BuildingId>) -> Option<u32> {
    let rounds = &world.services.waste.rounds;
    if let Some(v) = vehicle
        && let Some((&k, _)) = rounds.iter().find(|(_, r)| r.vehicle == Some(v))
    {
        return Some(k);
    }
    rounds
        .iter()
        .find(|(_, r)| {
            r.vehicle.is_none()
                && r.requested == requested
                && from == Some(r.depot)
                && matches!(r.stage, RoundStage::ToStop(_) | RoundStage::ToTip(_) | RoundStage::Home)
        })
        .map(|(&k, _)| k)
}

/// Is a departure a round's (and its lorry still wanted)?
pub(crate) fn departure_round(world: &World, d: &Departure) -> bool {
    round_of(world, None, d.requested_tick, d.from_building).is_some()
}

/// A round's leg pulled out.
pub(crate) fn departed(world: &mut World, v: VehicleId, d: &Departure) {
    if let Some(id) = round_of(world, None, d.requested_tick, d.from_building)
        && let Some(r) = world.services.waste.rounds.get_mut(&id)
    {
        r.vehicle = Some(v);
    }
}

/// A round's leg ended. `false` when the trip was no round's.
pub(crate) fn trip_ended(world: &mut World, e: &Ended) -> bool {
    let Some(id) = round_of(world, e.vehicle, e.requested_tick, e.from_building) else {
        return false;
    };
    // (The streets' buildings for these roads: a loaded world finds them
    // at first use, as the running one did.)
    ensure_streets(world);
    let now = world.time.tick;
    let Some(r) = world.services.waste.rounds.get_mut(&id) else {
        return true;
    };
    r.vehicle = None;
    let stage = r.stage;
    match e.end {
        TripEnd::Arrived(_) => arrive(world, id, stage),
        _ => {
            let then = match stage {
                RoundStage::ToStop(k) => AwayThen::Stop(k),
                RoundStage::ToTip(_) => AwayThen::Tip,
                _ => AwayThen::Home,
            };
            r.stage = RoundStage::Away {
                until: now.saturating_add(ticks(60.0)),
                then,
            };
        }
    }
    world.services.waste.version += 1;
    true
}

/// The lorry reached the end of its leg.
fn arrive(world: &mut World, id: u32, stage: RoundStage) {
    let now = world.time.tick;
    match stage {
        RoundStage::ToStop(k) => {
            let s = world.services.waste.rounds[&id].stops.get(k as usize).copied();
            // The streets round the stop.
            let area = s.map_or_else(Vec::new, |s| streets_near(world, s));
            let bins: usize = area
                .iter()
                .map(|x| world.services.waste.by_seg.get(x).map_or(0, |v| v.len()))
                .sum();
            let secs = (balance::WASTE_STOP_S + balance::WASTE_PER_BIN_S * bins as f32).min(45.0);
            for x in area {
                collect(world, id, x);
            }
            if let Some(s) = s
                && let Some(p) = street_point(world, s)
                && let Some(r) = world.services.waste.rounds.get_mut(&id)
            {
                r.at = p;
            }
            if let Some(r) = world.services.waste.rounds.get_mut(&id) {
                r.stage = RoundStage::Collecting {
                    stop: k,
                    until: now.saturating_add(ticks(secs)),
                };
            }
        }
        RoundStage::ToTip(tip) => {
            let at = tip.and_then(|t| world.buildings.get(t)).map(super::drive_point);
            if let Some(r) = world.services.waste.rounds.get_mut(&id) {
                if let Some(p) = at {
                    r.at = p;
                }
                r.stage = RoundStage::Unloading {
                    tip,
                    until: now.saturating_add(ticks(balance::WASTE_UNLOAD_S)),
                };
            }
        }
        _ => {
            world.services.waste.rounds.remove(&id);
        }
    }
}

/// The streets with bins whose middle is within `WASTE_STOP_AREA_M` of
/// street `s`'s (itself first).
fn streets_near(world: &World, s: SegmentId) -> Vec<SegmentId> {
    let Some(p) = street_point(world, s) else {
        return vec![s];
    };
    let mut out = vec![s];
    for &x in world.services.waste.by_seg.keys() {
        if x != s && street_point(world, x).is_some_and(|q| crate::geom::dist(p, q) <= balance::WASTE_STOP_AREA_M) {
            out.push(x);
        }
    }
    out
}

/// Empty the bins of street `s` into round `id`'s lorry (as much as fits).
fn collect(world: &mut World, id: u32, s: SegmentId) {
    let now = world.time.tick;
    let have = street_pile(world, s);
    let Some(r) = world.services.waste.rounds.get(&id) else {
        return;
    };
    let room = (balance::LORRY_T - r.load).max(0.0);
    let take = have.min(room);
    if take <= 0.0 {
        return;
    }
    let w = &mut world.services.waste;
    if let Some(r) = w.rounds.get_mut(&id) {
        r.load += take;
    }
    w.today.collected += take;
    // Emptied: the street's clock starts again (a part left: as if emptied
    // that much later than it last was).
    let left = (have - take).max(0.0);
    let since = if left <= 1e-4 || have <= 0.0 {
        now
    } else {
        let last = w.seg_last.get(&s).copied().unwrap_or(w.epoch);
        last + ((now.saturating_sub(last)) as f32 * (take / have)) as u64
    };
    w.seg_last.insert(s, since);
    w.version += 1;
}

/// The tip a lorry with `load` aboard at `at` drives to: the nearest
/// incinerator with room left today, else the nearest landfill not full
/// (`None`: none, out to the highway).
fn tip_for(world: &World, at: [f32; 2], load: f32) -> Option<BuildingId> {
    let w = &world.services.waste;
    let mut best: Option<(u8, f32, BuildingId)> = None;
    for (id, b) in world.buildings.iter() {
        let Some(p) = b.placed else { continue };
        let rank = match p.facility {
            Facility::Incinerator => 0,
            Facility::Landfill => 1,
            _ => continue,
        };
        let spec = p.spec();
        let taken = w.taken.get(&id).copied().unwrap_or(0.0);
        if taken + load > spec.tip * p.share() {
            continue;
        }
        if spec.holds > 0.0 && w.filled.get(&id).copied().unwrap_or(0.0) + load > spec.holds {
            continue;
        }
        let d = crate::geom::dist(b.center(), at);
        if best.is_none_or(|x| (rank, d) < (x.0, x.1)) {
            best = Some((rank, d, id));
        }
    }
    best.map(|x| x.2)
}

/// Unload `load` at `tip` (`None`: taken out of town).
fn unload(world: &mut World, tip: Option<BuildingId>, load: f32) {
    // A recycling yard takes its share off first, up to its day's room.
    let mut rest = load;
    let yards: Vec<(BuildingId, f32)> = world
        .buildings
        .iter()
        .filter_map(|(id, b)| {
            let p = b.placed?;
            (p.facility == Facility::RecyclingYard).then(|| (id, p.spec().tip * p.share()))
        })
        .collect();
    let w = &mut world.services.waste;
    for (yard, room) in yards {
        let taken = w.taken.get(&yard).copied().unwrap_or(0.0);
        let take = (rest * balance::RECYCLE_SHARE).min((room - taken).max(0.0));
        if take > 0.0 {
            *w.taken.entry(yard).or_insert(0.0) += take;
            w.today.recycled += take;
            rest -= take;
        }
    }
    match tip {
        Some(t) => {
            *w.taken.entry(t).or_insert(0.0) += rest;
            let incinerator = world
                .buildings
                .get(t)
                .and_then(|b| b.placed)
                .is_some_and(|p| p.facility == Facility::Incinerator);
            let w = &mut world.services.waste;
            if incinerator {
                *w.bunker.entry(t).or_insert(0.0) += rest;
            } else {
                *w.filled.entry(t).or_insert(0.0) += rest;
                w.today.buried += rest;
            }
        }
        None => {
            w.today.exported += rest;
            w.today.export_cost += rest * balance::WASTE_EXPORT_PRICE;
        }
    }
}

/// Every check: lorries done at their stops and tips go on.
fn step_rounds(world: &mut World) {
    ensure_streets(world);
    let now = world.time.tick;
    let ids: Vec<u32> = world.services.waste.rounds.keys().copied().collect();
    for id in ids {
        let Some(r) = world.services.waste.rounds.get(&id).cloned() else {
            continue;
        };
        if !world.buildings.contains_key(r.depot) {
            world.services.waste.rounds.remove(&id);
            continue;
        }
        match r.stage {
            RoundStage::Collecting { stop, until } if now >= until => {
                let next = stop as usize + 1;
                let full = r.load >= balance::LORRY_T * 0.9;
                if !full && next < r.stops.len() {
                    if let Some(p) = street_point(world, r.stops[next]) {
                        if let Some(x) = world.services.waste.rounds.get_mut(&id) {
                            x.stage = RoundStage::ToStop(next as u8);
                        }
                        leg(world, id, Place::At(p), None);
                    } else if let Some(x) = world.services.waste.rounds.get_mut(&id) {
                        x.stage = RoundStage::Collecting {
                            stop: next as u8,
                            until: now,
                        };
                    }
                } else {
                    to_tip(world, id);
                }
            }
            RoundStage::Unloading { tip, until } if now >= until => {
                unload(world, tip, r.load);
                let depot = r.depot;
                if let Some(x) = world.services.waste.rounds.get_mut(&id) {
                    x.load = 0.0;
                    x.stage = RoundStage::Home;
                    if let Some(t) = tip.and_then(|t| world.buildings.get(t)) {
                        x.at = super::drive_point(t);
                    }
                }
                let p = world.buildings.get(depot).map(super::drive_point);
                match p {
                    Some(p) => leg(world, id, Place::At(p), Some(depot)),
                    None => {
                        world.services.waste.rounds.remove(&id);
                    }
                }
                world.services.waste.version += 1;
            }
            RoundStage::Away { until, then } if now >= until => match then {
                AwayThen::Stop(k) => arrive(world, id, RoundStage::ToStop(k)),
                AwayThen::Tip => {
                    let tip = tip_for(world, r.at, r.load);
                    arrive(world, id, RoundStage::ToTip(tip));
                }
                AwayThen::Home => {
                    world.services.waste.rounds.remove(&id);
                }
            },
            _ => {}
        }
    }
}

/// Round `id` drives to its tip (or home, empty).
fn to_tip(world: &mut World, id: u32) {
    let Some(r) = world.services.waste.rounds.get(&id).cloned() else {
        return;
    };
    if r.load <= 0.0 {
        if let Some(x) = world.services.waste.rounds.get_mut(&id) {
            x.stage = RoundStage::Home;
        }
        match world.buildings.get(r.depot).map(super::drive_point) {
            Some(p) => leg(world, id, Place::At(p), Some(r.depot)),
            None => {
                world.services.waste.rounds.remove(&id);
            }
        }
        return;
    }
    let tip = tip_for(world, r.at, r.load);
    if let Some(x) = world.services.waste.rounds.get_mut(&id) {
        x.stage = RoundStage::ToTip(tip);
    }
    match tip.and_then(|t| world.buildings.get(t)).map(super::drive_point) {
        Some(p) => leg(world, id, Place::At(p), tip),
        None => leg(world, id, Place::Entry, None),
    }
}

/// Every hour: the incinerators burn a 24th of their day, the grid of
/// overdue refuse is counted again.
fn hourly(world: &mut World) {
    let incinerators: Vec<(BuildingId, f32)> = world
        .buildings
        .iter()
        .filter_map(|(id, b)| {
            let p = b.placed?;
            (p.facility == Facility::Incinerator).then(|| (id, p.spec().tip * p.share() / 24.0))
        })
        .collect();
    let w = &mut world.services.waste;
    for (id, per_h) in incinerators {
        if let Some(t) = w.bunker.get_mut(&id) {
            let burn = t.min(per_h);
            *t -= burn;
            w.today.burnt += burn;
        }
    }
    let k = |v: f32| libm::floorf(v / balance::CRIME_CELL_M) as i16;
    let mut grid: BTreeMap<(i16, i16), f32> = BTreeMap::new();
    // (Nothing counts against a town in its grace.)
    let grace = world.services.civic.in_grace(world.time.tick);
    for list in world.services.waste.by_seg.values().filter(|_| !grace) {
        for &b in list {
            let Some(bb) = world.buildings.get(b) else { continue };
            let r = rate(bb);
            let over = r * (days_waiting(world, b) - balance::WASTE_OVERDUE_DAYS);
            if over > 0.0 {
                let p = crate::land::spot_of(bb);
                *grid.entry((k(p[0]), k(p[1]))).or_insert(0.0) += over;
            }
        }
    }
    let w = &mut world.services.waste;
    if w.grid != grid {
        w.grid = grid;
        w.version += 1;
    }
}

/// Midnight: the day's record, the tips' rooms open again.
pub(crate) fn day_ended(world: &mut World) {
    let w = &mut world.services.waste;
    w.yesterday = w.today;
    w.today = WasteDay::default();
    w.taken.clear();
}

/// Refuse overdue near `pos` (0 .. 1 at `WASTE_BAD_T` and more): the
/// land-value hook.
pub fn waste_at(world: &World, pos: [f32; 2]) -> f32 {
    let g = &world.services.waste.grid;
    if g.is_empty() {
        return 0.0;
    }
    let k = |v: f32| libm::floorf(v / balance::CRIME_CELL_M) as i32;
    let (i, j) = (k(pos[0]), k(pos[1]));
    let mut sum = 0.0;
    for di in -1..=1 {
        for dj in -1..=1 {
            let w = if di == 0 && dj == 0 { 1.0 } else { 0.3 };
            let (x, y) = (i.saturating_add(di), j.saturating_add(dj));
            if let (Ok(x), Ok(y)) = (i16::try_from(x), i16::try_from(y))
                && let Some(v) = g.get(&(x, y))
            {
                sum += w * v;
            }
        }
    }
    (sum / balance::WASTE_BAD_T).clamp(0.0, 1.0)
}

/// Can incinerator `b` burn now (refuse in its bunker)?
pub(crate) fn burning(world: &World, b: BuildingId) -> bool {
    world.services.waste.bunker.get(&b).is_some_and(|&t| t > 0.01)
}

/// A refuse lorry on the road or at a stop, for drawing and its panel.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundView {
    pub round: u32,
    pub depot: BuildingId,
    pub stage: RoundStage,
    pub load: f32,
    pub stops: usize,
    /// Where it stands when it is not on the road (at a stop or a tip).
    pub at: Option<[f32; 2]>,
}

/// The round vehicle `v` drives, if any.
pub fn round_of_vehicle(world: &World, v: VehicleId) -> Option<RoundView> {
    let (&k, r) = world.services.waste.rounds.iter().find(|(_, r)| r.vehicle == Some(v))?;
    Some(round_view(k, r))
}

fn round_view(k: u32, r: &Round) -> RoundView {
    let off_road = matches!(r.stage, RoundStage::Collecting { .. } | RoundStage::Unloading { .. });
    RoundView {
        round: k,
        depot: r.depot,
        stage: r.stage,
        load: r.load,
        stops: r.stops.len(),
        at: off_road.then_some(r.at),
    }
}

/// Every round under way.
pub fn rounds(world: &World) -> Vec<RoundView> {
    world
        .services
        .waste
        .rounds
        .iter()
        .map(|(&k, r)| round_view(k, r))
        .collect()
}

/// The town's refuse at a glance (samples the buildings: a few times a
/// second at most).
#[derive(Debug, Clone, PartialEq)]
pub struct WasteView {
    pub today: WasteDay,
    pub yesterday: WasteDay,
    /// Tonnes the town puts out a day, of a sample scaled up, and the share
    /// of buildings whose refuse waits more than `WASTE_OVERDUE_DAYS`.
    pub made_t_day: f32,
    pub overdue: f32,
    /// Lorries out, all; landfill held, its room.
    pub lorries: (u32, u32),
    pub landfill: (f32, f32),
    pub depots: u32,
}

/// Buildings sampled for `waste_view`.
pub const WASTE_SAMPLE: usize = 400;

pub fn waste_view(world: &World) -> WasteView {
    let w = &world.services.waste;
    let n = world.buildings.slot_count();
    let step = (n / WASTE_SAMPLE).max(1);
    let (mut seen, mut over, mut made, mut all) = (0u32, 0u32, 0.0f32, 0u32);
    let mut k = 0;
    while k < n {
        if let Some(id) = world.buildings.key_at(k)
            && world.buildings[id].placed.is_none()
            && !world.buildings[id].uses.is_empty()
        {
            seen += 1;
            made += rate(&world.buildings[id]);
            if days_waiting(world, id) > balance::WASTE_OVERDUE_DAYS {
                over += 1;
            }
        }
        k += step;
    }
    for b in world.buildings.values() {
        if b.placed.is_none() && !b.uses.is_empty() {
            all += 1;
        }
    }
    let (mut out, mut lorries, mut held, mut room, mut depots) = (0, 0, 0.0, 0.0, 0);
    for (id, b) in world.buildings.iter() {
        let Some(p) = b.placed else { continue };
        if p.facility.is_depot() {
            depots += 1;
            let (o, a) = self::lorries(world, id);
            out += o;
            lorries += a;
        }
        if p.facility == Facility::Landfill {
            held += w.filled.get(&id).copied().unwrap_or(0.0);
            room += p.spec().holds;
        }
    }
    WasteView {
        today: w.today,
        yesterday: w.yesterday,
        made_t_day: if seen > 0 { made * all as f32 / seen as f32 } else { 0.0 },
        overdue: if seen > 0 { over as f32 / seen as f32 } else { 0.0 },
        lorries: (out, lorries),
        landfill: (held, room),
        depots,
    }
}

/// After a load: the rounds' trips and departures get their purpose back,
/// their vehicles their class.
pub(crate) fn restore_trips(w: &mut World) {
    let rounds: Vec<Round> = w.services.waste.rounds.values().cloned().collect();
    for r in &rounds {
        if let Some(v) = r.vehicle {
            if let Some(t) = w.traffic.trips.get_mut(v) {
                t.purpose = TripPurpose::Service;
            }
            if let Some(x) = w.vehicles.get_mut(v) {
                x.class = crate::VehicleClass::RefuseLorry;
                x.siren = false;
            }
        }
    }
    for d in w.traffic.pending.iter_mut() {
        if d.purpose != TripPurpose::MoveOut || d.household.is_some() {
            continue;
        }
        if rounds
            .iter()
            .any(|r| r.vehicle.is_none() && r.requested == d.requested_tick && d.from_building == Some(r.depot))
        {
            d.purpose = TripPurpose::Service;
        }
    }
}

/// Save block 21's part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct WasteSave {
    pub(crate) seg_last: Vec<(SegmentId, u64)>,
    pub(crate) epoch: u64,
    pub(crate) rounds: Vec<(u32, Round)>,
    pub(crate) next_id: u32,
    pub(crate) filled: Vec<(BuildingId, f32)>,
    pub(crate) bunker: Vec<(BuildingId, f32)>,
    pub(crate) taken: Vec<(BuildingId, f32)>,
    pub(crate) grid: Vec<((i16, i16), f32)>,
    pub(crate) today: WasteDay,
    pub(crate) yesterday: WasteDay,
}

impl WasteSave {
    pub(crate) fn of(world: &World) -> WasteSave {
        let w = &world.services.waste;
        WasteSave {
            seg_last: w.seg_last.iter().map(|(&k, &v)| (k, v)).collect(),
            epoch: w.epoch,
            rounds: w.rounds.iter().map(|(&k, v)| (k, v.clone())).collect(),
            next_id: w.next_id,
            filled: w.filled.iter().map(|(&k, &v)| (k, v)).collect(),
            bunker: w.bunker.iter().map(|(&k, &v)| (k, v)).collect(),
            taken: w.taken.iter().map(|(&k, &v)| (k, v)).collect(),
            grid: w.grid.iter().map(|(&k, &v)| (k, v)).collect(),
            today: w.today,
            yesterday: w.yesterday,
        }
    }

    pub(crate) fn restore(self, world: &mut World) {
        let w = &mut world.services.waste;
        w.seg_last = self.seg_last.into_iter().collect();
        w.epoch = self.epoch;
        w.rounds = self.rounds.into_iter().collect();
        w.next_id = self.next_id;
        w.filled = self.filled.into_iter().collect();
        w.bunker = self.bunker.into_iter().collect();
        w.taken = self.taken.into_iter().collect();
        w.grid = self.grid.into_iter().collect();
        w.today = self.today;
        w.yesterday = self.yesterday;
        restore_trips(world);
    }
}

/// Is `s` the waste service (for the catalogue's readers)?
pub fn is_waste(s: Service) -> bool {
    s == Service::Waste
}

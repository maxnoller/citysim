//! Parking: every household car is a real car that stands somewhere when it is not driving.
//!
//! * **Spaces.** Kerb bays along streets ([`kerb_bays`]: parallel bays beside the carriageway between the corners,
//!   clear of zebras and junctions; the pavement steps out round them) and spaces on lots ([`lot_spots`]: a house's
//!   driveway, the bays a model draws, a car park in the yard of a shop or a works). Each space has a stable
//!   [`SpotKey`]; kerb spaces are derived from the roads ([`KerbIndex`], not saved), lot spaces from the building.
//! * **Cars** ([`Car`], `world.parking.cars`, saved in extension block 10): one per car a household owns, keyed by
//!   household and number. A car stands on a space, drives as a vehicle on the road, or is away (on a trip made off
//!   the map, or left out of sight when no space could be found). A space holds at most one car ([`Parking::occ`],
//!   derived from the cars).
//! * **Trips** ([`CarTrip`], saved): a driver drawn on the map walks from the door to the car, drives, looks for a
//!   space near where they are going ([`choose`]), parks and walks to the door (`day::car` holds the steps).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::citizens::{CitizenId, Location, TravelMode};
use crate::households::HouseholdId;
use crate::idmap::key_index;
use crate::roads::{RoadKind, SegmentId};
use crate::traffic::{Departure, VehicleId};
use crate::{BuildingId, World, Zone, balance, geom};

/// Spatial buckets of kerb spaces, metres.
const BUCKET_M: f32 = 32.0;
const BUCKETS: i32 = (crate::MAP_SIZE_M / BUCKET_M) as i32;

/// A car: household and its number (`0..household.cars`).
pub type CarKey = (HouseholdId, u8);

/// A parking space's stable name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SpotKey {
    /// Bay `k` (counted from `a`) on side `side` of a street (0: left of `a -> b`, 1: right).
    Kerb { segment: SegmentId, side: u8, k: u16 },
    /// Space `k` of a building's lot ([`lot_spots`] order).
    Lot { building: BuildingId, k: u16 },
}

/// Where a car is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CarAt {
    Spot(SpotKey),
    /// Driving: this vehicle.
    Road(VehicleId),
    /// Not on the map (a trip made off it, or left out of sight).
    Away,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Car {
    pub at: CarAt,
    /// The member who has it with them (driving it, or parked where they are).
    pub holder: Option<CitizenId>,
    /// Looks (body, paint) for renderers.
    pub seed: u32,
}

/// The step of a drawn car trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leg {
    /// Walking from the door to the car.
    ToCar,
    /// Driving (no space chosen yet).
    Driving,
    /// Driving to the space it found (held for it).
    Searching(SpotKey),
    /// Found nothing near: the car goes out of sight on arrival.
    GaveUp,
    /// Walking from the car to the door.
    FromCar,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarTrip {
    pub car: CarKey,
    pub leg: Leg,
    /// Where they are going.
    pub to: BuildingId,
    /// The drive, while they walk to the car.
    pub depart: Option<Departure>,
    /// The leg after the walk to the car (the drive to the space held for them).
    pub then: Leg,
    /// Seconds the walks to and from the car take at their pace (counted with
    /// the drive's free flow: walking is not time lost in traffic).
    pub walk_s: f32,
}

impl CarTrip {
    /// The space held for this trip (driving to it, or walking to the car first).
    pub fn held(&self) -> Option<SpotKey> {
        match (self.leg, self.then) {
            (Leg::Searching(s), _) | (Leg::ToCar, Leg::Searching(s)) => Some(s),
            _ => None,
        }
    }
}

/// What a driver is doing on a car trip (for the interface).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarStage {
    WalkingToCar,
    Driving,
    LookingForParking,
    WalkingFromCar,
}

/// Running counts (all time) of where drivers parked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ParkingStats {
    /// Parked on a lot / at the kerb / at the kerb beyond `PARK_WALK_OK_M`.
    pub lot: u32,
    pub kerb: u32,
    pub far: u32,
    /// Found nothing within `PARK_WALK_MAX_M`: left the car out of sight.
    pub gave_up: u32,
    /// Metres walked between cars and doors.
    pub walked_m: f32,
}

/// A kerb space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KerbSpot {
    pub key: SpotKey,
    /// Centre of a car standing there, and its heading (along the side's travel).
    pub pos: [f32; 2],
    pub heading: f32,
    /// The point on the pavement beside it.
    pub walk: [f32; 2],
}

/// Kerb spaces of the current roads (derived, not saved).
#[derive(Debug, Clone, Default)]
pub struct KerbIndex {
    pub roads_version: u64,
    built: bool,
    pub spots: Vec<KerbSpot>,
    by_key: BTreeMap<SpotKey, u32>,
    grid: Vec<Vec<u32>>,
    /// Spaces by segment slot: index range into `spots`.
    by_seg: Vec<(u32, u32)>,
    /// Taken (a car on it or on its way), by space index: `Parking::occ` for the kerb.
    taken: Vec<bool>,
    /// Free spaces per bucket (searches skip full ones).
    free: Vec<u32>,
    /// Bucket of each space.
    bucket_of: Vec<u32>,
    /// Kerb spaces come first in `spots`; the spaces of public car parks after them.
    pub kerb_count: usize,
    /// The public car parks the index was made with.
    parks: Vec<(BuildingId, u32, u32)>,
    /// Kerb spaces at a stop (`transit`): nobody parks there. For
    /// `transit.version` `stops_for`.
    blocked: Vec<bool>,
    stops_for: Option<u64>,
}

/// A building's lot spaces and the building fields they follow.
#[derive(Debug, Clone, Default)]
struct LotEntry {
    sig: [u32; 7],
    spots: Vec<([f32; 2], f32)>,
}

fn lot_sig(b: &crate::Building) -> [u32; 7] {
    let c = b.center();
    [
        c[0].to_bits(),
        c[1].to_bits(),
        b.rotation().to_bits(),
        b.level as u32
            | (crate::derived::zone_index(b.zone) as u32) << 8
            | (b.footprint.size[0] as u32) << 16
            | (b.footprint.size[1] as u32) << 24,
        b.seed,
        b.footprint.lattice.0 as u32,
        b.form.index() as u32,
    ]
}

/// All parking state (`world.parking`).
#[derive(Debug, Clone, Default)]
pub struct Parking {
    pub cars: BTreeMap<CarKey, Car>,
    pub trips: BTreeMap<CitizenId, CarTrip>,
    pub stats: ParkingStats,
    /// Which car stands on (or is coming to) each space (derived from the cars and trips).
    pub occ: BTreeMap<SpotKey, CarKey>,
    pub index: KerbIndex,
    /// Lot spaces by building, with what they were worked out from (derived;
    /// by slot: checked for every building whenever one changes).
    lots: crate::side::SideTable<BuildingId, LotEntry>,
    /// Bumped whenever a car parks or leaves (renderers).
    pub version: u64,
    /// `occ` matches the cars (false after a load).
    occ_ok: bool,
    /// `versions.buildings` lot spaces were last checked against.
    buildings_checked: u64,
}

impl PartialEq for Parking {
    fn eq(&self, o: &Self) -> bool {
        self.cars == o.cars && self.trips == o.trips && self.stats == o.stats
    }
}

// ------------------------------------------------------------ spaces ----

/// The bays along street `s`: per side (0: left of `a -> b`, 1: right), runs of `(from, to)` metres from `a`. Both
/// sides of a street, the right side of a narrow street (one row beside its shared carriageway); none on pedestrian
/// streets, avenues or the highway, none within `KERB_CLEAR_M` of a junction's zebra or stop line or of a mid-block
/// zebra.
pub fn kerb_bays(world: &World, s: SegmentId) -> [Vec<(f32, f32)>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let Some(seg) = world.roads.segments.get(s) else {
        return out;
    };
    if !matches!(seg.kind, RoadKind::Street | RoadKind::Narrow) {
        return out;
    }
    let half_z = balance::ZEBRA_WIDTH_M * 0.5;
    let end = |n| crate::walk::zebra_line_at(world, n, s) + half_z + balance::KERB_CLEAR_M;
    let (lo, hi) = (end(seg.a), seg.length - end(seg.b));
    let mut cuts = vec![lo];
    for z in crate::walk::midblock_positions(world, s) {
        cuts.push(z - half_z - balance::KERB_CLEAR_M);
        cuts.push(z + half_z + balance::KERB_CLEAR_M);
    }
    cuts.push(hi);
    let min = balance::KERB_SPOT_M * balance::KERB_MIN_SPOTS as f32 + 2.0 * balance::KERB_RAMP_M;
    let mut runs = Vec::new();
    for w in cuts.chunks(2) {
        if let [a, b] = *w
            && b - a >= min
        {
            runs.push((a, b));
        }
    }
    if seg.kind == RoadKind::Street {
        out[0] = runs.clone();
    }
    out[1] = runs;
    out
}

/// How far the pavement stands out from the carriageway at `d` metres from `a` on side `side` of a street with
/// `bays` (0 outside the runs, `KERB_BAY_W_M` along them, a ramp between): renderers and the walking network.
pub fn bay_out(bays: &[(f32, f32)], d: f32) -> f32 {
    let r = balance::KERB_RAMP_M;
    for &(a, b) in bays {
        if d >= a && d <= b {
            let t = ((d - a) / r).min((b - d) / r).clamp(0.0, 1.0);
            return balance::KERB_BAY_W_M * t;
        }
    }
    0.0
}

fn bucket(p: [f32; 2]) -> (i32, i32) {
    (
        ((p[0] / BUCKET_M) as i32).clamp(0, BUCKETS - 1),
        ((p[1] / BUCKET_M) as i32).clamp(0, BUCKETS - 1),
    )
}

fn build_index(world: &World) -> KerbIndex {
    let mut ix = KerbIndex {
        roads_version: world.versions.roads,
        built: true,
        grid: vec![Vec::new(); (BUCKETS * BUCKETS) as usize],
        by_seg: vec![(0, 0); world.roads.segments.slot_count()],
        ..Default::default()
    };
    for (s, seg) in world.roads.segments.iter() {
        let start = ix.spots.len() as u32;
        let bays = kerb_bays(world, s);
        let h = seg.kind.half_width_m();
        let pave = crate::walk::pavement_m(seg.kind);
        for (side, runs) in bays.iter().enumerate() {
            let sign = if side == 1 { 1.0 } else { -1.0 };
            let mut k = 0u16;
            for &(a, b) in runs {
                let usable = b - a - 2.0 * balance::KERB_RAMP_M;
                let n = (usable / balance::KERB_SPOT_M).floor() as usize;
                let pad = (usable - n as f32 * balance::KERB_SPOT_M) * 0.5 + balance::KERB_RAMP_M;
                for i in 0..n {
                    let d = a + pad + (i as f32 + 0.5) * balance::KERB_SPOT_M;
                    let p = seg.pose(d, sign * (h + balance::KERB_BAY_W_M * 0.5));
                    let w = seg.pose(d, sign * (h + balance::KERB_BAY_W_M + pave * 0.5));
                    // Cars on the right of `a -> b` face `b`; on the left, `a`.
                    let dir = if side == 1 { p.dir } else { [-p.dir[0], -p.dir[1]] };
                    let key = SpotKey::Kerb {
                        segment: s,
                        side: side as u8,
                        k,
                    };
                    k += 1;
                    let i = ix.spots.len() as u32;
                    ix.spots.push(KerbSpot {
                        key,
                        pos: p.pos,
                        heading: libm::atan2f(dir[1], dir[0]),
                        walk: w.pos,
                    });
                    ix.by_key.insert(key, i);
                    let (bx, by) = bucket(p.pos);
                    ix.grid[(by * BUCKETS + bx) as usize].push(i);
                }
            }
        }
        ix.by_seg[key_index(s)] = (start, ix.spots.len() as u32);
    }
    // Car parks and garages the player placed: public spaces, found as the kerb's are; people walk from their door.
    ix.kerb_count = ix.spots.len();
    ix.parks = parks_sig(world);
    for (b, door, spots) in public_parks(world) {
        for (k, (pos, heading)) in spots.into_iter().enumerate() {
            let key = SpotKey::Lot {
                building: b,
                k: k as u16,
            };
            let i = ix.spots.len() as u32;
            ix.spots.push(KerbSpot {
                key,
                pos,
                heading,
                walk: door,
            });
            ix.by_key.insert(key, i);
            let (bx, by) = bucket(pos);
            ix.grid[(by * BUCKETS + bx) as usize].push(i);
        }
    }
    ix.taken = vec![false; ix.spots.len()];
    ix.free = ix.grid.iter().map(|b| b.len() as u32).collect();
    ix.bucket_of = vec![0; ix.spots.len()];
    for (b, list) in ix.grid.iter().enumerate() {
        for &i in list {
            ix.bucket_of[i as usize] = b as u32;
        }
    }
    ix
}

/// Mark kerb space `s` taken or free in the index's mirror of `occ`.
fn mark(p: &mut Parking, s: SpotKey, taken: bool) {
    if let Some(&i) = p.index.by_key.get(&s)
        && let Some(t) = p.index.taken.get_mut(i as usize)
        && *t != taken
    {
        *t = taken;
        let b = p.index.bucket_of[i as usize] as usize;
        if taken {
            p.index.free[b] -= 1;
        } else {
            p.index.free[b] += 1;
        }
    }
}

/// The kerb spaces of the current roads, the space occupancy, and lot spaces of changed buildings checked.
pub(crate) fn ensure(world: &mut World) {
    if world.parking.index.roads_version != world.versions.roads || !world.parking.index.built {
        // (Bays follow the junctions' stop lines and zebras.)
        crate::traffic::sync_junctions(world);
        let rebuilt = world.parking.index.built;
        world.parking.index = build_index(world);
        // Lot spaces follow the kerb bays in front of them.
        world.parking.lots = Default::default();
        world.parking.buildings_checked = 0;
        if rebuilt {
            world.parking.occ_ok = false;
        }
    }
    if world.parking.buildings_checked != world.versions.buildings && parks_sig(world) != world.parking.index.parks {
        // A car park placed or taken down: its spaces join or leave the public ones.
        world.parking.index = build_index(world);
        world.parking.occ_ok = false;
    }
    if world.parking.buildings_checked != world.versions.buildings {
        world.parking.buildings_checked = world.versions.buildings;
        // Lots whose building changed or went: cars on them park again.
        let mut changed: Vec<BuildingId> = Vec::new();
        let mut lots = std::mem::take(&mut world.parking.lots);
        lots.retain_keys(|b| {
            let keep = world.buildings.contains_key(b);
            if !keep {
                changed.push(b);
            }
            keep
        });
        for (id, b) in world.buildings.iter() {
            let sig = lot_sig(b);
            let old = lots.get(id);
            if old.is_some_and(|e| e.sig == sig) {
                continue;
            }
            if old.is_some() {
                changed.push(id);
            }
            lots.insert(
                id,
                LotEntry {
                    sig,
                    spots: compute_lot_spots(world, id),
                },
            );
        }
        world.parking.lots = lots;
        if !changed.is_empty() && world.parking.occ_ok {
            let moved: Vec<CarKey> = world
                .parking
                .cars
                .iter()
                .filter(
                    |(_, c)| matches!(c.at, CarAt::Spot(SpotKey::Lot { building, .. }) if changed.contains(&building)),
                )
                .map(|(&k, _)| k)
                .collect();
            for k in moved {
                let CarAt::Spot(s) = world.parking.cars[&k].at else {
                    continue;
                };
                if spot_pose(world, s).is_none() {
                    let p = last_pos(world, s);
                    let at = p
                        .and_then(|p| nearest_free_kerb(world, p, balance::PARK_WALK_MAX_M))
                        .map_or(CarAt::Away, |(s, _)| CarAt::Spot(s));
                    put(world, k, at);
                }
            }
            // Spaces held for cars on their way that are gone: they look again.
            let lost: Vec<(CitizenId, SpotKey, CarKey)> = world
                .parking
                .trips
                .iter()
                .filter_map(|(&c, t)| t.held().map(|s| (c, s, t.car)))
                .filter(|&(_, s, _)| matches!(s, SpotKey::Lot { building, .. } if changed.contains(&building)))
                .collect();
            for (c, s, car) in lost {
                if spot_pose(world, s).is_some() {
                    continue;
                }
                release_hold(world, s, car);
                if let Some(t) = world.parking.trips.get_mut(&c) {
                    if t.leg == Leg::ToCar {
                        t.then = Leg::Driving;
                    } else {
                        t.leg = Leg::Driving;
                    }
                }
            }
        }
    }
    if !world.parking.occ_ok {
        rebuild_occ(world);
    }
    // The kerb at stops (after the spaces and who stands where are known).
    if world.parking.index.stops_for != Some(world.transit.version) {
        block_stops(world);
    }
}

/// Every space taken in the occupancy (while it is kept up to date) is the
/// place its car stands, or held for it by a car trip under way.
pub(crate) fn check_claims(world: &World) -> Result<(), String> {
    let p = &world.parking;
    if !p.occ_ok {
        return Ok(());
    }
    let held: std::collections::BTreeSet<(SpotKey, CarKey)> =
        p.trips.values().filter_map(|t| t.held().map(|s| (s, t.car))).collect();
    for (&s, &k) in &p.occ {
        let stands = p.cars.get(&k).is_some_and(|c| c.at == CarAt::Spot(s));
        if !stands && !held.contains(&(s, k)) {
            return Err(format!(
                "{s:?} is taken by {k:?}, which neither stands there nor is coming to it"
            ));
        }
    }
    Ok(())
}

/// Occupancy from the cars and the spaces held for cars on their way; a car on a space that no longer exists (a
/// road edit, a building rebuilt) is parked again near where it stood.
fn rebuild_occ(world: &mut World) {
    world.parking.occ_ok = true;
    world.parking.occ.clear();
    let ix = &mut world.parking.index;
    ix.taken.iter_mut().for_each(|t| *t = false);
    ix.free = ix.grid.iter().map(|b| b.len() as u32).collect();
    let mut homeless: Vec<(CarKey, Option<[f32; 2]>)> = Vec::new();
    let keys: Vec<CarKey> = world.parking.cars.keys().copied().collect();
    for k in keys {
        let CarAt::Spot(s) = world.parking.cars[&k].at else {
            continue;
        };
        if spot_pose(world, s).is_some() && !world.parking.occ.contains_key(&s) {
            world.parking.occ.insert(s, k);
            mark(&mut world.parking, s, true);
        } else {
            homeless.push((k, last_pos(world, s)));
        }
    }
    let held: Vec<(CitizenId, SpotKey, CarKey)> = world
        .parking
        .trips
        .iter()
        .filter_map(|(&c, t)| t.held().map(|s| (c, s, t.car)))
        .collect();
    for (c, s, car) in held {
        if spot_pose(world, s).is_some() && !world.parking.occ.contains_key(&s) {
            world.parking.occ.insert(s, car);
            mark(&mut world.parking, s, true);
        } else if let Some(t) = world.parking.trips.get_mut(&c) {
            // Look again.
            if t.leg == Leg::ToCar {
                t.then = Leg::Driving;
            } else {
                t.leg = Leg::Driving;
            }
        }
    }
    for (k, p) in homeless {
        let at = match p {
            Some(p) => {
                nearest_free_kerb(world, p, balance::PARK_WALK_MAX_M).map_or(CarAt::Away, |(s, _)| CarAt::Spot(s))
            }
            None => CarAt::Away,
        };
        put(world, k, at);
    }
    world.parking.version += 1;
}

/// Roughly where a space was (kerb: its road may be gone; lot: its building's centre).
fn last_pos(world: &World, s: SpotKey) -> Option<[f32; 2]> {
    match s {
        SpotKey::Kerb { segment, .. } => world
            .roads
            .segments
            .get(segment)
            .map(|x| x.pose(x.length * 0.5, 0.0).pos),
        SpotKey::Lot { building, .. } => world.buildings.get(building).map(|b| b.center()),
    }
}

/// The spaces on building `b`'s lot: those its model draws (a driveway, marked bays), then a car park in the yard of
/// a shop (up to `WORK_YARD_ROWS` rows) or a works (its first row). Car centre and heading.
pub fn lot_spots(world: &World, b: BuildingId) -> Vec<([f32; 2], f32)> {
    match world.parking.lots.get(b) {
        Some(e) if world.buildings.get(b).is_some_and(|x| lot_sig(x) == e.sig) => e.spots.clone(),
        _ => compute_lot_spots(world, b),
    }
}

/// Does building `b` have a courtyard with bays: a row or corner of a perimeter block at level 3, a town-centre
/// building from level 2.
fn courtyard(b: &crate::Building) -> bool {
    match b.zone {
        Zone::Residential => matches!(b.form, crate::Form::Row | crate::Form::Corner) && b.level >= 3,
        Zone::Mixed => b.level >= 2,
        _ => false,
    }
}

/// The spaces of the underground garage that comes with building `b` (`balance::GARAGE_PER_CELL` by form and
/// level, less the spaces its model draws: the two together are what the building has). Car parks and multi-storey garages the player places are public spaces of their own (`public_parks`).
pub fn garage_spaces(b: &crate::Building) -> usize {
    // (A building the player placed has the spaces its kind lays out.)
    if b.placed.is_some() {
        return 0;
    }
    let row = match (b.zone, b.form) {
        (Zone::Residential, crate::Form::Row | crate::Form::Corner) => 0,
        (Zone::Mixed, _) => 1,
        (Zone::Commercial, _) => 2,
        (Zone::Industrial, _) => 3,
        (Zone::Houses, _) => 4,
        _ => return 0,
    };
    let per = balance::GARAGE_PER_CELL[row][(b.level.clamp(1, 3) - 1) as usize];
    // (Less the spaces its model draws: a house's drive or carport counts.)
    (libm::floorf(per * b.footprint.built_area() as f32) as usize).saturating_sub(crate::walk::building_spots(b).len())
}

/// Space `k` of building `b`'s lot: those on the lot first, then its garage's (cached).
fn lot_spot(world: &World, b: BuildingId, k: usize) -> Option<([f32; 2], f32)> {
    let n = visible_len(world, b);
    if k < n {
        return match world.parking.lots.get(b) {
            Some(e) if world.buildings.get(b).is_some_and(|x| lot_sig(x) == e.sig) => e.spots.get(k).copied(),
            _ => compute_lot_spots(world, b).get(k).copied(),
        };
    }
    let bb = world.buildings.get(b)?;
    (k < n + garage_spaces(bb)).then(|| {
        (
            crate::walk::door(bb),
            libm::atan2f(bb.front_dir()[1], bb.front_dir()[0]),
        )
    })
}

/// Spaces on building `b`'s lot one can see (drawn by its model or in its yard).
fn visible_len(world: &World, b: BuildingId) -> usize {
    match world.parking.lots.get(b) {
        Some(e) if world.buildings.get(b).is_some_and(|x| lot_sig(x) == e.sig) => e.spots.len(),
        _ => compute_lot_spots(world, b).len(),
    }
}

/// All spaces of building `b`: on its lot and in its garage.
fn lot_len(world: &World, b: BuildingId) -> usize {
    visible_len(world, b) + world.buildings.get(b).map_or(0, garage_spaces)
}

/// Is space `s` in a garage (out of sight: not drawn)?
pub fn in_garage(world: &World, s: SpotKey) -> bool {
    matches!(s, SpotKey::Lot { building, k } if k as usize >= visible_len(world, building))
}

fn compute_lot_spots(world: &World, b: BuildingId) -> Vec<([f32; 2], f32)> {
    let Some(bb) = world.buildings.get(b) else {
        return Vec::new();
    };
    if let Some(p) = bb.placed {
        return if p.facility.is_parking() {
            car_park_spots(world, bb, p.spec().storeys)
        } else {
            Vec::new()
        };
    }
    let mut out = crate::walk::building_spots(bb);
    // A lot fronting a run of kerb bays: the pavement stands further into
    // it, and so do the model and its driveway (as drawn).
    let f = bb.front_dir();
    let (_, depth) = bb.size();
    let c = bb.center();
    let front = [
        c[0] + f[0] * depth as f32 * crate::CELL_SIZE * 0.5,
        c[1] + f[1] * depth as f32 * crate::CELL_SIZE * 0.5,
    ];
    if let Some(a) = world.cache.access_near(&world.roads, front)
        && let Some(seg) = world.roads.segments.get(a.segment)
        && geom::dist(seg.pose(a.from_a, 0.0).pos, front) <= 6.0
    {
        let (s, from_a) = (a.segment, a.from_a);
        let side = usize::from(
            geom::dot(
                geom::sub(front, seg.pose(from_a, 0.0).pos),
                crate::junction::right_of(seg.pose(from_a, 0.0).dir),
            ) > 0.0,
        );
        let back = bay_out(&kerb_bays(world, s)[side], from_a);
        if back > 0.0 {
            for (p, _) in out.iter_mut() {
                *p = [p[0] - f[0] * back, p[1] - f[1] * back];
            }
        }
    }
    let rows = match bb.zone {
        Zone::Commercial => balance::WORK_YARD_ROWS,
        Zone::Industrial => balance::WORKS_YARD_ROWS,
        _ if courtyard(bb) => balance::COURTYARD_ROWS,
        _ => 0.0,
    };
    let fp = &bb.footprint;
    if rows > 0.0
        && fp.yard_depth() > 0
        && let Some(q) = world.zoning.lot_quad(fp)
    {
        // Along the lot: `t` 0 at the front, 1 at the back; across: `u` 0 left, 1 right.
        let depth_rows = fp.size[1].max(1) as f32;
        let row_m = (geom::dist(q[3], q[0]) + geom::dist(q[2], q[1])) * 0.5 / depth_rows;
        let width = (geom::dist(q[0], q[1]) + geom::dist(q[3], q[2])) * 0.5;
        let built = balance::BUILT_DEPTH as f32 * row_m;
        let yard = (fp.yard_depth() as f32).min(rows) * row_m;
        let at = |u: f32, depth: f32| {
            let t = (depth / (depth_rows * row_m)).clamp(0.0, 1.0);
            let l = [q[0][0] + (q[3][0] - q[0][0]) * t, q[0][1] + (q[3][1] - q[0][1]) * t];
            let r = [q[1][0] + (q[2][0] - q[1][0]) * t, q[1][1] + (q[2][1] - q[1][1]) * t];
            [l[0] + (r[0] - l[0]) * u, l[1] + (r[1] - l[1]) * u]
        };
        let n = ((width - 0.4) / balance::LOT_BAY_W_M).floor().max(0.0) as usize;
        let f = bb.front_dir();
        let mut z = built + 0.5;
        let mut facing_front = false;
        while z + balance::LOT_ROW_M <= built + yard - 0.2 && n > 0 {
            let mid = z + balance::LOT_ROW_M * 0.5;
            let heading = if facing_front {
                libm::atan2f(f[1], f[0])
            } else {
                libm::atan2f(-f[1], -f[0])
            };
            for k in 0..n {
                let x = 0.2 + (k as f32 + 0.5) * balance::LOT_BAY_W_M;
                out.push((at(x / width, mid), heading));
            }
            z += balance::LOT_ROW_M;
            if facing_front {
                z += balance::LOT_AISLE_M;
            }
            facing_front = !facing_front;
        }
    }
    out
}

/// The spaces of a car park or garage placed by the player: rows of bays across its whole lot, an aisle from the
/// drive behind the first row and one behind every second row after, on every deck (`decks`; the same place on
/// each, deck by deck).
fn car_park_spots(world: &World, bb: &crate::Building, decks: u8) -> Vec<([f32; 2], f32)> {
    let Some(q) = world.zoning.lot_quad(&bb.footprint) else {
        return Vec::new();
    };
    let depth = (geom::dist(q[3], q[0]) + geom::dist(q[2], q[1])) * 0.5;
    let width = (geom::dist(q[0], q[1]) + geom::dist(q[3], q[2])) * 0.5;
    let at = |u: f32, d: f32| {
        let t = (d / depth).clamp(0.0, 1.0);
        let l = [q[0][0] + (q[3][0] - q[0][0]) * t, q[0][1] + (q[3][1] - q[0][1]) * t];
        let r = [q[1][0] + (q[2][0] - q[1][0]) * t, q[1][1] + (q[2][1] - q[1][1]) * t];
        [l[0] + (r[0] - l[0]) * u, l[1] + (r[1] - l[1]) * u]
    };
    let f = bb.front_dir();
    let (front, back) = (libm::atan2f(f[1], f[0]), libm::atan2f(-f[1], -f[0]));
    let n = ((width - 1.0) / balance::LOT_BAY_W_M).floor().max(0.0) as usize;
    let mut rows: Vec<(f32, f32)> = Vec::new();
    // A row along the front, the aisle, then rows back to back with an aisle between each pair.
    let mut z = 1.0;
    let mut k = 0;
    while z + balance::LOT_ROW_M <= depth - 0.5 {
        rows.push((z + balance::LOT_ROW_M * 0.5, if k % 2 == 0 { back } else { front }));
        z += balance::LOT_ROW_M;
        if k % 2 == 0 {
            z += balance::LOT_AISLE_M;
        }
        k += 1;
    }
    let mut out = Vec::with_capacity(rows.len() * n * decks.max(1) as usize);
    for _ in 0..decks.max(1) {
        for &(mid, heading) in &rows {
            for i in 0..n {
                let x = 0.5 + (i as f32 + 0.5) * balance::LOT_BAY_W_M;
                out.push((at(x / width, mid), heading));
            }
        }
    }
    out
}

/// Height of a garage's decks above each other, metres.
pub const DECK_M: f32 = 3.0;

/// How high space `s` is: the deck of a garage it is on (its spaces are laid out deck by deck), else the ground.
pub fn spot_height(world: &World, s: SpotKey) -> f32 {
    let SpotKey::Lot { building, k } = s else {
        return 0.0;
    };
    let Some(p) = world.buildings.get(building).and_then(|b| b.placed) else {
        return 0.0;
    };
    let decks = p.spec().storeys.max(1) as usize;
    if !p.facility.is_parking() || decks == 1 {
        return 0.0;
    }
    let per_deck = (lot_len(world, building) / decks).max(1);
    (k as usize / per_deck) as f32 * DECK_M
}

/// A space: a car's centre and heading.
type Space = ([f32; 2], f32);

/// The public car parks and garages: id, the pavement point at their door, and their spaces.
fn public_parks(world: &World) -> Vec<(BuildingId, [f32; 2], Vec<Space>)> {
    world
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|p| p.facility.is_parking()))
        .map(|(id, b)| (id, crate::services::door_point(b), compute_lot_spots(world, id)))
        .collect()
}

/// What the public car parks are (their spaces follow it).
fn parks_sig(world: &World) -> Vec<(BuildingId, u32, u32)> {
    world
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|p| p.facility.is_parking()))
        .map(|(id, b)| (id, b.center()[0].to_bits(), b.center()[1].to_bits()))
        .collect()
}

/// Where a car on space `s` stands: centre and heading (`None`: no such space now).
pub fn spot_pose(world: &World, s: SpotKey) -> Option<([f32; 2], f32)> {
    match s {
        SpotKey::Kerb { .. } => {
            let i = *world.parking.index.by_key.get(&s)?;
            let k = &world.parking.index.spots[i as usize];
            Some((k.pos, k.heading))
        }
        SpotKey::Lot { building, k } => lot_spot(world, building, k as usize),
    }
}

/// The kerb space `s`, if it exists.
pub fn kerb_spot(world: &World, s: SpotKey) -> Option<&KerbSpot> {
    let i = *world.parking.index.by_key.get(&s)?;
    world.parking.index.spots.get(i as usize)
}

/// The nearest free kerb space within `r` metres of `p` (one across the street counts `PARK_ACROSS_M` further), and
/// its distance.
pub(crate) fn nearest_free_kerb(world: &World, p: [f32; 2], r: f32) -> Option<(SpotKey, f32)> {
    let ix = &world.parking.index;
    if ix.grid.is_empty() {
        return None;
    }
    let (bx, by) = bucket(p);
    // Public car parks are worth a longer walk than a kerb space.
    let public = if ix.spots.len() > ix.kerb_count {
        balance::PARK_PUBLIC_WALK_M.max(r)
    } else {
        r
    };
    let reach = (public / BUCKET_M).ceil() as i32;
    let mut best: Option<(f32, SpotKey, f32)> = None;
    // Rings of buckets outwards; stop once a ring is beyond the best found.
    for ring in 0..=reach {
        if best.is_some_and(|b| b.0 < ((ring - 1).max(0) as f32 * BUCKET_M - balance::PARK_ACROSS_M).max(0.0)) {
            break;
        }
        for y in (by - ring).max(0)..=(by + ring).min(BUCKETS - 1) {
            for x in (bx - ring).max(0)..=(bx + ring).min(BUCKETS - 1) {
                if (x - bx).abs() != ring && (y - by).abs() != ring {
                    continue;
                }
                if ix.free[(y * BUCKETS + x) as usize] == 0 {
                    continue;
                }
                for &i in &ix.grid[(y * BUCKETS + x) as usize] {
                    let s = &ix.spots[i as usize];
                    let d = geom::dist(p, s.pos);
                    let kerb = (i as usize) < ix.kerb_count;
                    if d > if kerb { r } else { public }
                        || ix.taken[i as usize]
                        || ix.blocked.get(i as usize).copied().unwrap_or(false)
                    {
                        continue;
                    }
                    // A space across the street counts as further (people
                    // park on their own side when they can).
                    let out = [-libm::sinf(s.heading), libm::cosf(s.heading)];
                    let across = kerb && geom::dot(geom::sub(p, s.pos), out) < -2.0 && d < 200.0;
                    let cost = if across { d + balance::PARK_ACROSS_M } else { d };
                    if best.is_none_or(|b| (cost, s.key) < (b.0, b.1)) {
                        best = Some((cost, s.key, d));
                    }
                }
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// Kerb spaces at stops are kept clear (`transit`): within half the longest
/// vehicle calling there and `STOP_KERB_CLEAR_M` of each side a stop is
/// served on. Cars standing there park again nearby (or go out of sight).
fn block_stops(world: &mut World) {
    let ix = &world.parking.index;
    let mut blocked = vec![false; ix.spots.len()];
    for (sid, st) in world.transit.stops.iter() {
        let sides = crate::transit::stop_sides(world, sid);
        let long = world
            .transit
            .lines
            .values()
            .filter(|l| l.stops().any(|x| x == sid))
            .map(|l| l.fleet.class().dims()[0])
            .fold(0.0f32, f32::max);
        let reach = long * 0.5 + balance::STOP_KERB_CLEAR_M;
        let Some(&(a, b)) = ix.by_seg.get(key_index(st.segment)) else {
            continue;
        };
        for i in a..b {
            let sp = &ix.spots[i as usize];
            let SpotKey::Kerb { side, .. } = sp.key else { continue };
            if !sides[usize::from(side == 1)] {
                continue;
            }
            if geom::dist(sp.pos, st.pos) <= reach + crate::RoadKind::Street.half_width_m() + 1.5 {
                blocked[i as usize] = true;
            }
        }
    }
    let moved: Vec<(CarKey, SpotKey)> = world
        .parking
        .cars
        .iter()
        .filter_map(|(&k, c)| match c.at {
            CarAt::Spot(s @ SpotKey::Kerb { .. }) => {
                let i = *world.parking.index.by_key.get(&s)?;
                blocked.get(i as usize).copied().unwrap_or(false).then_some((k, s))
            }
            _ => None,
        })
        .collect();
    world.parking.index.blocked = blocked;
    world.parking.index.stops_for = Some(world.transit.version);
    for (k, s) in moved {
        let at = last_pos(world, s)
            .and_then(|p| nearest_free_kerb(world, p, balance::PARK_WALK_MAX_M))
            .map_or(CarAt::Away, |(s, _)| CarAt::Spot(s));
        put(world, k, at);
    }
}

/// The space a car going to building `to` takes: a free space on its lot, else the nearest free kerb space within
/// `PARK_WALK_OK_M` of the door, else within `PARK_WALK_MAX_M`. With whether it is beyond the first.
pub(crate) fn choose(world: &World, to: BuildingId, door: [f32; 2]) -> Option<(SpotKey, bool)> {
    for k in 0..lot_len(world, to) {
        let key = SpotKey::Lot {
            building: to,
            k: k as u16,
        };
        if !world.parking.occ.contains_key(&key) {
            return Some((key, false));
        }
    }
    nearest_free_kerb(world, door, balance::PARK_WALK_MAX_M).map(|(s, d)| (s, d > balance::PARK_WALK_OK_M))
}

// -------------------------------------------------------------- cars ----

/// Put car `k` at `at` (keeping the occupancy).
pub(crate) fn put(world: &mut World, k: CarKey, at: CarAt) {
    let p = &mut world.parking;
    let Some(car) = p.cars.get_mut(&k) else { return };
    let old = car.at;
    car.at = at;
    if let CarAt::Spot(old) = old
        && p.occ.get(&old) == Some(&k)
    {
        p.occ.remove(&old);
        mark(p, old, false);
    }
    if let CarAt::Spot(s) = at {
        debug_assert!(
            p.occ.get(&s).is_none_or(|&o| o == k),
            "put {k:?} on {s:?} taken by {:?}",
            p.occ.get(&s)
        );
        p.occ.insert(s, k);
        mark(p, s, true);
    }
    p.version += 1;
}

/// Hold space `s` for car `k` on its way there.
pub(crate) fn hold(world: &mut World, s: SpotKey, k: CarKey) {
    debug_assert!(
        world.parking.occ.get(&s).is_none_or(|&o| o == k),
        "hold {s:?} for {k:?} taken by {:?}",
        world.parking.occ.get(&s)
    );
    world.parking.occ.insert(s, k);
    mark(&mut world.parking, s, true);
}

/// Let go of a space held for car `k`.
pub(crate) fn release_hold(world: &mut World, s: SpotKey, k: CarKey) {
    if world.parking.occ.get(&s) == Some(&k) && world.parking.cars.get(&k).is_none_or(|c| c.at != CarAt::Spot(s)) {
        world.parking.occ.remove(&s);
        mark(&mut world.parking, s, false);
    }
}

/// Park car `k` near building `b` (its lot first, then the kerb near the door), or out of sight when nothing is
/// free.
pub(crate) fn park_near(world: &mut World, k: CarKey, b: BuildingId) {
    let Some(bb) = world.buildings.get(b) else {
        put(world, k, CarAt::Away);
        return;
    };
    let door = crate::walk::door(bb);
    let at = choose(world, b, door).map_or(CarAt::Away, |(s, _)| CarAt::Spot(s));
    put(world, k, at);
}

/// The car `id` has with them, or a free one of their household (nearest the door of `from`), now held by them.
/// Cars missing for the household are made first.
pub(crate) fn take_car(world: &mut World, id: CitizenId, from: Option<BuildingId>) -> Option<CarKey> {
    let hid = world.citizens.get(id)?.household;
    ensure_household(world, hid);
    if let Some((&k, _)) = world
        .parking
        .cars
        .range((hid, 0)..=(hid, u8::MAX))
        .find(|(_, c)| c.holder == Some(id))
    {
        return Some(k);
    }
    let door = from.and_then(|b| world.buildings.get(b)).map(crate::walk::door);
    let mut best: Option<(f32, CarKey)> = None;
    for (&k, c) in world.parking.cars.range((hid, 0)..=(hid, u8::MAX)) {
        // (Held by a member who has it with them.)
        if c.holder
            .is_some_and(|h| h != id && world.citizens.get(h).is_some_and(|x| x.has_car))
        {
            continue;
        }
        if matches!(c.at, CarAt::Road(_)) {
            continue;
        }
        let d = match (c.at, door) {
            (CarAt::Spot(s), Some(p)) => spot_pose(world, s).map_or(f32::MAX, |x| geom::dist(x.0, p)),
            _ => f32::MAX,
        };
        if best.is_none_or(|b| d < b.0) {
            best = Some((d, k));
        }
    }
    let (_, k) = best?;
    world.parking.cars.get_mut(&k)?.holder = Some(id);
    // A car that is out of sight (or whose space is gone) comes back near where they set off.
    let lost = match world.parking.cars[&k].at {
        CarAt::Spot(s) => spot_pose(world, s).is_none(),
        CarAt::Away => true,
        CarAt::Road(_) => false,
    };
    if lost && let Some(b) = from {
        park_near(world, k, b);
    }
    Some(k)
}

/// The car `id` holds.
pub(crate) fn car_of(world: &World, id: CitizenId) -> Option<CarKey> {
    let hid = world.citizens.get(id)?.household;
    world
        .parking
        .cars
        .range((hid, 0)..=(hid, u8::MAX))
        .find(|(_, c)| c.holder == Some(id))
        .map(|(&k, _)| k)
}

/// How far (straight line, metres) the car `id` would take stands from the door of `from`: the one they hold,
/// else the household's free one nearest that door. `None`: no car on a space (out of sight, or none).
pub(crate) fn car_walk(world: &World, id: CitizenId, from: Option<BuildingId>) -> Option<f32> {
    let hid = world.citizens.get(id)?.household;
    let door = crate::walk::door(world.buildings.get(from?)?);
    let at = |c: &Car| match c.at {
        CarAt::Spot(s) => spot_pose(world, s).map(|p| geom::dist(p.0, door)),
        _ => None,
    };
    let cars = world.parking.cars.range((hid, 0)..=(hid, u8::MAX));
    if let Some((_, c)) = cars.clone().find(|(_, c)| c.holder == Some(id)) {
        return at(c);
    }
    cars.filter(|(_, c)| {
        c.holder
            .is_none_or(|h| !world.citizens.get(h).is_some_and(|x| x.has_car))
    })
    .filter_map(|(_, c)| at(c))
    .min_by(|a, b| a.total_cmp(b))
}

/// `id` no longer holds a car (back home: the car stays where it stands, free for the household).
pub(crate) fn let_go(world: &mut World, id: CitizenId) {
    if let Some(k) = car_of(world, id)
        && let Some(c) = world.parking.cars.get_mut(&k)
    {
        c.holder = None;
    }
}

/// The household's cars as many as it owns: new ones parked near home (or on the road with a member driving),
/// surplus ones gone.
pub(crate) fn ensure_household(world: &mut World, hid: HouseholdId) {
    let Some(h) = world.households.get(hid) else {
        let gone: Vec<CarKey> = world
            .parking
            .cars
            .range((hid, 0)..=(hid, u8::MAX))
            .map(|(&k, _)| k)
            .collect();
        for k in gone {
            put(world, k, CarAt::Away);
            world.parking.cars.remove(&k);
        }
        return;
    };
    let (n, home, members, seed) = (h.cars, h.home, h.citizens.clone(), h.seed);
    let surplus: Vec<CarKey> = world
        .parking
        .cars
        .range((hid, n)..=(hid, u8::MAX))
        .map(|(&k, _)| k)
        .collect();
    for k in surplus {
        put(world, k, CarAt::Away);
        world.parking.cars.remove(&k);
    }
    for i in 0..n {
        let k = (hid, i);
        if world.parking.cars.contains_key(&k) {
            continue;
        }
        // A member out driving one of the household's cars has this one.
        let driving = members.iter().copied().find_map(|m| {
            let c = world.citizens.get(m)?;
            let Location::Travelling(j) = c.location else {
                return None;
            };
            let v = j.vehicle.filter(|_| j.mode == TravelMode::Driving)?;
            let taken = world
                .parking
                .cars
                .range((hid, 0)..=(hid, u8::MAX))
                .any(|(_, c)| c.at == CarAt::Road(v));
            (!taken && world.vehicles.contains_key(v)).then_some((m, v))
        });
        let seed = crate::people::hash(seed as u64 ^ ((i as u64 + 1) * 0xCA5)) as u32;
        world.parking.cars.insert(
            k,
            Car {
                at: CarAt::Away,
                holder: None,
                seed,
            },
        );
        // Moving in: the car comes with them.
        let moving_in = members.iter().any(|&m| {
            world.citizens.get(m).is_some_and(
                |c| matches!(c.location, Location::Travelling(j) if j.purpose == crate::TripPurpose::MoveIn),
            )
        });
        match driving {
            None if moving_in => {}
            Some((m, v)) => {
                if let Some(c) = world.parking.cars.get_mut(&k) {
                    c.holder = Some(m);
                }
                put(world, k, CarAt::Road(v));
            }
            None => park_near(world, k, home),
        }
    }
}

/// The households (by slot, `part` of `balance::CAR_SWEEP_PARTS`) looked after now: their cars as they own them;
/// cars of households gone taken away; cars of a vehicle no longer on the road out of sight; cars left out of sight
/// brought back near home. Every household is looked after once every `CAR_SWEEP_TICKS`, a part at a time (#29).
fn sweep(world: &mut World, part: usize) {
    let parts = balance::CAR_SWEEP_PARTS;
    let hids: Vec<HouseholdId> = world
        .households
        .keys()
        .filter(|&h| key_index(h) % parts == part)
        .collect();
    for &h in &hids {
        ensure_household(world, h);
    }
    if part == 0 {
        // Once a round, over all cars: those of households gone, those of a
        // vehicle no longer on the road.
        let orphans: Vec<CarKey> = world
            .parking
            .cars
            .keys()
            .filter(|k| !world.households.contains_key(k.0))
            .copied()
            .collect();
        for k in orphans {
            put(world, k, CarAt::Away);
            world.parking.cars.remove(&k);
        }
        let lost: Vec<CarKey> = world
            .parking
            .cars
            .iter()
            .filter(|(_, c)| matches!(c.at, CarAt::Road(v) if !world.vehicles.contains_key(v)))
            .map(|(&k, _)| k)
            .collect();
        for k in lost {
            put(world, k, CarAt::Away);
        }
    }
    // Cars left out of sight while nobody has them out (no space was free
    // when they came home): back to a space near home once one is free.
    let unseen: Vec<(CarKey, BuildingId)> = hids
        .iter()
        .flat_map(|&h| world.parking.cars.range((h, 0)..=(h, u8::MAX)))
        .filter(|(_, c)| c.at == CarAt::Away)
        .filter_map(|(&k, c)| {
            let home = world.households.get(k.0)?.home;
            let free = match c.holder.and_then(|h| world.citizens.get(h)) {
                None => true,
                Some(x) => x.location == Location::In(home),
            };
            free.then_some((k, home))
        })
        .take(balance::CAR_SWEEP_REPARK)
        .collect();
    for (k, home) in unseen {
        if let Some(b) = world.buildings.get(home)
            && let Some((s, _)) = choose(world, home, crate::walk::door(b))
        {
            put(world, k, CarAt::Spot(s));
        }
    }
}

/// Every part of the households looked after at once (tests).
#[cfg(test)]
pub(crate) fn sweep_all(world: &mut World) {
    for part in 0..balance::CAR_SWEEP_PARTS {
        sweep(world, part);
    }
}

/// Per tick, after the cars moved: spaces up to date, cars looked after now and then.
pub(crate) fn tick(world: &mut World) {
    ensure(world);
    let every = balance::CAR_SWEEP_TICKS / balance::CAR_SWEEP_PARTS as u64;
    // (Half a part's interval off the hour, the day and the services' rounds.)
    if world.time.tick % every == every / 2 {
        sweep(world, (world.time.tick / every) as usize % balance::CAR_SWEEP_PARTS);
    }
}

/// Is `id` walking to or from their car on a car trip?
pub(crate) fn on_foot(world: &World, id: CitizenId) -> bool {
    world
        .parking
        .trips
        .get(&id)
        .is_some_and(|t| matches!(t.leg, Leg::ToCar | Leg::FromCar))
}

/// Where `id` walks to on the way to their car (the pavement beside it), if they are.
pub(crate) fn walk_goal(world: &World, id: CitizenId) -> Option<[f32; 2]> {
    let t = world.parking.trips.get(&id).filter(|t| t.leg == Leg::ToCar)?;
    let CarAt::Spot(s) = world.parking.cars.get(&t.car)?.at else {
        return None;
    };
    kerb_spot(world, s).map(|k| k.walk)
}

// -------------------------------------------------------------- views ----

/// What `id` is doing on a car trip drawn on the map, if they are on one.
pub fn stage(world: &World, id: CitizenId) -> Option<CarStage> {
    let lead = match world.parking.trips.contains_key(&id) {
        true => id,
        false => {
            let c = world.citizens.get(id)?;
            let Location::Travelling(j) = c.location else {
                return None;
            };
            j.driver?
        }
    };
    Some(match world.parking.trips.get(&lead)?.leg {
        Leg::ToCar => CarStage::WalkingToCar,
        Leg::Driving | Leg::GaveUp => CarStage::Driving,
        // Looking out for the space over the last stretch.
        Leg::Searching(_) => {
            let near = world
                .citizens
                .get(lead)
                .and_then(|c| c.location.journey())
                .and_then(|j| j.vehicle)
                .and_then(|v| world.vehicles.get(v))
                .zip(world.buildings.get(world.parking.trips[&lead].to))
                .is_some_and(|(v, b)| geom::dist(v.pos, crate::walk::door(b)) <= balance::PARK_SEARCH_M);
            if near {
                CarStage::LookingForParking
            } else {
                CarStage::Driving
            }
        }
        Leg::FromCar => CarStage::WalkingFromCar,
    })
}

/// The city's parking at a glance (`totals`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParkingTotals {
    /// Kerb and lot spaces: taken, all.
    pub kerb: (u32, u32),
    pub lot: (u32, u32),
    /// Garage spaces (part of `lot`): taken, all.
    pub garage: (u32, u32),
    /// Household cars: all of them, out of sight (no space, or a trip off the map), on the road.
    pub cars: u32,
    pub away: u32,
    pub driving: u32,
    /// Drivers looking for a space right now.
    pub searching: u32,
}

/// The city's parking totals: O(spaces + cars); for a panel, not every frame.
pub fn totals(world: &World) -> ParkingTotals {
    let ix = &world.parking.index;
    let kerb_taken = ix.taken[..ix.kerb_count.min(ix.taken.len())]
        .iter()
        .filter(|&&t| t)
        .count() as u32;
    let lot_all: u32 = world.buildings.keys().map(|b| lot_len(world, b) as u32).sum();
    let lot_taken = world
        .parking
        .occ
        .keys()
        .filter(|k| matches!(k, SpotKey::Lot { .. }))
        .count() as u32;
    let garage_all: u32 = world.buildings.values().map(|b| garage_spaces(b) as u32).sum();
    let garage_taken = world.parking.occ.keys().filter(|&&k| in_garage(world, k)).count() as u32;
    let (mut away, mut driving) = (0, 0);
    for c in world.parking.cars.values() {
        match c.at {
            CarAt::Away => away += 1,
            CarAt::Road(_) => driving += 1,
            CarAt::Spot(_) => {}
        }
    }
    let searching = world
        .parking
        .trips
        .keys()
        .filter(|&&c| stage(world, c) == Some(CarStage::LookingForParking))
        .count() as u32;
    ParkingTotals {
        kerb: (kerb_taken, ix.kerb_count as u32),
        lot: (lot_taken, lot_all),
        garage: (garage_taken, garage_all),
        cars: world.parking.cars.len() as u32,
        away,
        driving,
        searching,
    }
}

/// Where the car of someone on a car trip stands while it is parked (walking to it, about to pull out, just
/// parked).
pub fn car_position(world: &World, id: CitizenId) -> Option<[f32; 2]> {
    let t = world.parking.trips.get(&id)?;
    let CarAt::Spot(s) = world.parking.cars.get(&t.car)?.at else {
        return None;
    };
    spot_pose(world, s).map(|p| p.0)
}

/// The space held for `id`'s car trip (where they will park), if any.
pub fn held_space(world: &World, id: CitizenId) -> Option<SpotKey> {
    world.parking.trips.get(&id)?.held()
}

/// Is space `s` taken (a car on it or on its way to it)?
pub fn taken(world: &World, s: SpotKey) -> bool {
    world.parking.occ.contains_key(&s)
}

/// Kerb spaces of street `s`: (taken, all).
pub fn segment_use(world: &World, s: SegmentId) -> (u32, u32) {
    let ix = &world.parking.index;
    let Some(&(a, b)) = ix.by_seg.get(key_index(s)) else {
        return (0, 0);
    };
    let used = ix.spots[a as usize..b as usize]
        .iter()
        .filter(|x| world.parking.occ.contains_key(&x.key))
        .count();
    (used as u32, b - a)
}

/// Spaces on building `b`'s lot: (taken, all).
pub fn lot_use(world: &World, b: BuildingId) -> (u32, u32) {
    let n = lot_len(world, b) as u16;
    let used = (0..n)
        .filter(|&k| world.parking.occ.contains_key(&SpotKey::Lot { building: b, k }))
        .count();
    (used as u32, n as u32)
}

/// Every parked car on a space one can see (not those in garages that come with a building): its key, where it
/// stands (centre, heading), its looks seed and its height (a placed garage's deck). For renderers (re-read when
/// `world.parking.version` changes).
pub fn parked(world: &World) -> impl Iterator<Item = (CarKey, [f32; 2], f32, u32, f32)> + '_ {
    world.parking.cars.iter().filter_map(|(&k, c)| {
        let CarAt::Spot(s) = c.at else { return None };
        if in_garage(world, s) {
            return None;
        }
        let (p, h) = spot_pose(world, s)?;
        Some((k, p, h, c.seed, spot_height(world, s)))
    })
}

/// The car a vehicle on the road is (its looks seed), if it is a household's car.
pub fn car_on_road(world: &World, v: VehicleId) -> Option<(CarKey, u32)> {
    let hid = world.vehicles.get(v)?.household?;
    world
        .parking
        .cars
        .range((hid, 0)..=(hid, u8::MAX))
        .find(|(_, c)| c.at == CarAt::Road(v))
        .map(|(&k, c)| (k, c.seed))
}

/// For tests: every rule about where cars are. Each car is in one place; no two cars on one space; every parked
/// car's space exists; every car on the road is a vehicle of its household; every trip's car is held by its driver.
pub fn check(world: &World) -> Result<(), String> {
    let mut seen: BTreeMap<SpotKey, CarKey> = BTreeMap::new();
    let mut on_road: BTreeMap<VehicleId, CarKey> = BTreeMap::new();
    for (&k, c) in &world.parking.cars {
        match c.at {
            CarAt::Spot(s) => {
                if let Some(o) = seen.insert(s, k) {
                    return Err(format!("cars {k:?} and {o:?} on one space {s:?}"));
                }
                // (The occupancy is built on the first step after a load.)
                if world.parking.occ_ok && world.parking.occ.get(&s) != Some(&k) {
                    return Err(format!("car {k:?} on {s:?} not in the occupancy"));
                }
            }
            CarAt::Road(v) => {
                if let Some(o) = on_road.insert(v, k) {
                    return Err(format!("cars {k:?} and {o:?} are one vehicle {v:?}"));
                }
                // (A car whose household has left, or that was handed on
                // with a trip, is nobody's until it is swept.)
                if let Some(veh) = world.vehicles.get(v)
                    && veh.household.is_some_and(|h| h != k.0)
                {
                    return Err(format!("car {k:?} is vehicle {v:?} of another household"));
                }
            }
            CarAt::Away => {}
        }
    }
    for (&id, t) in &world.parking.trips {
        let Some(c) = world.parking.cars.get(&t.car) else {
            continue;
        };
        if c.holder != Some(id) {
            return Err(format!("trip of {id:?}: car {:?} held by {:?}", t.car, c.holder));
        }
    }
    check_claims(world)
}

// -------------------------------------------------------------- saves ----

/// What extension block 13 carries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ParkingSave {
    pub cars: Vec<(CarKey, Car)>,
    pub trips: Vec<(CitizenId, CarTrip)>,
    pub stats: ParkingStats,
}

impl ParkingSave {
    pub(crate) fn of(world: &World) -> ParkingSave {
        ParkingSave {
            cars: world.parking.cars.iter().map(|(&k, c)| (k, *c)).collect(),
            trips: world.parking.trips.iter().map(|(&k, t)| (k, t.clone())).collect(),
            stats: world.parking.stats,
        }
    }

    pub(crate) fn restore(self, world: &mut World) {
        world.parking.cars = self.cars.into_iter().collect();
        world.parking.trips = self.trips.into_iter().collect();
        world.parking.stats = self.stats;
        world.parking.occ_ok = false;
    }
}

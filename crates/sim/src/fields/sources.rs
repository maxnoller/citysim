//! What feeds the fields: cars on the road, buildings, and the land that is
//! public (squares, pedestrian streets). All of it goes
//! into the next cycle's sources (`Piece::src_next`).

use super::*;
use crate::{Use, VehicleClass, Zone};

/// How much a vehicle class puts into the air (times a car's) and how much
/// louder it is (dB over a car's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassEmission {
    pub air: f32,
    pub noise_db: f32,
}

pub fn class_emission(c: VehicleClass) -> ClassEmission {
    let (air, noise_db) = match c {
        VehicleClass::Compact => (0.8, -1.0),
        VehicleClass::Car => (1.0, 0.0),
        VehicleClass::Estate => (1.1, 0.5),
        VehicleClass::Van => (1.6, 2.0),
        VehicleClass::Lorry => (3.0, 7.0),
        VehicleClass::LongLorry => (4.0, 8.0),
        VehicleClass::Bus => (3.0, 6.0),
        VehicleClass::ArticBus => (3.6, 6.5),
        // Electric: no exhaust here; the wheels on the rails, the bell.
        VehicleClass::Tram => (0.0, 4.0),
        VehicleClass::FireEngine => (3.0, 7.0),
        VehicleClass::PoliceCar => (1.1, 0.5),
        VehicleClass::Ambulance => (1.6, 2.0),
        VehicleClass::RefuseLorry => (3.0, 7.0),
    };
    ClassEmission { air, noise_db }
}

/// Samples of the cars in a cycle.
fn samples() -> f32 {
    (balance::FIELD_CYCLE_TICKS / balance::FIELD_TRAFFIC_SAMPLE_TICKS) as f32
}

/// A car of class `c` at `speed` m/s: air it emits (index points a real
/// second) and its sound energy, from the energy of its class at the
/// reference speed (`energy`, `class_energy`): it grows with the square of
/// the speed (+6 dB a doubling).
pub(crate) fn car(c: VehicleClass, speed: f32, energy: f32) -> (f32, f32) {
    let e = class_emission(c);
    // Standing and crawling in a queue: idling, stop and go.
    let idle = (1.0 - speed / 5.0).clamp(0.0, 1.0);
    let air = balance::AIR_PER_CAR * e.air * (1.0 + (balance::AIR_IDLE_FACTOR - 1.0) * idle);
    let k = speed.max(balance::NOISE_MIN_SPEED_MPS) / balance::NOISE_REF_SPEED_MPS;
    (air, energy * k * k)
}

/// Sound energy of each class at the reference speed (`VehicleClass::ALL`
/// order).
fn class_energy() -> [f32; 13] {
    VehicleClass::ALL.map(|c| libm::powf(10.0, (balance::NOISE_CAR_DB + class_emission(c).noise_db) / 10.0))
}

/// The cars on the road now, into the next cycle's sources.
pub(super) fn traffic(world: &mut World) {
    let n = samples();
    let energy = class_energy();
    let World { vehicles, fields, .. } = world;
    for v in vehicles.values() {
        if v.segment.is_none() {
            continue;
        }
        let at = VehicleClass::ALL.iter().position(|&c| c == v.class).unwrap_or(1);
        let (air, energy) = car(v.class, v.speed, energy[at]);
        if let Some((p, i)) = fields.piece_at(v.pos) {
            p.src_next.air[i] += air / n;
            p.src_next.noise[i] += energy / n;
        }
    }
}

/// The buildings whose turn it is at tick `t` of the cycle (every slot once
/// a cycle), into the next cycle's sources.
pub(super) fn buildings(world: &mut World, t: u64, cycle: u64) {
    let slots = world.buildings.slot_count();
    let (lo, hi) = (
        (t as usize * slots) / cycle as usize,
        ((t as usize + 1) * slots) / cycle as usize,
    );
    let hour = world.time.hour();
    let [from, to] = balance::NOISE_NIGHT_H;
    let night = if from > to {
        hour >= from || hour < to
    } else {
        (from..to).contains(&hour)
    };
    for slot in lo..hi {
        let Some(id) = world.buildings.key_at(slot) else {
            continue;
        };
        let b = &world.buildings[id];
        let place = world.people.places.get(id);
        let staff = place.map_or(0, |p| p.staff_present) as f32;
        let visitors = place.map_or(0, |p| p.visitors) as f32;
        let fp = b.footprint;
        let front = [libm::cosf(fp.rotation), libm::sinf(fp.rotation)];
        let right = [-front[1], front[0]];
        let w = fp.size[0] as f32 * crate::CELL_SIZE;
        let d_lot = fp.size[1] as f32 * crate::CELL_SIZE;
        let d = fp.size[1].min(balance::BUILT_DEPTH) as f32 * crate::CELL_SIZE;
        let c = fp.center;
        let at = |a: f32, s: f32| {
            let along = d_lot * 0.5 - a;
            [
                c[0] + front[0] * along + right[0] * s,
                c[1] + front[1] * along + right[1] * s,
            ]
        };
        let middle = at(d * 0.5, 0.0);
        let level = b.level.clamp(1, 3) as usize - 1;
        let industry = b.uses.has(Use::Industry);
        let shops = b.has_customers();
        let jobs = b.uses.jobs();
        let mixed = b.zone == Zone::Mixed;
        // A quarter of the built area at each of four points (a 16 m cell
        // is four 8 m cells).
        let share = (w * d / 4.0) / (FIELD_M * FIELD_M);
        let built = libm::roundf(share * 255.0).clamp(0.0, 255.0) as u8;
        let landfill = b
            .placed
            .filter(|p| p.facility == crate::services::Facility::Landfill)
            .map(|_| crate::services::waste::fill_share(world, id));
        let fields = &mut world.fields;
        for (a, s) in [(0.25, -0.25), (0.25, 0.25), (0.75, -0.25), (0.75, 0.25)] {
            if let Some((p, i)) = fields.piece_at(at(d * a, w * s)) {
                let m = &mut p.src_next.marks[i];
                m[0] = m[0].saturating_add(built);
            }
        }
        let Some((p, i)) = fields.piece_at(middle) else {
            continue;
        };
        let s = &mut p.src_next;
        let m = &mut s.marks[i];
        if industry {
            m[5] = 255;
            s.air[i] += staff * balance::AIR_PER_WORKER[level];
            s.ground[i] += staff * balance::GROUND_PER_WORKER;
            if staff > 0.0 {
                s.noise[i] += libm::powf(10.0, balance::NOISE_WORKS_DB / 10.0) * staff / 10.0;
            }
        }
        // A power station: smoke, ground and noise by how hard it runs (the
        // `services::emitters` rule, one building at a time).
        if let Some(pl) = b.placed {
            let spec = pl.spec();
            if spec.pollution > 0.0 {
                let o = world.services.output.get(&id).copied().unwrap_or_default();
                let share = spec.provides.map_or(0.0, |x| o.used / (x.1 * pl.share()).max(1e-3));
                let e = spec.pollution * share.clamp(0.0, 1.0);
                m[5] = 255;
                s.air[i] += e * balance::AIR_PER_PLANT;
                s.ground[i] += e * balance::GROUND_PER_PLANT;
                if e > 0.0 {
                    s.noise[i] += libm::powf(10.0, balance::NOISE_PLANT_DB / 10.0) * e;
                }
            }
        }
        if shops {
            m[2] = m[2].max([150, 200, 255][level]);
            if night && visitors > 0.0 {
                s.noise[i] += libm::powf(10.0, balance::NOISE_VENUE_DB / 10.0) * visitors / 10.0;
            }
        }
        if jobs > 0 {
            m[3] = m[3].max(((jobs as f32 / 40.0).min(1.0) * 255.0) as u8);
        }
        if mixed {
            m[4] = 255;
        }
        // Power and water: a building served with both counts fully, with
        // one of them half (`land::Hooks::services`).
        if let Some(sup) = world.services.supply.get(id) {
            use crate::services::Service;
            let n = [Service::Power, Service::Water]
                .into_iter()
                .filter(|&sv| !sup.lack.has(sv))
                .count();
            m[6] = m[6].max([0, 128, 255][n]);
        }
        // Plants, treatment works, outfalls, pumps and what handles refuse
        // are bad neighbours, running or not (parking, towers, wells and
        // the stations of fire, police and health are not). A landfill
        // fouls the ground, more as it fills.
        if let Some(pl) = b.placed {
            use crate::services::Facility as F;
            if !matches!(
                pl.facility,
                F::CarPark
                    | F::Garage
                    | F::WaterTower
                    | F::Well
                    | F::FireStation
                    | F::FireHq
                    | F::PoliceStation
                    | F::Clinic
                    | F::Hospital
            ) {
                m[5] = 255;
            }
            if let Some(full) = landfill {
                s.ground[i] += balance::GROUND_PER_LANDFILL * (0.3 + 0.7 * full);
            }
        }
    }
}

/// Squares and pedestrian streets, into the next cycle's sources
/// (once a cycle).
pub(super) fn statics(world: &mut World) {
    let squares = squares(world);
    let streets = pedestrian_streets(world);
    let fields = &mut world.fields;
    for &(pos, kind, v) in squares.iter().chain(streets.iter()) {
        if let Some((p, i)) = fields.piece_at(pos) {
            let m = &mut p.src_next.marks[i];
            m[kind] = m[kind].max(v);
        }
    }
}

/// A point of green or public land: where, which mark, how much.
pub(crate) type Static = ([f32; 2], usize, u8);

/// The squares' cells (cached until the zones change).
fn squares(world: &mut World) -> std::sync::Arc<Vec<Static>> {
    let key = world.zoning.zones_version;
    if let Some((k, v)) = &world.cache.land_squares
        && *k == key
    {
        return v.clone();
    }
    let _p = crate::prof::span("fields.statics_squares");
    let v: Vec<Static> = world
        .zoning
        .cells()
        .filter(|(_, c)| c.zone == Some(Zone::Square))
        .filter_map(|(r, _)| Some((world.zoning.cell_center(r)?, 1, 255)))
        .collect();
    let v = std::sync::Arc::new(v);
    world.cache.land_squares = Some((key, v.clone()));
    v
}

/// The pedestrian streets, a point every 8 m (cached until the roads
/// change: one pass over the road pieces). The small greens on left-over
/// land (`faces::leftovers`) are not counted: finding them walks every face
/// of the road network, too much for a step after every road edit; parks
/// the player places will come with the services (`land::Hooks`).
fn pedestrian_streets(world: &mut World) -> std::sync::Arc<Vec<Static>> {
    let key = (world.versions.roads, world.zoning.roads_version);
    if let Some((k, v)) = &world.cache.land_streets
        && *k == key
    {
        return v.clone();
    }
    let _p = crate::prof::span("fields.statics_roads");
    let mut v: Vec<Static> = Vec::new();
    for seg in world.roads.segments.values() {
        if seg.kind != crate::RoadKind::Pedestrian {
            continue;
        }
        let n = libm::ceilf(seg.length / crate::CELL_SIZE).max(1.0) as u32;
        for k in 0..=n {
            let p = seg.pose(seg.length * k as f32 / n as f32, 0.0).pos;
            v.push((p, 4, 230));
        }
    }
    let v = std::sync::Arc::new(v);
    world.cache.land_streets = Some((key, v.clone()));
    v
}

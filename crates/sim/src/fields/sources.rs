//! What feeds the fields: cars on the road, buildings, and the land that is
//! green or public (squares, greens, pedestrian streets). All of it goes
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
    };
    ClassEmission { air, noise_db }
}

/// Samples of the cars in a cycle.
fn samples() -> f32 {
    (balance::FIELD_CYCLE_TICKS / balance::FIELD_TRAFFIC_SAMPLE_TICKS) as f32
}

/// A car of class `c` at `speed` m/s: air it emits (index points a real
/// second) and its sound energy.
pub(crate) fn car(c: VehicleClass, speed: f32) -> (f32, f32) {
    let e = class_emission(c);
    // Standing and crawling in a queue: idling, stop and go.
    let idle = (1.0 - speed / 5.0).clamp(0.0, 1.0);
    let air = balance::AIR_PER_CAR * e.air * (1.0 + (balance::AIR_IDLE_FACTOR - 1.0) * idle);
    let v = speed.max(balance::NOISE_MIN_SPEED_MPS);
    let db = balance::NOISE_CAR_DB
        + e.noise_db
        + balance::NOISE_PER_SPEED_DOUBLING_DB * libm::log2f(v / balance::NOISE_REF_SPEED_MPS);
    (air, libm::powf(10.0, db / 10.0))
}

/// The cars on the road now, into the next cycle's sources.
pub(super) fn traffic(world: &mut World) {
    let n = samples();
    let World { vehicles, fields, .. } = world;
    for v in vehicles.values() {
        if v.segment.is_none() {
            continue;
        }
        let (air, energy) = car(v.class, v.speed);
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
    }
}

/// Squares, greens and pedestrian streets, into the next cycle's sources
/// (once a cycle).
pub(super) fn statics(world: &mut World) {
    let squares = squares(world);
    let greens = greens(world);
    let fields = &mut world.fields;
    for &(pos, kind, v) in squares.iter().chain(greens.iter()) {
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

/// The greens (left-over land made into small parks) and the pedestrian
/// streets (cached until the roads change).
fn greens(world: &mut World) -> std::sync::Arc<Vec<Static>> {
    let key = (world.versions.roads, world.zoning.roads_version);
    if let Some((k, v)) = &world.cache.land_greens
        && *k == key
    {
        return v.clone();
    }
    let mut v: Vec<Static> = Vec::new();
    for g in crate::faces::leftovers(world) {
        // Bigger greens count for more; one point every 8 m.
        let strength = (140.0 + g.area_m2 / 12.0).min(255.0) as u8;
        let every = (crate::CELL_SIZE / g.step).max(1.0) as u32;
        for y in (0..g.size[1]).step_by(every as usize) {
            for x in (0..g.size[0]).step_by(every as usize) {
                if g.inside[(y * g.size[0] + x) as usize] {
                    let p = [g.origin[0] + x as f32 * g.step, g.origin[1] + y as f32 * g.step];
                    v.push((p, 1, strength));
                }
            }
        }
    }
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
    world.cache.land_greens = Some((key, v.clone()));
    v
}

//! Doors: where people step out of a building and in, the doors its model draws (`door_table`, written from the
//! game's building models), and the short path from the door out to the lot's front edge.

use super::*;
use crate::Zone;

#[path = "door_table.rs"]
mod door_table;

/// Model variants per kind, size and level (`Building::seed % DOOR_VARIANTS`
/// picks the model the game draws; the game checks it uses the same count).
pub const DOOR_VARIANTS: u32 = 32;

/// The doors of the model drawn for a building of `kind`, `cells` (width,
/// built rows: at most 2 each), `level` and `variant`, in the model's frame:
/// metres `[x, z]`, the front is `+z`, the built part centred on the origin.
pub fn model_doors(kind: Zone, cells: (u8, u8), level: u8, variant: u8) -> Vec<[f32; 2]> {
    let k = crate::derived::zone_index(kind);
    let (w, d) = (cells.0.clamp(1, 2) as usize, cells.1.clamp(1, 2) as usize);
    let l = level.clamp(1, 3) as usize;
    let i = (((k * 3 + l - 1) * 2 + w - 1) * 2 + d - 1) * DOOR_VARIANTS as usize
        + (variant as u32 % DOOR_VARIANTS) as usize;
    let (Some(&a), Some(&b)) = (door_table::START.get(i), door_table::START.get(i + 1)) else {
        return Vec::new();
    };
    door_table::DOORS[a as usize..b as usize]
        .iter()
        .map(|d| [d[0] as f32 / 100.0, d[1] as f32 / 100.0])
        .collect()
}

/// The parking spaces of the model drawn for a building (driveways, marked
/// bays; see [`model_doors`] for the frame): the car's centre and the
/// angle its nose points (radians from model `+x` towards `+z`).
pub fn model_spots(kind: Zone, cells: (u8, u8), level: u8, variant: u8) -> Vec<([f32; 2], f32)> {
    let i = model_index(kind, cells, level, variant);
    let (Some(&a), Some(&b)) = (door_table::SPOT_START.get(i), door_table::SPOT_START.get(i + 1)) else {
        return Vec::new();
    };
    door_table::SPOTS[a as usize..b as usize]
        .iter()
        .map(|d| ([d[0] as f32 / 100.0, d[1] as f32 / 100.0], (d[2] as f32).to_radians()))
        .collect()
}

/// A model's place in the tables.
fn model_index(kind: Zone, cells: (u8, u8), level: u8, variant: u8) -> usize {
    let k = crate::derived::zone_index(kind);
    let (w, d) = (cells.0.clamp(1, 2) as usize, cells.1.clamp(1, 2) as usize);
    let l = level.clamp(1, 3) as usize;
    (((k * 3 + l - 1) * 2 + w - 1) * 2 + d - 1) * DOOR_VARIANTS as usize + (variant as u32 % DOOR_VARIANTS) as usize
}

/// The parking spaces of building `b`'s model in sim metres: the car's
/// centre and heading (radians, `atan2` in sim axes).
pub fn building_spots(b: &crate::Building) -> Vec<([f32; 2], f32)> {
    let (w, _) = b.size();
    let cells = (w.clamp(1, 2) as u8, built_rows(b) as u8);
    let v = (b.seed % DOOR_VARIANTS) as u8;
    let f = b.front_dir();
    let right = [f[1], -f[0]];
    model_spots(b.zone, cells, b.level.max(1), v)
        .into_iter()
        .map(|(m, a)| {
            let n = [libm::cosf(a), libm::sinf(a)];
            // Model +x is the building's right, +z its front.
            let d = [right[0] * n[0] + f[0] * n[1], right[1] * n[0] + f[1] * n[1]];
            (model_to_sim(b, m), libm::atan2f(d[1], d[0]))
        })
        .collect()
}

/// The built rows of a building's lot (the rows behind are its yard).
fn built_rows(b: &crate::Building) -> i32 {
    b.size().1.clamp(1, balance::BUILT_DEPTH as i32)
}

/// Model frame -> sim metres for building `b` (the model stands on the
/// lot's front `built_rows`, its front towards the road).
fn model_to_sim(b: &crate::Building, m: [f32; 2]) -> [f32; 2] {
    let f = b.front_dir();
    let (_, d) = b.size();
    let back = (d - built_rows(b)) as f32 * crate::CELL_SIZE * 0.5;
    let c = b.center();
    let right = [f[1], -f[0]];
    [
        c[0] + f[0] * (back + m[1]) + right[0] * m[0],
        c[1] + f[1] * (back + m[1]) + right[1] * m[0],
    ]
}

/// The doors of building `b` in sim metres, on the ground at its facade
/// (several for a terrace: one per house). Never empty: a building whose
/// model is unknown gets the middle of its front, [`DOOR_INSET_M`] inside
/// the lot.
pub fn doors(b: &crate::Building) -> Vec<[f32; 2]> {
    let (w, _) = b.size();
    let cells = (w.clamp(1, 2) as u8, built_rows(b) as u8);
    let v = (b.seed % DOOR_VARIANTS) as u8;
    let out: Vec<[f32; 2]> = model_doors(b.zone, cells, b.level.max(1), v)
        .into_iter()
        .map(|m| model_to_sim(b, m))
        .collect();
    if out.is_empty() { vec![lot_front_door(b)] } else { out }
}

/// The middle of the lot's front edge, [`DOOR_INSET_M`] inside it.
fn lot_front_door(b: &crate::Building) -> [f32; 2] {
    let f = b.front_dir();
    let depth = b.footprint.size[1] as f32 * crate::CELL_SIZE;
    let k = (depth * 0.5 - balance::DOOR_INSET_M).max(0.0);
    [b.footprint.center[0] + f[0] * k, b.footprint.center[1] + f[1] * k]
}

/// The door `who` (a household, a person) uses: one of the building's doors,
/// the same one every time.
pub fn door_for(b: &crate::Building, who: u64) -> [f32; 2] {
    let ds = doors(b);
    let i = (crate::people::hash(who ^ 0xD00A) % ds.len() as u64) as usize;
    ds[i]
}

/// The door, then the point straight out from it on the lot's front edge
/// (the front path: people do not cut across gardens, forecourts or car
/// parks to the nearest pavement).
pub fn door_path(b: &crate::Building, who: u64) -> [[f32; 2]; 2] {
    let d = door_for(b, who);
    let f = b.front_dir();
    let c = b.center();
    let front = b.footprint.size[1] as f32 * crate::CELL_SIZE * 0.5;
    let out = geom::dot(geom::sub(d, c), f);
    let k = (front - out).max(0.0);
    [d, [d[0] + f[0] * k, d[1] + f[1] * k]]
}

//! Models of the stations the player places for fire, police and health
//! (`citysim_sim::services`): fire stations, the main fire station, police
//! stations, clinics and hospitals. The same frame and levels of detail as
//! `building_svc`.

use citysim_sim::Facility;

use super::building_gen::{Rect, body, flat_roof, lot_ground};
use super::mesh_util::MeshBuilder;
use super::noise::Stream;
use super::palette;

/// The model of station `facility` on `lot`.
pub(super) fn model(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, facility: Facility, _drive: f32, _door: f32) {
    lot_ground(m, lot, palette::ASPHALT);
    let r = lot.inset(1.0);
    let h = facility.spec().storeys as f32 * 3.4;
    let c = rng.pick(&palette::TOWN_RENDERS);
    body(m, r, 0.0, h, c, palette::ASPHALT, None);
    flat_roof(m, r, h, c, palette::ASPHALT, 0.6);
}

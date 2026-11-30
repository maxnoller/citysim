//! Town terraces: houses joined along the street, drawn by
//! `building_town`. (The houses zone's detached houses and pairs are
//! `building_house`, the slab blocks `building_slab`.)

use super::building_gen::Rect;
use super::mesh_util::MeshBuilder;
use super::noise::Stream;

/// Terraced houses of the town: the full width of the lot, a small front
/// garden behind a low wall, rendered in the town's pastels under a steep
/// red or brown roof, joined to the next lot's (`building_town`); `ends`:
/// `ModelKey::ends`.
pub(super) fn town_terrace(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, ends: u8) {
    let spec = super::building_town::Spec {
        kind: super::building_town::Kind::Terrace,
        storeys,
        ground: super::building_town::Ground::Flats,
        joined: true,
        corner: false,
        left: false,
        open: false,
        free: super::building_com::free_ends(ends),
    };
    super::building_town::build(m, rng, lot, spec);
}

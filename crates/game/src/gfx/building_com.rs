//! Commercial buildings: shops (levels 1-2) and the town centre's houses
//! (a shop, café or office below, flats above, a tiled roof) and rows of
//! perimeter blocks, which `building_town` puts together; offices and the
//! discount market are `building_work`. See `building_gen` for the frame
//! and the levels of detail.

use super::building_gen::{CORNER_LEFT, END_LEFT, END_RIGHT, OPEN_FRONT, Rect};
use super::building_town::{self as town, Ground, Kind, Spec};
use super::mesh_util::MeshBuilder;
use super::noise::Stream;

pub(super) fn shop(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    let spec = Spec {
        kind: Kind::ShopRow,
        storeys,
        ground: Ground::Shop,
        joined: false,
        corner: false,
        left: false,
        open: false,
        free: [false; 2],
    };
    town::build(m, rng, lot, spec);
}

/// A town-centre building: a shop, café or office on the ground floor and
/// `storeys - 1` floors of flats above, under a tiled roof, built to the
/// pavement and joined to its neighbours (turning the corner on a corner
/// lot). `bits`: the model variant's flags (`building_gen::CORNER_LEFT`,
/// `OPEN_FRONT`); `ends`: `ModelKey::ends`.
#[allow(clippy::too_many_arguments)]
pub(super) fn town_house(
    m: &mut MeshBuilder,
    rng: &mut Stream,
    lot: Rect,
    storeys: u32,
    office: bool,
    corner: bool,
    bits: u8,
    ends: u8,
) {
    let spec = Spec {
        kind: Kind::Town,
        storeys: storeys.max(2),
        ground: if office { Ground::Office } else { Ground::Shop },
        joined: true,
        corner,
        left: bits & CORNER_LEFT != 0,
        open: bits & OPEN_FRONT != 0,
        free: free_ends(ends),
    };
    town::build(m, rng, lot, spec);
}

/// A row of a perimeter block of flats: rendered front at the pavement,
/// tall windows in a regular grid, balconies on the courtyard side, a
/// mansard or steep tiled roof; joined to its neighbours, turning the
/// corner on a corner lot.
pub(super) fn block_row(
    m: &mut MeshBuilder,
    rng: &mut Stream,
    lot: Rect,
    storeys: u32,
    corner: bool,
    bits: u8,
    ends: u8,
) {
    let spec = Spec {
        kind: Kind::Block,
        storeys,
        ground: Ground::Flats,
        joined: true,
        corner,
        left: bits & CORNER_LEFT != 0,
        open: false,
        free: free_ends(ends),
    };
    town::build(m, rng, lot, spec);
}

/// A row of shops joined to its neighbours: one storey under a flat roof,
/// or two under a tiled roof.
pub(super) fn shop_row(
    m: &mut MeshBuilder,
    rng: &mut Stream,
    lot: Rect,
    storeys: u32,
    corner: bool,
    bits: u8,
    ends: u8,
) {
    let spec = Spec {
        kind: Kind::ShopRow,
        storeys,
        ground: Ground::Shop,
        joined: true,
        corner,
        left: bits & CORNER_LEFT != 0,
        open: bits & OPEN_FRONT != 0,
        free: free_ends(ends),
    };
    town::build(m, rng, lot, spec);
}

/// Which party walls stand free (left, right) from `ModelKey::ends`.
pub(super) fn free_ends(ends: u8) -> [bool; 2] {
    [ends & END_LEFT != 0, ends & END_RIGHT != 0]
}

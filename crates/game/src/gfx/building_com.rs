//! Commercial buildings: shops (levels 1-2), offices (level 3+), the
//! big-box store with its car park (big level-1 lots), and the town
//! centre's houses (a shop, café or office below, flats above, a tiled
//! roof) and rows of perimeter blocks, which `building_town` puts
//! together. See `building_gen` for the frame and the levels of detail.

use bevy::prelude::*;

use super::building_gen::{
    CORNER_LEFT, Face, OPEN_FRONT, Rect, Win, body, cornice, downpipe, flat_roof, lot_ground, roof_details, spread,
    wrand,
};
use super::building_town::{self as town, Ground, Kind, Spec};
use super::glyphs;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};
use super::props;

/// Lettering on a sign: `text` in the built-in face (`glyphs`) inside
/// `a0..a1` at `b0..b1`, glowing at night; the middle and far models keep a
/// light bar where the words are (the letters are under a pixel there).
#[allow(clippy::too_many_arguments)]
fn lettering(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, b0: f32, b1: f32, off: f32, ink: Color, text: &str) {
    let h = b1 - b0;
    if !m.fine {
        let w = glyphs::width(text, h * 0.7).min(a1 - a0);
        let mid = (a0 + a1) * 0.5;
        m.glow(Glow::Sign, 0.0, |m| {
            f.rect(m, mid - w * 0.5, mid + w * 0.5, b0 + h * 0.3, b1 - h * 0.3, off, ink)
        });
        return;
    }
    glyphs::draw_centred(
        m,
        f.at((a0 + a1) * 0.5, (b0 + b1) * 0.5, off),
        f.u,
        Vec3::Y,
        h * 0.8,
        a1 - a0,
        text,
        ink,
        Some(Glow::Sign),
    );
}

pub(super) fn shop(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    let spec = Spec {
        kind: Kind::ShopRow,
        storeys,
        ground: Ground::Shop,
        joined: false,
        corner: false,
        left: false,
        open: false,
    };
    town::build(m, rng, lot, spec);
}

/// A town-centre building: a shop, café or office on the ground floor and
/// `storeys - 1` floors of flats above, under a tiled roof, built to the
/// pavement and joined to its neighbours (turning the corner on a corner
/// lot). `bits`: the model variant's flags (`building_gen::CORNER_LEFT`,
/// `OPEN_FRONT`).
#[allow(clippy::too_many_arguments)]
pub(super) fn town_house(
    m: &mut MeshBuilder,
    rng: &mut Stream,
    lot: Rect,
    storeys: u32,
    office: bool,
    corner: bool,
    bits: u8,
) {
    let spec = Spec {
        kind: Kind::Town,
        storeys: storeys.max(2),
        ground: if office { Ground::Office } else { Ground::Shop },
        joined: true,
        corner,
        left: bits & CORNER_LEFT != 0,
        open: bits & OPEN_FRONT != 0,
    };
    town::build(m, rng, lot, spec);
}

/// A row of a perimeter block of flats: rendered front at the pavement,
/// tall windows in a regular grid, balconies on the courtyard side, a
/// mansard or steep tiled roof; joined to its neighbours, turning the
/// corner on a corner lot.
pub(super) fn block_row(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, corner: bool, bits: u8) {
    let spec = Spec {
        kind: Kind::Block,
        storeys,
        ground: Ground::Flats,
        joined: true,
        corner,
        left: bits & CORNER_LEFT != 0,
        open: false,
    };
    town::build(m, rng, lot, spec);
}

/// A row of shops joined to its neighbours: one storey under a flat roof,
/// or two under a tiled roof.
pub(super) fn shop_row(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, corner: bool, bits: u8) {
    let spec = Spec {
        kind: Kind::ShopRow,
        storeys,
        ground: Ground::Shop,
        joined: true,
        corner,
        left: bits & CORNER_LEFT != 0,
        open: bits & OPEN_FRONT != 0,
    };
    town::build(m, rng, lot, spec);
}

/// Office block: three facade systems by seed (ribbon windows over
/// spandrel bands; punched windows in stone between pilasters; a curtain
/// wall with mullions and spandrels), a two-storey podium with the upper
/// floors set back on taller blocks, an entrance colonnade with a canopy,
/// a crown or plant screen on the roof.
pub(super) fn office(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    lot_ground(m, lot, palette::PAVING);
    let style = rng.below(3);
    let wall = rng.pick(&palette::OFFICE_WALLS);
    let accent = rng.pick(&palette::ACCENTS);
    let margin = if lot.w() > 12.0 { 1.0 } else { 0.35 };
    let body_r = Rect {
        x0: lot.x0 + margin,
        x1: lot.x1 - margin,
        z0: lot.z0 + margin,
        z1: lot.z1 - margin - 0.4,
    };
    let sh = 3.3;
    let base_h = 4.0;
    // Four floors and up: a two-storey podium over the whole lot with the
    // upper floors set back on top of it.
    let setback = storeys >= 4;
    let low_storeys = if setback { 2 } else { storeys };
    let glass = mix(palette::GLASS, palette::WINDOW, rng.range(0.0, 0.6));
    let mullion = if rng.chance(0.5) {
        palette::METAL_DARK
    } else {
        palette::ROOF_DETAIL
    };
    let brick = style == 1 && rng.chance(0.4);
    let section = |m: &mut MeshBuilder, r: Rect, s0: u32, s1: u32| -> f32 {
        let y0 = if s0 == 0 { 0.0 } else { base_h + (s0 - 1) as f32 * sh };
        let top = base_h + (s1 - 1) as f32 * sh;
        let body_col = if style == 2 { shade(glass, 0.8) } else { wall };
        let finish = if brick { Some(Glow::Brick) } else { None };
        body(m, r, y0, top, body_col, body_col, finish);
        let faces = Face::of(r, 0.0);
        for f in &faces {
            if s0 == 0 {
                // Lobby glass on the ground floor, with mullions.
                f.lit_rect(m, Glow::Shop, 0.5, f.width - 0.5, 0.3, 3.3, 0.04, shade(glass, 0.85));
                if !m.lod {
                    let n = ((f.width - 1.0) / 1.6).floor().max(1.0) as usize;
                    for k in 0..=n {
                        let a = 0.5 + (f.width - 1.0) * k as f32 / n as f32;
                        f.rect(m, a - 0.05, a + 0.05, 0.3, 3.3, 0.05, mullion);
                    }
                    f.rect(m, 0.5, f.width - 0.5, 3.25, 3.4, 0.05, mullion);
                }
            }
            for s in s0.max(1)..s1 {
                let y = base_h + (s - 1) as f32 * sh;
                match style {
                    0 => {
                        // Ribbon windows over spandrel bands.
                        f.lit_rect(m, Glow::Window, 0.3, f.width - 0.3, y + 0.75, y + 2.7, 0.04, glass);
                        if !m.lod {
                            let n = ((f.width - 0.6) / 1.5).floor().max(1.0) as usize;
                            for k in 1..n {
                                let a = 0.3 + (f.width - 0.6) * k as f32 / n as f32;
                                f.rect(m, a - 0.04, a + 0.04, y + 0.75, y + 2.7, 0.05, mullion);
                            }
                            f.ledge(m, 0.2, f.width - 0.2, y + 0.62, y + 0.75, 0.08, shade(wall, 0.92));
                        }
                    }
                    1 => {
                        // Punched windows in a stone or brick facade.
                        let n = ((f.width / 1.7).floor() as usize).max(1);
                        let w = Win {
                            frame: shade(wall, 0.82),
                            glass,
                            sill: Some(palette::STONE),
                            bars: 4,
                            shutters: None,
                        };
                        for a in spread(f.width, n) {
                            f.window_s(m, a, y + 0.8, 0.95, 1.8, &w);
                        }
                    }
                    _ => {
                        // Curtain wall: opaque spandrel panel at each floor.
                        f.rect(m, 0.0, f.width, y - 0.1, y + 0.55, 0.04, shade(mullion, 1.15));
                        // Lit floors (the glass behind reads as windows).
                        f.lit_rect(
                            m,
                            Glow::Window,
                            0.05,
                            f.width - 0.05,
                            y + 0.6,
                            y + sh - 0.15,
                            0.02,
                            glass,
                        );
                    }
                }
            }
            if style == 1 && !m.lod {
                // Pilasters between the bays.
                let n = ((f.width / 1.7).floor() as usize).max(1);
                for k in 0..=n {
                    let a = f.width * k as f32 / n as f32;
                    let y_a = y0.max(base_h - 0.3);
                    f.rect(m, a - 0.12, a + 0.12, y_a - y0 + y0, top - 0.2, 0.06, shade(wall, 1.06));
                }
            }
            if style == 2 {
                let n = ((f.width / 1.5).floor() as usize).max(1);
                for k in 1..n {
                    let a = f.width * k as f32 / n as f32;
                    f.rect(m, a - 0.05, a + 0.05, y0.max(3.4) - y0 + y0, top, 0.05, mullion);
                }
                // Fins (near): shallow vertical blades.
                m.fine_only(|m| {
                    for k in 1..n {
                        let a = f.width * k as f32 / n as f32;
                        f.slab(m, a - 0.03, a + 0.03, y0.max(3.4), top, 0.25, mullion, mullion);
                    }
                });
            }
        }
        top
    };
    let mut top = section(m, body_r, 0, low_storeys);
    let roof_wall = if style == 2 { palette::ROOF_DETAIL } else { wall };
    let upper = if setback { body_r.inset(0.9) } else { body_r };
    if setback {
        flat_roof(m, body_r, top, roof_wall, palette::ROOF_FLAT, 0.4);
        // Planters on the podium roof (near).
        let t = top;
        m.fine_only(|m| {
            for x in [body_r.x0 + 0.5, body_r.x1 - 0.5] {
                m.cuboid2(
                    Vec3::new(x - 0.25, t, body_r.z1 - 0.65),
                    Vec3::new(x + 0.25, t + 0.5, body_r.z1 - 0.3),
                    palette::STONE,
                    shade(palette::STONE, 0.9),
                );
                props::bush(m, Vec3::new(x, t + 0.35, body_r.z1 - 0.47), 0.5, palette::HEDGE, x);
            }
        });
        top = section(m, upper, low_storeys, storeys);
        flat_roof(m, upper, top, roof_wall, palette::ROOF_FLAT, 0.6);
    } else {
        flat_roof(m, body_r, top, roof_wall, palette::ROOF_FLAT, 0.6);
    }
    if style == 1 {
        cornice(m, upper, top - 0.4, 0.3, 0.2, palette::STONE);
    }
    // Entrance: a canopy in the accent colour on columns, revolving door.
    let f = Face::of(body_r, 0.0)[0];
    f.slab(m, f.width * 0.3, f.width * 0.7, 3.5, 3.7, 1.6, accent, accent);
    m.fine_only(|m| {
        for a in [f.width * 0.32, f.width * 0.68] {
            let p = f.at(a, 0.0, 1.4);
            m.cylinder(p, 0.09, 3.5, 8, palette::METAL_DARK, palette::METAL_DARK);
        }
        let c = f.at(f.width * 0.5, 0.0, 0.5);
        f.entrance(m, f.width * 0.5);
        m.cylinder(c, 0.85, 2.4, 10, shade(glass, 0.9), mullion);
        // Company name on the canopy edge.
        let name = names::office_name((wrand(f.at(1.0, 2.0, 0.0)) * 1e6) as u32);
        lettering(
            m,
            &f,
            f.width * 0.36,
            f.width * 0.64,
            3.53,
            3.67,
            1.61,
            palette::WINDOW_FRAME,
            &name,
        );
    });
    if rng.chance(0.5) {
        let crown = Face::of(upper, 0.0);
        for f in &crown {
            f.rect(m, 0.0, f.width, top - 0.7, top - 0.1, 0.06, accent);
        }
    }
    // Plant room with a louvred screen.
    let plant = upper.inset(upper.w().min(upper.d()) * 0.3);
    m.cuboid2(
        Vec3::new(plant.x0, top, plant.z0),
        Vec3::new(plant.x1, top + 1.8, plant.z1),
        shade(wall, 0.85),
        palette::ROOF_DETAIL,
    );
    if !m.lod {
        for pf in Face::of(plant, top) {
            let n = ((pf.width / 0.35) as usize).max(1);
            if m.fine {
                for k in 0..n {
                    let a = (k as f32 + 0.5) * pf.width / n as f32;
                    pf.rect(m, a - 0.04, a + 0.04, 0.2, 1.6, 0.02, shade(wall, 0.7));
                }
            } else {
                pf.rect(m, 0.15, pf.width - 0.15, 0.2, 1.6, 0.02, shade(wall, 0.75));
            }
        }
    }
    let mut rr = upper.inset(0.4);
    rr.z1 = plant.z0 - 0.2;
    if rr.d() > 1.5 {
        roof_details(m, rng, rr, top);
    } else {
        roof_details(m, rng, upper.inset(0.4), top + 1.8);
    }
    if rng.chance(0.4) {
        let c = Vec3::new(plant.x1 - 0.4, top + 1.8, plant.z0 + 0.4);
        m.detail_only(|m| m.cylinder(c, 0.06, 3.5, 4, palette::ROOF_DETAIL, palette::ROOF_DETAIL));
        m.glow(Glow::Always, 0.0, |m| {
            if !m.lod {
                m.cuboid(
                    c + Vec3::new(-0.08, 3.5, -0.08),
                    c + Vec3::new(0.08, 3.65, 0.08),
                    Color::srgb(0.9, 0.1, 0.08),
                )
            }
        });
    }
    // Trees in planters by the entrance (mid).
    if lot.w() > 12.0 && !m.lod {
        for a in [f.width * 0.12, f.width * 0.88] {
            let p = f.at(a, 0.0, 0.9);
            m.cuboid2(
                p - Vec3::new(0.5, 0.0, 0.5),
                p + Vec3::new(0.5, 0.45, 0.5),
                palette::STONE,
                shade(palette::EARTH, 0.6),
            );
            props::garden_tree(m, p + Vec3::Y * 0.4, 0.5, palette::CANOPIES[1], a, 0);
        }
    }
}

/// Big-box store with a car park (commercial, large lot, low level).
pub(super) fn supermarket(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect) {
    lot_ground(m, lot, palette::ASPHALT);
    let wall = rng.pick(&palette::SHOP_WALLS);
    let accent = rng.pick(&palette::ACCENTS);
    let body_r = Rect {
        x0: lot.x0 + 0.8,
        x1: lot.x1 - 0.8,
        z0: lot.z0 + 0.8,
        z1: lot.z0 + lot.d() * 0.55,
    };
    let top = 5.0;
    body(m, body_r, 0.0, top, wall, wall, Some(Glow::Cladding));
    let f = Face::of(body_r, 0.0)[0];
    // A band of the brand colour along the top, the glazed entrance under
    // a deep canopy on posts, a tall sign over it.
    f.rect(m, 0.0, f.width, top - 1.1, top, 0.03, accent);
    f.entrance(m, f.width * 0.5);
    f.lit_rect(
        m,
        Glow::Shop,
        f.width * 0.3,
        f.width * 0.7,
        0.0,
        3.0,
        0.04,
        palette::GLASS,
    );
    f.slab(
        m,
        f.width * 0.28,
        f.width * 0.72,
        3.0,
        3.25,
        2.0,
        shade(wall, 0.9),
        wall,
    );
    if !m.lod {
        let n = 6;
        for k in 0..=n {
            let a = f.width * (0.3 + 0.4 * k as f32 / n as f32);
            f.rect(m, a - 0.05, a + 0.05, 0.0, 3.0, 0.05, palette::METAL_DARK);
        }
        for a in [f.width * 0.29, f.width * 0.71] {
            f.slab(
                m,
                a - 0.08,
                a + 0.08,
                0.0,
                3.0,
                1.9,
                palette::METAL_DARK,
                palette::METAL_DARK,
            );
        }
    }
    f.slab(
        m,
        f.width * 0.35,
        f.width * 0.65,
        top,
        top + 1.2,
        0.2,
        accent,
        shade(accent, 1.1),
    );
    let name = names::shop_name(1, (wrand(f.at(1.0, 2.0, 0.0)) * 1e6) as u32);
    lettering(
        m,
        &f,
        f.width * 0.38,
        f.width * 0.62,
        top + 0.3,
        top + 0.9,
        0.21,
        palette::WINDOW_FRAME,
        &name,
    );
    flat_roof(m, body_r, top, wall, palette::ROOF_FLAT, 0.4);
    roof_details(m, rng, body_r.inset(1.0), top);
    // Car park bays and a few parked cars, lamp posts, a trolley shelter.
    let white = lin(palette::MARKING);
    let bay_z0 = body_r.z1 + 2.2;
    let bay_z1 = lot.z1 - 1.0;
    let n = ((lot.w() - 2.0) / 2.6) as usize;
    for i in 0..=n {
        let x = lot.x0 + 1.0 + i as f32 * 2.6;
        m.quad_up(
            [
                Vec3::new(x - 0.06, 0.05, bay_z0),
                Vec3::new(x + 0.06, 0.05, bay_z0),
                Vec3::new(x + 0.06, 0.05, bay_z1),
                Vec3::new(x - 0.06, 0.05, bay_z1),
            ],
            white,
        );
        if i < n {
            m.spots.push((Vec2::new(x + 1.3, (bay_z0 + bay_z1) * 0.5), Vec2::NEG_Y));
        }
        // (The draws a drawn car used.)
        if i < n && rng.chance(0.55) {
            let _ = rng.chance(0.5);
            m.detail_only(|_| {
                let _ = rng.next_u32();
                let _ = rng.below(8);
            });
        }
    }
    m.fine_only(|m| {
        // Walkway paint in front of the doors.
        flat_patch_lin(
            m,
            f.width * 0.3 + body_r.x0,
            body_r.z1 + 0.2,
            f.width * 0.7 + body_r.x0,
            body_r.z1 + 2.0,
            lin(mix(palette::ASPHALT, palette::MARKING, 0.25)),
        );
        // Trolley shelter.
        let x = body_r.x0 + f.width * 0.15;
        let z = body_r.z1 + 1.2;
        m.cuboid2(
            Vec3::new(x - 1.2, 2.0, z - 0.6),
            Vec3::new(x + 1.2, 2.1, z + 0.6),
            accent,
            accent,
        );
        for dx in [-1.1, 1.1] {
            m.cuboid(
                Vec3::new(x + dx - 0.04, 0.0, z - 0.04),
                Vec3::new(x + dx + 0.04, 2.0, z + 0.04),
                palette::METAL_DARK,
            );
        }
        for k in 0..4 {
            let p = Vec3::new(x - 0.8 + k as f32 * 0.5, 0.0, z);
            m.cuboid(
                p - Vec3::new(0.2, 0.0, 0.35),
                p + Vec3::new(0.2, 0.9, 0.35),
                palette::GUARDRAIL,
            );
        }
    });
    // Lamp posts between the rows.
    if !m.lod {
        let z = (bay_z0 + bay_z1) * 0.5;
        for x in [lot.x0 + lot.w() * 0.25, lot.x0 + lot.w() * 0.75] {
            m.cuboid(
                Vec3::new(x - 0.07, 0.0, bay_z1 + 0.3),
                Vec3::new(x + 0.07, 6.0, bay_z1 + 0.44),
                palette::LAMP,
            );
            m.glow(Glow::Lamp, 0.0, |m| {
                m.cuboid(
                    Vec3::new(x - 0.3, 5.85, bay_z1 + 0.22),
                    Vec3::new(x + 0.3, 6.0, bay_z1 + 0.52),
                    palette::LAMP_GLASS,
                )
            });
            let _ = z;
        }
    }
    downpipe(m, body_r.x0 + 0.15, body_r.z1 + 0.06, top);
}

fn flat_patch_lin(m: &mut MeshBuilder, x0: f32, z0: f32, x1: f32, z1: f32, c: [f32; 4]) {
    m.quad_up(
        [
            Vec3::new(x0, 0.055, z0),
            Vec3::new(x1, 0.055, z0),
            Vec3::new(x1, 0.055, z1),
            Vec3::new(x0, 0.055, z1),
        ],
        c,
    );
}

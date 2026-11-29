//! Offices and the discount market (commercial buildings at the edge of
//! the centre; the town centre's shops are `building_com`).
//!
//! * Office (level 3+): a modest block with a flat roof. Most have ribbon
//!   windows over spandrel bands (glass in panes lit one by one at night),
//!   a ground floor of glass, a canopy over the entrance and the firm's
//!   name in letters over it, a set-back top floor on some; a few are
//!   older rendered buildings with punched windows in stone surrounds, a
//!   cornice and a flat or low hipped roof. No glass towers.
//! * Discount market (big level-1 lots): a low box with a flat roof, a
//!   glazed front under a deep canopy on columns, its invented name in big
//!   letters on the fascia and on a pylon by the car park.

use bevy::prelude::*;

use super::building_gen::{
    Face, Rect, Roof, Win, body, cornice, downpipe, flat_patch, lot_ground, pitched, roof_details, spread,
};
use super::building_house::tree_in;
use super::glyphs;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};

/// Letters on face `f` inside `a0..a1` at heights `b0..b1`, `off` out from
/// the wall, glowing at night; the middle model keeps a bar where the words
/// are (the letters are under a pixel there), the distant one nothing.
#[allow(clippy::too_many_arguments)]
pub(super) fn letters(
    m: &mut MeshBuilder,
    f: &Face,
    a0: f32,
    a1: f32,
    b0: f32,
    b1: f32,
    off: f32,
    ink: Color,
    text: &str,
) {
    let h = b1 - b0;
    if m.lod {
        return;
    }
    if !m.fine {
        let w = glyphs::width(text, h * 0.8).min(a1 - a0);
        let mid = (a0 + a1) * 0.5;
        m.glow(Glow::Sign, 0.0, |m| {
            f.rect(
                m,
                mid - w * 0.5,
                mid + w * 0.5,
                b0 + h * 0.25,
                b1 - h * 0.25,
                off,
                mix(ink, Color::WHITE, 0.15),
            )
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

/// Light render and concrete panels of a post-war office.
const PANELS: [Color; 5] = [
    Color::srgb_u32(0xF0EEE8),
    Color::srgb_u32(0xE2E1DC),
    Color::srgb_u32(0xD8D2C4),
    Color::srgb_u32(0xC9CBC8),
    Color::srgb_u32(0xE9E2D2),
];

/// Office block of `storeys` on `lot` (see the module).
pub(super) fn office(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    lot_ground(m, lot, palette::PAVING);
    let old = rng.chance(0.35);
    let wall = if old {
        rng.pick(&[
            palette::EDGE_PASTELS[0],
            palette::EDGE_PASTELS[1],
            palette::EDGE_PASTELS[2],
            palette::OFFICE_WALLS[2],
            palette::OFFICE_WALLS[5],
            palette::TOWN_RENDERS[0],
        ])
    } else {
        rng.pick(&PANELS)
    };
    let glass = mix(palette::WINDOW, palette::GLASS, rng.range(0.0, 0.4));
    let frame = if rng.chance(0.6) {
        palette::ANTHRACITE
    } else {
        palette::WINDOW_FRAME
    };
    let sign = rng.pick(&palette::FIRM_SIGNS);
    let attic = !old && storeys >= 4 && rng.chance(0.55);
    let hipped = old && rng.chance(0.5);
    let trees = rng.chance(0.6);
    let name_seed = rng.next_u32();
    let wide = lot.w() > 12.0;
    let margin = if wide { 1.0 } else { 0.5 };
    let r = Rect {
        x0: lot.x0 + margin,
        x1: lot.x1 - margin,
        z0: lot.z0 + 0.6,
        z1: lot.z1 - 2.2,
    };
    let sh = 3.3;
    let ground = 3.8;
    let main = if attic { storeys - 1 } else { storeys };
    let top = ground + (main - 1) as f32 * sh;
    body(m, r, 0.0, top, wall, palette::ROOF_FLAT, None);
    let faces = Face::of(r, 0.0);
    let door_a = faces[0].width * 0.5;
    for (fi, f) in faces.iter().enumerate() {
        // Ground floor.
        if old {
            // A stone base and punched windows.
            if !m.lod {
                f.rect(m, -0.02, f.width + 0.02, 0.0, 0.9, 0.03, shade(palette::STONE, 0.85));
            }
            let n = ((f.width / 2.1).floor() as usize).max(1);
            let w = Win {
                frame,
                glass,
                sill: Some(palette::STONE),
                bars: 1,
                shutters: None,
            };
            for a in spread(f.width, n) {
                if fi == 0 && (a - door_a).abs() < 1.3 {
                    continue;
                }
                f.window_s(m, a, 1.0, 1.2, 1.9, &w);
            }
        } else {
            band(
                m,
                f,
                0.3,
                3.2,
                glass,
                frame,
                if fi == 0 { Glow::Shop } else { Glow::Window },
                fi == 0,
                door_a,
            );
        }
        for s in 1..main {
            let y = ground + (s - 1) as f32 * sh;
            if old {
                let n = ((f.width / 2.1).floor() as usize).max(1);
                let w = Win {
                    frame,
                    glass,
                    sill: Some(palette::STONE),
                    bars: 1,
                    shutters: None,
                };
                for a in spread(f.width, n) {
                    f.window_s(m, a, y + 0.85, 1.15, 1.65, &w);
                }
            } else {
                band(m, f, y + 0.95, y + 2.55, glass, frame, Glow::Window, false, 0.0);
                // The sill of the band (mid).
                if !m.lod {
                    f.ledge(m, 0.0, f.width, y + 0.85, y + 0.95, 0.1, shade(wall, 0.9));
                }
            }
        }
    }
    let f = faces[0];
    // The entrance: glass doors, a canopy, the name over it.
    f.lit_rect(
        m,
        Glow::Shop,
        door_a - 1.0,
        door_a + 1.0,
        0.0,
        2.5,
        0.06,
        shade(glass, 0.9),
    );
    f.entrance(m, door_a);
    let name = names::office_name(name_seed);
    if old {
        // A stone portal and the name on a stone band over it.
        f.slab(
            m,
            door_a - 1.35,
            door_a + 1.35,
            0.0,
            3.0,
            0.15,
            palette::STONE,
            palette::STONE,
        );
        f.lit_rect(
            m,
            Glow::Shop,
            door_a - 0.9,
            door_a + 0.9,
            0.0,
            2.5,
            0.17,
            shade(glass, 0.9),
        );
        letters(m, &f, door_a - 2.6, door_a + 2.6, 3.15, 3.6, 0.04, sign, &name);
        cornice(m, r, top - 0.45, 0.3, 0.22, palette::STONE);
    } else {
        f.slab(
            m,
            door_a - 1.6,
            door_a + 1.6,
            2.7,
            2.9,
            1.6,
            palette::ANTHRACITE,
            shade(palette::ANTHRACITE, 1.2),
        );
        letters(
            m,
            &f,
            door_a - 1.6,
            door_a + 1.6,
            2.72,
            2.88,
            1.61,
            palette::WINDOW_FRAME,
            &name,
        );
        // The name in letters on the parapet too.
        let lw = (f.width * 0.7).min(7.5);
        letters(
            m,
            &f,
            door_a - lw * 0.5,
            door_a + lw * 0.5,
            top - 0.6,
            top + 0.3,
            0.04,
            sign,
            &name,
        );
    }
    m.fine_only(|m| {
        f.rect(m, door_a - 0.03, door_a + 0.03, 0.0, 2.5, 0.08, palette::METAL_DARK);
        f.slab(
            m,
            door_a - 1.2,
            door_a + 1.2,
            0.0,
            0.15,
            0.9,
            palette::STONE,
            palette::STONE,
        );
    });
    // The roof.
    if hipped {
        pitched(
            m,
            r,
            top,
            r.d() * 0.22,
            &Roof {
                along_x: true,
                hip: true,
                over: 0.45,
                color: rng.pick(&palette::EDGE_ROOFS),
                wall,
                finish: Glow::Roof,
            },
        );
    } else {
        rng.next_u32();
        // A parapet band and a coping.
        for f in &faces {
            f.rect(m, -0.01, f.width + 0.01, top - 0.2, top + 0.4, 0.02, shade(wall, 0.92));
        }
        if !m.lod {
            m.cuboid2(
                Vec3::new(r.x0 - 0.05, top + 0.4, r.z0 - 0.05),
                Vec3::new(r.x1 + 0.05, top + 0.48, r.z1 + 0.05),
                palette::STONE,
                palette::STONE,
            );
        }
    }
    let mut roof_top = top;
    if attic {
        // A set-back top floor of glass and dark panels.
        let a = Rect {
            x0: r.x0 + 1.2,
            x1: r.x1 - 1.2,
            z0: r.z0 + 1.0,
            z1: r.z1 - 1.8,
        };
        let at = top + sh;
        body(m, a, top, at, palette::ANTHRACITE, palette::ROOF_FLAT, None);
        for af in Face::of(a, top).iter() {
            band(
                m,
                af,
                0.3,
                sh - 0.5,
                glass,
                palette::ANTHRACITE,
                Glow::Window,
                false,
                0.0,
            );
        }
        roof_top = at;
    }
    if !hipped {
        let rr = if attic {
            Rect {
                x0: r.x0 + 1.6,
                x1: r.x1 - 1.6,
                z0: r.z0 + 1.4,
                z1: r.z1 - 2.2,
            }
        } else {
            r.inset(0.6)
        };
        roof_details(m, rng, rr, roof_top);
    } else {
        let mut scratch = MeshBuilder::new();
        roof_details(&mut scratch, rng, r, top);
    }
    // The forecourt: paving, a tree or two, bicycle stands (near).
    if trees && wide {
        tree_in(m, rng, lot, Vec2::new(lot.x0 + 1.6, lot.z1 - 1.2), 0.45);
        tree_in(m, rng, lot, Vec2::new(lot.x1 - 1.6, lot.z1 - 1.2), 0.45);
    } else {
        for _ in 0..8 {
            rng.next_u32();
        }
    }
    m.fine_only(|m| {
        let x = r.x0 + door_a + 2.3;
        if x + 1.6 < lot.x1 {
            for k in 0..4 {
                let c = Vec3::new(x + k as f32 * 0.45, 0.0, lot.z1 - 1.0);
                m.cuboid(
                    c - Vec3::new(0.02, 0.0, 0.3),
                    c + Vec3::new(0.02, 0.75, 0.3),
                    palette::METAL_DARK,
                );
            }
        }
    });
    downpipe(m, r.x0 + 0.12, r.z1 + 0.06, top);
}

/// A band of windows on face `f` from `b0` to `b1`: panes of glass about
/// 2.7 m wide, each lit on its own at night, mullions between them (and
/// in them, near). With `door`, the panes leave room at `door_a`.
#[allow(clippy::too_many_arguments)]
fn band(
    m: &mut MeshBuilder,
    f: &Face,
    b0: f32,
    b1: f32,
    glass: Color,
    frame: Color,
    glow: Glow,
    door: bool,
    door_a: f32,
) {
    let (a0, a1) = (0.25, f.width - 0.25);
    let n = (((a1 - a0) / 2.7).round() as usize).max(1);
    let pw = (a1 - a0) / n as f32;
    for k in 0..n {
        let (p0, p1) = (a0 + pw * k as f32 + 0.06, a0 + pw * (k + 1) as f32 - 0.06);
        if door && p1 > door_a - 1.1 && p0 < door_a + 1.1 {
            // Panes either side of the doors.
            for (q0, q1) in [(p0, door_a - 1.15), (door_a + 1.15, p1)] {
                if q1 - q0 > 0.4 {
                    f.lit_rect(m, glow, q0, q1, b0, b1, 0.04, glass);
                }
            }
            continue;
        }
        f.lit_rect(m, glow, p0, p1, b0, b1, 0.04, glass);
        if !m.lod {
            f.rect(m, p1, p1 + 0.12, b0, b1, 0.035, frame);
        }
        m.fine_only(|m| {
            let mid = (p0 + p1) * 0.5;
            f.rect(m, mid - 0.03, mid + 0.03, b0, b1, 0.05, frame);
            f.rect(m, p0, p1, b1 - 0.04, b1, 0.05, frame);
        });
    }
}

/// Invented names of discount markets (no real chain).
const MARKETS: [&str; 8] = [
    "PREISWERK",
    "KORBLAND",
    "FRISCHHOF",
    "FELDMARKT",
    "GRÜNKORB",
    "MARKTWERK",
    "TAGESKORB",
    "LINDENMARKT",
];

/// A discount market's colours: (fascia, letters).
const MARKET_COLOURS: [(u32, u32); 5] = [
    (0x1F4E9C, 0xF4D03F),
    (0xC8322B, 0xFFFFFF),
    (0x2E7D4F, 0xFFFFFF),
    (0xE07A1F, 0x1F2A44),
    (0x2A4F7A, 0xFFFFFF),
];

/// The name of a discount market from a seed.
pub(super) fn market_name(seed: u32) -> &'static str {
    MARKETS[(super::noise::hash(seed ^ 0x3c6e_f372) as usize) % MARKETS.len()]
}

/// Discount market with its car park on `lot` (see the module).
pub(super) fn market(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect) {
    lot_ground(m, lot, palette::ASPHALT);
    let (fascia, ink) = rng.pick(&MARKET_COLOURS);
    let (fascia, ink) = (Color::srgb_u32(fascia), Color::srgb_u32(ink));
    let wall = rng.pick(&[
        Color::srgb_u32(0xE4E4E0),
        Color::srgb_u32(0xD6D8D8),
        Color::srgb_u32(0xEDE7DA),
    ]);
    let name = market_name(rng.next_u32());
    let left = rng.chance(0.5);
    let r = Rect {
        x0: lot.x0 + 0.6,
        x1: lot.x1 - 0.6,
        z0: lot.z0 + 0.6,
        z1: lot.z0 + lot.d() * 0.5 + 0.25,
    };
    let top = 5.2;
    m.surface(Glow::Cladding, |m| {
        m.cuboid2(
            Vec3::new(r.x0, 0.0, r.z0),
            Vec3::new(r.x1, top, r.z1),
            wall,
            palette::ROOF_FLAT,
        )
    });
    let f = Face::of(r, 0.0)[0];
    // The glazed front: the entrance end glass, the rest a dark plinth band
    // with the fascia over it all.
    let (g0, g1) = if left {
        (0.4, f.width * 0.62)
    } else {
        (f.width * 0.38, f.width - 0.4)
    };
    f.lit_rect(m, Glow::Shop, g0, g1, 0.0, 3.4, 0.04, palette::GLASS);
    if !m.lod {
        let n = ((g1 - g0) / 1.5).round().max(1.0) as usize;
        for k in 0..=n {
            let a = g0 + (g1 - g0) * k as f32 / n as f32;
            f.rect(m, a - 0.05, a + 0.05, 0.0, 3.4, 0.05, palette::ANTHRACITE);
        }
        f.rect(m, g0, g1, 3.35, 3.5, 0.05, palette::ANTHRACITE);
    }
    let door = if left { g0 + 1.6 } else { g1 - 1.6 };
    f.entrance(m, door);
    // Fascia along the top in the market's colour, the name on it.
    f.rect(m, -0.02, f.width + 0.02, top - 1.3, top + 0.3, 0.05, fascia);
    letters(
        m,
        &f,
        f.width * 0.15,
        f.width * 0.85,
        top - 1.15,
        top + 0.15,
        0.08,
        ink,
        name,
    );
    // A deep canopy over the glazed front on slim columns.
    f.slab(
        m,
        g0 - 0.3,
        g1 + 0.3,
        3.6,
        3.85,
        2.2,
        shade(wall, 0.9),
        shade(palette::ROOF_FLAT, 1.05),
    );
    if !m.lod {
        let n = ((g1 - g0) / 4.0).round().max(1.0) as usize;
        for k in 0..=n {
            let a = g0 + (g1 - g0) * k as f32 / n as f32;
            let p = f.at(a, 0.0, 2.0);
            m.cylinder(p, 0.1, 3.6, 6, palette::ANTHRACITE, palette::ANTHRACITE);
        }
    }
    // A low roof edge all round.
    for side in Face::of(r, 0.0) {
        side.rect(
            m,
            -0.02,
            side.width + 0.02,
            top - 0.25,
            top + 0.3,
            0.03,
            shade(wall, 0.85),
        );
    }
    roof_details(m, rng, r.inset(1.2), top);
    // The car park: bays in rows across the front, the name on a pylon.
    let white = lin(palette::MARKING);
    let bay_z0 = r.z1 + 2.4;
    let bay_z1 = lot.z1 - 0.3;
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
        if i < n && i != if left { n - 1 } else { 0 } {
            m.spots.push((Vec2::new(x + 1.3, (bay_z0 + bay_z1) * 0.5), Vec2::NEG_Y));
        }
    }
    // The walkway in front of the glass, marked.
    flat_patch(
        m,
        Rect {
            x0: r.x0,
            x1: r.x1,
            z0: r.z1,
            z1: r.z1 + 2.3,
        },
        0.05,
        palette::PAVERS,
    );
    // The pylon at the car park's corner (where no bay is).
    let px = if left { lot.x1 - 2.3 } else { lot.x0 + 2.3 };
    let pz = lot.z1 - 1.6;
    m.cuboid2(
        Vec3::new(px - 0.15, 0.0, pz - 0.15),
        Vec3::new(px + 0.15, 4.2, pz + 0.15),
        palette::ANTHRACITE,
        palette::ANTHRACITE,
    );
    m.cuboid2(
        Vec3::new(px - 1.0, 4.2, pz - 0.2),
        Vec3::new(px + 1.0, 6.0, pz + 0.2),
        fascia,
        shade(fascia, 1.1),
    );
    let pf = Face::of(
        Rect {
            x0: px - 1.0,
            x1: px + 1.0,
            z0: pz - 0.2,
            z1: pz + 0.2,
        },
        0.0,
    )[0];
    letters(m, &pf, 0.1, 1.9, 4.8, 5.4, 0.02, ink, name);
    m.fine_only(|m| {
        // A trolley shelter beside the doors.
        let x = r.x0 + if left { g1 + 2.2 } else { g0 - 2.2 };
        let z = r.z1 + 1.4;
        m.cuboid2(
            Vec3::new(x - 1.2, 2.0, z - 0.6),
            Vec3::new(x + 1.2, 2.1, z + 0.6),
            fascia,
            fascia,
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
        // Lamps over the car park.
        for x in [lot.x0 + lot.w() * 0.3, lot.x0 + lot.w() * 0.7] {
            m.cuboid(
                Vec3::new(x - 0.06, 0.0, bay_z1 + 0.1),
                Vec3::new(x + 0.06, 6.0, bay_z1 + 0.25),
                palette::LAMP,
            );
            m.glow(Glow::Lamp, 0.0, |m| {
                m.cuboid(
                    Vec3::new(x - 0.3, 5.85, bay_z1 + 0.05),
                    Vec3::new(x + 0.3, 6.0, bay_z1 + 0.35),
                    palette::LAMP_GLASS,
                )
            });
        }
    });
    downpipe(m, r.x0 + 0.15, r.z1 + 0.06, top);
}

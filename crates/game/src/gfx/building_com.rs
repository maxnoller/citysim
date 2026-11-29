//! Commercial buildings: shops (levels 1-2) and the town centre's houses
//! (a shop, café or office below, flats above, a tiled roof); offices and
//! the discount market are `building_work`. See `building_gen` for the
//! frame and the levels of detail.

use bevy::prelude::*;

use super::building_gen::{
    Face, Rect, Roof, Win, body, cornice, downpipe, flat_roof, lot_ground, pitched, roof_details, spread, wrand,
};
use super::glyphs;
use super::lot_props;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::Stream;
use super::palette::{self, mix, shade};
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

/// A striped shop awning on face `f` from `a0` to `a1`, top at `y`,
/// sloping out `out` metres; scalloped valance near.
#[allow(clippy::too_many_arguments)]
fn awning(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, y: f32, out: f32, color: Color, stripes: bool) {
    let drop = 0.45;
    let light = mix(color, palette::WINDOW_FRAME, 0.85);
    let n = if stripes && !m.lod {
        ((a1 - a0) / 0.45).round().max(1.0) as usize
    } else {
        1
    };
    let w = (a1 - a0) / n as f32;
    for i in 0..n {
        let (s0, s1) = (a0 + w * i as f32, a0 + w * (i + 1) as f32);
        let c = if stripes && i % 2 == 1 { light } else { color };
        let p = [
            f.at(s0, y, 0.05),
            f.at(s1, y, 0.05),
            f.at(s1, y - drop, out),
            f.at(s0, y - drop, out),
        ];
        m.quad(p[3], p[2], p[1], p[0], c);
        m.quad(p[0], p[1], p[2], p[3], shade(c, 0.6));
        // Valance.
        let v = shade(c, 0.88);
        let vh = 0.25;
        m.quad(p[3], p[2], p[2] - Vec3::Y * vh, p[3] - Vec3::Y * vh, v);
        m.quad(p[2], p[3], p[3] - Vec3::Y * vh, p[2] - Vec3::Y * vh, v);
        if m.fine {
            // Scallop: a little triangle under each stripe.
            let mid = (p[2] + p[3]) * 0.5 - Vec3::Y * (vh + 0.1);
            m.tri_facing(p[3] - Vec3::Y * vh, p[2] - Vec3::Y * vh, mid, f.n, v);
        }
    }
    if !m.lod {
        // Side cheeks.
        for s in [a0, a1] {
            let q = [f.at(s, y, 0.05), f.at(s, y - drop, out), f.at(s, y - drop - 0.25, out)];
            m.tri_facing(
                q[0],
                q[1],
                q[2],
                f.u * if s == a0 { -1.0 } else { 1.0 },
                shade(color, 0.8),
            );
        }
    }
}

/// What a shop sells, for the display out front (near).
#[derive(Clone, Copy, PartialEq)]
enum Trade {
    Cafe,
    Grocer,
    Florist,
    Fashion,
    Bakery,
    Hardware,
}

pub(super) fn shop(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    shopfront(m, rng, lot, storeys, Front::default());
}

/// How a building with a shop front is finished: the town centre's have a
/// pitched tiled roof over flats; some have an office on the ground floor
/// (no awning, no goods out front). The look's parameters live here so a
/// later restyle changes them without touching the rules.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Front {
    pub pitched: bool,
    pub office: bool,
    /// Joined to its neighbours: the full width of the lot, at its front
    /// (the building line is the back of the pavement).
    pub joined: bool,
    /// On a corner lot: the full depth of the lot too, fronts on both
    /// sides, a hipped roof.
    pub corner: bool,
    /// Flats on the ground floor too (a row of a perimeter block of flats).
    pub flats: bool,
}

/// A town-centre building: a shop, café or office on the ground floor and
/// `storeys - 1` floors of flats above, under a pitched tiled roof, built to
/// the pavement and joined to its neighbours (turning the corner on a
/// corner lot).
pub(super) fn town_house(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, office: bool, corner: bool) {
    let f = Front {
        pitched: true,
        office,
        joined: true,
        corner,
        flats: false,
    };
    shopfront(m, rng, lot, storeys.max(2), f);
}

/// A row of a perimeter block of flats: four or five storeys of rendered
/// front at the pavement, tall windows in a regular grid, balconies on the
/// courtyard side, a steep tiled roof; joined to its neighbours, turning the
/// corner on a corner lot.
pub(super) fn block_row(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, corner: bool) {
    let f = Front {
        pitched: true,
        office: false,
        joined: true,
        corner,
        flats: true,
    };
    shopfront(m, rng, lot, storeys, f);
}

/// A row of shops (flat roofs) joined to its neighbours.
pub(super) fn shop_row(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, corner: bool) {
    let f = Front {
        joined: true,
        corner,
        ..Front::default()
    };
    shopfront(m, rng, lot, storeys, f);
}

fn shopfront(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, opts: Front) {
    lot_ground(m, lot, palette::PAVING);
    // The town centre is rendered in pastels with brick as an accent; plain
    // shops keep their own walls.
    let brick = rng.chance(if opts.pitched { 0.12 } else { 0.3 });
    let wall = if brick {
        rng.pick(&palette::BRICKS)
    } else if opts.pitched {
        rng.pick(&palette::TOWN_RENDERS)
    } else {
        let w = rng.pick(&palette::SHOP_WALLS);
        mix(w, rng.pick(&palette::HOUSE_WALLS), rng.range(0.0, 0.5))
    };
    let finish = brick.then_some(Glow::Brick);
    let accent = rng.pick(&palette::ACCENTS);
    let trade = [
        Trade::Cafe,
        Trade::Grocer,
        Trade::Florist,
        Trade::Fashion,
        Trade::Bakery,
        Trade::Hardware,
    ][rng.below(6) as usize];
    let name_seed = rng.next_u32();
    let sign_text = if opts.office {
        names::office_name(name_seed)
    } else {
        names::shop_name(trade as u32, name_seed)
    };
    let margin = 0.5;
    // (The draw is made whatever the ground floor, so an office below keeps
    // the door where a shop would have it.)
    let maybe_cafe = rng.chance(0.25);
    let cafe = !opts.office && !opts.flats && lot.d() >= 8.0 && (trade == Trade::Cafe || maybe_cafe);
    let front = if opts.joined {
        0.25
    } else if cafe {
        2.6
    } else {
        0.9
    };
    let side = if opts.joined { 0.0 } else { margin };
    let mut body_r = Rect {
        x0: lot.x0 + side,
        x1: lot.x1 - side,
        z0: lot.z0 + margin + rng.range(0.0, 1.0).min(lot.d() - front - 6.0).max(0.0),
        z1: lot.z1 - front,
    };
    if opts.joined && !opts.corner {
        // A row building is 12-14 m deep at most; its garden or the
        // courtyard lies behind.
        body_r.z0 = body_r.z0.max(body_r.z1 - 13.0);
    }
    if opts.corner {
        body_r.z0 = lot.z0 + 0.25;
    }
    if cafe {
        lot_props::cafe_seating(m, rng, body_r.x0, body_r.x1, lot.z1 - 1.25, accent);
    }
    let ground_h = 3.6;
    let sh = 3.1;
    let top = ground_h + (storeys - 1) as f32 * sh;
    body(m, body_r, 0.0, top, wall, wall, finish);
    let faces = Face::of(body_r, 0.0);
    let f = faces[0];
    let mut door = f.width * 0.5;
    if opts.flats {
        // Flats on the ground floor too: a stone plinth, a door in the
        // middle, windows like the floors above.
        f.rect(m, 0.0, f.width, 0.0, 0.6, 0.03, palette::STONE);
        f.entrance(m, door);
    } else {
        // Shop front: a timber surround (pilasters and a fascia) in the accent
        // or a dark colour, stall riser, big glass with mullions, the door.
        let surround = if rng.chance(0.5) {
            shade(accent, 0.75)
        } else {
            mix(palette::METAL_DARK, accent, 0.25)
        };
        let fascia_y = 3.05;
        f.rect(m, 0.15, f.width - 0.15, 0.0, fascia_y + 0.5, 0.025, surround);
        f.rect(m, 0.35, f.width - 0.35, 0.0, 0.45, 0.035, shade(surround, 0.8));
        f.lit_rect(m, Glow::Shop, 0.4, f.width - 0.4, 0.45, 2.9, 0.04, palette::GLASS);
        door = f.width * rng.range(0.25, 0.75);
        f.entrance(m, door);
        f.rect(m, door - 0.6, door + 0.6, 0.0, 2.5, 0.06, shade(palette::GLASS, 0.75));
        for a in spread(f.width - 0.8, 3) {
            f.rect(m, 0.4 + a - 0.04, 0.4 + a + 0.04, 0.45, 2.9, 0.06, surround);
        }
        m.fine_only(|m| {
            // Transom bar, the door's frame and handle, a display shelf.
            f.rect(m, 0.4, f.width - 0.4, 2.35, 2.42, 0.06, surround);
            f.rect(m, door - 0.62, door + 0.62, 2.5, 2.56, 0.07, surround);
            for x in [door - 0.62, door + 0.56] {
                f.rect(m, x, x + 0.06, 0.0, 2.5, 0.07, surround);
            }
            f.rect(m, door + 0.35, door + 0.4, 0.9, 1.3, 0.08, palette::GUARDRAIL);
            // Goods in the window: a row of coloured blocks behind the glass.
            let mut a = 0.6;
            while a < f.width - 0.6 {
                if (a - door).abs() > 0.8 {
                    let c = rng_color(wrand(f.at(a, 0.5, 0.0)));
                    f.rect(
                        m,
                        a,
                        a + 0.32,
                        0.5,
                        0.5 + 0.25 + 0.5 * wrand(f.at(a, 1.0, 0.0)),
                        0.041,
                        c,
                    );
                }
                a += 0.5;
            }
            // Pilaster capitals.
            for a in [0.15, f.width - 0.45] {
                f.slab(m, a, a + 0.3, fascia_y - 0.1, fascia_y + 0.05, 0.12, surround, surround);
            }
        });
        // Awning: striped on some.
        let stripes = rng.chance(0.55);
        if !opts.office && !(cafe && rng.chance(0.4)) {
            awning(
                m,
                &f,
                0.3,
                f.width - 0.3,
                3.0,
                if opts.joined { 0.95 } else { 1.3 },
                accent,
                stripes,
            );
        }
        // Fascia sign with lettering (glows at night).
        let sign_y = if storeys == 1 { top - 0.75 } else { fascia_y };
        let board = if rng.chance(0.5) { accent } else { surround };
        f.slab(
            m,
            0.35,
            f.width - 0.35,
            sign_y,
            sign_y + 0.5,
            0.1,
            board,
            shade(board, 1.1),
        );
        lettering(
            m,
            &f,
            f.width * 0.18,
            f.width * 0.82,
            sign_y + 0.12,
            sign_y + 0.38,
            0.11,
            palette::WINDOW_FRAME,
            &sign_text,
        );
        // A hanging sign on a bracket (near).
        let hang = rng.chance(0.5);
        m.fine_only(|m| {
            if hang {
                let a = if door > f.width * 0.5 { 0.5 } else { f.width - 0.5 };
                f.slab(
                    m,
                    a - 0.03,
                    a + 0.03,
                    3.65,
                    3.7,
                    0.85,
                    palette::METAL_DARK,
                    palette::METAL_DARK,
                );
                let p = f.at(a, 3.05, 0.65);
                m.cuboid2(
                    p - Vec3::new(0.03, 0.0, 0.0) + f.u * 0.0 - f.n * 0.0,
                    p + Vec3::new(0.03, 0.55, 0.0) + f.n * 0.0,
                    accent,
                    accent,
                );
                m.box_yaw(
                    p,
                    Vec3::new(0.06, 0.55, 0.5),
                    if f.n.z.abs() > 0.5 {
                        std::f32::consts::FRAC_PI_2
                    } else {
                        0.0
                    },
                    accent,
                    accent,
                );
            }
        });
    }
    // Upper floors.
    let win = Win {
        frame: palette::WINDOW_FRAME,
        glass: palette::GLASS,
        sill: Some(if brick || opts.pitched {
            palette::STONE
        } else {
            shade(wall, 0.88)
        }),
        bars: [0, 2, 3][rng.below(3) as usize],
        shutters: None,
    };
    for (fi, f) in faces.iter().enumerate() {
        let per = ((f.width / 2.2).floor() as usize).clamp(1, 6);
        // Flats from the ground floor up (a gap for the front door).
        let first = if opts.flats { 0 } else { 1 };
        for s in first..storeys {
            let base = if s == 0 {
                1.0
            } else {
                ground_h + (s - 1) as f32 * sh + 0.8
            };
            for a in spread(f.width, per) {
                if s == 0 && fi == 0 && (a - door).abs() < 1.0 {
                    continue;
                }
                // Tall windows on the town's rows.
                let h = if opts.pitched { 1.75 } else { 1.45 };
                f.window_s(m, a, base, 1.0, h, &win);
                // Balconies over the courtyard or garden.
                if opts.joined && fi == 2 && s >= 1 && (a as i32 + s as i32) % 2 == 0 {
                    f.slab(
                        m,
                        a - 0.8,
                        a + 0.8,
                        base - 0.9,
                        base - 0.75,
                        1.1,
                        palette::STONE,
                        palette::STONE,
                    );
                    f.rect(m, a - 0.8, a + 0.8, base - 0.75, base + 0.15, 1.1, palette::METAL_DARK);
                }
            }
        }
        // A corner building's side is a front too: shop windows below.
        if opts.corner && !opts.flats && (fi == 1 || fi == 3) {
            f.lit_rect(m, Glow::Shop, 0.6, f.width - 0.6, 0.45, 2.9, 0.04, palette::GLASS);
        }
        if fi > 0 && storeys == 1 {
            f.lit_rect(
                m,
                Glow::Shop,
                0.6,
                f.width - 0.6,
                1.0,
                2.2,
                0.03,
                shade(palette::GLASS, 0.9),
            );
        }
        // Back door for deliveries.
        if fi == 2 && !m.lod {
            f.rect(m, 0.8, 1.8, 0.0, 2.2, 0.03, shade(palette::INDUSTRY_ROOF, 1.1));
        }
    }
    if opts.pitched {
        // Flats under a steep tiled roof: the ridge along the street,
        // mostly gabled, a stone band under the eaves.
        cornice(m, body_r, top - 0.3, 0.2, 0.12, palette::STONE);
        let rise = body_r.d().min(12.0) * 0.5 * rng.range(1.0, 1.3);
        let hip = opts.corner || rng.chance(0.2);
        pitched(
            m,
            body_r,
            top,
            rise,
            &Roof {
                along_x: true,
                hip,
                over: 0.3,
                color: rng.pick(&palette::TOWN_ROOFS),
                wall,
                finish: Glow::Roof,
            },
        );
    } else {
        if storeys > 1 {
            cornice(
                m,
                body_r,
                top - 0.3,
                0.25,
                0.15,
                if brick { palette::STONE } else { shade(wall, 0.92) },
            );
        }
        flat_roof(m, body_r, top, wall, palette::ROOF_FLAT, 0.45);
        roof_details(m, rng, body_r.inset(0.3), top);
    }
    downpipe(m, body_r.x0 + 0.12, body_r.z1 + 0.06, top);
    // Bollards / planters on the pavement.
    if rng.chance(0.5) {
        for a in [0.6, f.width - 0.6] {
            let c = f.at(a, 0.0, 0.5);
            props::bush(m, c.with_y(0.25), 0.7, palette::HEDGE, a);
            m.cuboid(
                Vec3::new(c.x - 0.4, 0.0, c.z - 0.3),
                Vec3::new(c.x + 0.4, 0.4, c.z + 0.3),
                shade(palette::PAVING, 0.8),
            );
        }
    } else if !cafe && !opts.office {
        // The trade's display out front (near).
        let seed = rng.f();
        m.fine_only(|m| display(m, &f, trade, door, seed));
    }
}

fn rng_color(r: f32) -> Color {
    let c = [
        Color::srgb_u32(0xE0564A),
        Color::srgb_u32(0xF2B33D),
        Color::srgb_u32(0x3FA66B),
        Color::srgb_u32(0x2F8FCB),
        Color::srgb_u32(0xF7F1E5),
        Color::srgb_u32(0xB07CD8),
    ];
    c[((r * c.len() as f32) as usize).min(c.len() - 1)]
}

/// Goods set out in front of a shop (near only).
fn display(m: &mut MeshBuilder, f: &Face, trade: Trade, door: f32, seed: f32) {
    let (a0, a1) = if door > f.width * 0.5 {
        (0.6, door - 1.0)
    } else {
        (door + 1.0, f.width - 0.6)
    };
    if a1 - a0 < 1.0 {
        return;
    }
    match trade {
        Trade::Grocer => {
            // Crates of fruit on a stand.
            let stand = Color::srgb_u32(0x8A6A4A);
            f.slab(m, a0, a1, 0.0, 0.7, 0.7, stand, shade(stand, 1.1));
            let mut a = a0 + 0.05;
            let mut k = 0;
            while a < a1 - 0.4 {
                let c = [
                    Color::srgb_u32(0xE0564A),
                    Color::srgb_u32(0xF2B33D),
                    Color::srgb_u32(0x6FAE3E),
                    Color::srgb_u32(0xE88A3A),
                ][k % 4];
                f.slab(m, a, a + 0.4, 0.7, 0.85, 0.65, Color::srgb_u32(0xB89263), c);
                a += 0.45;
                k += 1;
            }
        }
        Trade::Florist => {
            let mut a = a0 + 0.2;
            let mut k = 0;
            while a < a1 - 0.2 {
                let p = f.at(a, 0.0, 0.45);
                m.cylinder(p, 0.15, 0.35, 6, Color::srgb_u32(0x5C6670), Color::srgb_u32(0x3B4046));
                let c = [
                    Color::srgb_u32(0xE86A8A),
                    Color::srgb_u32(0xF2C94C),
                    Color::srgb_u32(0xB07CD8),
                    Color::srgb_u32(0xF7F1E5),
                ][(k + (seed * 4.0) as usize) % 4];
                props::blob(m, p + Vec3::Y * 0.5, Vec3::new(0.2, 0.18, 0.2), c, a);
                a += 0.4;
                k += 1;
            }
        }
        Trade::Fashion | Trade::Bakery => {
            // A sandwich board.
            let p = f.at((a0 + a1) * 0.5, 0.0, 0.7);
            let c = if trade == Trade::Bakery {
                Color::srgb_u32(0x2A2D31)
            } else {
                palette::WINDOW_FRAME
            };
            m.box_yaw(
                p,
                Vec3::new(0.55, 0.9, 0.12),
                if f.n.z.abs() > 0.5 {
                    0.0
                } else {
                    std::f32::consts::FRAC_PI_2
                },
                c,
                c,
            );
        }
        Trade::Hardware => {
            // Stacked goods: buckets and a ladder against the wall.
            let mut a = a0 + 0.2;
            while a < a1 - 0.2 {
                let p = f.at(a, 0.0, 0.35);
                m.cylinder(p, 0.16, 0.3, 6, Color::srgb_u32(0x2F8FCB), Color::srgb_u32(0x26282B));
                a += 0.45;
            }
            f.slab(
                m,
                a1 - 0.5,
                a1 - 0.45,
                0.0,
                2.2,
                0.15,
                Color::srgb_u32(0xC9CCCF),
                Color::srgb_u32(0xC9CCCF),
            );
            f.slab(
                m,
                a1 - 0.1,
                a1 - 0.05,
                0.0,
                2.2,
                0.15,
                Color::srgb_u32(0xC9CCCF),
                Color::srgb_u32(0xC9CCCF),
            );
        }
        Trade::Cafe => {}
    }
}

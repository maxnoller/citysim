//! Models of the schools (`citysim_sim::services::education`), in the look of a made-up country German in its bones:
//!
//! * Primary school (`PrimarySchool`): a school house of about 1900 (Wilhelminian) across the front of the lot, in
//!   ochre or cream render or red brick with stone trim, on a stone plinth: tall windows in a regular grid with stone
//!   surrounds, a projecting centre bay over the entrance with its own gable (the year it was built in it, a round
//!   window), the school's name over the door, a steep red tiled hipped roof with chimneys and a ridge turret with
//!   clocks and a bell under a green copper cap. Behind it the fenced schoolyard: plane trees with benches round them,
//!   hopscotch and a ring painted on the ground, a climbing frame, and a low gym hall (Turnhalle) of the same brick or
//!   render with tall windows. A low wall with iron railings along the street, gates at the door and the drive, the
//!   name on a board at the gate, bicycle stands along the side.
//! * Secondary school (`SecondarySchool`): a three- or four-storey block of the 1960s-70s across the front, render
//!   with ribbon windows over coloured spandrel panels, a glazed entrance under a deep canopy, a stair tower; the old
//!   school house of 1900 behind (two storeys, the same as a primary school's, its ridge turret), a gym hall with a
//!   band of high windows, a small sports pitch with goals and a two-lane sprint track, the forecourt with a bicycle
//!   shelter and trees.
//! * College (`College`): a campus. The main hall to the street, either neoclassical (sandstone render, a portico
//!   of columns under a pediment, a low hipped roof) or of the 1960s (white, ribbon windows, a tall glazed entrance
//!   hall under a thin roof slab); two wings back from its ends, a lawn quad between them with paths crossing to a
//!   round bed and trees, the library closing the quad (brick with tall slit windows), a forecourt of lawns and
//!   trees, a car park at the drive, the name on a stone slab at the gate.
//!
//! The same frame and levels of detail as `building_svc`: the lot centred on the origin, the front towards `+z`, the
//! whole lot the model's; every level draws the same random numbers (all at the start of each model). Only the main
//! entrance is recorded as a door.

use bevy::prelude::*;
use citysim_sim::Facility;

use super::building_civic::{canopy, disc, glass_entrance, plain, ribbon, roof_plant, window_row};
use super::building_facade::{self as fa, Band, Head, Hole, WinStyle, front_door, stack, window};
use super::building_gen::{
    Face, Rect, Win, body, cornice, flat_patch, flat_roof, hedge, lot_ground, pitched_roof, spread,
};
use super::building_work::letters;
use super::mesh_util::{Glow, MeshBuilder};
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};
use super::{names, props, road_geom};

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// Renders of the old school houses: ochre, cream, sand, a pale yellow.
const OLD_RENDERS: [Color; 4] = [c(0xDDBE84), c(0xE9DAB2), c(0xD6B27A), c(0xEDE0BC)];
/// Their brick: red and a darker red-brown.
const OLD_BRICKS: [Color; 3] = [c(0xA4513C), c(0x9A4A38), c(0xB0604A)];
/// Stone trim: sandstone, a pale limestone, a grey-yellow.
const OLD_TRIMS: [Color; 3] = [c(0xE6D7B4), c(0xEDE6D4), c(0xD5C9A6)];
/// Red tiles.
const OLD_ROOFS: [Color; 3] = [c(0xA4462F), c(0xB25A3C), c(0x8E3F2E)];
/// Painted doors of old schools: green, oxblood, blue-grey.
const OLD_DOORS: [Color; 3] = [c(0x3E5F48), c(0x6E2E2A), c(0x4A5A6A)];
/// Green copper of a turret's cap.
const VERDIGRIS: Color = c(0x6FA595);
/// A turret's boarding (slate grey) and the gold of a finial.
const SLATE: Color = c(0x50585E);
const GOLD: Color = c(0xC9A23A);
const WHITE: Color = c(0xF3F1EA);
const INK: Color = c(0x23262A);
/// Renders of the post-war school blocks.
const NEW_RENDERS: [Color; 4] = [c(0xEEEBE3), c(0xE6E2D8), c(0xDDDCD5), c(0xEAE3D3)];
/// Their spandrel panels: the 1970s' orange, brown, olive and blue.
const SPANDRELS: [Color; 4] = [c(0xD0743A), c(0x8A5A3A), c(0x7F8A45), c(0x4F7FA0)];
/// The college's sandstone and the white of its post-war hall.
const SANDSTONE: [Color; 3] = [c(0xE3D3B0), c(0xD9C49A), c(0xEADFC6)];
/// A school yard's asphalt and its painted games, an artificial pitch, a track.
const YARD: Color = c(0x6E6F70);
const PAINT: Color = c(0xF2EFE6);
const PAINTS: [Color; 4] = [c(0xE8C33A), c(0x4F9FD8), c(0xE0603F), c(0x5DB86A)];
const TURF: Color = c(0x4E9A4A);
const TRACK: Color = c(0xB4523E);
/// Railings and mesh fences: cast iron, green steel.
const IRON: Color = c(0x2E3236);
const FENCE_GREEN: Color = c(0x3D5E48);
/// The enamel board at a school's gate.
const BOARD: Color = c(0x1E4E86);
/// A bell, the steel and the timber of a climbing frame, the earth of a bed.
const BRONZE: Color = c(0x8C6A3A);
const STEEL: Color = c(0x9AA1A6);
const WOOD: Color = c(0x9C7650);
const BED: Color = c(0x8A6A4A);

/// The old school house's raised ground floor and storey height.
const PLINTH_H: f32 = 1.1;
const OLD_STOREY: f32 = 3.9;
/// The post-war block's storey height.
const NEW_STOREY: f32 = 3.4;

/// The models of the schools (`building_svc::model` sends them here).
pub(super) fn model(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, facility: Facility, drive: f32, door: f32) {
    match facility {
        Facility::PrimarySchool => primary(m, rng, lot, drive, door),
        Facility::SecondarySchool => secondary(m, rng, lot, drive, door),
        Facility::College => college(m, rng, lot, drive, door),
        _ => super::building_civic::model(m, rng, lot, facility, drive, door),
    }
}

// ------------------------------------------------------------------------------------------------ parts

/// What an old school house looks like (drawn at the start of a model).
#[derive(Debug, Clone, Copy)]
struct Old {
    wall: Color,
    brick: bool,
    trim: Color,
    plinth: Color,
    roof: Color,
    leaf: Color,
    year: u32,
}

fn old_style(rng: &mut Stream) -> Old {
    let brick = rng.chance(0.45);
    let render = rng.pick(&OLD_RENDERS);
    let bricks = rng.pick(&OLD_BRICKS);
    let trim = rng.pick(&OLD_TRIMS);
    let roof = rng.pick(&OLD_ROOFS);
    let leaf = rng.pick(&OLD_DOORS);
    let year = 1884 + rng.below(28);
    Old {
        wall: if brick { bricks } else { render },
        brick,
        trim,
        plinth: mix(trim, palette::ANTHRACITE, 0.4),
        roof,
        leaf,
        year,
    }
}

impl Old {
    fn finish(&self) -> Option<Glow> {
        self.brick.then_some(Glow::Brick)
    }

    fn win(&self) -> WinStyle {
        WinStyle {
            frame: palette::WINDOW_FRAME,
            glass: palette::TOWN_GLASS,
            surround: Some(self.trim),
            sill: self.trim,
            reveal: shade(self.wall, 0.88),
            bars: 2,
        }
    }
}

/// An old school house on `r` (see the module): `storeys` over a raised plinth, its entrance in a projecting centre
/// bay at `door` (x) on the front when given (recorded as the door when `record`), `name` over it, a ridge turret
/// when `turret`. Returns the ridge's height.
#[allow(clippy::too_many_arguments)]
fn old_house(
    m: &mut MeshBuilder,
    o: &Old,
    r: Rect,
    storeys: u32,
    door: Option<f32>,
    record: bool,
    name: &str,
    turret: bool,
) -> f32 {
    let doors_before = m.doors.len();
    let eave = PLINTH_H + storeys as f32 * OLD_STOREY;
    let win = o.win();
    let bands = [
        Band::new(0.0, PLINTH_H, o.plinth, None),
        Band::new(PLINTH_H, eave, o.wall, o.finish()),
    ];
    let bay = door.map(|d| {
        let hw = 3.2f32.min(r.w() * 0.25);
        let x = d.clamp(r.x0 + hw + 1.0, r.x1 - hw - 1.0);
        Rect {
            x0: x - hw,
            x1: x + hw,
            z0: r.z1 - 0.4,
            z1: r.z1 + 0.5,
        }
    });
    for (i, f) in Face::of(r, 0.0).iter().enumerate() {
        let mut holes: Vec<Hole> = Vec::new();
        let n = (((f.width - 1.6) / 2.7).floor() as usize).max(1);
        for a in spread(f.width - 1.6, n) {
            let a = a + 0.8;
            let x = f.at(a, 0.0, 0.0).x;
            if i == 0 && bay.is_some_and(|b| x > b.x0 - 0.9 && x < b.x1 + 0.9) {
                continue;
            }
            for s in 0..storeys {
                let b = PLINTH_H + 0.85 + s as f32 * OLD_STOREY;
                let head = if s == 0 { Head::Keystone } else { Head::Hood };
                window(m, f, &mut holes, a, b, 1.2, 2.3, &win, head);
            }
            // A cellar window in the plinth.
            m.detail_only(|m| f.rect(m, a - 0.42, a + 0.42, 0.3, 0.75, 0.02, shade(o.plinth, 0.45)));
        }
        fa::wall(m, f, 0.0, f.width, &bands, &holes);
        trims(m, o, f, storeys, eave);
    }
    cornice(m, r, eave - 0.32, 0.32, 0.22, o.trim);
    let rise = (r.w().min(r.d()) * 0.5 * 1.1).min(6.0);
    let along_x = r.w() >= r.d();
    pitched_roof(m, r, eave, rise, along_x, true, 0.45, o.roof, o.wall);
    let ridge = eave + rise;
    // Chimneys on the ridge.
    let half = ((r.w() - r.d()).abs() * 0.5).max(0.0);
    if half > 1.5 {
        for s in [-1.0f32, 1.0] {
            let (x, z) = if along_x {
                (r.cx() + s * half * 0.75, r.cz())
            } else {
                (r.cx(), r.cz() + s * half * 0.75)
            };
            stack(m, x, z, ridge - 1.0, ridge + 1.1, o.wall, o.brick);
        }
    }
    if let Some(b) = bay {
        centre_bay(m, o, r, b, door.unwrap_or(b.cx()), storeys, eave, name);
    }
    if turret {
        ridge_turret(m, Vec3::new(r.cx(), ridge, r.cz()), o);
    }
    if !record {
        m.doors.truncate(doors_before);
    }
    ridge
}

/// The quoins, string courses and plinth ledge of an old school house's face `f`.
fn trims(m: &mut MeshBuilder, o: &Old, f: &Face, storeys: u32, eave: f32) {
    if m.lod {
        return;
    }
    for s in 0..storeys {
        let y = PLINTH_H + s as f32 * OLD_STOREY;
        f.ledge(m, -0.04, f.width + 0.04, y - 0.16, y, 0.08, o.trim);
    }
    // Quoins at the corners: stone blocks, alternately long and short (near), a strip in the middle model.
    if m.fine {
        let mut y = PLINTH_H;
        let mut k = 0;
        while y < eave - 0.4 {
            let l = if k % 2 == 0 { 0.55 } else { 0.32 };
            for (a0, a1) in [(0.0, l), (f.width - l, f.width)] {
                f.rect(m, a0, a1, y, y + 0.3, 0.025, o.trim);
            }
            y += 0.36;
            k += 1;
        }
    } else {
        for (a0, a1) in [(0.0, 0.45), (f.width - 0.45, f.width)] {
            f.rect(m, a0, a1, PLINTH_H, eave - 0.3, 0.02, mix(o.trim, o.wall, 0.25));
        }
    }
}

/// The centre bay of an old school house: the entrance with the name over it, a group of windows above, a gable with
/// a round window and the year.
#[allow(clippy::too_many_arguments)]
fn centre_bay(m: &mut MeshBuilder, o: &Old, r: Rect, b: Rect, door: f32, storeys: u32, eave: f32, name: &str) {
    let win = o.win();
    let faces = Face::of(b, 0.0);
    let bands = [
        Band::new(0.0, PLINTH_H, o.plinth, None),
        Band::new(PLINTH_H, eave, o.wall, o.finish()),
    ];
    for (i, f) in faces.iter().enumerate() {
        if i == 2 {
            continue;
        }
        let mut holes: Vec<Hole> = Vec::new();
        if i == 0 {
            let da = (door - b.x0).clamp(1.3, b.w() - 1.3);
            front_door(m, f, &mut holes, da, 1.9, 2.7, o.leaf, o.trim, o.wall);
            // The steps up to it (the ground floor is raised).
            m.detail_only(|m| {
                for (k, out) in [(0usize, 1.3f32), (1, 0.95), (2, 0.6)] {
                    let y = 0.16 * (k + 1) as f32;
                    f.slab(m, da - 1.5, da + 1.5, y - 0.16, y, out, o.plinth, shade(o.trim, 0.95));
                }
            });
            for s in 1..storeys {
                let y = PLINTH_H + 0.85 + s as f32 * OLD_STOREY;
                for k in [-1.0f32, 0.0, 1.0] {
                    window(
                        m,
                        f,
                        &mut holes,
                        b.w() * 0.5 + k * 1.55,
                        y,
                        1.0,
                        2.35,
                        &win,
                        Head::Plain,
                    );
                }
            }
        }
        fa::wall(m, f, 0.0, f.width, &bands, &holes);
        if i == 0 {
            trims(m, o, f, storeys, eave);
            // A stone panel over the door with the name.
            let y = PLINTH_H + OLD_STOREY - 1.05;
            f.slab_out(m, 0.35, f.width - 0.35, y, y + 0.72, 0.0, 0.06, o.trim);
            carved(
                m,
                f,
                0.5,
                f.width - 0.5,
                y + 0.12,
                y + 0.6,
                0.065,
                shade(o.trim, 0.45),
                name,
            );
            // Pilasters either side of the door.
            if !m.lod {
                let da = (door - b.x0).clamp(1.3, b.w() - 1.3);
                for a in [da - 1.45, da + 1.45] {
                    f.slab_out(m, a - 0.2, a + 0.2, PLINTH_H * 0.3, y - 0.05, 0.0, 0.12, o.trim);
                }
            }
        }
    }
    for f in [faces[0], faces[1], faces[3]] {
        f.ledge(m, -0.04, f.width + 0.04, eave - 0.32, eave, 0.22, o.trim);
    }
    // The gable: a pitched roof along z from the main roof's ridge line to the bay's front.
    let rise = b.w() * 0.5 * 1.35;
    let g = Rect { z0: r.cz(), ..b };
    pitched_roof(m, g, eave, rise, false, false, 0.35, o.roof, o.wall);
    let f = faces[0];
    // A round window in a stone ring, the year under it.
    disc(m, &f, b.w() * 0.5, eave + rise * 0.48, 0.62, 0.02, 12, o.trim);
    m.glow(Glow::Window, 0.37, |m| {
        disc(
            m,
            &f,
            b.w() * 0.5,
            eave + rise * 0.48,
            0.45,
            0.03,
            12,
            palette::TOWN_GLASS,
        )
    });
    if !m.lod {
        f.ledge(m, 0.2, f.width - 0.2, eave + 0.05, eave + 0.2, 0.1, o.trim);
    }
    carved(
        m,
        &f,
        b.w() * 0.5 - 1.2,
        b.w() * 0.5 + 1.2,
        eave + 0.32,
        eave + 0.82,
        0.03,
        shade(o.trim, 0.55),
        &o.year.to_string(),
    );
}

/// A ridge turret (Dachreiter) whose foot is at `c` on the ridge: a slate-hung lantern with a clock on each side, an
/// open belfry with its bell, a green copper cap and a gilt finial.
fn ridge_turret(m: &mut MeshBuilder, c: Vec3, o: &Old) {
    let s = 0.8;
    let base = Rect {
        x0: c.x - s,
        x1: c.x + s,
        z0: c.z - s,
        z1: c.z + s,
    };
    let (y0, y1) = (c.y - 1.4, c.y + 1.5);
    body(m, base, y0, y1, SLATE, SLATE, Some(Glow::Siding));
    for f in Face::of(base, 0.0) {
        let cy = y1 - 0.8;
        disc(m, &f, s, cy, 0.56, 0.03, 12, o.trim);
        disc(m, &f, s, cy, 0.48, 0.04, 12, WHITE);
        m.detail_only(|m| {
            // The hands: ten to two... a quarter past eight, whatever: a long one up, a short one to the side.
            f.rect(m, s - 0.03, s + 0.03, cy, cy + 0.4, 0.05, INK);
            f.rect(m, s, s + 0.3, cy - 0.03, cy + 0.03, 0.052, INK);
        });
    }
    // The belfry: a floor, four posts, a bell between them.
    let (b0, b1) = (y1, y1 + 1.35);
    m.cuboid(
        Vec3::new(base.x0 - 0.08, b0, base.z0 - 0.08),
        Vec3::new(base.x1 + 0.08, b0 + 0.12, base.z1 + 0.08),
        o.trim,
    );
    for (x, z) in [
        (base.x0, base.z0),
        (base.x1 - 0.18, base.z0),
        (base.x0, base.z1 - 0.18),
        (base.x1 - 0.18, base.z1 - 0.18),
    ] {
        m.cuboid(Vec3::new(x, b0, z), Vec3::new(x + 0.18, b1, z + 0.18), WHITE);
    }
    m.detail_only(|m| {
        m.cone(Vec3::new(c.x, b0 + 0.35, c.z), 0.36, 0.7, 8, BRONZE, 0.0);
    });
    m.cuboid(
        Vec3::new(base.x0 - 0.1, b1, base.z0 - 0.1),
        Vec3::new(base.x1 + 0.1, b1 + 0.16, base.z1 + 0.1),
        o.trim,
    );
    // The cap: a bell-shaped copper roof (two cones) and a spike.
    let top = b1 + 0.16;
    m.cone(Vec3::new(c.x, top, c.z), 1.2, 0.9, 8, VERDIGRIS, 0.0625);
    m.cylinder(Vec3::new(c.x, top + 0.5, c.z), 0.36, 0.5, 8, VERDIGRIS, VERDIGRIS);
    m.cone(Vec3::new(c.x, top + 1.0, c.z), 0.42, 1.7, 8, VERDIGRIS, 0.0625);
    m.fine_only(|m| {
        m.cylinder(Vec3::new(c.x, top + 2.6, c.z), 0.035, 0.9, 4, GOLD, GOLD);
        props::blob(m, Vec3::new(c.x, top + 3.05, c.z), Vec3::splat(0.12), GOLD, 0.0);
    });
}

/// A low gym hall (Turnhalle) on `r` of the old school's brick or render: tall windows along its long sides, a
/// gabled roof, a door on the side `door_face` (0 front .. 3 left, `Face::of`'s order; not recorded).
fn turnhalle(m: &mut MeshBuilder, o: &Old, r: Rect, door_face: usize) {
    let eave = 5.4;
    body(m, r, 0.0, eave, o.wall, o.wall, o.finish());
    let along_x = r.w() >= r.d();
    pitched_roof(
        m,
        r,
        eave,
        (r.w().min(r.d()) * 0.5 * 0.55).min(3.0),
        along_x,
        false,
        0.4,
        o.roof,
        o.wall,
    );
    let win = Win {
        frame: palette::WINDOW_FRAME,
        glass: palette::TOWN_GLASS,
        sill: Some(o.trim),
        bars: 2,
        shutters: None,
    };
    for (i, f) in Face::of(r, 0.0).iter().enumerate() {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 0.6, 0.02, o.plinth);
        if !m.lod {
            f.ledge(m, -0.03, f.width + 0.03, eave - 0.3, eave, 0.15, o.trim);
        }
        let long = (f.n.z.abs() > 0.5) == along_x;
        if long {
            let n = (((f.width - 1.4) / 2.4).floor() as usize).max(1);
            for a in spread(f.width - 1.4, n) {
                let a = a + 0.7;
                f.window_s(m, a, 2.2, 1.3, 2.5, &win);
                m.detail_only(|m| disc(m, f, a, 4.7, 0.66, 0.035, 8, o.trim));
                m.glow(Glow::Window, super::building_gen::wrand(f.at(a, 4.6, 0.0)), |m| {
                    disc(m, f, a, 4.7, 0.52, 0.045, 8, palette::TOWN_GLASS)
                });
            }
        } else {
            // A round window in the gable end.
            disc(m, f, f.width * 0.5, eave + 0.9, 0.5, 0.03, 10, o.trim);
        }
        if i == door_face {
            let a = f.width * 0.5;
            f.rect(m, a - 1.0, a + 1.0, 0.0, 2.5, 0.04, o.leaf);
            if !m.lod {
                f.rect(m, a - 1.15, a + 1.15, 0.0, 2.65, 0.02, o.trim);
                f.slab(
                    m,
                    a - 1.4,
                    a + 1.4,
                    2.65,
                    2.85,
                    0.9,
                    palette::ANTHRACITE,
                    shade(o.roof, 0.9),
                );
            }
        }
    }
}

/// An iron railing from `a` to `b` on a wall `y0` high: posts, rails (not far), bars (near).
fn railing(m: &mut MeshBuilder, a: Vec2, b: Vec2, y0: f32, h: f32) {
    let len = a.distance(b);
    if len < 0.2 {
        return;
    }
    let n = (len / 2.4).ceil().max(1.0) as usize;
    for i in 0..=n {
        let p = a.lerp(b, i as f32 / n as f32);
        m.cuboid(
            Vec3::new(p.x - 0.05, y0, p.y - 0.05),
            Vec3::new(p.x + 0.05, y0 + h + 0.08, p.y + 0.05),
            IRON,
        );
    }
    m.detail_only(|m| {
        let (lo, hi) = (a.min(b), a.max(b));
        for y in [y0 + 0.12, y0 + h - 0.08] {
            m.cuboid(
                Vec3::new(lo.x - 0.02, y, lo.y - 0.02),
                Vec3::new(hi.x + 0.02, y + 0.05, hi.y + 0.02),
                IRON,
            );
        }
        m.fine_only(|m| {
            let k = (len / 0.14) as usize;
            for i in 0..k {
                let p = a.lerp(b, (i as f32 + 0.5) / k as f32);
                m.cuboid(
                    Vec3::new(p.x - 0.012, y0, p.y - 0.012),
                    Vec3::new(p.x + 0.012, y0 + h, p.y + 0.012),
                    IRON,
                );
            }
        });
    });
}

/// A low wall from `a` to `b` (brick or render, a stone coping) with an iron railing on it.
fn front_wall(m: &mut MeshBuilder, o: &Old, a: Vec2, b: Vec2) {
    if a.distance(b) < 0.3 {
        return;
    }
    let (lo, hi) = (a.min(b) - Vec2::splat(0.15), a.max(b) + Vec2::splat(0.15));
    let wall = |m: &mut MeshBuilder| m.cuboid(Vec3::new(lo.x, 0.0, lo.y), Vec3::new(hi.x, 0.55, hi.y), o.wall);
    match o.finish() {
        Some(k) => m.surface(k, wall),
        None => wall(m),
    }
    m.cuboid2(
        Vec3::new(lo.x - 0.04, 0.55, lo.y - 0.04),
        Vec3::new(hi.x + 0.04, 0.63, hi.y + 0.04),
        o.trim,
        o.trim,
    );
    railing(m, a, b, 0.63, 1.05);
}

/// A gate pier at `p` (stone, a cap with a ball near).
fn pier(m: &mut MeshBuilder, o: &Old, p: Vec2) {
    m.cuboid2(
        Vec3::new(p.x - 0.28, 0.0, p.y - 0.28),
        Vec3::new(p.x + 0.28, 1.75, p.y + 0.28),
        o.trim,
        shade(o.trim, 1.05),
    );
    m.detail_only(|m| {
        m.cuboid(
            Vec3::new(p.x - 0.34, 1.75, p.y - 0.34),
            Vec3::new(p.x + 0.34, 1.86, p.y + 0.34),
            shade(o.trim, 0.92),
        );
        m.fine_only(|m| props::blob(m, Vec3::new(p.x, 2.0, p.y), Vec3::splat(0.16), o.trim, 0.0));
    });
}

/// A green welded-mesh fence round a school yard from `a` to `b`: posts, rails (not far), the bars (near).
fn mesh_fence(m: &mut MeshBuilder, a: Vec2, b: Vec2, h: f32) {
    let len = a.distance(b);
    if len < 0.3 {
        return;
    }
    let n = (len / 2.5).ceil().max(1.0) as usize;
    for i in 0..=n {
        let p = a.lerp(b, i as f32 / n as f32);
        m.cuboid(
            Vec3::new(p.x - 0.04, 0.0, p.y - 0.04),
            Vec3::new(p.x + 0.04, h, p.y + 0.04),
            FENCE_GREEN,
        );
    }
    let dir = (b - a) / len;
    let nn = Vec3::new(-dir.y, 0.0, dir.x);
    m.detail_only(|m| {
        let (lo, hi) = (a.min(b), a.max(b));
        for y in [0.15, h * 0.5, h - 0.06] {
            m.cuboid(
                Vec3::new(lo.x - 0.015, y, lo.y - 0.015),
                Vec3::new(hi.x + 0.015, y + 0.04, hi.y + 0.015),
                FENCE_GREEN,
            );
        }
        m.fine_only(|m| {
            let k = (len / 0.2) as usize;
            for i in 0..k {
                let p = a.lerp(b, (i as f32 + 0.5) / k as f32);
                let (l, r) = (p - dir * 0.012, p + dir * 0.012);
                let q = [
                    Vec3::new(l.x, 0.05, l.y),
                    Vec3::new(r.x, 0.05, r.y),
                    Vec3::new(r.x, h, r.y),
                    Vec3::new(l.x, h, l.y),
                ];
                m.quad_facing(q, nn, FENCE_GREEN);
                m.quad_facing(q, -nn, FENCE_GREEN);
            }
        });
    });
}

/// A mesh fence round `r` but for the gaps `(x0, x1)` in its front (`+z`) side.
fn fence_round(m: &mut MeshBuilder, r: Rect, gaps: &[(f32, f32)], h: f32, front: bool) {
    let (p0, p1, p2, p3) = (
        Vec2::new(r.x0, r.z1),
        Vec2::new(r.x1, r.z1),
        Vec2::new(r.x1, r.z0),
        Vec2::new(r.x0, r.z0),
    );
    mesh_fence(m, p1, p2, h);
    mesh_fence(m, p2, p3, h);
    mesh_fence(m, p3, p0, h);
    if front {
        let mut x = r.x0;
        for &(g0, g1) in gaps {
            mesh_fence(m, Vec2::new(x, r.z1), Vec2::new(g0.max(x), r.z1), h);
            x = g1;
        }
        mesh_fence(m, Vec2::new(x.min(r.x1), r.z1), p1, h);
    }
}

/// A plane tree at `base` (`s` 1: about 9 m): a mottled trunk, a wide crown. Its crown reaches `3.8 s` round it.
fn plane_tree(m: &mut MeshBuilder, base: Vec3, s: f32, yaw: f32) {
    let bark = c(0xB9B39C);
    let canopy = mix(palette::CANOPIES[0], palette::CANOPIES[1], 0.5);
    m.cylinder(base, 0.24 * s, 3.6 * s, 6, bark, bark);
    m.fine_only(|m| {
        for k in 0..3 {
            let y = (0.7 + k as f32 * 0.95) * s;
            m.cylinder(base + Vec3::Y * y, 0.255 * s, 0.38 * s, 6, c(0x8D8B6C), c(0x8D8B6C));
        }
    });
    let at = base + Vec3::Y * 5.6 * s;
    let r = Vec3::new(3.3, 2.4, 3.1) * s;
    if m.lod {
        props::octa_blob(m, at, r, canopy, yaw);
    } else {
        props::crown(m, at, r, canopy, yaw);
    }
}

/// Paint on the ground over `r` (a line, a box).
fn paint(m: &mut MeshBuilder, r: Rect, y: f32, col: Color) {
    flat_patch(m, r, y, col);
}

/// The outline of `r` in lines `t` wide.
fn outline(m: &mut MeshBuilder, r: Rect, t: f32, y: f32, col: Color) {
    for q in [
        Rect { z1: r.z0 + t, ..r },
        Rect { z0: r.z1 - t, ..r },
        Rect { x1: r.x0 + t, ..r },
        Rect { x0: r.x1 - t, ..r },
    ] {
        paint(m, q, y, col);
    }
}

/// A painted ring round `c` (radii `r0`..`r1`).
fn ring(m: &mut MeshBuilder, c: Vec2, r0: f32, r1: f32, y: f32, col: Color, n: usize) {
    let l = lin(col);
    for k in 0..n {
        let (t0, t1) = (
            k as f32 / n as f32 * std::f32::consts::TAU,
            (k + 1) as f32 / n as f32 * std::f32::consts::TAU,
        );
        let p = |t: f32, r: f32| Vec3::new(c.x + r * t.cos(), y, c.y + r * t.sin());
        m.quad_up([p(t0, r0), p(t1, r0), p(t1, r1), p(t0, r1)], l);
    }
}

/// Hopscotch painted from `p` along `+x` (not far; the numbers near): 1, 2, 3, then 4-5 side by side, 6, 7-8, and
/// the half round of heaven.
fn hopscotch(m: &mut MeshBuilder, p: Vec2) {
    m.detail_only(|m| {
        let s = 0.6;
        let y = 0.07;
        let cells: [(f32, f32, &str); 8] = [
            (0.0, 0.0, "1"),
            (1.0, 0.0, "2"),
            (2.0, 0.0, "3"),
            (3.0, -0.5, "4"),
            (3.0, 0.5, "5"),
            (4.0, 0.0, "6"),
            (5.0, -0.5, "7"),
            (5.0, 0.5, "8"),
        ];
        for (k, &(i, j, num)) in cells.iter().enumerate() {
            let r = Rect {
                x0: p.x + i * s,
                x1: p.x + (i + 1.0) * s,
                z0: p.y + (j - 0.5) * s,
                z1: p.y + (j + 0.5) * s,
            };
            if k % 3 == 1 {
                paint(m, r.inset(0.06), y - 0.004, mix(PAINTS[k % 4], YARD, 0.45));
            }
            outline(m, r, 0.05, y, PAINT);
            m.fine_only(|m| {
                super::glyphs::draw_centred(
                    m,
                    Vec3::new(r.cx(), y + 0.003, r.cz()),
                    Vec3::NEG_Z,
                    Vec3::NEG_X,
                    0.3,
                    0.4,
                    num,
                    PAINT,
                    None,
                );
            });
        }
        // Heaven: a half round beyond the last pair.
        let c = Vec2::new(p.x + 6.0 * s, p.y);
        let l = lin(PAINT);
        let n = 8;
        for k in 0..n {
            let t = |k: usize| -std::f32::consts::FRAC_PI_2 + k as f32 / n as f32 * std::f32::consts::PI;
            let q = |t: f32, r: f32| Vec3::new(c.x + r * t.cos(), y, c.y + r * t.sin());
            m.quad_up(
                [q(t(k), s - 0.05), q(t(k + 1), s - 0.05), q(t(k + 1), s), q(t(k), s)],
                l,
            );
        }
    });
}

/// A climbing frame at `c`: a cube of bars (not far), a slide down one side.
fn climbing_frame(m: &mut MeshBuilder, c: Vec2) {
    let (h, s) = (2.2, 1.2);
    for (x, z) in [(-s, -s), (s, -s), (-s, s), (s, s)] {
        m.cuboid(
            Vec3::new(c.x + x - 0.05, 0.0, c.y + z - 0.05),
            Vec3::new(c.x + x + 0.05, h, c.y + z + 0.05),
            PAINTS[2],
        );
    }
    m.detail_only(|m| {
        for y in [0.7, 1.4, h - 0.05] {
            for (a, b) in [
                (Vec2::new(-s, -s), Vec2::new(s, -s)),
                (Vec2::new(-s, s), Vec2::new(s, s)),
                (Vec2::new(-s, -s), Vec2::new(-s, s)),
                (Vec2::new(s, -s), Vec2::new(s, s)),
            ] {
                let (lo, hi) = (c + a.min(b), c + a.max(b));
                m.cuboid(
                    Vec3::new(lo.x - 0.03, y, lo.y - 0.03),
                    Vec3::new(hi.x + 0.03, y + 0.05, hi.y + 0.03),
                    STEEL,
                );
            }
        }
        // A deck at the top, the slide down to +z.
        m.cuboid(
            Vec3::new(c.x - s, 1.4, c.y - s),
            Vec3::new(c.x + s, 1.46, c.y + s),
            WOOD,
        );
        let (a, b) = (Vec3::new(c.x, 1.46, c.y + s), Vec3::new(c.x, 0.25, c.y + s + 2.2));
        let w = Vec3::X * 0.32;
        m.quad_facing([a - w, a + w, b + w, b - w], Vec3::new(0.0, 1.0, 0.5), PAINTS[0]);
        m.quad_facing(
            [a - w, b - w, b + w, a + w],
            Vec3::new(0.0, -1.0, -0.5),
            shade(PAINTS[0], 0.7),
        );
        for x in [-0.34f32, 0.34] {
            let e = Vec3::X * x;
            m.quad_facing(
                [a + e, b + e, b + e + Vec3::Y * 0.15, a + e + Vec3::Y * 0.15],
                Vec3::X * x.signum(),
                PAINTS[0],
            );
        }
    });
}

/// A bench looking along `face` at `p`.
fn bench(m: &mut MeshBuilder, p: Vec2, face: Vec2) {
    m.detail_only(|m| road_geom::bench(m, Vec3::new(p.x, 0.0, p.y), face));
}

/// Bicycle stands along `d` from `p` (`n` hoops), with bicycles in some (near).
fn bikes(m: &mut MeshBuilder, p: Vec2, d: Vec2, n: usize, seed: u32) {
    m.detail_only(|m| {
        road_geom::bike_stands(m, Vec3::new(p.x, 0.0, p.y), d, n);
        m.fine_only(|m| {
            let yaw = (-d.perp().y).atan2(d.perp().x);
            for k in 0..n {
                if (seed >> (k % 16)) & 3 == 0 {
                    continue;
                }
                let along = (k as f32 - (n as f32 - 1.0) * 0.5) * 0.9;
                let q = p + d * along + d.perp() * 0.15;
                let col = palette::CAR_BODIES[(seed as usize + k * 5) % palette::CAR_BODIES.len()];
                super::lot_props::bike(m, Vec3::new(q.x, 0.0, q.y), yaw, col);
            }
        });
    });
}

/// Letters cut in stone on face `f` inside `a0..a1`, `b0..b1` (the name over a door, a year in a gable): drawn near,
/// a shade in the middle model, never lit.
#[allow(clippy::too_many_arguments)]
fn carved(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, b0: f32, b1: f32, off: f32, ink: Color, text: &str) {
    let h = b1 - b0;
    if m.lod {
        return;
    }
    if !m.fine {
        let w = super::glyphs::width(text, h * 0.8).min(a1 - a0);
        let mid = (a0 + a1) * 0.5;
        f.rect(
            m,
            mid - w * 0.5,
            mid + w * 0.5,
            b0 + h * 0.3,
            b1 - h * 0.3,
            off,
            mix(ink, Color::WHITE, 0.4),
        );
        return;
    }
    super::glyphs::draw_centred(
        m,
        f.at((a0 + a1) * 0.5, (b0 + b1) * 0.5, off),
        f.u,
        Vec3::Y,
        h * 0.8,
        a1 - a0,
        text,
        ink,
        None,
    );
}

/// The board at a school's gate: blue enamel on two posts at `p` facing the street, the name in white.
fn gate_board(m: &mut MeshBuilder, p: Vec2, name: &str) {
    // (Over the railings beside it.)
    let (w, y0, y1) = (2.6, 1.85, 2.55);
    for x in [p.x - w * 0.5 + 0.12, p.x + w * 0.5 - 0.12] {
        m.cuboid(
            Vec3::new(x - 0.04, 0.0, p.y - 0.04),
            Vec3::new(x + 0.04, y1, p.y + 0.04),
            palette::SIGN_POLE,
        );
    }
    let r = Rect {
        x0: p.x - w * 0.5,
        x1: p.x + w * 0.5,
        z0: p.y + 0.05,
        z1: p.y + 0.09,
    };
    body(m, r, y0, y1, BOARD, BOARD, None);
    let f = Face::of(r, 0.0)[0];
    if !m.lod {
        f.rect(m, 0.05, w - 0.05, y0 + 0.05, y1 - 0.05, 0.005, WHITE);
        f.rect(m, 0.1, w - 0.1, y0 + 0.1, y1 - 0.1, 0.01, BOARD);
    }
    letters(m, &f, 0.18, w - 0.18, y0 + 0.2, y1 - 0.2, 0.02, WHITE, name);
}

// ------------------------------------------------------------------------------------------------ primary school

fn primary(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let o = old_style(rng);
    let name = names::school_name(1, rng.next_u32());
    let bike_seed = rng.next_u32();
    let tree_yaw = rng.range(0.0, 6.0);
    let gym_right = rng.chance(0.5);
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS));
    // The school house across the front, its door in the centre bay; the passage to the yard on the drive's side.
    let w = (lot.w() - 8.0).clamp(12.0, 18.0);
    let left = drive < lot.cx();
    let cx = (door).clamp(lot.x0 + 4.0 + w * 0.5, lot.x1 - 4.0 - w * 0.5);
    let house = Rect {
        x0: cx - w * 0.5,
        x1: cx + w * 0.5,
        z0: lot.z1 - 13.5,
        z1: lot.z1 - 4.0,
    };
    let inner = lot.inset(0.4);
    // (Clear of the lot's edge by a roof's overhang.)
    let edge = lot.inset(1.0);
    // The yard behind: asphalt over the whole back; the gym hall in a back corner.
    let yard = Rect {
        x0: inner.x0,
        x1: inner.x1,
        z0: inner.z0,
        z1: house.z0,
    };
    m.glow(Glow::Asphalt, 0.0, |m| flat_patch(m, yard, 0.04, YARD));
    let gw = (lot.w() * 0.36).clamp(7.5, 10.0);
    let gd = (yard.d() - 3.0).clamp(6.0, 7.5);
    let gym = if gym_right {
        Rect {
            x0: edge.x1 - gw,
            x1: edge.x1,
            z0: edge.z0,
            z1: edge.z0 + gd,
        }
    } else {
        Rect {
            x0: edge.x0,
            x1: edge.x0 + gw,
            z0: edge.z0,
            z1: edge.z0 + gd,
        }
    };
    // The passage beside the house: paving from the gate to the yard.
    let passage = if left {
        Rect {
            x0: inner.x0,
            x1: house.x0 - 0.3,
            z0: house.z0,
            z1: lot.z1,
        }
    } else {
        Rect {
            x0: house.x1 + 0.3,
            x1: inner.x1,
            z0: house.z0,
            z1: lot.z1,
        }
    };
    flat_patch(m, passage, 0.045, palette::PAVERS);
    // The front garden: a path to the door, lawn either side, shrubs.
    m.detail_only(|m| {
        flat_patch(
            m,
            Rect {
                x0: door - 1.6,
                x1: door + 1.6,
                z0: house.z1,
                z1: lot.z1,
            },
            0.05,
            palette::PAVERS,
        );
        m.fine_only(|m| {
            for x in [house.x0 + 1.5, house.x1 - 1.5] {
                props::bush(m, Vec3::new(x, 0.0, house.z1 + 2.0), 0.9, palette::HEDGE, x);
            }
        });
    });
    old_house(m, &o, house, 2, Some(door), true, &name, true);
    let gym_door = if gym_right { 3 } else { 1 };
    turnhalle(m, &o, gym, gym_door);
    // The street side: a low wall with railings, gates at the path and the passage, the board at the gate.
    let z = lot.z1 - 0.45;
    let gate_door = (door - 1.6, door + 1.6);
    let gate_drive = (passage.x0 + 0.5, passage.x1 - 0.3);
    let mut gaps = [gate_door, gate_drive];
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut x = inner.x0;
    for (g0, g1) in gaps {
        front_wall(m, &o, Vec2::new(x, z), Vec2::new(g0, z));
        pier(m, &o, Vec2::new(g0, z));
        pier(m, &o, Vec2::new(g1, z));
        x = g1;
    }
    front_wall(m, &o, Vec2::new(x, z), Vec2::new(inner.x1, z));
    let bx = if door + 3.4 < house.x1 - 0.5 {
        door + 3.3
    } else {
        door - 3.3
    };
    gate_board(m, Vec2::new(bx, z - 0.9), &name);
    // Bicycles along the house's side in the passage.
    let along = Vec2::Y;
    let bxs = if left { passage.x1 - 0.9 } else { passage.x0 + 0.9 };
    bikes(m, Vec2::new(bxs, house.cz() + 1.0), along, 6, bike_seed);
    // The yard: a fence round it (the house closes its front), plane trees with benches, games painted.
    fence_round(m, Rect { z1: house.z1, ..inner }, &[], 1.8, false);
    let free = if gym_right {
        Rect {
            x1: gym.x0 - 0.6,
            ..yard
        }
    } else {
        Rect {
            x0: gym.x1 + 0.6,
            ..yard
        }
    };
    let reach = 3.8 * 0.72;
    let t1 = Vec2::new(
        if gym_right {
            free.x0 + reach + 0.2
        } else {
            free.x1 - reach - 0.2
        },
        free.z0 + reach + 0.2,
    );
    plane_tree(m, Vec3::new(t1.x, 0.0, t1.y), 0.72, tree_yaw);
    // A bed of setts round its foot, benches facing it.
    m.detail_only(|m| {
        ring(m, t1, 0.0, 1.0, 0.06, palette::PAVERS, 8);
        for d in [Vec2::X, Vec2::NEG_Y] {
            bench(m, t1 + d * 1.6, -d);
        }
    });
    // A smaller one in the garden on the other side of the house.
    let (g0, g1) = if left {
        (house.x1 + 0.3, inner.x1)
    } else {
        (inner.x0, house.x0 - 0.3)
    };
    let s2 = ((g1 - g0) * 0.5 / 3.8).min(0.5);
    if s2 > 0.3 {
        plane_tree(m, Vec3::new((g0 + g1) * 0.5, 0.0, house.z1 - 2.0), s2, tree_yaw + 1.3);
    }
    // Hopscotch along the house, a ring, a climbing frame in the corner by the gym.
    let hx = free.cx() - 2.0;
    hopscotch(m, Vec2::new(hx, house.z0 - 1.6));
    m.detail_only(|m| {
        let rc = Vec2::new(if gym_right { free.x1 - 1.9 } else { free.x0 + 1.9 }, house.z0 - 2.4);
        ring(m, rc, 1.25, 1.35, 0.07, PAINTS[1], 16);
        ring(m, rc, 0.55, 0.65, 0.07, PAINTS[0], 12);
    });
    let cf = Vec2::new(if gym_right { free.x1 - 1.6 } else { free.x0 + 1.6 }, free.z0 + 1.5);
    if (cf.x - t1.x).abs() > reach + 1.0 {
        climbing_frame(m, cf);
    } else {
        bench(m, Vec2::new(cf.x, free.z0 + 0.6), Vec2::Y);
    }
}

// ------------------------------------------------------------------------------------------------ secondary school

/// A post-war school block on `r` (see the module): `storeys` of ribbon windows over spandrel panels, its entrance
/// at `door` (x) under a canopy, a stair tower at one end, the name on the parapet.
#[allow(clippy::too_many_arguments)]
fn new_block(
    m: &mut MeshBuilder,
    r: Rect,
    storeys: u32,
    wall: Color,
    accent: Color,
    door: f32,
    tower_right: bool,
    name: &str,
) -> f32 {
    let gh = 3.8;
    let top = gh + (storeys - 1) as f32 * NEW_STOREY;
    body(m, r, 0.0, top, wall, palette::ROOF_FLAT, None);
    flat_roof(m, r, top, wall, palette::ROOF_FLAT, 0.7);
    let frame = palette::ANTHRACITE;
    let floor_y = |s: u32| if s == 0 { 0.0 } else { gh + (s - 1) as f32 * NEW_STOREY };
    let da = (door - r.x0).clamp(2.5, r.w() - 2.5);
    for (i, f) in Face::of(r, 0.0).iter().enumerate() {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 0.5, 0.02, palette::ANTHRACITE);
        let end = f.n.x.abs() > 0.5;
        if end && f.width < 12.0 {
            // A blank end wall (the stairs), a slit of glass up it.
            m.glow(Glow::Window, 0.5, |m| {
                f.rect(
                    m,
                    f.width * 0.5 - 0.35,
                    f.width * 0.5 + 0.35,
                    1.0,
                    top - 1.0,
                    0.03,
                    palette::GLASS,
                )
            });
            continue;
        }
        for s in 0..storeys {
            let y = floor_y(s);
            let (b0, b1) = if s == 0 { (1.0, 3.0) } else { (y + 1.0, y + 2.9) };
            // The spandrel panel under the band of glass.
            if s > 0 {
                f.rect(m, 0.3, f.width - 0.3, y - 0.05, b0, 0.03, accent);
            }
            if i == 0 && s == 0 {
                // The ground floor's ribbon broken by the entrance.
                let (g0, g1) = (da - 2.6, da + 2.6);
                if g0 > 0.9 {
                    ribbon(m, f, (0.5, g0), (b0, b1), palette::GLASS, frame);
                }
                if g1 < f.width - 0.9 {
                    ribbon(m, f, (g1, f.width - 0.5), (b0, b1), palette::GLASS, frame);
                }
            } else {
                ribbon(m, f, (0.5, f.width - 0.5), (b0, b1), palette::GLASS, frame);
            }
        }
    }
    let f = Face::of(r, 0.0)[0];
    glass_entrance(m, &f, da, 3.0, 2.8);
    canopy(m, &f, (da - 2.8, da + 2.8), 3.1, 2.6, palette::ANTHRACITE, true);
    // The name on the parapet over the entrance.
    letters(
        m,
        &f,
        (da - 7.0).max(0.4),
        (da + 7.0).min(f.width - 0.4),
        top + 0.05,
        top + 0.65,
        0.04,
        palette::ANTHRACITE,
        name,
    );
    // The stair tower at one end, standing forward of the front.
    let tw = 3.2;
    let t = if tower_right {
        Rect {
            x0: r.x1 - tw - 0.6,
            x1: r.x1 - 0.6,
            z0: r.z1 - 1.0,
            z1: r.z1 + 1.1,
        }
    } else {
        Rect {
            x0: r.x0 + 0.6,
            x1: r.x0 + 0.6 + tw,
            z0: r.z1 - 1.0,
            z1: r.z1 + 1.1,
        }
    };
    body(m, t, 0.0, top + 1.4, shade(wall, 0.94), palette::ROOF_FLAT, None);
    let tf = Face::of(t, 0.0)[0];
    m.glow(Glow::Window, 0.6, |m| {
        tf.rect(m, tw * 0.5 - 0.5, tw * 0.5 + 0.5, 0.8, top + 0.6, 0.03, palette::GLASS)
    });
    if !m.lod {
        tf.rect(m, tw * 0.5 - 0.06, tw * 0.5 + 0.06, 0.8, top + 0.6, 0.04, frame);
        tf.rect(m, 0.0, tw, top + 0.75, top + 1.25, 0.03, accent);
    }
    roof_plant(m, r.inset(2.0), top);
    top
}

fn secondary(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let o = old_style(rng);
    let wall = rng.pick(&NEW_RENDERS);
    let accent = rng.pick(&SPANDRELS);
    let storeys = 3 + rng.below(2);
    let name = names::school_name(2, rng.next_u32());
    let bike_seed = rng.next_u32();
    let yaw = rng.range(0.0, 6.0);
    let tower_right = rng.chance(0.5);
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS));
    let inner = lot.inset(0.4);
    // (Clear of the lot's edge by a roof's overhang.)
    let edge = lot.inset(1.0);
    let left = drive < lot.cx();
    // The block across the front, on the side away from the drive; the forecourt on the drive's side.
    let fw = (lot.w() * 0.22).clamp(6.0, 8.0);
    let block = if left {
        Rect {
            x0: inner.x0 + fw,
            x1: inner.x1,
            z0: lot.z1 - 13.5,
            z1: lot.z1 - 3.5,
        }
    } else {
        Rect {
            x0: inner.x0,
            x1: inner.x1 - fw,
            z0: lot.z1 - 13.5,
            z1: lot.z1 - 3.5,
        }
    };
    let court = if left {
        Rect {
            x0: inner.x0,
            x1: block.x0 - 0.4,
            z0: block.z0,
            z1: lot.z1,
        }
    } else {
        Rect {
            x0: block.x1 + 0.4,
            x1: inner.x1,
            z0: block.z0,
            z1: lot.z1,
        }
    };
    // Paving before the block and in the forecourt; the yard behind.
    flat_patch(
        m,
        Rect {
            x0: inner.x0,
            x1: inner.x1,
            z0: block.z1,
            z1: lot.z1,
        },
        0.045,
        palette::PAVERS,
    );
    flat_patch(m, court, 0.046, palette::PAVERS);
    // Behind, worked out with the drive on the left and mirrored: the pitch and the sprint track behind the
    // forecourt, the gym hall in the middle at the back, the old school house in the far back corner, the yard
    // between them and the block.
    let mx = |r: Rect| {
        if left {
            r
        } else {
            Rect {
                x0: 2.0 * lot.cx() - r.x1,
                x1: 2.0 * lot.cx() - r.x0,
                ..r
            }
        }
    };
    // (The lot is centred on its middle: mirrored, its edges are the same.)
    let (x0, e1) = (inner.x0, edge.x1);
    let back = Rect {
        x0: inner.x0,
        x1: inner.x1,
        z0: inner.z0,
        z1: block.z0,
    };
    m.glow(Glow::Asphalt, 0.0, |m| flat_patch(m, back, 0.04, YARD));
    let pitch_w = (fw + 1.6).min(lot.w() * 0.3);
    let pitch = mx(Rect {
        x0: x0 + 0.3,
        x1: x0 + pitch_w,
        z0: inner.z0 + 0.3,
        z1: block.z0 - 1.0,
    });
    let track_x = x0 + pitch_w + 0.4;
    let track = mx(Rect {
        x0: track_x,
        x1: track_x + 2.4,
        z0: inner.z0 + 0.3,
        z1: block.z0 - 1.0,
    });
    sports(m, pitch, track);
    let old_w = (lot.w() * 0.27).clamp(8.0, 9.5);
    let old = mx(Rect {
        x0: e1 - old_w,
        x1: e1,
        z0: edge.z0,
        z1: (block.z0 - 3.5).min(edge.z0 + 15.0),
    });
    let gym_x0 = track_x + 3.0;
    let gym = mx(Rect {
        x0: gym_x0,
        x1: (e1 - old_w - 1.0).min(gym_x0 + 11.0),
        z0: inner.z0,
        z1: (block.z0 - 6.0).min(inner.z0 + 12.0),
    });
    // The buildings.
    new_block(m, block, storeys, wall, accent, door, tower_right, &name);
    old_house(m, &o, old, 2, Some(old.cx()), false, &name, true);
    gym_hall(m, gym, wall, accent, 0);
    // Between the gym hall and the block: a plane tree, benches round it.
    let gap = Rect {
        x0: gym.x0,
        x1: gym.x1,
        z0: gym.z1 + 0.5,
        z1: block.z0 - 0.5,
    };
    if gap.d() > 3.0 {
        let s = ((gap.d() * 0.5 - 0.2) / 3.8).clamp(0.35, 0.7);
        let p = Vec2::new(gap.cx(), gap.cz());
        plane_tree(m, Vec3::new(p.x, 0.0, p.y), s, yaw);
        m.detail_only(|m| ring(m, p, 0.0, 0.9, 0.06, palette::PAVERS, 8));
        for d in [Vec2::X, Vec2::NEG_X] {
            bench(m, p + d * 1.5, -d);
        }
    }
    // The forecourt: a bicycle shelter along its side, a tree, the gate at the drive with the board.
    let sx = if left { court.x0 + 1.2 } else { court.x1 - 1.2 };
    let shelter = Rect {
        x0: sx - 1.1,
        x1: sx + 1.1,
        z0: court.z0 + 0.5,
        z1: court.z0 + 0.5 + (court.d() * 0.55).min(9.0),
    };
    bike_shelter(m, shelter, bike_seed);
    let tz = shelter.z1 + 2.2;
    if tz + 1.5 < lot.z1 - 1.5 {
        let tx = court.cx();
        let s = ((court.w() * 0.5 - 0.3) / 3.8).clamp(0.35, 0.65);
        plane_tree(
            m,
            Vec3::new(tx, 0.0, tz.max(lot.z1 - 4.0 * s - 1.0).min(lot.z1 - 3.8 * s)),
            s,
            yaw + 2.0,
        );
    }
    // Along the street: a hedge with gaps for the entrance and the forecourt's gate, the board at the gate.
    let z = lot.z1 - 0.5;
    let da = door;
    let gate = (court.x0 + 0.3, court.x1 - 0.3);
    m.detail_only(|m| {
        let mut gaps = [(da - 3.0, da + 3.0), gate];
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = inner.x0;
        for (g0, g1) in gaps {
            if g0 - x > 0.8 {
                hedge(m, Vec2::new(x, z), Vec2::new(g0, z), 0.9);
            }
            x = x.max(g1);
        }
        if inner.x1 - x > 0.8 {
            hedge(m, Vec2::new(x, z), Vec2::new(inner.x1, z), 0.9);
        }
    });
    let bx = (da + 4.6).min(block.x1 - 1.5);
    gate_board(m, Vec2::new(bx, z - 0.7), &name);
    // A fence round the back.
    fence_round(m, Rect { z1: block.z0, ..inner }, &[], 2.0, false);
}

/// A gym hall of the 1970s on `r`: render over a dark plinth, a band of high windows on the long sides, a flat
/// roof, a door on side `door_face` (not recorded).
fn gym_hall(m: &mut MeshBuilder, r: Rect, wall: Color, accent: Color, door_face: usize) {
    let h = 7.2;
    body(m, r, 0.0, h, wall, palette::ROOF_FLAT, None);
    flat_roof(m, r, h, wall, palette::ROOF_FLAT, 0.5);
    let along_x = r.w() >= r.d();
    for (i, f) in Face::of(r, 0.0).iter().enumerate() {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 0.8, 0.02, palette::ANTHRACITE);
        f.rect(m, -0.02, f.width + 0.02, h - 0.9, h - 0.5, 0.025, accent);
        let long = (f.n.z.abs() > 0.5) == along_x;
        if long || f.width > 10.0 {
            ribbon(
                m,
                f,
                (0.6, f.width - 0.6),
                (4.3, 6.0),
                palette::GLASS,
                palette::ANTHRACITE,
            );
        }
        if i == door_face {
            let a = f.width * 0.5;
            f.rect(m, a - 1.1, a + 1.1, 0.0, 2.5, 0.04, palette::METAL_DARK);
            if !m.lod {
                f.slab(
                    m,
                    a - 1.5,
                    a + 1.5,
                    2.6,
                    2.8,
                    1.2,
                    palette::ANTHRACITE,
                    palette::ROOF_FLAT,
                );
            }
        }
    }
}

/// A small sports pitch (artificial turf, white lines, two goals) and a two-lane sprint track beside it, both along
/// their longer side.
fn sports(m: &mut MeshBuilder, pitch: Rect, track: Rect) {
    // `u` along a rectangle's longer side, `v` across it.
    let sub = |r: Rect, (u0, u1): (f32, f32), (v0, v1): (f32, f32)| {
        if r.d() > r.w() {
            Rect {
                x0: r.x0 + v0,
                x1: r.x0 + v1,
                z0: r.z0 + u0,
                z1: r.z0 + u1,
            }
        } else {
            Rect {
                x0: r.x0 + u0,
                x1: r.x0 + u1,
                z0: r.z0 + v0,
                z1: r.z0 + v1,
            }
        }
    };
    let dims = |r: Rect| (r.w().max(r.d()), r.w().min(r.d()));
    let (len, wid) = dims(pitch);
    if len > 8.0 && wid > 5.0 {
        m.glow(Glow::Ground, super::mesh_util::GROUND_MOWN, |m| {
            flat_patch(m, pitch, 0.06, TURF)
        });
        m.detail_only(|m| {
            let y = 0.075;
            outline(m, pitch.inset(0.3), 0.08, y, PAINT);
            paint(
                m,
                sub(pitch, (len * 0.5 - 0.04, len * 0.5 + 0.04), (0.3, wid - 0.3)),
                y,
                PAINT,
            );
            let r = (wid * 0.18).min(1.6);
            ring(m, Vec2::new(pitch.cx(), pitch.cz()), r - 0.08, r, y, PAINT, 16);
            // The goal areas.
            for (u0, u1) in [(0.3, 1.8), (len - 1.8, len - 0.3)] {
                outline(
                    m,
                    sub(pitch, (u0, u1), (wid * 0.5 - 2.2, wid * 0.5 + 2.2)),
                    0.08,
                    y,
                    PAINT,
                );
            }
        });
        // Goals at the ends: white frames, a bar on the ground behind for the net.
        for (u, s) in [(0.35f32, -1.0f32), (len - 0.35, 1.0)] {
            let post = |v: f32| sub(pitch, (u - 0.05, u + 0.05), (v - 0.05, v + 0.05));
            let (a, b) = (post(wid * 0.5 - 1.5), post(wid * 0.5 + 1.5));
            for p in [a, b] {
                m.cuboid(Vec3::new(p.x0, 0.0, p.z0), Vec3::new(p.x1, 2.0, p.z1), PAINT);
            }
            m.cuboid(
                Vec3::new(a.x0.min(b.x0), 1.95, a.z0.min(b.z0)),
                Vec3::new(a.x1.max(b.x1), 2.05, a.z1.max(b.z1)),
                PAINT,
            );
            m.fine_only(|m| {
                let n = sub(
                    pitch,
                    (u + s * 0.9 - 0.03, u + s * 0.9 + 0.03),
                    (wid * 0.5 - 1.5, wid * 0.5 + 1.5),
                );
                m.cuboid(Vec3::new(n.x0, 0.0, n.z0), Vec3::new(n.x1, 0.05, n.z1), PAINT);
            });
        }
    }
    let (len, wid) = dims(track);
    if len > 6.0 {
        flat_patch(m, track, 0.065, TRACK);
        m.detail_only(|m| {
            let y = 0.08;
            for v in [0.08, wid * 0.5, wid - 0.08] {
                paint(m, sub(track, (0.0, len), (v - 0.04, v + 0.04)), y, PAINT);
            }
            for u in [1.0, len - 1.0] {
                paint(m, sub(track, (u - 0.05, u + 0.05), (0.0, wid)), y, PAINT);
            }
        });
    }
}

/// A bicycle shelter over `r`: a green steel roof on posts, stands under it.
fn bike_shelter(m: &mut MeshBuilder, r: Rect, seed: u32) {
    for z in [r.z0 + 0.2, r.z1 - 0.2] {
        let x = if r.cx() < 0.0 { r.x0 + 0.1 } else { r.x1 - 0.1 };
        m.cuboid(
            Vec3::new(x - 0.06, 0.0, z - 0.06),
            Vec3::new(x + 0.06, 2.2, z + 0.06),
            FENCE_GREEN,
        );
    }
    m.cuboid2(
        Vec3::new(r.x0, 2.2, r.z0),
        Vec3::new(r.x1, 2.32, r.z1),
        FENCE_GREEN,
        mix(palette::GLASS, palette::ROOF_FLAT, 0.5),
    );
    let n = ((r.d() - 0.6) / 0.9).floor().max(1.0) as usize;
    bikes(m, Vec2::new(r.cx(), r.cz()), Vec2::Y, n, seed);
}

// ------------------------------------------------------------------------------------------------ college

fn college(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let classic = rng.chance(0.55);
    let stone = rng.pick(&SANDSTONE);
    let wing_wall = rng.pick(&NEW_RENDERS);
    let roof = rng.pick(&[c(0x5F6A6E), c(0x4E5A5E), c(0x6E8E7E)]);
    let brick = rng.pick(&OLD_BRICKS);
    let name = names::school_name(3, rng.next_u32());
    let bike_seed = rng.next_u32();
    let yaw = rng.range(0.0, 6.0);
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    let inner = lot.inset(0.4);
    // (Clear of the lot's edge by a roof's overhang.)
    let edge = lot.inset(1.0);
    // The main hall to the street, wings back from its ends, the library closing the quad between them.
    let wing_w = (lot.w() * 0.2).clamp(7.0, 8.5);
    let main = Rect {
        x0: inner.x0 + wing_w - 0.5,
        x1: inner.x1 - wing_w + 0.5,
        z0: lot.z1 - 15.0,
        z1: lot.z1 - 6.5,
    };
    let wings = [
        Rect {
            x0: edge.x0,
            x1: edge.x0 + wing_w,
            z0: edge.z0,
            z1: main.z1 - 3.5,
        },
        Rect {
            x0: edge.x1 - wing_w,
            x1: edge.x1,
            z0: edge.z0,
            z1: main.z1 - 3.5,
        },
    ];
    let lib = Rect {
        x0: lot.cx() - 6.0,
        x1: lot.cx() + 6.0,
        z0: inner.z0,
        z1: inner.z0 + 5.6,
    };
    let quad = Rect {
        x0: wings[0].x1 + 0.3,
        x1: wings[1].x0 - 0.3,
        z0: lib.z1 + 0.3,
        z1: main.z0 - 0.3,
    };
    // The forecourt: a paved approach to the door, lawns either side with trees, a car park at the drive.
    let da = door.clamp(main.x0 + 4.0, main.x1 - 4.0);
    flat_patch(
        m,
        Rect {
            x0: da - 2.0,
            x1: da + 2.0,
            z0: main.z1,
            z1: lot.z1,
        },
        0.045,
        palette::PAVERS,
    );
    flat_patch(
        m,
        Rect {
            x0: da - 6.5,
            x1: da + 6.5,
            z0: main.z1,
            z1: main.z1 + 3.4,
        },
        0.044,
        palette::PAVERS,
    );
    let left = drive < lot.cx();
    let park = if left {
        Rect {
            x0: inner.x0,
            x1: (drive + 3.5).max(inner.x0 + 7.0).min(da - 7.5),
            z0: wings[0].z1 + 0.8,
            z1: lot.z1,
        }
    } else {
        Rect {
            x0: (drive - 3.5).min(inner.x1 - 7.0).max(da + 7.5),
            x1: inner.x1,
            z0: wings[1].z1 + 0.8,
            z1: lot.z1,
        }
    };
    m.glow(Glow::Asphalt, 0.0, |m| flat_patch(m, park, 0.045, palette::ASPHALT));
    m.detail_only(|m| {
        // Bays marked across the back of the car park.
        let n = ((park.w() - 0.6) / 2.5).floor().max(0.0) as usize;
        for k in 0..=n {
            let x = park.x0 + 0.3 + k as f32 * 2.5;
            paint(
                m,
                Rect {
                    x0: x - 0.05,
                    x1: x + 0.05,
                    z0: park.z0 + 0.3,
                    z1: park.z0 + 5.0,
                },
                0.06,
                palette::MARKING,
            );
        }
    });
    // Trees in the forecourt's lawns, on the side away from the car park.
    let s = 0.55;
    for k in 0..2 {
        let x = if left {
            da + 8.0 + k as f32 * 6.5
        } else {
            da - 8.0 - k as f32 * 6.5
        };
        if x - 3.8 * s > inner.x0 && x + 3.8 * s < inner.x1 {
            plane_tree(m, Vec3::new(x, 0.0, lot.z1 - 3.6), s, yaw + k as f32);
        }
    }
    // The main hall.
    if classic {
        classic_hall(m, main, stone, roof, da, &name);
    } else {
        modern_hall(m, main, wing_wall, da, &name);
    }
    // The wings: three storeys, punched windows, a hipped roof (classic) or flat (modern).
    for w in &wings {
        let wall = if classic { stone } else { wing_wall };
        let top = 0.6 + 3.0 * 3.6;
        body(m, *w, 0.0, top, wall, palette::ROOF_FLAT, None);
        if classic {
            pitched_roof(m, *w, top, 3.2, false, true, 0.4, roof, wall);
        } else {
            flat_roof(m, *w, top, wall, palette::ROOF_FLAT, 0.6);
            roof_plant(m, w.inset(1.5), top);
        }
        let st = plain(if classic {
            palette::WINDOW_FRAME
        } else {
            palette::ANTHRACITE
        });
        for f in Face::of(*w, 0.0).iter() {
            f.rect(
                m,
                -0.01,
                f.width + 0.01,
                0.0,
                0.6,
                0.02,
                mix(wall, palette::ANTHRACITE, 0.4),
            );
            for s in 0..3 {
                let b = 1.4 + s as f32 * 3.6;
                window_row(m, f, (0.5, f.width - 0.5), b, (1.3, 1.9), 2.4, &st, &|_| false);
            }
            if !m.lod && classic {
                f.ledge(m, -0.04, f.width + 0.04, top - 0.35, top, 0.18, shade(wall, 0.95));
            }
        }
    }
    // The quad: a lawn, paths from the corners and the middles to a round bed, trees in its quarters.
    if quad.w() > 6.0 && quad.d() > 5.0 {
        m.glow(Glow::Ground, super::mesh_util::GROUND_MOWN, |m| {
            flat_patch(m, quad, 0.05, palette::GRASS)
        });
        let c = Vec2::new(quad.cx(), quad.cz());
        m.detail_only(|m| {
            let path = lin(palette::PATH);
            let y = 0.065;
            for p in [
                Vec2::new(quad.x0, quad.z0),
                Vec2::new(quad.x1, quad.z0),
                Vec2::new(quad.x1, quad.z1),
                Vec2::new(quad.x0, quad.z1),
                Vec2::new(c.x, quad.z0),
                Vec2::new(c.x, quad.z1),
            ] {
                let d = (p - c).normalize_or_zero().perp() * 0.7;
                m.quad_up(
                    [
                        Vec3::new(c.x - d.x, y, c.y - d.y),
                        Vec3::new(p.x - d.x, y, p.y - d.y),
                        Vec3::new(p.x + d.x, y, p.y + d.y),
                        Vec3::new(c.x + d.x, y, c.y + d.y),
                    ],
                    path,
                );
            }
            ring(m, c, 1.6, 2.4, y + 0.002, palette::PATH, 16);
            ring(m, c, 0.0, 1.6, y + 0.004, BED, 16);
            for d in [Vec2::X, Vec2::NEG_X] {
                bench(m, c + d * 2.9, -d);
            }
        });
        let s = ((quad.d() * 0.25) / 3.8).clamp(0.3, 0.5);
        for (dx, dz) in [(-1.0f32, -1.0f32), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] {
            let p = Vec2::new(
                c.x + dx * quad.w() * 0.3,
                c.y + dz * (quad.d() * 0.5 - 3.8 * s - 0.2).max(0.0),
            );
            if (p.x - c.x).abs() > 3.0 {
                plane_tree(m, Vec3::new(p.x, 0.0, p.y), s, yaw + dx + dz * 0.5);
            }
        }
    }
    library(m, lib, brick);
    // Bicycles at the wings' front ends, the board at the gate.
    let far_wing = if left { wings[1] } else { wings[0] };
    bikes(
        m,
        Vec2::new(far_wing.cx(), far_wing.z1 + 1.4),
        Vec2::X,
        ((far_wing.w() - 1.0) / 0.9) as usize,
        bike_seed,
    );
    m.detail_only(|m| {
        let z = lot.z1 - 0.5;
        let mut x = inner.x0;
        let gaps = if left {
            [(park.x0, park.x1), (da - 2.0, da + 2.0)]
        } else {
            [(da - 2.0, da + 2.0), (park.x0, park.x1)]
        };
        for (g0, g1) in gaps {
            if g0 - x > 0.8 {
                hedge(m, Vec2::new(x, z), Vec2::new(g0, z), 0.8);
            }
            x = x.max(g1);
        }
        if inner.x1 - x > 0.8 {
            hedge(m, Vec2::new(x, z), Vec2::new(inner.x1, z), 0.8);
        }
    });
    name_slab(
        m,
        Vec2::new(da + if left { 4.0 } else { -4.0 }, lot.z1 - 1.4),
        stone,
        &name,
    );
}

/// The neoclassical main hall on `r`: three tall storeys of sandstone over a rusticated ground floor, a portico of
/// six columns under a pediment at `door`, a low hipped roof.
fn classic_hall(m: &mut MeshBuilder, r: Rect, stone: Color, roof: Color, door: f32, name: &str) {
    let gh = 4.6;
    let sh = 4.2;
    let top = gh + 2.0 * sh;
    let win = WinStyle {
        frame: palette::WINDOW_FRAME,
        glass: palette::TOWN_GLASS,
        surround: Some(shade(stone, 1.04)),
        sill: shade(stone, 1.04),
        reveal: shade(stone, 0.9),
        bars: 2,
    };
    let ground = mix(stone, palette::ANTHRACITE, 0.12);
    let bands = [
        Band::new(0.0, 0.7, mix(stone, palette::ANTHRACITE, 0.35), None),
        Band::new(0.7, gh, ground, Some(Glow::Siding)),
        Band::new(gh, top, stone, None),
    ];
    let da = door - r.x0;
    let (p0, p1) = (da - 6.2, da + 6.2);
    for (i, f) in Face::of(r, 0.0).iter().enumerate() {
        let mut holes: Vec<Hole> = Vec::new();
        let n = (((f.width - 1.2) / 2.8).floor() as usize).max(1);
        for a in spread(f.width - 1.2, n) {
            let a = a + 0.6;
            let behind = i == 0 && a > p0 - 0.6 && a < p1 + 0.6;
            for s in 0..3 {
                if behind && s == 0 && (a - da).abs() < 2.2 {
                    continue;
                }
                let (b, h, head) = match s {
                    0 => (1.3, 2.4, Head::Keystone),
                    1 => (gh + 0.9, 2.7, Head::Pediment),
                    _ => (gh + sh + 0.9, 2.4, Head::Hood),
                };
                window(m, f, &mut holes, a, b, 1.3, h, &win, head);
            }
        }
        if i == 0 {
            front_door(m, f, &mut holes, da, 2.2, 3.0, c(0x4A3A2A), shade(stone, 1.04), stone);
        }
        fa::wall(m, f, 0.0, f.width, &bands, &holes);
        if !m.lod {
            f.ledge(m, -0.05, f.width + 0.05, gh - 0.2, gh, 0.14, shade(stone, 1.04));
        }
    }
    cornice(m, r, top - 0.5, 0.5, 0.35, shade(stone, 1.04));
    pitched_roof(m, r, top, (r.d() * 0.5 * 0.5).min(3.0), true, true, 0.5, roof, stone);
    // The portico: steps, six columns, the entablature with the name, a pediment.
    let f = Face::of(r, 0.0)[0];
    let depth = 3.2;
    let ch = gh + sh - 0.4;
    for (k, out) in [(0usize, depth + 1.0), (1, depth + 0.6), (2, depth + 0.2)] {
        let y = 0.18 * (k + 1) as f32;
        f.slab(
            m,
            p0 - 0.6 + k as f32 * 0.2,
            p1 + 0.6 - k as f32 * 0.2,
            y - 0.18,
            y,
            out,
            stone,
            shade(stone, 1.06),
        );
    }
    let base_y = 0.54;
    for k in 0..6 {
        let a = p0 + 0.5 + k as f32 * (p1 - p0 - 1.0) / 5.0;
        let p = f.at(a, 0.0, depth - 0.5);
        m.cylinder(p.with_y(base_y), 0.38, ch - base_y, 10, shade(stone, 1.06), stone);
        if !m.lod {
            m.cuboid(
                p + Vec3::new(-0.5, base_y, -0.5),
                p + Vec3::new(0.5, base_y + 0.3, 0.5),
                stone,
            );
            m.cuboid(
                p + Vec3::new(-0.52, ch - 0.35, -0.52),
                p + Vec3::new(0.52, ch, 0.52),
                stone,
            );
        }
    }
    // The entablature: a beam over the columns back to the wall.
    f.slab(m, p0, p1, ch, ch + 1.2, depth, shade(stone, 1.02), shade(stone, 0.98));
    let ef = Face {
        origin: f.at(p0, 0.0, depth),
        u: Vec3::X,
        n: Vec3::Z,
        width: p1 - p0,
    };
    carved(
        m,
        &ef,
        0.6,
        ef.width - 0.6,
        ch + 0.25,
        ch + 0.95,
        0.03,
        c(0x5A4E3A),
        name,
    );
    // The pediment: a triangle of stone, its sloping tops.
    let (y0, y1) = (ch + 1.2, ch + 1.2 + 2.4);
    let (l, rr) = (f.at(p0 - 0.15, y0, depth + 0.1), f.at(p1 + 0.15, y0, depth + 0.1));
    let apex = f.at(da, y1, depth + 0.1);
    m.tri_facing(l, rr, apex, Vec3::Z, stone);
    let back = |p: Vec3| p.with_z(r.z1);
    for (a, b) in [(l, apex), (apex, rr)] {
        let n = (b - a).cross(Vec3::Z).normalize_or(Vec3::Y);
        let n = if n.y < 0.0 { -n } else { n };
        m.quad_facing([a, b, back(b), back(a)], n, roof);
    }
    m.quad_facing([l, rr, back(rr), back(l)], Vec3::NEG_Y, shade(stone, 0.8));
    if !m.lod {
        disc(m, &ef, ef.width * 0.5, ch + 2.15, 0.55, 0.12, 12, shade(stone, 1.08));
    }
}

/// The 1960s main hall on `r`: white render, ribbon windows, a tall glazed entrance hall at `door` under a thin roof
/// slab with the name on its edge.
fn modern_hall(m: &mut MeshBuilder, r: Rect, wall: Color, door: f32, name: &str) {
    let top = 0.6 + 4.0 * 3.5;
    body(m, r, 0.0, top, wall, palette::ROOF_FLAT, None);
    flat_roof(m, r, top, wall, palette::ROOF_FLAT, 0.8);
    let da = door - r.x0;
    let (h0, h1) = (da - 5.0, da + 5.0);
    for (i, f) in Face::of(r, 0.0).iter().enumerate() {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 0.6, 0.02, palette::ANTHRACITE);
        for s in 0..4 {
            let y = 0.6 + s as f32 * 3.5;
            if i == 0 && s < 3 {
                if h0 > 1.0 {
                    ribbon(
                        m,
                        f,
                        (0.5, h0 - 0.3),
                        (y + 0.9, y + 2.9),
                        palette::GLASS,
                        palette::ANTHRACITE,
                    );
                }
                if h1 < f.width - 1.0 {
                    ribbon(
                        m,
                        f,
                        (h1 + 0.3, f.width - 0.5),
                        (y + 0.9, y + 2.9),
                        palette::GLASS,
                        palette::ANTHRACITE,
                    );
                }
            } else {
                ribbon(
                    m,
                    f,
                    (0.5, f.width - 0.5),
                    (y + 0.9, y + 2.9),
                    palette::GLASS,
                    palette::ANTHRACITE,
                );
            }
        }
    }
    // The entrance hall: three storeys of glass standing out, a thin roof slab over it.
    let hall = Rect {
        x0: r.x0 + h0,
        x1: r.x0 + h1,
        z0: r.z1 - 0.2,
        z1: r.z1 + 2.6,
    };
    let hh = 0.6 + 3.0 * 3.5;
    for hf in Face::of(hall, 0.0) {
        if hf.n.z < -0.5 {
            continue;
        }
        m.glow(Glow::Shop, 0.0, |m| {
            hf.rect(m, 0.0, hf.width, 0.0, hh, 0.0, shade(palette::GLASS, 0.8))
        });
        if !m.lod {
            let n = (hf.width / 1.6).round().max(1.0) as usize;
            for k in 0..=n {
                let a = hf.width * k as f32 / n as f32;
                hf.rect(m, a - 0.06, a + 0.06, 0.0, hh, 0.02, palette::ANTHRACITE);
            }
            for y in [3.6, 7.1] {
                hf.rect(m, 0.0, hf.width, y - 0.05, y + 0.05, 0.02, palette::ANTHRACITE);
            }
        }
    }
    let slab = Rect {
        x0: hall.x0 - 0.8,
        x1: hall.x1 + 0.8,
        z0: r.z1 - 0.2,
        z1: hall.z1 + 1.2,
    };
    body(m, slab, hh, hh + 0.5, WHITE, palette::ROOF_FLAT, None);
    let sf = Face::of(slab, 0.0)[0];
    letters(
        m,
        &sf,
        0.4,
        sf.width - 0.4,
        hh + 0.08,
        hh + 0.45,
        0.02,
        palette::ANTHRACITE,
        name,
    );
    let hf = Face::of(hall, 0.0)[0];
    glass_entrance(m, &hf, door - hall.x0, 2.4, 2.8);
}

/// The library on `r`: a brick block of two tall storeys, tall slit windows between brick piers, a flat roof.
fn library(m: &mut MeshBuilder, r: Rect, brick: Color) {
    let h = 8.6;
    body(m, r, 0.0, h, brick, palette::ROOF_FLAT, Some(Glow::Brick));
    flat_roof(m, r, h, brick, palette::ROOF_FLAT, 0.5);
    for f in Face::of(r, 0.0) {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 0.5, 0.02, palette::ANTHRACITE);
        let n = ((f.width - 1.0) / 1.5).floor().max(1.0) as usize;
        for a in spread(f.width - 1.0, n) {
            let a = a + 0.5;
            f.lit_rect(
                m,
                Glow::Window,
                a - 0.35,
                a + 0.35,
                1.0,
                h - 1.2,
                0.03,
                palette::TOWN_GLASS,
            );
            if !m.lod {
                f.rect(m, a - 0.42, a + 0.42, 0.9, 1.0, 0.04, palette::STONE);
            }
        }
        if !m.lod {
            f.ledge(m, -0.04, f.width + 0.04, h - 0.5, h, 0.12, palette::STONE);
        }
    }
}

/// The college's name on a low stone slab at `p`, facing the street.
fn name_slab(m: &mut MeshBuilder, p: Vec2, stone: Color, name: &str) {
    let r = Rect {
        x0: p.x - 2.4,
        x1: p.x + 2.4,
        z0: p.y - 0.25,
        z1: p.y + 0.25,
    };
    body(m, r, 0.0, 1.1, stone, shade(stone, 1.05), None);
    let f = Face::of(r, 0.0)[0];
    carved(m, &f, 0.2, f.width - 0.2, 0.35, 0.85, 0.02, c(0x4A3F30), name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::building_gen::{Lod, ModelKey, generate};
    use citysim_sim::Zone;

    const SCHOOLS: [Facility; 3] = [Facility::PrimarySchool, Facility::SecondarySchool, Facility::College];

    fn key(f: Facility, variant: u8) -> ModelKey {
        let [w, d] = f.spec().size;
        ModelKey {
            facility: Some(f),
            ..ModelKey::of(Zone::Commercial, (w, d), 1, variant)
        }
    }

    fn lot_of(f: Facility) -> Rect {
        let [w, d] = f.spec().size;
        let (w, d) = (w as f32 * citysim_sim::CELL_SIZE, d as f32 * citysim_sim::CELL_SIZE);
        Rect {
            x0: -w * 0.5,
            x1: w * 0.5,
            z0: -d * 0.5,
            z1: d * 0.5,
        }
    }

    /// Every school stays on its lot, stands on the ground, records one door near the sim's on its front half, and
    /// each level of detail is lighter than the one before.
    #[test]
    fn schools_stay_on_their_lots_with_their_doors() {
        for f in SCHOOLS {
            let spec = f.spec();
            let lot = lot_of(f);
            for variant in 0..12 {
                let mut tris = Vec::new();
                for lod in Lod::ALL {
                    let m = generate(key(f, variant), lod);
                    let mut top: f32 = 0.0;
                    for p in &m.pos {
                        assert!(p.iter().all(|v| v.is_finite()), "{f:?}");
                        assert!(
                            p[0].abs() <= lot.x1 + 0.05 && p[2].abs() <= lot.z1 + 0.05,
                            "{f:?} {variant} {lod:?} {p:?}"
                        );
                        assert!(p[1] >= -0.01, "{f:?} {lod:?} {p:?}");
                        top = top.max(p[1]);
                    }
                    let (lo, hi) = match f {
                        Facility::PrimarySchool => (17.0, 22.0),
                        Facility::SecondarySchool => (12.0, 22.0),
                        _ => (12.0, 20.0),
                    };
                    assert!(top > lo && top < hi, "{f:?} {variant} {lod:?} {top}");
                    let door = lot.x0 + spec.door * lot.w();
                    assert_eq!(m.doors.len(), 1, "{f:?} {lod:?} {:?}", m.doors);
                    assert!(
                        m.doors.iter().all(|p| (p.x - door).abs() < 3.5 && p.z > 0.0),
                        "{f:?} {lod:?} {:?} (door at {door})",
                        m.doors
                    );
                    assert!(m.emitters.is_empty(), "{f:?}");
                    tris.push(m.triangle_count());
                }
                assert!(tris[0] > tris[1] && tris[1] > tris[2], "{f:?} {tris:?}");
                if variant == 0 {
                    println!("{f:?}: {tris:?} triangles");
                }
            }
        }
    }
}

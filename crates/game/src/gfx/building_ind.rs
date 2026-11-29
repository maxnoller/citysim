//! Industry: the works of a small town in brick, render and metal, with
//! their yards. See `building_gen` for the frame and the levels of detail.
//!
//! By seed a lot gets one of five forms:
//! * a workshop: a rendered or brick building under a tiled roof, its
//!   office end with windows and the door, roller doors in the rest;
//! * a gabled brick hall: its gable to the street between brick piers, a
//!   big roller door in it (two halls side by side on a wide lot);
//! * a shed hall with a sawtooth roof, its north lights glazed;
//! * a warehouse in profiled metal, dock doors and an office annex;
//! * a modest process plant: a shed with silos or tanks and a pipe rack.
//!
//! The works' name (`names::works_name`) is over the door in letters (on a
//! sign board, or painted on a brick gable). Metal walls and roofs are
//! profiled cladding (`Glow::Cladding`), brick walls `Glow::Brick`.

use bevy::prelude::*;

use super::building_gen::{Face, Rect, Roof, Win, body, flat_roof, lot_ground, pitched, spread};
use super::building_work::letters;
use super::lot_props;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::Stream;
use super::palette::{self, mix, shade};
use super::props;

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Workshop,
    BrickHall,
    Saw,
    Warehouse,
    Plant,
}

/// Slate-grey fibre cement of a shed roof.
const FIBRE: Color = Color::srgb_u32(0x8C8F8B);

pub(super) fn works(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, level: u8) {
    let ground = mix(palette::YARD_CONCRETE, palette::EARTH, rng.range(0.0, 0.5));
    m.glow(Glow::Soil, super::mesh_util::SOIL_GRAVEL, |m| {
        lot_ground(m, lot, ground)
    });
    let clad = mix(
        rng.pick(&palette::CLADDING),
        palette::SHOP_WALLS[1],
        rng.range(0.0, 0.25),
    );
    let big = lot.w() > 12.0;
    let form = match rng.below(20) {
        0..=6 => Form::Workshop,
        7..=10 => Form::BrickHall,
        11..=14 => Form::Saw,
        15..=17 => Form::Warehouse,
        _ => Form::Plant,
    };
    let brick_roll = rng.f();
    let brick = match form {
        Form::BrickHall => true,
        Form::Saw => brick_roll < 0.6,
        Form::Workshop => brick_roll < 0.35,
        _ => false,
    };
    let brick_col = rng.pick(&palette::EDGE_BRICKS[..3]);
    let render = rng.pick(&[
        palette::EDGE_WHITES[3],
        palette::EDGE_PASTELS[1],
        palette::EDGE_PASTELS[4],
        palette::STONE,
    ]);
    let (wall, finish) = match form {
        _ if brick => (brick_col, Some(Glow::Brick)),
        Form::Workshop | Form::Saw => (render, None),
        _ => (clad, Some(Glow::Cladding)),
    };
    let tile = rng.pick(&[
        palette::EDGE_ROOFS[0],
        palette::EDGE_ROOFS[2],
        palette::EDGE_ROOFS[4],
        Color::srgb_u32(0x5E6266),
    ]);
    let roof = match form {
        Form::Workshop | Form::BrickHall => tile,
        Form::Saw => FIBRE,
        _ => mix(palette::INDUSTRY_ROOF, wall, rng.range(0.0, 0.25)),
    };
    // Door frames, stripes: a works colour.
    let stripe = rng.pick(&[
        palette::INDUSTRY_STRIPE,
        Color::srgb_u32(0x2F6FB5),
        Color::srgb_u32(0x3F8A5A),
        Color::srgb_u32(0x8E2F2A),
        palette::ANTHRACITE,
    ]);
    let sign = rng.pick(&palette::FIRM_SIGNS);
    let name = names::works_name(rng.next_u32());
    let margin = 0.6;
    let plant_w = if form == Form::Plant {
        (lot.w() * 0.38).clamp(3.0, 7.0)
    } else {
        0.0
    };
    let side_yard = if big { 0.0 } else { rng.range(0.0, 1.5) };
    let body_r = Rect {
        x0: lot.x0 + margin,
        x1: lot.x1 - margin - plant_w - side_yard,
        z0: lot.z0 + margin,
        z1: lot.z1 - if big { 5.0 } else { 2.2 },
    };
    let h = if level >= 2 {
        rng.range(6.0, 7.5)
    } else {
        rng.range(4.4, 5.4)
    } * if form == Form::Warehouse { 1.08 } else { 1.0 };
    let plinth = shade(palette::YARD_CONCRETE, 0.85);
    let metal = finish == Some(Glow::Cladding);
    let faces = Face::of(body_r, 0.0);
    let f = faces[0];
    // Bodies: a brick hall is one or two gabled halls side by side.
    let halls: Vec<Rect> = if form == Form::BrickHall && big {
        let mid = body_r.cx();
        vec![
            Rect {
                x1: mid - 0.1,
                ..body_r
            },
            Rect {
                x0: mid + 0.1,
                ..body_r
            },
        ]
    } else {
        vec![body_r]
    };
    for r in &halls {
        body(m, *r, 0.0, h, wall, wall, finish);
    }
    if metal || brick {
        m.cuboid(
            Vec3::new(body_r.x0 - 0.05, 0.0, body_r.z0 - 0.05),
            Vec3::new(body_r.x1 + 0.05, 0.5, body_r.z1 + 0.05),
            plinth,
        );
    }
    let win = Win {
        frame: if brick {
            palette::WINDOW_FRAME
        } else {
            palette::ANTHRACITE
        },
        glass: palette::WINDOW,
        sill: m.fine.then_some(palette::STONE),
        bars: 2,
        shutters: None,
    };
    match form {
        Form::Workshop => {
            // The office end (two floors of windows and the door) and the
            // hall end (roller doors, high windows).
            let ow = (f.width * 0.36).clamp(3.2, 5.0);
            let office_left = rng.chance(0.5);
            let (o0, o1) = if office_left {
                (0.0, ow)
            } else {
                (f.width - ow, f.width)
            };
            for fi in [0, 2] {
                let ff = faces[fi];
                let (a0, a1) = if fi == 0 {
                    (o0, o1)
                } else {
                    (ff.width - o1, ff.width - o0)
                };
                let n = (((a1 - a0) / 1.8).floor() as usize).max(1);
                for (k, a) in spread(a1 - a0, n).into_iter().enumerate() {
                    if fi == 0 && k == 0 {
                        continue;
                    }
                    ff.window_s(m, a0 + a, 1.0, 1.1, 1.3, &win);
                    if h > 5.5 {
                        ff.window_s(m, a0 + a, 3.8, 1.1, 1.2, &win);
                    }
                }
            }
            let door = o0 + spread(o1 - o0, (((o1 - o0) / 1.8).floor() as usize).max(1))[0];
            f.door(m, door, 0.0, 1.0, 2.2, win.frame, palette::ANTHRACITE, plinth);
            // The sign board over the door.
            sign_board(m, &f, door, 2.55, (ow - 0.4).max(2.6), sign, &name);
            let (h0, h1) = if office_left {
                (ow + 0.4, f.width)
            } else {
                (0.0, f.width - ow - 0.4)
            };
            let doors = if h1 - h0 > 7.5 { 2 } else { 1 };
            for a in spread(h1 - h0, doors) {
                roller_door(m, &f, h0 + a, 1.5, 3.3f32.min(h - 1.0), stripe);
            }
            high_windows(m, &faces[1], h, &win);
            high_windows(m, &faces[3], h, &win);
            pitched(
                m,
                body_r,
                h,
                body_r.d() * 0.5 * rng.range(0.45, 0.6),
                &Roof {
                    along_x: true,
                    hip: false,
                    over: 0.35,
                    color: roof,
                    wall,
                    finish: Glow::Roof,
                },
            );
        }
        Form::BrickHall => {
            let pitch = rng.range(0.5, 0.65);
            for (i, r) in halls.iter().enumerate() {
                let hf = Face::of(*r, 0.0);
                for (fi, ff) in hf.iter().enumerate() {
                    // Piers between tall windows (mid), windows lit by bay.
                    let n = ((ff.width / 3.0).round() as usize).max(1);
                    for k in 0..=n {
                        let a = ff.width * k as f32 / n as f32;
                        if !m.lod {
                            ff.slab(
                                m,
                                (a - 0.25).max(0.0),
                                (a + 0.25).min(ff.width),
                                0.0,
                                h,
                                0.12,
                                wall,
                                wall,
                            );
                        }
                    }
                    if fi == 0 {
                        continue;
                    }
                    for a in spread(ff.width, n) {
                        ff.window_s(m, a, 1.6, 1.4, (h - 2.6).max(1.6), &win);
                    }
                }
                let ff = hf[0];
                // The big door in the gable, the name over it, a round
                // window high up.
                let dh = 3.6f32.min(h - 0.8);
                roller_door(m, &ff, ff.width * 0.5, 1.7, dh, stripe);
                // A door for people beside it.
                let pa = (ff.width * 0.5 + 2.45).min(ff.width - 0.6);
                ff.door(m, pa, 0.0, 0.9, 2.1, win.frame, stripe, plinth);
                let ink = palette::WINDOW_FRAME;
                let lw = ff.width - 1.2;
                if i == 0 || halls.len() == 1 {
                    letters(m, &ff, 0.6, 0.6 + lw, h - 0.5, h + 0.35, 0.13, ink, &name);
                }
                let rise = r.w() * 0.5 * pitch;
                if rise > 1.6 {
                    let oc = ff.at(ff.width * 0.5, h + rise * 0.45, 0.13);
                    m.glow(Glow::Window, super::building_gen::wrand(oc), |m| {
                        let ring: Vec<Vec3> = (0..8)
                            .map(|k| {
                                let t = k as f32 / 8.0 * std::f32::consts::TAU;
                                oc + Vec3::new(t.cos(), t.sin(), 0.0) * 0.5
                            })
                            .collect();
                        for k in 0..8 {
                            m.tri_facing(oc, ring[k], ring[(k + 1) % 8], Vec3::Z, palette::WINDOW);
                        }
                    });
                }
                // A stone band at the eaves (mid).
                if !m.lod {
                    for ff in &hf {
                        ff.rect(m, 0.0, ff.width, h - 0.35, h - 0.15, 0.13, palette::STONE);
                    }
                }
                pitched(
                    m,
                    *r,
                    h,
                    rise,
                    &Roof {
                        along_x: false,
                        hip: false,
                        over: 0.3,
                        color: roof,
                        wall,
                        finish: Glow::Roof,
                    },
                );
            }
            // The side door into the hall.
            let sf = faces[1];
            sf.door(m, sf.width - 1.6, 0.0, 1.0, 2.2, win.frame, stripe, plinth);
        }
        Form::Saw | Form::Plant => {
            // Loading doors and the office door with the name.
            let doors = if big { 2 } else { 1 };
            for (i, a) in spread(f.width, doors + 1).into_iter().enumerate() {
                if i == doors {
                    f.door(m, a, 0.0, 1.0, 2.2, win.frame, palette::DOOR, plinth);
                    sign_board(m, &f, a, 2.55, 3.2, sign, &name);
                    continue;
                }
                roller_door(m, &f, a, 1.6, 3.35, stripe);
            }
            if metal {
                metal_trim(m, &faces, h, wall, stripe);
            } else {
                high_windows(m, &faces[1], h, &win);
                high_windows(m, &faces[3], h, &win);
            }
            if form == Form::Saw {
                saw_roof(m, body_r, h, roof, wall);
            } else {
                rng.f();
                shed_roof(m, rng, body_r, h, 0.16, roof, wall);
            }
        }
        Form::Warehouse => {
            // A row of dock doors with a canopy, the office annex at one
            // end with the name.
            metal_trim(m, &faces, h, wall, stripe);
            let annex_w = (f.width * 0.28).clamp(3.0, 5.0);
            let annex_left = rng.chance(0.5);
            let (d0, d1) = if annex_left {
                (annex_w + 0.4, f.width)
            } else {
                (0.0, f.width - annex_w - 0.4)
            };
            let n = (((d1 - d0) / 3.4).floor() as usize).max(1);
            for a in spread(d1 - d0, n) {
                dock_door(m, &f, d0 + a, stripe);
            }
            f.slab(
                m,
                d0 + 0.2,
                d1 - 0.2,
                3.9,
                4.05,
                1.4,
                shade(wall, 0.8),
                shade(roof, 1.1),
            );
            let ax0 = if annex_left { body_r.x0 } else { body_r.x1 - annex_w };
            let ar = Rect {
                x0: ax0,
                x1: ax0 + annex_w,
                z0: body_r.z1 - 3.0,
                z1: body_r.z1 + 0.6,
            };
            annex(m, rng, ar, stripe);
            let af = Face::of(ar, 0.0)[0];
            letters(m, &af, 0.2, af.width - 0.2, 5.3, 5.8, 0.04, sign, &name);
            shed_roof(m, rng, body_r, h, 0.1, roof, wall);
        }
    }
    // Side door and a vent louvre (near).
    m.fine_only(|m| {
        let s = faces[3];
        s.rect(m, 1.0, 1.9, 0.0, 2.1, 0.03, shade(wall, 0.7));
    });
    // Yard to the side and in front.
    let yard = Rect {
        x0: body_r.x1 + 0.3,
        x1: lot.x1 - 0.3,
        z0: body_r.z1 + 0.3,
        z1: lot.z1 - 0.3,
    };
    if form == Form::Plant {
        plant(
            m,
            rng,
            Rect {
                x0: body_r.x1 + 0.4,
                x1: lot.x1 - 0.4,
                z0: lot.z0 + 0.5,
                z1: body_r.z1,
            },
            level,
            stripe,
        );
    }
    let stack = rng.chance(if level >= 2 { 0.5 } else { 0.15 }) || form == Form::Plant;
    let stack_x = if rng.chance(0.5) {
        body_r.x0 + 1.0
    } else {
        body_r.x1 - 1.0
    };
    let stack_h = if level >= 2 {
        rng.range(5.0, 8.0) + if big { 2.0 } else { 0.0 }
    } else {
        rng.range(2.2, 3.6)
    };
    if stack {
        let c = Vec3::new(stack_x, h - 0.5, body_r.z0 + 1.0);
        let ch = stack_h;
        if brick || level >= 2 && form != Form::Plant && form != Form::Warehouse {
            // A round brick chimney with a darker crown.
            let col = if brick { shade(brick_col, 0.9) } else { palette::BRICK };
            m.surface(Glow::Brick, |m| m.cylinder(c, 0.5, ch, 8, col, shade(col, 0.45)));
            m.cylinder(c + Vec3::Y * (ch - 0.6), 0.6, 0.6, 8, shade(col, 0.7), shade(col, 0.4));
        } else {
            m.cylinder(c, 0.4, ch, 8, palette::TANK, shade(palette::TANK, 0.4));
            m.cylinder(
                c + Vec3::Y * (ch - 0.5),
                0.46,
                0.3,
                8,
                shade(palette::TANK, 0.8),
                palette::TANK,
            );
        }
        if level >= 2 {
            m.emitters.push(c + Vec3::Y * ch);
        }
        m.fine_only(|m| {
            m.cuboid(
                c + Vec3::new(-0.2, 0.0, 0.47),
                c + Vec3::new(0.2, ch - 0.9, 0.52),
                palette::METAL_DARK,
            );
        });
    }
    // The yard: pallets, crates or a tank, a skip, a van or lorry.
    let front = lot.z1 - body_r.z1;
    let tanks = form != Form::Plant && rng.chance(0.35);
    if tanks {
        let r = rng.range(0.8, 1.1);
        let th = rng.range(2.0, 3.0);
        if yard.w() > 2.0 * r + 0.2 {
            tank(m, Vec3::new(yard.cx(), 0.0, body_r.z0 + 1.5), r, th);
        }
    } else {
        let n = 2 + rng.below(4);
        let x = body_r.x1 - 1.0;
        for i in 0..n {
            let base = Vec3::new(x - (i % 3) as f32 * 0.95, (i / 3) as f32 * 0.85, body_r.z1 + 1.0);
            if front > 2.2 {
                props::crate_box(m, base, 0.85, rng.range(-0.15, 0.15));
            } else {
                rng.f();
            }
        }
    }
    if front > 2.6 {
        m.detail_only(|m| {
            for k in 0..1 + rng.below(3) {
                let c = Vec2::new(body_r.x0 + 1.0 + k as f32 * 1.5, lot.z1 - 1.0);
                lot_props::pallets(m, rng, c);
            }
        });
        let skip = rng.chance(0.4);
        let fork = rng.chance(0.4);
        m.fine_only(|m| {
            if skip && yard.w() > 2.4 {
                lot_props::skip(m, Vec3::new(yard.cx(), 0.0, lot.z1 - 1.3), stripe);
            }
            if fork {
                lot_props::forklift(m, Vec3::new(body_r.x0 + 3.0, 0.0, body_r.z1 + 1.4), 0.4);
            }
        });
    }
    if lot.d() > 12.0 && front > 5.5 && rng.chance(0.5) {
        let (cab, cargo, stripe) = rng.pick(&palette::TRUCK_LIVERIES);
        let body_kind = rng.below(3);
        let lod = if m.lod {
            super::building_gen::Lod::Far
        } else if m.fine {
            super::building_gen::Lod::Near
        } else {
            super::building_gen::Lod::Mid
        };
        let t = super::lorry_gen::truck_model(cab, cargo, stripe, body_kind, lod);
        let start = m.pos.len();
        let c = Vec3::new(body_r.cx() + rng.range(-1.0, 1.0), 0.03, body_r.z1 + front * 0.55);
        m.append(
            &t,
            c,
            std::f32::consts::FRAC_PI_2 * if rng.chance(0.5) { 1.0 } else { -1.0 },
            Vec3::ONE,
            [1.0; 4],
        );
        for uv in &mut m.uv[start..] {
            *uv = [0.0, 0.0];
        }
    }
    // A fence along the side and back (near): mesh panels on posts.
    m.fine_only(|m| {
        let post = palette::ANTHRACITE;
        let e = 0.2;
        let runs = [
            (Vec2::new(lot.x0 + e, lot.z0 + e), Vec2::new(lot.x1 - e, lot.z0 + e)),
            (Vec2::new(lot.x1 - e, lot.z0 + e), Vec2::new(lot.x1 - e, lot.z1 - 2.0)),
        ];
        for (a, b) in runs {
            let len = a.distance(b);
            let n = (len / 2.5).ceil().max(1.0) as usize;
            for i in 0..=n {
                let p = a + (b - a) * (i as f32 / n as f32);
                m.cuboid(
                    Vec3::new(p.x - 0.03, 0.0, p.y - 0.03),
                    Vec3::new(p.x + 0.03, 1.9, p.y + 0.03),
                    post,
                );
            }
            let dir = (b - a).normalize();
            let nrm = Vec3::new(-dir.y, 0.0, dir.x);
            let q = [
                Vec3::new(a.x, 0.05, a.y),
                Vec3::new(b.x, 0.05, b.y),
                Vec3::new(b.x, 1.8, b.y),
                Vec3::new(a.x, 1.8, a.y),
            ];
            m.surface(Glow::Cladding, |m| {
                m.quad_facing(q, nrm, shade(post, 1.3));
                m.quad_facing(q, -nrm, shade(post, 1.3));
            });
        }
    });
}

/// A sign board centred at `a` on face `f` from `y`: the works' colour
/// with the name in white letters.
fn sign_board(m: &mut MeshBuilder, f: &Face, a: f32, y: f32, w: f32, color: Color, name: &str) {
    f.slab(m, a - w * 0.5, a + w * 0.5, y, y + 0.6, 0.08, color, shade(color, 1.1));
    letters(
        m,
        f,
        a - w * 0.5 + 0.1,
        a + w * 0.5 - 0.1,
        y + 0.08,
        y + 0.52,
        0.09,
        palette::WINDOW_FRAME,
        name,
    );
}

/// A row of high windows along face `f` of a hall `h` tall.
fn high_windows(m: &mut MeshBuilder, f: &Face, h: f32, win: &Win) {
    let n = ((f.width / 3.0).floor() as usize).max(1);
    for a in spread(f.width, n) {
        f.window_s(m, a, h - 2.0, 1.6, 1.1, win);
    }
}

/// A metal shed's stripe under the eaves, high windows and corner
/// flashings.
fn metal_trim(m: &mut MeshBuilder, faces: &[Face; 4], h: f32, wall: Color, stripe: Color) {
    for f in faces {
        f.rect(m, 0.0, f.width, h - 0.9, h - 0.55, 0.02, stripe);
        let per = ((f.width / 3.0).floor() as usize).max(1);
        for a in spread(f.width, per) {
            f.lit_rect(
                m,
                Glow::Window,
                a - 0.7,
                a + 0.7,
                h - 2.0,
                h - 1.2,
                0.03,
                palette::WINDOW,
            );
        }
        if !m.lod {
            for a in [0.0, f.width - 0.12] {
                f.rect(m, a, a + 0.12, 0.6, h, 0.02, shade(wall, 0.8));
            }
        }
    }
}

/// A sawtooth roof over `r` from `h`: teeth across x, each with a glazed
/// north light (a vertical face towards -x) and a slope down to +x.
fn saw_roof(m: &mut MeshBuilder, r: Rect, h: f32, roof: Color, wall: Color) {
    let teeth = ((r.w() / 3.5).round() as usize).max(2);
    let tw = r.w() / teeth as f32;
    for t in 0..teeth {
        let x0 = r.x0 + t as f32 * tw;
        let x1 = x0 + tw;
        let rh = 1.7;
        let (a, b, c, d) = (
            Vec3::new(x0, h, r.z0),
            Vec3::new(x0, h, r.z1),
            Vec3::new(x0, h + rh, r.z1),
            Vec3::new(x0, h + rh, r.z0),
        );
        m.glow(Glow::Shop, (t as f32 * 0.37).fract(), |m| {
            m.quad(a, b, c, d, palette::GLASS)
        });
        m.surface(Glow::Cladding, |m| {
            m.quad(d, c, Vec3::new(x1, h, r.z1), Vec3::new(x1, h, r.z0), roof)
        });
        m.tri(a, d, Vec3::new(x1, h, r.z0), wall);
        m.tri(b, Vec3::new(x1, h, r.z1), c, wall);
        m.fine_only(|m| {
            // Glazing bars on the north lights.
            let n = ((r.d() / 1.2) as usize).max(1);
            for k in 1..n {
                let z = r.z0 + r.d() * k as f32 / n as f32;
                m.quad_facing(
                    [
                        Vec3::new(x0 - 0.01, h, z - 0.04),
                        Vec3::new(x0 - 0.01, h, z + 0.04),
                        Vec3::new(x0 - 0.01, h + rh, z + 0.04),
                        Vec3::new(x0 - 0.01, h + rh, z - 0.04),
                    ],
                    -Vec3::X,
                    palette::METAL_DARK,
                );
            }
        });
    }
}

/// A shallow gabled metal roof over `r` from `h` (`pitch`: rise per
/// depth), with roof lights along the slopes (mid) and vents (near).
fn shed_roof(m: &mut MeshBuilder, rng: &mut Stream, r: Rect, h: f32, pitch: f32, roof: Color, wall: Color) {
    pitched(
        m,
        r,
        h,
        r.d() * pitch,
        &Roof {
            along_x: true,
            hip: false,
            over: 0.25,
            color: roof,
            wall,
            finish: Glow::Cladding,
        },
    );
    if !m.lod && r.w() > 6.0 {
        let n = ((r.w() - 2.0) / 3.0) as usize;
        for a in spread(r.w() - 2.0, n) {
            let x = r.x0 + 1.0 + a;
            for (z0, z1) in [
                (r.cz() + 0.6, r.cz() + r.d() * 0.3),
                (r.cz() - r.d() * 0.3, r.cz() - 0.6),
            ] {
                let y0 = super::building_gen::roof_height(r, h, r.d() * pitch, true, x, z0) + 0.04;
                let y1 = super::building_gen::roof_height(r, h, r.d() * pitch, true, x, z1) + 0.04;
                let n = Vec3::new(0.0, 1.0, if z0 > r.cz() { pitch * 2.0 } else { -pitch * 2.0 }).normalize();
                m.glow(Glow::Shop, 0.9, |m| {
                    m.quad_facing(
                        [
                            Vec3::new(x - 0.5, y0, z0),
                            Vec3::new(x + 0.5, y0, z0),
                            Vec3::new(x + 0.5, y1, z1),
                            Vec3::new(x - 0.5, y1, z1),
                        ],
                        n,
                        mix(palette::GLASS, Color::WHITE, 0.3),
                    )
                });
            }
        }
    }
    let vents = rng.below(3);
    m.fine_only(|m| {
        for k in 0..vents {
            let x = r.x0 + 1.5 + k as f32 * 2.5;
            if x > r.x1 - 1.0 {
                break;
            }
            let y = h + r.d() * pitch * 0.9;
            m.cylinder(
                Vec3::new(x, y - 0.3, r.cz()),
                0.3,
                0.9,
                8,
                palette::TANK,
                shade(palette::TANK, 0.7),
            );
            m.cone(
                Vec3::new(x, y + 0.6, r.cz()),
                0.4,
                0.3,
                8,
                shade(palette::TANK, 1.1),
                0.0,
            );
        }
    });
}

fn roller_door(m: &mut MeshBuilder, f: &Face, a: f32, dw: f32, h: f32, stripe: Color) {
    f.rect(m, a - dw - 0.12, a + dw + 0.12, 0.0, h + 0.15, 0.03, stripe);
    f.rect(m, a - dw, a + dw, 0.0, h, 0.05, shade(palette::INDUSTRY_ROOF, 1.1));
    if m.lod {
        return;
    }
    let slat = shade(palette::INDUSTRY_ROOF, 0.8);
    let step = if m.fine { 0.21 } else { 0.42 };
    let mut y = 0.4;
    while y < h - 0.1 {
        f.rect(m, a - dw, a + dw, y, y + 0.05, 0.06, slat);
        y += step;
    }
    // Housing box over it and yellow-black bollards either side (near).
    f.slab(
        m,
        a - dw - 0.1,
        a + dw + 0.1,
        h,
        h + 0.4,
        0.3,
        shade(palette::INDUSTRY_ROOF, 0.9),
        palette::INDUSTRY_ROOF,
    );
    m.fine_only(|m| {
        for x in [a - dw - 0.35, a + dw + 0.35] {
            let p = f.at(x, 0.0, 0.3);
            m.cylinder(p, 0.1, 1.0, 6, Color::srgb_u32(0xE8C25A), Color::srgb_u32(0x26282B));
            m.cylinder(
                p + Vec3::Y * 0.5,
                0.105,
                0.15,
                6,
                Color::srgb_u32(0x26282B),
                Color::srgb_u32(0x26282B),
            );
        }
    });
}

/// A dock door at `a`: a raised door with a dark shelter round it, the
/// leveller plate and two bumpers.
fn dock_door(m: &mut MeshBuilder, f: &Face, a: f32, stripe: Color) {
    let dw = 1.3;
    let seal = Color::srgb_u32(0x2A2D31);
    f.rect(m, a - dw - 0.3, a + dw + 0.3, 1.0, 3.9, 0.04, seal);
    f.rect(m, a - dw, a + dw, 1.2, 3.6, 0.06, shade(palette::INDUSTRY_ROOF, 1.12));
    if m.lod {
        return;
    }
    f.rect(m, a - dw - 0.3, a + dw + 0.3, 3.6, 3.9, 0.07, stripe);
    let slat = shade(palette::INDUSTRY_ROOF, 0.82);
    let mut y = 1.5;
    while y < 3.5 {
        f.rect(m, a - dw, a + dw, y, y + 0.05, 0.07, slat);
        y += if m.fine { 0.22 } else { 0.44 };
    }
    m.fine_only(|m| {
        // Dock platform edge, leveller, bumpers.
        f.slab(
            m,
            a - dw,
            a + dw,
            0.0,
            1.0,
            0.35,
            shade(palette::YARD_CONCRETE, 0.8),
            shade(palette::YARD_CONCRETE, 0.95),
        );
        for x in [a - dw + 0.2, a + dw - 0.4] {
            f.slab(m, x, x + 0.2, 0.55, 0.95, 0.5, seal, seal);
        }
        f.slab(
            m,
            a - dw + 0.4,
            a + dw - 0.4,
            0.95,
            1.0,
            0.4,
            Color::srgb_u32(0xE8C25A),
            Color::srgb_u32(0xE8C25A),
        );
    });
}

/// Two-storey office annex of a warehouse.
fn annex(m: &mut MeshBuilder, rng: &mut Stream, r: Rect, stripe: Color) {
    let wall = mix(palette::OFFICE_WALLS[rng.below(6) as usize], palette::WINDOW_FRAME, 0.3);
    let top = 6.4;
    body(m, r, 0.0, top, wall, wall, None);
    let win = Win {
        frame: palette::METAL_DARK,
        glass: palette::GLASS,
        sill: None,
        bars: 1,
        shutters: None,
    };
    let faces = Face::of(r, 0.0);
    for (fi, f) in faces.iter().enumerate() {
        if fi == 2 {
            continue;
        }
        let n = ((f.width / 1.6) as usize).max(1);
        for a in spread(f.width, n) {
            for y in [0.9, 4.0] {
                if fi == 0 && y < 1.0 && (a - f.width * 0.5).abs() < 0.8 {
                    continue;
                }
                f.window_s(m, a, y, 1.0, 1.4, &win);
            }
        }
    }
    let f = faces[0];
    f.door(
        m,
        f.width * 0.5,
        0.0,
        1.1,
        2.3,
        palette::METAL_DARK,
        shade(palette::GLASS, 0.7),
        palette::YARD_CONCRETE,
    );
    f.slab(
        m,
        f.width * 0.5 - 1.0,
        f.width * 0.5 + 1.0,
        2.6,
        2.75,
        1.0,
        stripe,
        stripe,
    );
    flat_roof(m, r, top, wall, palette::ROOF_FLAT, 0.4);
    if !m.lod {
        f.rect(m, 0.0, f.width, top - 0.6, top - 0.2, 0.03, stripe);
    }
}

/// A vertical tank with a domed top and (near) a ladder.
fn tank(m: &mut MeshBuilder, pos: Vec3, r: f32, h: f32) {
    m.cylinder(pos, r, h, 10, palette::TANK, shade(palette::TANK, 1.1));
    m.cone(pos + Vec3::Y * h, r, r * 0.35, 10, shade(palette::TANK, 1.06), 0.0);
    if !m.lod {
        // Weld bands.
        m.cylinder(
            pos + Vec3::Y * (h * 0.5),
            r + 0.02,
            0.06,
            10,
            shade(palette::TANK, 0.85),
            shade(palette::TANK, 0.85),
        );
    }
    m.fine_only(|m| {
        m.cuboid(
            pos + Vec3::new(-0.18, 0.0, r - 0.02),
            pos + Vec3::new(0.18, h + 0.2, r + 0.05),
            palette::METAL_DARK,
        );
    });
}

/// The process part of a plant in `r`: silos with conical tops or tanks,
/// a pipe rack joining them to the shed.
fn plant(m: &mut MeshBuilder, rng: &mut Stream, r: Rect, level: u8, stripe: Color) {
    if r.w() < 2.4 || r.d() < 3.0 {
        return;
    }
    let silos = rng.chance(0.5);
    let rad = (r.w() * 0.5 - 0.2).min(1.5);
    let n = ((r.d() / (rad * 2.0 + 0.4)) as usize).clamp(1, 3);
    let hgt = if level >= 2 {
        rng.range(5.5, 7.5)
    } else {
        rng.range(4.0, 5.5)
    };
    let cx = r.cx();
    let mut tops = Vec::new();
    for i in 0..n {
        let cz = r.z0 + (rad + 0.2) + i as f32 * (rad * 2.0 + 0.4);
        let base = Vec3::new(cx, 0.0, cz);
        if silos {
            // Silo on legs with a conical hopper and a cone roof.
            let legs = 1.8;
            m.cylinder(
                base + Vec3::Y * legs,
                rad,
                hgt - legs,
                12,
                palette::TANK,
                shade(palette::TANK, 1.1),
            );
            m.cone(
                base + Vec3::Y * (hgt),
                rad,
                rad * 0.6,
                12,
                shade(palette::TANK, 1.08),
                0.0,
            );
            if !m.lod {
                // Hopper (an inverted cone drawn as a short taper).
                m.cylinder(
                    base + Vec3::Y * (legs - 0.6),
                    rad * 0.4,
                    0.6,
                    8,
                    shade(palette::TANK, 0.85),
                    palette::TANK,
                );
                for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let p = base + Vec3::new(dx * rad * 0.7, 0.0, dz * rad * 0.7);
                    m.cuboid(
                        p - Vec3::new(0.08, 0.0, 0.08),
                        p + Vec3::new(0.08, legs + 0.2, 0.08),
                        palette::METAL_DARK,
                    );
                }
                m.cylinder(base + Vec3::Y * (hgt * 0.75), rad + 0.02, 0.25, 12, stripe, stripe);
            }
        } else {
            tank(m, base, rad, hgt * 0.6);
        }
        tops.push(base + Vec3::Y * (if silos { hgt } else { hgt * 0.6 }));
    }
    // Pipe rack from the tanks to the shed wall (mid).
    if !m.lod {
        let y = 3.2;
        let z0 = r.z0 + 0.4;
        let z1 = r.z1 - 0.4;
        let px = r.x0 + 0.15;
        for z in [z0, z1] {
            m.cuboid(
                Vec3::new(px - 0.08, 0.0, z - 0.08),
                Vec3::new(px + 0.08, y, z + 0.08),
                palette::METAL_DARK,
            );
        }
        for (k, col) in [palette::TANK, palette::INDUSTRY_STRIPE, Color::srgb_u32(0x3F8A5A)]
            .into_iter()
            .enumerate()
        {
            let yy = y + 0.1 + k as f32 * 0.22;
            m.cuboid(Vec3::new(px - 0.09, yy, z0), Vec3::new(px + 0.09, yy + 0.16, z1), col);
        }
        // A walkway across the silo tops (near).
        m.fine_only(|m| {
            if tops.len() > 1 {
                let t = tops[0].y + 0.3;
                m.cuboid(
                    Vec3::new(cx - 0.4, t, tops[0].z),
                    Vec3::new(cx + 0.4, t + 0.08, tops[tops.len() - 1].z),
                    palette::METAL_DARK,
                );
                for z in [tops[0].z, tops[tops.len() - 1].z] {
                    m.cuboid(
                        Vec3::new(cx + 0.36, t, z - 0.02),
                        Vec3::new(cx + 0.4, t + 1.0, z + 0.02),
                        palette::INDUSTRY_STRIPE,
                    );
                }
            }
        });
    }
}

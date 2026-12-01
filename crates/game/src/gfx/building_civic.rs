//! Models of the stations the player places for fire, police and health (`citysim_sim::services`), in the look of
//! the town's other public buildings: rendered blocks under flat roofs, windows in rows, a little brick.
//!
//! * Fire station: the appliance hall to the road at the drive, two tall red sectional doors (four on the main fire
//!   station) between piers, a concrete apron with keep-clear hatching before them, the station's emblem over them;
//!   an office and crew wing of two storeys (three) beside the hall, a hose tower over the back of the hall. The main
//!   fire station has a training yard behind with a drill tower of open floors and a radio mast on its roof.
//! * Police station: a three-storey block on a dark stone plinth, its entrance under a canopy with a lit blue sign
//!   panel (an invented star, no words) over it, a radio mast, the yard for the patrol cars behind a wall and a
//!   sliding gate at the drive, carports at its back.
//! * Clinic: a small two-storey practice in pastel render, a flat or tiled hipped roof, a canopy and a ramp at the
//!   door, a lit green cross on a panel by the door and on a blade sign at the corner, a lawn and a lay-by at the
//!   drive.
//! * Hospital: a five-storey front block of ribbon windows with two four-storey wings behind round a garden court,
//!   the glazed entrance hall under a deep canopy on columns with a white H on blue, the emergency annex at the drive
//!   with its ambulance bay under a canopy, a red band over it, and a helipad on the roof, lit at its edge.
//!
//! The same frame and levels of detail as `building_svc`: the lot centred on the origin, the front towards `+z`, the
//! whole lot the model's; every level draws the same random numbers (all of them at the start of each model).

use bevy::prelude::*;
use citysim_sim::Facility;

use super::building_gen::{Face, Rect, Win, body, flat_patch, flat_roof, hedge, lot_ground, pitched_roof, spread};
use super::mesh_util::{Glow, MeshBuilder};
use super::noise::Stream;
use super::palette::{self, mix, shade};

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// Fire red of the bay doors and the emblem; the white of bands.
const FIRE_RED: Color = c(0xB3261E);
const BAND_WHITE: Color = c(0xF1F1EC);
/// Keep-clear hatching on an apron.
const HATCH_YELLOW: Color = c(0xE2B630);
const CONCRETE: Color = c(0xB4B0A6);
/// The police sign's blue.
const POLICE_BLUE: Color = c(0x1C4A9A);
/// The hospital's sign blue, its accent and the emergency band.
const HOSPITAL_BLUE: Color = c(0x1F5AA8);
const EMERGENCY_RED: Color = c(0xC8382A);
/// Pale renders of public buildings.
const PUBLIC_RENDERS: [Color; 5] = [c(0xEEEBE3), c(0xE4E2DA), c(0xE9E1CF), c(0xDCE0DC), c(0xE6DED6)];
/// Light panels of the hospital.
const HOSPITAL_WALLS: [Color; 3] = [c(0xF2F1EC), c(0xEAE8E2), c(0xE6E9E8)];
/// Accents of the hospital's stair cores.
const HOSPITAL_ACCENTS: [Color; 3] = [c(0x7FA9C9), c(0x8DBFA4), c(0xC9B57F)];
/// Renders of a police station: sand, grey-green, stone grey.
const POLICE_RENDERS: [Color; 4] = [c(0xDCD5C2), c(0xCDD4CC), c(0xE2DCCD), c(0xC8CCCC)];
/// Pastel renders of a clinic.
const CLINIC_RENDERS: [Color; 4] = [c(0xEFE3C8), c(0xE3EAD8), c(0xF0DCCB), c(0xDCE5EA)];

/// Storey height of the stations.
const SH: f32 = 3.3;

/// The model of station `facility` on `lot`; the drive at `drive` and the door at `door` (x along the front).
pub(super) fn model(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, facility: Facility, drive: f32, door: f32) {
    match facility {
        Facility::FireStation => fire_station(m, rng, lot, drive, door, false),
        Facility::FireHq => fire_station(m, rng, lot, drive, door, true),
        Facility::PoliceStation => police_station(m, rng, lot, drive, door),
        Facility::Clinic => clinic(m, rng, lot, drive, door),
        Facility::Hospital => hospital(m, rng, lot, drive, door),
        _ => {
            // (Not a station: a plain block, should another facility come here.)
            lot_ground(m, lot, palette::PAVING);
            let r = lot.inset(1.0);
            let h = facility.spec().storeys.max(1) as f32 * SH;
            let wall = rng.pick(&PUBLIC_RENDERS);
            body(m, r, 0.0, h, wall, palette::ROOF_FLAT, None);
            flat_roof(m, r, h, wall, palette::ROOF_FLAT, 0.6);
        }
    }
}

/// Plain windows of a public building.
pub(super) fn plain(frame: Color) -> Win {
    Win {
        frame,
        glass: palette::WINDOW,
        sill: Some(mix(palette::STONE, palette::ROOF_FLAT, 0.4)),
        bars: 1,
        shutters: None,
    }
}

/// A row of windows `w` x `h` on face `f` from `a0` to `a1` about `step` apart, sills at `b`, leaving out those
/// `skip` says.
#[allow(clippy::too_many_arguments)]
pub(super) fn window_row(
    m: &mut MeshBuilder,
    f: &Face,
    (a0, a1): (f32, f32),
    b: f32,
    (w, h): (f32, f32),
    step: f32,
    st: &Win,
    skip: &dyn Fn(f32) -> bool,
) {
    let n = (((a1 - a0) / step).floor() as usize).max(1);
    for a in spread(a1 - a0, n) {
        let a = a0 + a;
        if !skip(a) {
            f.window_s(m, a, b, w, h, st);
        }
    }
}

/// A ribbon of glass on face `f` from `b0` to `b1`: panes about 2.4 m wide, each lit on its own at night, mullions
/// between them (and in them, near).
pub(super) fn ribbon(
    m: &mut MeshBuilder,
    f: &Face,
    (a0, a1): (f32, f32),
    (b0, b1): (f32, f32),
    glass: Color,
    frame: Color,
) {
    let n = (((a1 - a0) / 2.4).round() as usize).max(1);
    let pw = (a1 - a0) / n as f32;
    for k in 0..n {
        let (p0, p1) = (a0 + pw * k as f32 + 0.05, a0 + pw * (k + 1) as f32 - 0.05);
        f.lit_rect(m, Glow::Window, p0, p1, b0, b1, 0.04, glass);
        if !m.lod {
            f.rect(m, p1, p1 + 0.1, b0, b1, 0.035, frame);
        }
        m.fine_only(|m| {
            let mid = (p0 + p1) * 0.5;
            f.rect(m, mid - 0.03, mid + 0.03, b0, b1, 0.05, frame);
        });
    }
}

/// A flat disc of `n` sides on face `f` centred at `(a, b)`, `off` out.
#[allow(clippy::too_many_arguments)]
pub(super) fn disc(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, r: f32, off: f32, n: usize, col: Color) {
    let c = f.at(a, b, off);
    for i in 0..n {
        let t0 = i as f32 / n as f32 * std::f32::consts::TAU;
        let t1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
        let p = |t: f32| f.at(a + r * t.cos(), b + r * t.sin(), off);
        m.tri_facing(c, p(t0), p(t1), f.n, col);
    }
}

/// A six-pointed star (the invented emblem of the police) on face `f` at `(a, b)`.
fn star(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, r: f32, off: f32, col: Color) {
    for k in 0..2 {
        let p = |i: usize| {
            let t = (i as f32 / 3.0 + k as f32 / 6.0) * std::f32::consts::TAU + std::f32::consts::FRAC_PI_2;
            f.at(a + r * t.cos(), b + r * t.sin(), off)
        };
        m.tri_facing(p(0), p(1), p(2), f.n, col);
    }
}

/// A cross of two bars on face `f` at `(a, b)`, `s` across.
fn cross(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, s: f32, off: f32, col: Color) {
    let t = s * 0.34;
    f.rect(m, a - s * 0.5, a + s * 0.5, b - t * 0.5, b + t * 0.5, off, col);
    f.rect(m, a - t * 0.5, a + t * 0.5, b - s * 0.5, b + s * 0.5, off + 0.003, col);
}

/// A lit sign panel on face `f` (a box `out` deep), its face in `col`; what is drawn on it goes in `on`, lit too.
#[allow(clippy::too_many_arguments)]
pub(super) fn sign_panel(
    m: &mut MeshBuilder,
    f: &Face,
    (a0, a1): (f32, f32),
    (b0, b1): (f32, f32),
    out: f32,
    col: Color,
    on: impl FnOnce(&mut MeshBuilder, f32),
) {
    m.glow(Glow::Sign, 0.0, |m| {
        f.slab(m, a0, a1, b0, b1, out, shade(col, 0.8), shade(col, 0.8));
        f.rect(m, a0, a1, b0, b1, out + 0.005, col);
        on(m, out + 0.012);
    });
}

/// A canopy on face `f` from `a0` to `a1` at height `y`, `out` deep, on two posts at its front corners when `posts`.
#[allow(clippy::too_many_arguments)]
pub(super) fn canopy(m: &mut MeshBuilder, f: &Face, (a0, a1): (f32, f32), y: f32, out: f32, col: Color, posts: bool) {
    f.slab(m, a0, a1, y, y + 0.28, out, col, shade(col, 1.1));
    if posts {
        for a in [a0 + 0.25, a1 - 0.25] {
            let p = f.at(a, 0.0, out - 0.25);
            m.cuboid(
                p - Vec3::new(0.11, 0.0, 0.11),
                p + Vec3::new(0.11, y, 0.11),
                palette::ANTHRACITE,
            );
        }
    }
    // Downlights under it (near), lit at night.
    m.fine_only(|m| {
        let n = ((a1 - a0) / 1.6).floor().max(1.0) as usize;
        for a in spread(a1 - a0, n) {
            let p = f.at(a0 + a, y - 0.01, out * 0.5);
            m.glow(Glow::Lamp, 0.0, |m| {
                m.cuboid(
                    p - Vec3::new(0.12, 0.02, 0.12),
                    p + Vec3::new(0.12, 0.0, 0.12),
                    palette::LAMP_GLASS,
                )
            });
        }
    });
}

/// A glazed entrance of width `w` at `a` on face `f`: glass doors lit as a lobby after dark, a frame; records the
/// door.
pub(super) fn glass_entrance(m: &mut MeshBuilder, f: &Face, a: f32, w: f32, h: f32) {
    f.entrance(m, a);
    if !m.lod {
        f.rect(
            m,
            a - w * 0.5 - 0.1,
            a + w * 0.5 + 0.1,
            0.0,
            h + 0.1,
            0.03,
            palette::ANTHRACITE,
        );
    }
    f.lit_rect(
        m,
        Glow::Shop,
        a - w * 0.5,
        a + w * 0.5,
        0.0,
        h,
        0.05,
        shade(palette::GLASS, 0.85),
    );
    m.fine_only(|m| {
        f.rect(m, a - 0.03, a + 0.03, 0.0, h, 0.06, palette::ANTHRACITE);
        f.rect(
            m,
            a - w * 0.5,
            a + w * 0.5,
            h - 0.5,
            h - 0.45,
            0.06,
            palette::ANTHRACITE,
        );
    });
}

/// A radio mast on a roof at `p`: a lattice-looking pole and a few aerials (not far).
pub(super) fn radio_mast(m: &mut MeshBuilder, p: Vec3, h: f32) {
    m.detail_only(|m| {
        m.cuboid(
            p - Vec3::new(0.12, 0.0, 0.12),
            p + Vec3::new(0.12, h, 0.12),
            palette::GUARDRAIL,
        );
        for (y, l) in [(h * 0.55, 1.2), (h * 0.8, 0.9)] {
            m.cuboid(
                p + Vec3::new(-l, y, -0.03),
                p + Vec3::new(l, y + 0.06, 0.03),
                palette::GUARDRAIL,
            );
        }
        m.fine_only(|m| {
            m.cylinder(p + Vec3::Y * h, 0.03, 2.2, 4, palette::GUARDRAIL, palette::GUARDRAIL);
            m.glow(Glow::TailLight, 0.0, |m| {
                m.cuboid(
                    p + Vec3::new(-0.07, h + 2.2, -0.07),
                    p + Vec3::new(0.07, h + 2.35, 0.07),
                    palette::SIGN_RED,
                )
            });
        });
    });
}

/// A flat roof's plant: a box or two and vents (not far).
pub(super) fn roof_plant(m: &mut MeshBuilder, r: Rect, top: f32) {
    m.detail_only(|m| {
        let c = mix(palette::ROOF_FLAT, palette::GUARDRAIL, 0.5);
        m.cuboid2(
            Vec3::new(r.x0, top, r.z0),
            Vec3::new(r.x0 + (r.w() * 0.35).min(4.0), top + 1.3, r.z0 + (r.d() * 0.4).min(3.0)),
            c,
            shade(c, 1.1),
        );
        m.fine_only(|m| {
            for k in 0..3 {
                let p = Vec3::new(r.x1 - 1.0 - k as f32 * 1.4, top, r.z1 - 1.2);
                m.cylinder(p, 0.22, 0.7, 6, palette::GUARDRAIL, shade(palette::GUARDRAIL, 0.6));
            }
        });
    });
}

/// A wall along a lot edge from `a` to `b` (rendered, a coping).
fn yard_wall(m: &mut MeshBuilder, a: Vec2, b: Vec2, h: f32, col: Color) {
    let (lo, hi) = (a.min(b) - Vec2::splat(0.12), a.max(b) + Vec2::splat(0.12));
    m.cuboid2(
        Vec3::new(lo.x, 0.0, lo.y),
        Vec3::new(hi.x, h, hi.y),
        col,
        shade(col, 0.92),
    );
}

/// The appliance hall's sectional door on face `f` centred at `a`, `w` x `h`: red panels, a glazed row lit at
/// night, the opening's dark frame.
pub(super) fn bay_door(m: &mut MeshBuilder, f: &Face, a: f32, w: f32, h: f32, col: Color) {
    let (a0, a1) = (a - w * 0.5, a + w * 0.5);
    if !m.lod {
        f.rect(m, a0 - 0.12, a1 + 0.12, 0.0, h + 0.12, 0.02, palette::ANTHRACITE);
    }
    f.rect(m, a0, a1, 0.0, h, 0.04, col);
    let gy = h * 0.6;
    f.lit_rect(m, Glow::Window, a0 + 0.2, a1 - 0.2, gy, gy + 0.5, 0.05, palette::WINDOW);
    m.detail_only(|m| {
        // The panels' joints: every 0.55 m near, every other one in the middle model.
        let step = if m.fine { 0.55 } else { 1.1 };
        let mut y = step;
        while y < h - 0.1 {
            if (y - gy).abs() > 0.3 && (y - gy - 0.5).abs() > 0.2 {
                f.rect(m, a0, a1, y - 0.02, y + 0.02, 0.046, shade(col, 0.72));
            }
            y += step;
        }
    });
    m.fine_only(|m| {
        let n = ((w - 0.4) / 0.9).round().max(1.0) as usize;
        for k in 1..n {
            let x = a0 + 0.2 + (w - 0.4) * k as f32 / n as f32;
            f.rect(m, x - 0.04, x + 0.04, gy, gy + 0.5, 0.056, shade(col, 0.8));
        }
        // A handle bar and the reflective strip at the foot.
        f.rect(m, a - 0.3, a + 0.3, 0.9, 0.95, 0.06, palette::GUARDRAIL);
        f.rect(m, a0, a1, 0.05, 0.16, 0.05, BAND_WHITE);
    });
}

/// Keep-clear hatching (yellow diagonals in a frame) on the ground over `r` (not far).
pub(super) fn hatching(m: &mut MeshBuilder, r: Rect) {
    m.detail_only(|m| {
        let y = 0.06;
        let t = 0.18;
        for (x0, x1, z0, z1) in [
            (r.x0, r.x1, r.z0, r.z0 + t),
            (r.x0, r.x1, r.z1 - t, r.z1),
            (r.x0, r.x0 + t, r.z0, r.z1),
            (r.x1 - t, r.x1, r.z0, r.z1),
        ] {
            flat_patch(m, Rect { x0, x1, z0, z1 }, y, HATCH_YELLOW);
        }
        if !m.fine {
            return;
        }
        // Diagonals, clipped to the frame.
        let mut s = r.x0 - r.d();
        while s < r.x1 {
            let (p0, p1) = (Vec2::new(s, r.z1), Vec2::new(s + r.d(), r.z0));
            let clip = |p: Vec2, q: Vec2| -> Option<(Vec2, Vec2)> {
                let (t0, t1) = (
                    ((r.x0 - p.x) / (q.x - p.x)).max(0.0),
                    ((r.x1 - p.x) / (q.x - p.x)).min(1.0),
                );
                (t1 > t0).then(|| (p.lerp(q, t0), p.lerp(q, t1)))
            };
            if let Some((a, b)) = clip(p0, p1) {
                let d = Vec2::new(0.16, 0.0);
                m.quad_up(
                    [
                        Vec3::new(a.x - d.x, y + 0.002, a.y),
                        Vec3::new(a.x + d.x, y + 0.002, a.y),
                        Vec3::new(b.x + d.x, y + 0.002, b.y),
                        Vec3::new(b.x - d.x, y + 0.002, b.y),
                    ]
                    .map(|p| p.with_x(p.x.clamp(r.x0, r.x1))),
                    palette::lin(HATCH_YELLOW),
                );
            }
            s += 1.1;
        }
    });
}

/// A fire station (`hq`: the main fire station with four bays, a taller wing, a training yard).
fn fire_station(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32, hq: bool) {
    let wall = rng.pick(&PUBLIC_RENDERS);
    let brick = rng.pick(&palette::BRICKS);
    let brick_hall = rng.chance(0.5);
    let frame = if rng.chance(0.5) {
        palette::ANTHRACITE
    } else {
        palette::WINDOW_FRAME
    };
    let tower_left = rng.chance(0.5);
    let storeys = if hq { 3 } else { 2 };
    lot_ground(m, lot, palette::PAVING);
    // The hall: bays between piers, centred on the drive, inside the lot.
    let bays = if hq { 4 } else { 2 };
    let (bay_w, pier) = (4.4, 0.8);
    let hall_w = bays as f32 * bay_w + (bays + 1) as f32 * pier;
    let apron = if hq { 10.0 } else { 9.0 };
    let x0 = (drive - hall_w * 0.5).clamp(lot.x0 + 1.0, lot.x1 - 1.0 - hall_w);
    let hall = Rect {
        x0,
        x1: x0 + hall_w,
        z0: lot.z1 - apron - 14.5,
        z1: lot.z1 - apron,
    };
    let hall_h = 6.4;
    let hall_wall = if brick_hall { brick } else { wall };
    let finish = if brick_hall { Some(Glow::Brick) } else { None };
    body(m, hall, 0.0, hall_h, hall_wall, palette::ROOF_FLAT, finish);
    flat_roof(m, hall, hall_h, hall_wall, palette::ROOF_FLAT, 0.5);
    // The apron, its hatching before each door.
    flat_patch(
        m,
        Rect {
            x0: hall.x0 - 0.5,
            x1: hall.x1 + 0.5,
            z0: hall.z1,
            z1: lot.z1,
        },
        0.045,
        CONCRETE,
    );
    let f = Face::of(hall, 0.0)[0];
    let door_h = 4.4;
    // The pier nearest the sim's door has the crew's door in it (made wide enough for one).
    let pier_at = |k: usize| k as f32 * (bay_w + pier) + pier * 0.5;
    let door_pier = (0..=bays)
        .min_by(|&a, &b| {
            (hall.x0 + pier_at(a) - door)
                .abs()
                .total_cmp(&(hall.x0 + pier_at(b) - door).abs())
        })
        .unwrap_or(0);
    for k in 0..bays {
        let a = pier_at(k) + pier * 0.5 + bay_w * 0.5;
        // Bays beside the crew's door step aside a little to leave it room.
        let shift = if k + 1 == door_pier {
            -0.35
        } else if k == door_pier {
            0.35
        } else {
            0.0
        };
        bay_door(m, &f, a + shift, bay_w - 0.7, door_h, FIRE_RED);
        let x = hall.x0 + a + shift;
        hatching(
            m,
            Rect {
                x0: x - bay_w * 0.45,
                x1: x + bay_w * 0.45,
                z0: hall.z1 + 0.6,
                z1: hall.z1 + 5.0,
            },
        );
    }
    {
        let a = pier_at(door_pier).clamp(0.6, hall_w - 0.6);
        f.door(
            m,
            a,
            0.0,
            0.95,
            2.2,
            palette::ANTHRACITE,
            shade(FIRE_RED, 0.9),
            CONCRETE,
        );
    }
    // The fascia over the doors: a white band with a red line, the emblem (a red flame on a white disc in a red
    // ring) in the middle.
    f.rect(m, -0.02, hall_w + 0.02, door_h + 0.45, door_h + 1.25, 0.03, BAND_WHITE);
    m.detail_only(|m| f.rect(m, -0.02, hall_w + 0.02, door_h + 0.55, door_h + 0.68, 0.035, FIRE_RED));
    let ea = hall_w * 0.5;
    let eb = hall_h - 0.25;
    if !m.lod {
        disc(m, &f, ea, eb, 0.62, 0.05, 12, FIRE_RED);
        disc(m, &f, ea, eb, 0.5, 0.06, 12, BAND_WHITE);
        m.fine_only(|m| {
            // The flame: three tongues.
            for (dx, h, w) in [(0.0, 0.62, 0.17), (-0.14, 0.4, 0.11), (0.15, 0.44, 0.11)] {
                let base = eb - 0.28;
                m.tri_facing(
                    f.at(ea + dx - w, base, 0.07),
                    f.at(ea + dx + w, base, 0.07),
                    f.at(ea + dx + 0.04, base + h, 0.07),
                    f.n,
                    FIRE_RED,
                );
            }
        });
    }
    // Windows high in the hall's sides.
    for side in [1usize, 3] {
        let sf = Face::of(hall, 0.0)[side];
        window_row(
            m,
            &sf,
            (1.0, sf.width - 1.0),
            4.6,
            (1.6, 0.9),
            3.0,
            &plain(frame),
            &|_| false,
        );
    }
    // The office and crew wing beside the hall on its wider side.
    let room_r = lot.x1 - 1.0 - hall.x1;
    let room_l = hall.x0 - lot.x0 - 1.0;
    let wing = if room_r >= room_l {
        Rect {
            x0: hall.x1,
            x1: lot.x1 - 1.0,
            z0: hall.z0 + 2.0,
            z1: hall.z1,
        }
    } else {
        Rect {
            x0: lot.x0 + 1.0,
            x1: hall.x0,
            z0: hall.z0 + 2.0,
            z1: hall.z1,
        }
    };
    let wing_h = storeys as f32 * SH + 0.4;
    if wing.w() > 3.0 {
        body(m, wing, 0.0, wing_h, wall, palette::ROOF_FLAT, None);
        flat_roof(m, wing, wing_h, wall, palette::ROOF_FLAT, 0.5);
        let faces = Face::of(wing, 0.0);
        // A plinth of brick under the windows.
        m.surface(Glow::Brick, |m| {
            for wf in &faces {
                wf.rect(m, -0.01, wf.width + 0.01, 0.0, 0.8, 0.02, brick);
            }
        });
        // The wing's own front door (to the offices), under a small canopy.
        let wf = faces[0];
        let da = wf.width * if wing.x0 >= hall.x1 { 0.72 } else { 0.28 };
        glass_entrance(m, &wf, da, 1.6, 2.4);
        canopy(m, &wf, (da - 1.4, da + 1.4), 2.7, 1.3, palette::ANTHRACITE, false);
        for (i, wf) in faces.iter().enumerate() {
            for s in 0..storeys {
                let b = 0.95 + s as f32 * SH;
                let skip = |a: f32| i == 0 && s == 0 && (a - da).abs() < 1.8;
                window_row(m, wf, (0.4, wf.width - 0.4), b, (1.3, 1.45), 2.3, &plain(frame), &skip);
            }
        }
        // The station's name band: a red line under the parapet.
        for wf in &faces {
            wf.rect(m, -0.01, wf.width + 0.01, wing_h - 0.55, wing_h - 0.35, 0.025, FIRE_RED);
        }
        if hq {
            radio_mast(m, Vec3::new(wing.cx(), wing_h, wing.z0 + 2.0), 7.0);
        }
        roof_plant(m, wing.inset(1.0), wing_h);
    }
    // The hose tower over the back of the hall.
    let ts = 3.4;
    let tx = if tower_left { hall.x0 } else { hall.x1 - ts };
    let tower = Rect {
        x0: tx,
        x1: tx + ts,
        z0: hall.z0,
        z1: hall.z0 + ts,
    };
    let th = if hq { 21.0 } else { 15.5 };
    body(m, tower, 0.0, th, hall_wall, palette::ROOF_FLAT, finish);
    for tf in Face::of(tower, 0.0) {
        // Slit windows up the tower, louvres under the top.
        let mut b = hall_h + 1.0;
        while b + 1.6 < th - 2.0 {
            let r = super::building_gen::wrand(tf.at(ts * 0.5, b, 0.0));
            m.glow(Glow::Window, r, |m| {
                tf.rect(m, ts * 0.5 - 0.22, ts * 0.5 + 0.22, b, b + 1.5, 0.04, palette::WINDOW)
            });
            b += 2.6;
        }
        tf.rect(m, 0.5, ts - 0.5, th - 1.7, th - 0.6, 0.04, palette::ANTHRACITE);
        m.detail_only(|m| {
            for k in 0..4 {
                let y = th - 1.6 + k as f32 * 0.25;
                tf.ledge(m, 0.5, ts - 0.5, y, y + 0.06, 0.06, shade(palette::GUARDRAIL, 0.8));
            }
        });
    }
    // A flat cap over the tower, a little proud.
    m.cuboid2(
        Vec3::new(tower.x0 - 0.25, th, tower.z0 - 0.25),
        Vec3::new(tower.x1 + 0.25, th + 0.35, tower.z1 + 0.25),
        shade(hall_wall, 0.85),
        palette::ROOF_FLAT,
    );
    m.detail_only(|m| {
        // The siren on the cap.
        let c = Vec3::new(tower.cx(), th + 0.35, tower.cz());
        m.cylinder(c, 0.05, 1.1, 5, palette::GUARDRAIL, palette::GUARDRAIL);
        m.cylinder(
            c + Vec3::Y * 1.1,
            0.32,
            0.35,
            8,
            palette::GUARDRAIL,
            shade(palette::GUARDRAIL, 1.1),
        );
    });
    // Behind: the yard; the main fire station's drill tower in it.
    let yard = Rect {
        x0: lot.x0 + 0.5,
        x1: lot.x1 - 0.5,
        z0: lot.z0 + 0.5,
        z1: hall.z0,
    };
    if yard.d() > 1.0 {
        m.glow(Glow::Asphalt, 0.0, |m| flat_patch(m, yard, 0.04, palette::ASPHALT));
    }
    if hq && yard.d() > 5.0 {
        drill_tower(m, yard, tower_left, wall);
    }
    m.detail_only(|m| {
        // A fence round the back of the lot.
        let r = lot.inset(0.2);
        for (a, b) in [
            (Vec2::new(r.x0, r.z0), Vec2::new(r.x1, r.z0)),
            (Vec2::new(r.x0, r.z0), Vec2::new(r.x0, hall.z1 - 2.0)),
            (Vec2::new(r.x1, r.z0), Vec2::new(r.x1, hall.z1 - 2.0)),
        ] {
            super::building_gen::fence(m, a, b);
        }
    });
}

/// The main fire station's drill tower in `yard`: four open floors on concrete frames (window holes to climb into),
/// a stair, at the yard's far corner from the hose tower.
fn drill_tower(m: &mut MeshBuilder, yard: Rect, tower_left: bool, wall: Color) {
    let s = 4.2;
    let x0 = if tower_left { yard.x1 - s - 1.5 } else { yard.x0 + 1.5 };
    let r = Rect {
        x0,
        x1: x0 + s,
        z0: yard.z0 + 0.8,
        z1: yard.z0 + 0.8 + s,
    };
    let floors = 4;
    let fh = 3.0;
    let col = mix(wall, CONCRETE, 0.5);
    body(m, r, 0.0, floors as f32 * fh, col, palette::ROOF_FLAT, None);
    m.cuboid2(
        Vec3::new(r.x0 - 0.15, floors as f32 * fh, r.z0 - 0.15),
        Vec3::new(r.x1 + 0.15, floors as f32 * fh + 1.0, r.z1 + 0.15),
        shade(col, 0.95),
        palette::ROOF_FLAT,
    );
    for tf in Face::of(r, 0.0) {
        for k in 0..floors {
            let b = k as f32 * fh + 0.9;
            // Dark openings, no glass.
            tf.rect(m, 0.9, s - 0.9, b, b + 1.6, 0.03, shade(palette::ANTHRACITE, 0.6));
            m.fine_only(|m| tf.ledge(m, 0.8, s - 0.8, b - 0.12, b, 0.12, shade(col, 0.9)));
        }
    }
    // A ladder up its front (near) and practice markings on the yard.
    m.fine_only(|m| {
        let f = Face::of(r, 0.0)[0];
        for a in [0.35, 0.75] {
            f.rect(m, a - 0.03, a + 0.03, 0.0, floors as f32 * fh, 0.08, palette::GUARDRAIL);
        }
        let mut b = 0.3;
        while b < floors as f32 * fh {
            f.rect(m, 0.35, 0.75, b, b + 0.04, 0.085, palette::GUARDRAIL);
            b += 0.3;
        }
    });
    m.detail_only(|m| {
        let z = r.z1 + 1.2;
        let (a, b) = (yard.x0 + 1.0, yard.x1 - 1.0);
        flat_patch(
            m,
            Rect {
                x0: a,
                x1: b,
                z0: z,
                z1: z + 0.15,
            },
            0.07,
            BAND_WHITE,
        );
    });
}

/// The police station: a three-storey block, the entrance under a canopy with the lit blue sign, the yard for the
/// patrol cars at the drive behind a wall and a sliding gate.
fn police_station(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let wall = rng.pick(&POLICE_RENDERS);
    let plinth = rng.pick(&[palette::ANTHRACITE, c(0x6D6A63), c(0x5B5E5F)]);
    let frame = if rng.chance(0.6) {
        palette::ANTHRACITE
    } else {
        palette::WINDOW_FRAME
    };
    let mast = rng.chance(0.7);
    lot_ground(m, lot, palette::PAVING);
    // The yard on the drive's side.
    let yard_w = 6.5;
    let yard_right = drive > lot.cx();
    let (bx0, bx1) = if yard_right {
        (lot.x0 + 0.8, lot.x1 - yard_w)
    } else {
        (lot.x0 + yard_w, lot.x1 - 0.8)
    };
    let r = Rect {
        x0: bx0,
        x1: bx1,
        z0: lot.z0 + 2.5,
        z1: lot.z1 - 3.5,
    };
    let storeys = 3;
    let top = 0.6 + storeys as f32 * SH;
    body(m, r, 0.0, top, wall, palette::ROOF_FLAT, None);
    flat_roof(m, r, top, wall, palette::ROOF_FLAT, 0.6);
    let faces = Face::of(r, 0.0);
    let f = faces[0];
    let da = (door - r.x0).clamp(1.5, r.w() - 1.5);
    let stone = mix(palette::STONE, plinth, 0.3);
    for (i, wf) in faces.iter().enumerate() {
        // The ground storey in stone over a dark plinth, a ledge over it.
        wf.rect(m, -0.02, wf.width + 0.02, 0.0, 4.0, 0.02, stone);
        wf.rect(m, -0.02, wf.width + 0.02, 0.0, 0.7, 0.025, plinth);
        if !m.lod {
            wf.ledge(m, -0.04, wf.width + 0.04, 4.0, 4.15, 0.1, shade(stone, 0.95));
        }
        for s in 0..storeys {
            let b = 1.15 + s as f32 * SH;
            let skip = |a: f32| i == 0 && (a - da).abs() < 2.2 && s == 0;
            window_row(m, wf, (0.4, wf.width - 0.4), b, (1.25, 1.5), 2.2, &plain(frame), &skip);
        }
        // A cornice band under the parapet.
        if !m.lod {
            wf.ledge(m, -0.05, wf.width + 0.05, top - 0.45, top - 0.3, 0.12, shade(wall, 0.9));
        }
    }
    // The entrance: steps, glass doors, a canopy, the sign over it.
    f.slab(m, da - 2.0, da + 2.0, 0.0, 0.3, 1.6, plinth, shade(plinth, 1.2));
    glass_entrance(m, &f, da, 2.0, 2.6);
    canopy(m, &f, (da - 2.0, da + 2.0), 3.0, 1.8, palette::ANTHRACITE, false);
    let sb = 3.4;
    sign_panel(
        m,
        &f,
        (da - 2.4, da + 2.4),
        (sb, sb + 0.5),
        0.12,
        POLICE_BLUE,
        |m, off| {
            if !m.lod {
                star(m, &f, da - 1.95, sb + 0.25, 0.2, off, BAND_WHITE);
                m.detail_only(|m| {
                    // A white line where a name would be (no words).
                    f.rect(m, da - 1.6, da + 2.1, sb + 0.2, sb + 0.3, off, BAND_WHITE);
                });
            }
        },
    );
    // A blade sign at the corner on the first floor (both faces), seen down the street.
    let corner_a = if yard_right { 0.0 } else { f.width };
    m.glow(Glow::Sign, 0.0, |m| {
        let p = f.at(corner_a, SH + 1.2, 0.45);
        m.cuboid2(
            p - Vec3::new(0.06, 0.0, 0.42),
            p + Vec3::new(0.06, 0.85, 0.42),
            POLICE_BLUE,
            POLICE_BLUE,
        );
    });
    m.fine_only(|m| {
        for s in [1.0f32, -1.0] {
            let p = f.at(corner_a, SH + 1.625, 0.45) + Vec3::X * s * 0.07;
            let side = Face {
                origin: p,
                u: Vec3::Z * -s,
                n: Vec3::X * s,
                width: 0.0,
            };
            m.glow(Glow::Sign, 0.0, |m| star(m, &side, 0.0, 0.0, 0.26, 0.0, BAND_WHITE));
        }
    });
    if mast {
        radio_mast(m, Vec3::new(r.x0 + 2.0, top, r.z0 + 2.0), 6.0);
    }
    roof_plant(m, r.inset(1.5), top);
    // The yard: a wall round it, a sliding gate at the drive, carports at its back.
    let (yx0, yx1) = if yard_right {
        (r.x1 + 0.2, lot.x1 - 0.3)
    } else {
        (lot.x0 + 0.3, r.x0 - 0.2)
    };
    m.glow(Glow::Asphalt, 0.0, |m| {
        flat_patch(
            m,
            Rect {
                x0: yx0,
                x1: yx1,
                z0: lot.z0 + 0.3,
                z1: lot.z1,
            },
            0.04,
            palette::ASPHALT,
        )
    });
    let wall_c = mix(wall, plinth, 0.25);
    let zf = lot.z1 - 1.2;
    let (gx0, gx1) = ((drive - 2.4).max(yx0 + 0.3), (drive + 2.4).min(yx1 - 0.3));
    for (a, b) in [
        (Vec2::new(yx0, zf), Vec2::new(gx0, zf)),
        (Vec2::new(gx1, zf), Vec2::new(yx1, zf)),
        (Vec2::new(yx0, lot.z0 + 0.3), Vec2::new(yx1, lot.z0 + 0.3)),
        (
            Vec2::new(if yard_right { yx1 } else { yx0 }, lot.z0 + 0.3),
            Vec2::new(if yard_right { yx1 } else { yx0 }, zf),
        ),
    ] {
        if a.distance(b) > 0.2 {
            yard_wall(m, a, b, 2.2, wall_c);
        }
    }
    // The gate: a steel frame with bars (near), drawn shut beside the opening.
    m.detail_only(|m| {
        let g = Rect {
            x0: gx0,
            x1: gx1,
            z0: zf - 0.06,
            z1: zf + 0.06,
        };
        m.cuboid(
            Vec3::new(g.x0, 0.05, g.z0),
            Vec3::new(g.x1, 0.15, g.z1),
            palette::GUARDRAIL,
        );
        m.cuboid(
            Vec3::new(g.x0, 1.9, g.z0),
            Vec3::new(g.x1, 2.0, g.z1),
            palette::GUARDRAIL,
        );
        m.fine_only(|m| {
            let mut x = g.x0 + 0.1;
            while x < g.x1 {
                m.cuboid(
                    Vec3::new(x - 0.02, 0.15, g.z0),
                    Vec3::new(x + 0.02, 1.9, g.z1),
                    palette::GUARDRAIL,
                );
                x += 0.14;
            }
        });
    });
    // Carports at the back of the yard.
    let cp = Rect {
        x0: yx0 + 0.3,
        x1: yx1 - 0.3,
        z0: lot.z0 + 0.6,
        z1: lot.z0 + 6.0,
    };
    m.cuboid2(
        Vec3::new(cp.x0, 2.6, cp.z0),
        Vec3::new(cp.x1, 2.8, cp.z1),
        palette::ANTHRACITE,
        shade(palette::ROOF_FLAT, 0.9),
    );
    for x in [cp.x0 + 0.15, cp.x1 - 0.15] {
        m.cuboid(
            Vec3::new(x - 0.08, 0.0, cp.z1 - 0.3),
            Vec3::new(x + 0.08, 2.6, cp.z1 - 0.15),
            palette::ANTHRACITE,
        );
    }
    m.detail_only(|m| {
        for x in spread(cp.w(), 2) {
            let x = cp.x0 + x - cp.w() * 0.25;
            flat_patch(
                m,
                Rect {
                    x0: x - 0.05,
                    x1: x + 0.05,
                    z0: cp.z0,
                    z1: cp.z1,
                },
                0.06,
                palette::MARKING,
            );
        }
    });
}

/// The clinic: a two-storey practice (see the module).
fn clinic(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let wall = rng.pick(&CLINIC_RENDERS);
    let roof = rng.pick(&palette::EDGE_ROOFS);
    let pitched = rng.chance(0.5);
    let frame = if rng.chance(0.5) {
        palette::WINDOW_FRAME
    } else {
        palette::ANTHRACITE
    };
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    // The lay-by on the drive's side, the building beside it.
    let bay_w = 4.0;
    let right = drive > lot.cx();
    let (bx0, bx1) = if right {
        (lot.x0 + 1.2, lot.x1 - bay_w - 0.8)
    } else {
        (lot.x0 + bay_w + 0.8, lot.x1 - 1.2)
    };
    let r = Rect {
        x0: bx0,
        x1: bx1,
        z0: lot.z0 + 2.0,
        z1: lot.z1 - 4.0,
    };
    let eave = 2.0 * SH + 0.3;
    body(m, r, 0.0, eave, wall, palette::ROOF_FLAT, None);
    if pitched {
        pitched_roof(m, r, eave, (r.d() * 0.3).min(3.2), true, true, 0.45, roof, wall);
    } else {
        flat_roof(m, r, eave, wall, palette::ROOF_FLAT, 0.4);
        roof_plant(m, r.inset(1.2), eave);
    }
    let faces = Face::of(r, 0.0);
    let f = faces[0];
    let da = (door - r.x0).clamp(1.4, r.w() - 1.4);
    let plinth = mix(wall, palette::ANTHRACITE, 0.45);
    for (i, wf) in faces.iter().enumerate() {
        wf.rect(m, -0.01, wf.width + 0.01, 0.0, 0.5, 0.02, plinth);
        for s in 0..2 {
            let b = 0.9 + s as f32 * SH;
            let skip = |a: f32| i == 0 && s == 0 && (a - da).abs() < 2.0;
            window_row(m, wf, (0.4, wf.width - 0.4), b, (1.2, 1.4), 2.1, &plain(frame), &skip);
        }
    }
    // The door: a ramp up to it with a rail, glass doors, a canopy.
    glass_entrance(m, &f, da, 1.8, 2.4);
    canopy(m, &f, (da - 1.6, da + 1.6), 2.75, 1.5, palette::ANTHRACITE, false);
    f.slab(
        m,
        da - 1.2,
        da + 1.2,
        0.0,
        0.18,
        1.4,
        palette::PAVING,
        shade(palette::PAVING, 1.05),
    );
    m.detail_only(|m| {
        let path = Rect {
            x0: r.x0 + da - 0.9,
            x1: r.x0 + da + 0.9,
            z0: r.z1,
            z1: lot.z1,
        };
        flat_patch(m, path, 0.05, palette::PATH);
    });
    // The green cross: on a lit panel by the door, and on a blade sign at the first floor.
    let pa = if da + 2.6 < f.width { da + 2.2 } else { da - 2.2 };
    sign_panel(m, &f, (pa - 0.45, pa + 0.45), (1.5, 2.4), 0.08, BAND_WHITE, |m, off| {
        if !m.lod {
            cross(m, &f, pa, 1.95, 0.7, off, palette::PHARMACY_GREEN);
        }
    });
    let ca = if right { 0.0 } else { f.width };
    m.glow(Glow::Sign, 0.0, |m| {
        let p = f.at(ca, SH + 0.9, 0.5);
        let g = palette::PHARMACY_GREEN;
        for (w, h) in [(0.8, 0.27), (0.27, 0.8)] {
            m.cuboid2(
                p + Vec3::new(-0.06, -h * 0.5, -w * 0.5),
                p + Vec3::new(0.06, h * 0.5, w * 0.5),
                g,
                g,
            );
        }
    });
    m.detail_only(|m| {
        // The bracket of the blade sign.
        let p = f.at(ca, SH + 0.9, 0.0);
        m.cuboid(
            p - Vec3::new(0.03, 0.03, 0.0),
            p + Vec3::new(0.03, 0.03, 0.12),
            palette::METAL_DARK,
        );
    });
    // The lay-by: asphalt with two spaces, a hedge along the street but for the way in and the path.
    let (lx0, lx1) = if right {
        (r.x1 + 0.4, lot.x1 - 0.3)
    } else {
        (lot.x0 + 0.3, r.x0 - 0.4)
    };
    m.glow(Glow::Asphalt, 0.0, |m| {
        flat_patch(
            m,
            Rect {
                x0: lx0,
                x1: lx1,
                z0: r.z0 + 2.0,
                z1: lot.z1,
            },
            0.045,
            palette::ASPHALT,
        )
    });
    m.detail_only(|m| {
        let z = lot.z1 - 0.5;
        let (p0, p1) = (r.x0 + da - 1.2, r.x0 + da + 1.2);
        let (e0, e1) = if right {
            (lot.x0 + 0.4, r.x1)
        } else {
            (r.x0, lot.x1 - 0.4)
        };
        for (a, b) in [(e0, p0.max(e0)), (p1.min(e1), e1)] {
            if b - a > 0.6 {
                hedge(m, Vec2::new(a, z), Vec2::new(b, z), 0.9);
            }
        }
        // A bench on the lawn (near).
        m.fine_only(|m| {
            let bx = if right { r.x0 + 1.5 } else { r.x1 - 1.5 };
            let c = Vec3::new(bx, 0.0, r.z1 + 2.0);
            m.cuboid(
                c - Vec3::new(0.8, 0.0, 0.2),
                c + Vec3::new(0.8, 0.45, 0.2),
                palette::FENCE,
            );
        });
    });
}

/// The hospital (see the module).
fn hospital(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let wall = rng.pick(&HOSPITAL_WALLS);
    let accent = rng.pick(&HOSPITAL_ACCENTS);
    let glass = mix(palette::WINDOW, palette::GLASS, rng.range(0.1, 0.4));
    let pad_right = rng.chance(0.5);
    let frame = palette::ANTHRACITE;
    lot_ground(m, lot, palette::PAVING);
    // The emergency annex at the drive, one storey, the front block beside it, wings behind.
    let annex_w = 9.0;
    let left = drive < lot.cx();
    let annex = if left {
        Rect {
            x0: lot.x0 + 0.8,
            x1: lot.x0 + 0.8 + annex_w,
            z0: lot.z0 + 8.0,
            z1: lot.z1 - 12.0,
        }
    } else {
        Rect {
            x0: lot.x1 - 0.8 - annex_w,
            x1: lot.x1 - 0.8,
            z0: lot.z0 + 8.0,
            z1: lot.z1 - 12.0,
        }
    };
    let front = Rect {
        x0: if left { annex.x1 } else { lot.x0 + 1.0 },
        x1: if left { lot.x1 - 1.0 } else { annex.x0 },
        z0: lot.z1 - 6.0 - 12.5,
        z1: lot.z1 - 6.0,
    };
    let storeys = 5;
    let ground = 4.2;
    let top = ground + (storeys - 1) as f32 * SH + 0.6;
    body(m, front, 0.0, top, wall, palette::ROOF_FLAT, None);
    flat_roof(m, front, top, wall, palette::ROOF_FLAT, 0.7);
    let wing_top = ground + 3.0 * SH + 0.6;
    let wing_w = 9.0;
    let wings = [
        Rect {
            x0: front.x0 + 0.5,
            x1: front.x0 + 0.5 + wing_w,
            z0: lot.z0 + 1.0,
            z1: front.z0,
        },
        Rect {
            x0: front.x1 - 0.5 - wing_w,
            x1: front.x1 - 0.5,
            z0: lot.z0 + 1.0,
            z1: front.z0,
        },
    ];
    // The garden court between the wings.
    m.glow(Glow::Ground, 0.0, |m| {
        flat_patch(
            m,
            Rect {
                x0: wings[0].x1,
                x1: wings[1].x0,
                z0: lot.z0 + 0.5,
                z1: front.z0,
            },
            0.04,
            palette::GRASS_LIGHT,
        )
    });
    for w in wings {
        if w.d() < 2.0 {
            continue;
        }
        body(m, w, 0.0, wing_top, wall, palette::ROOF_FLAT, None);
        flat_roof(m, w, wing_top, wall, palette::ROOF_FLAT, 0.6);
        for (i, wf) in Face::of(w, 0.0).iter().enumerate() {
            if i == 0 {
                continue;
            }
            for s in 0..4 {
                let y = if s == 0 {
                    1.0
                } else {
                    ground + (s - 1) as f32 * SH + 0.95
                };
                ribbon(m, wf, (0.3, wf.width - 0.3), (y, y + 1.55), glass, frame);
            }
        }
        roof_plant(m, w.inset(1.5), wing_top);
    }
    // The front block: ribbons of glass over white spandrels, a stair core in the accent at each end.
    let faces = Face::of(front, 0.0);
    let f = faces[0];
    let da = (door - front.x0).clamp(4.0, front.w() - 4.0);
    for (i, wf) in faces.iter().enumerate() {
        for s in 1..storeys {
            let y = ground + (s - 1) as f32 * SH + 0.95;
            ribbon(m, wf, (2.2, wf.width - 2.2), (y, y + 1.6), glass, frame);
            if !m.lod {
                wf.ledge(m, 0.0, wf.width, y - 0.12, y, 0.12, shade(wall, 0.92));
            }
        }
        // The stair cores' tall glass in the accent's frame.
        if i % 2 == 0 {
            for a in [1.1, wf.width - 1.1] {
                wf.rect(m, a - 0.9, a + 0.9, ground, top - 0.3, 0.03, accent);
                let r = super::building_gen::wrand(wf.at(a, ground, 0.0));
                m.glow(Glow::Window, r, |m| {
                    wf.rect(m, a - 0.55, a + 0.55, ground + 0.4, top - 0.9, 0.045, glass)
                });
            }
        }
        // The ground floor: glass on the front, windows elsewhere.
        if i == 0 {
            let skip = |a: f32| (a - da).abs() < 5.5;
            for a in spread(wf.width - 4.0, ((wf.width - 4.0) / 2.6) as usize) {
                let a = a + 2.0;
                if !skip(a) {
                    wf.lit_rect(m, Glow::Window, a - 1.1, a + 1.1, 0.9, 3.3, 0.04, glass);
                }
            }
        } else {
            ribbon(m, wf, (2.2, wf.width - 2.2), (1.0, 3.2), glass, frame);
        }
    }
    // The entrance hall: a glass front two storeys high, a canopy on columns, the H sign over it.
    f.lit_rect(
        m,
        Glow::Shop,
        da - 5.0,
        da + 5.0,
        0.0,
        ground - 0.2,
        0.06,
        shade(glass, 0.9),
    );
    m.detail_only(|m| {
        for k in 0..=6 {
            let a = da - 5.0 + k as f32 * 10.0 / 6.0;
            f.rect(m, a - 0.05, a + 0.05, 0.0, ground - 0.2, 0.07, frame);
        }
    });
    glass_entrance(m, &f, da, 2.4, 2.6);
    canopy(m, &f, (da - 4.5, da + 4.5), 3.6, 4.5, BAND_WHITE, true);
    let sb = ground + 0.2;
    sign_panel(
        m,
        &f,
        (da - 0.7, da + 0.7),
        (sb, sb + 1.4),
        0.1,
        HOSPITAL_BLUE,
        |m, off| {
            if !m.lod {
                // A white H.
                let (a, b) = (da, sb + 0.7);
                f.rect(m, a - 0.42, a - 0.24, b - 0.48, b + 0.48, off, BAND_WHITE);
                f.rect(m, a + 0.24, a + 0.42, b - 0.48, b + 0.48, off, BAND_WHITE);
                f.rect(m, a - 0.24, a + 0.24, b - 0.08, b + 0.08, off, BAND_WHITE);
            }
        },
    );
    // The drop-off before the entrance.
    m.glow(Glow::Asphalt, 0.0, |m| {
        flat_patch(
            m,
            Rect {
                x0: front.x0 + da - 6.0,
                x1: front.x0 + da + 6.0,
                z0: front.z1 + 1.0,
                z1: lot.z1,
            },
            0.045,
            palette::ASPHALT,
        )
    });
    // The emergency annex: one tall storey, the ambulance bay under a deep canopy, the red band.
    let ah = 4.6;
    body(m, annex, 0.0, ah, wall, palette::ROOF_FLAT, None);
    flat_roof(m, annex, ah, wall, palette::ROOF_FLAT, 0.4);
    let af = Face::of(annex, 0.0)[0];
    let aa = (drive - annex.x0).clamp(2.0, annex.w() - 2.0);
    bay_door(m, &af, aa, 3.2, 3.1, shade(BAND_WHITE, 0.92));
    m.glow(Glow::Sign, 0.0, |m| {
        af.rect(m, -0.02, af.width + 0.02, ah - 0.9, ah - 0.3, 0.04, EMERGENCY_RED)
    });
    let out = (lot.z1 - annex.z1 - 1.0).max(2.0);
    canopy(m, &af, (0.2, af.width - 0.2), 3.8, out, BAND_WHITE, true);
    m.glow(Glow::Asphalt, 0.0, |m| {
        flat_patch(
            m,
            Rect {
                x0: annex.x0,
                x1: annex.x1,
                z0: annex.z1,
                z1: lot.z1,
            },
            0.045,
            palette::ASPHALT,
        )
    });
    hatching(
        m,
        Rect {
            x0: annex.x0 + aa - 1.8,
            x1: annex.x0 + aa + 1.8,
            z0: annex.z1 + 0.5,
            z1: annex.z1 + 4.5,
        },
    );
    // The helipad on the roof: a deck on posts, the circle and the H, lamps round its edge.
    let ps = (front.d() - 1.0).min(12.0);
    let px = if pad_right { front.x1 - 1.0 - ps } else { front.x0 + 1.0 };
    let pad = Rect {
        x0: px,
        x1: px + ps,
        z0: front.cz() - ps * 0.5,
        z1: front.cz() + ps * 0.5,
    };
    let py = top + 1.4;
    m.cuboid2(
        Vec3::new(pad.x0, py - 0.3, pad.z0),
        Vec3::new(pad.x1, py, pad.z1),
        palette::GUARDRAIL,
        c(0x4A4D4F),
    );
    m.detail_only(|m| {
        for x in [pad.x0 + 1.0, pad.x1 - 1.0] {
            for z in [pad.z0 + 1.0, pad.z1 - 1.0] {
                m.cuboid(
                    Vec3::new(x - 0.15, top, z - 0.15),
                    Vec3::new(x + 0.15, py - 0.3, z + 0.15),
                    palette::GUARDRAIL,
                );
            }
        }
    });
    let pc = Vec3::new(pad.cx(), py + 0.01, pad.cz());
    // The circle (a ring of quads), the H inside it.
    let n = if m.lod { 12 } else { 24 };
    let (r0, r1) = (ps * 0.36, ps * 0.42);
    for k in 0..n {
        let (t0, t1) = (
            k as f32 / n as f32 * std::f32::consts::TAU,
            (k + 1) as f32 / n as f32 * std::f32::consts::TAU,
        );
        let p = |r: f32, t: f32| pc + Vec3::new(r * t.cos(), 0.0, r * t.sin());
        m.quad_up([p(r0, t0), p(r1, t0), p(r1, t1), p(r0, t1)], palette::lin(BAND_WHITE));
    }
    let hs = ps * 0.18;
    for (x0, x1, z0, z1) in [
        (-hs, -hs * 0.6, -hs * 1.2, hs * 1.2),
        (hs * 0.6, hs, -hs * 1.2, hs * 1.2),
        (-hs * 0.6, hs * 0.6, -hs * 0.18, hs * 0.18),
    ] {
        flat_patch(
            m,
            Rect {
                x0: pc.x + x0,
                x1: pc.x + x1,
                z0: pc.z + z0,
                z1: pc.z + z1,
            },
            py + 0.02,
            BAND_WHITE,
        );
    }
    m.detail_only(|m| {
        // Lamps round the edge, lit at night.
        let k = 4;
        for i in 0..k {
            for (a, b) in [
                (Vec2::new(pad.x0, pad.z0), Vec2::new(pad.x1, pad.z0)),
                (Vec2::new(pad.x1, pad.z0), Vec2::new(pad.x1, pad.z1)),
                (Vec2::new(pad.x1, pad.z1), Vec2::new(pad.x0, pad.z1)),
                (Vec2::new(pad.x0, pad.z1), Vec2::new(pad.x0, pad.z0)),
            ] {
                let p = a.lerp(b, i as f32 / k as f32);
                m.glow(Glow::Lamp, 0.0, |m| {
                    m.cuboid(
                        Vec3::new(p.x - 0.1, py, p.y - 0.1),
                        Vec3::new(p.x + 0.1, py + 0.12, p.y + 0.1),
                        c(0xF2D27A),
                    )
                });
            }
        }
    });
    // Plant on the rest of the roof.
    let rest = if pad_right {
        Rect {
            x0: front.x0 + 2.0,
            x1: pad.x0 - 1.5,
            z0: front.z0 + 2.0,
            z1: front.z1 - 2.0,
        }
    } else {
        Rect {
            x0: pad.x1 + 1.5,
            x1: front.x1 - 2.0,
            z0: front.z0 + 2.0,
            z1: front.z1 - 2.0,
        }
    };
    if rest.w() > 4.0 {
        roof_plant(m, rest, top);
    }
    // Trees in the forecourt's beds (near and middle).
    m.detail_only(|m| {
        for a in [da - 10.0, da + 10.0] {
            let x = front.x0 + a;
            if x > front.x0 + 1.5 && x < front.x1 - 1.5 {
                let p = Vec3::new(x, 0.0, lot.z1 - 3.0);
                hedge(
                    m,
                    Vec2::new(x - 2.5, lot.z1 - 1.0),
                    Vec2::new(x + 2.5, lot.z1 - 1.0),
                    0.7,
                );
                super::props::round_tree(m, p, 0.8, palette::CANOPIES[1], 0.3);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::building_gen::{Lod, ModelKey, generate};
    use citysim_sim::Zone;

    const STATIONS: [Facility; 5] = [
        Facility::FireStation,
        Facility::FireHq,
        Facility::PoliceStation,
        Facility::Clinic,
        Facility::Hospital,
    ];

    fn key(f: Facility, variant: u8) -> ModelKey {
        let [w, d] = f.spec().size;
        ModelKey {
            facility: Some(f),
            ..ModelKey::of(Zone::Commercial, (w, d), 1, variant)
        }
    }

    /// Every station stays on its lot, stands on the ground, is about as tall as its storeys, records a door near
    /// the sim's, and each level of detail is lighter than the one before.
    #[test]
    fn stations_stay_on_their_lots_with_their_doors() {
        for f in STATIONS {
            let spec = f.spec();
            let (w, d) = (
                spec.size[0] as f32 * citysim_sim::CELL_SIZE,
                spec.size[1] as f32 * citysim_sim::CELL_SIZE,
            );
            for variant in 0..8 {
                let mut tris = Vec::new();
                for lod in Lod::ALL {
                    let m = generate(key(f, variant), lod);
                    let mut top: f32 = 0.0;
                    for p in &m.pos {
                        assert!(p.iter().all(|v| v.is_finite()), "{f:?}");
                        assert!(
                            p[0].abs() <= w * 0.5 + 0.3 && p[2].abs() <= d * 0.5 + 0.3,
                            "{f:?} {lod:?} {p:?}"
                        );
                        assert!(p[1] >= -0.01, "{f:?} {lod:?} {p:?}");
                        top = top.max(p[1]);
                    }
                    let storeys = spec.storeys as f32;
                    assert!(top > storeys * 3.0 && top < storeys * 3.3 + 16.0, "{f:?} {lod:?} {top}");
                    let door = -w * 0.5 + spec.door * w;
                    assert!(
                        m.doors.iter().any(|p| (p.x - door).abs() < 3.5 && p.z > 0.0),
                        "{f:?} {lod:?} {:?} (door at {door})",
                        m.doors
                    );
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

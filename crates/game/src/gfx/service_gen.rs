//! Low-poly vehicles of the city's services (`citysim_sim::services::fleet`), each at its class's body size
//! (`VehicleClass::dims`): the fire engine (a crew cab over the engine, a red body of roller-shuttered lockers, a
//! ladder on the roof, white reflective bands, red and white blocks at the back), the police patrol car (an estate,
//! white with a blue band), the ambulance (a box body on a van chassis, white with a yellow band of red-orange
//! reflective blocks) and the refuse lorry (a cab-over cab and a compactor body in municipal orange). Liveries are
//! invented: no real emblems or words.
//!
//! The blue lights (`Glow::Beacon`; the refuse lorry's amber, `Glow::AmberBeacon`) are coloured glass by day and
//! flash, two by two, while the vehicle's `MeshTag` has `TAG_SIREN` (`city.wesl`): a light bar on the roof, flashers
//! in the grille near the camera, lamps at the back corners. Every level of detail keeps the light bar, so a call
//! reads from afar.
//!
//! Local frame as every vehicle: along +x, centred, wheels on `y = 0`. The models draw no random numbers.

use bevy::prelude::*;
use citysim_sim::VehicleClass;

use super::building_gen::Lod;
use super::lorry_gen::{axle, cab_over, end_quad, extrude, markers, rear_lamps, side_guards, side_quad};
use super::mesh_util::{Glow, MeshBuilder};
use super::palette::{self, shade};
use super::vehicle_gen::{HEAD, POLICE_ESTATE, TAIL, TRIM, car_model, car_size, contact_shadow, plate, wheel};

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// Fire engines' red and the white of reflective bands.
const FIRE_RED: Color = c(0xB3261E);
const REFLECT_WHITE: Color = c(0xF1F1EC);
/// Roller shutters: anodised aluminium.
const SHUTTER: Color = c(0xB8BDC1);
/// The police car: white with a blue band and a pale blue line.
const POLICE_WHITE: Color = c(0xEFF0EC);
const POLICE_BLUE: Color = c(0x1C4A9A);
const POLICE_LINE: Color = c(0x7FB0DE);
/// The ambulance: white, a sulphur-yellow band with red-orange blocks.
const AMB_WHITE: Color = c(0xF2F2EE);
const AMB_YELLOW: Color = c(0xEED536);
const AMB_RED: Color = c(0xD5422C);
/// Municipal orange of the refuse lorry.
const REFUSE_ORANGE: Color = c(0xE07A2A);
/// Glass of the blue and the amber lights.
const BLUE_GLASS: Color = c(0x3A66D0);
const AMBER_GLASS: Color = c(0xE89A2C);

/// Length and width of a class, metres.
fn dims(class: VehicleClass) -> (f32, f32) {
    let [l, w] = class.dims();
    (l, w)
}

/// One light: a box of coloured glass from `min` to `max` lit as a beacon with `phase` (0 or 0.5: the two sides
/// alternate).
fn beacon(m: &mut MeshBuilder, min: Vec3, max: Vec3, phase: f32, amber: bool) {
    let (kind, glass) = if amber {
        (Glow::AmberBeacon, AMBER_GLASS)
    } else {
        (Glow::Beacon, BLUE_GLASS)
    };
    m.glow(kind, phase, |m| m.cuboid2(min, max, glass, shade(glass, 1.15)));
}

/// A light bar across a roof at `x` on `y`, `hw` half wide: a dark base, a light at each end (alternating) and, in
/// the detailed models, a white middle section.
fn light_bar(m: &mut MeshBuilder, x: f32, y: f32, hw: f32, amber: bool) {
    let d = 0.15;
    m.detail_only(|m| {
        m.cuboid(Vec3::new(x - d, y, -hw), Vec3::new(x + d, y + 0.05, hw), TRIM);
        m.cuboid(
            Vec3::new(x - d * 0.8, y + 0.05, -hw * 0.42),
            Vec3::new(x + d * 0.8, y + 0.15, hw * 0.42),
            shade(REFLECT_WHITE, 0.92),
        );
    });
    for (s, phase) in [(-1.0f32, 0.0), (1.0, 0.5)] {
        let (z0, z1) = (s * hw, s * hw * 0.42);
        beacon(
            m,
            Vec3::new(x - d * 0.9, y + 0.03, z0.min(z1)),
            Vec3::new(x + d * 0.9, y + 0.2, z0.max(z1)),
            phase,
            amber,
        );
    }
}

/// Small flashers on a front face at `x` (facing +x), either side of the middle at height `y` (near only).
fn grille_flashers(m: &mut MeshBuilder, x: f32, y: f32, z: f32) {
    m.fine_only(|m| {
        for (s, phase) in [(-1.0f32, 0.5), (1.0, 0.0)] {
            m.glow(Glow::Beacon, phase, |m| {
                end_quad(m, x, 1.0, (s * z, s * (z + 0.16)), (y, y + 0.07), BLUE_GLASS)
            });
        }
    });
}

/// Blocks of two colours alternating along both sides from `x0` to `x1`, `y0..y1`, at `z` from the middle (the
/// reflective markings); one plain band in `a` in the distant model.
#[allow(clippy::too_many_arguments)]
fn blocks(m: &mut MeshBuilder, (x0, x1): (f32, f32), (y0, y1): (f32, f32), z: f32, w: f32, a: Color, b: Color) {
    for s in [1.0f32, -1.0] {
        side_quad(m, s, z, (x0, x1), (y0, y1), a);
    }
    m.detail_only(|m| {
        let n = ((x1 - x0) / w).floor().max(1.0) as usize;
        let w = (x1 - x0) / n as f32;
        for k in (0..n).filter(|k| k % 2 == 1) {
            let xa = x0 + k as f32 * w;
            for s in [1.0f32, -1.0] {
                side_quad(m, s, z + 0.003, (xa, xa + w), (y0, y1), b);
            }
        }
    });
}

/// The fire engine (`VehicleClass::FireEngine`): a crew cab over the engine, the body of lockers behind it with
/// aluminium roller shutters, a ladder and a locker on the roof, the light bar over the windscreen.
pub fn fire_engine(lod: Lod) -> MeshBuilder {
    let mut m = lod.builder(0.0);
    let (len, wid) = dims(VehicleClass::FireEngine);
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let far = lod == Lod::Far;
    let seed = 0x0F1E_E001;
    m.detail_only(|m| m.cuboid(Vec3::new(-hl + 0.2, 0.5, -0.5), Vec3::new(hl - 0.3, 0.95, 0.5), TRIM));
    // The crew cab: two rows of doors (a red pillar between their glass).
    let xb = cab_over(&mut m, hl, hw, 2.55, 2.92, FIRE_RED, REFLECT_WHITE, seed, lod);
    m.detail_only(|m| {
        for s in [1.0f32, -1.0] {
            side_quad(m, s, hw - 0.018, (xb + 1.18, xb + 1.32), (1.6, 2.42), FIRE_RED);
            // The crew door's glass reaches lower.
            side_quad(m, s, hw - 0.018, (xb + 0.5, xb + 1.18), (1.4, 1.68), palette::CAR_GLASS);
        }
    });
    let rear = -hl + 1.75;
    let front = hl - 0.95;
    let (bx0, bx1) = (-hl, xb - 0.1);
    let top = 3.02;
    // The body, and the lockers low down between the axles and behind the back one.
    m.cuboid2(
        Vec3::new(bx0, 1.0, -hw),
        Vec3::new(bx1, top, hw),
        FIRE_RED,
        shade(FIRE_RED, 0.86),
    );
    for (x0, x1) in [(rear + 0.62, bx1), (bx0, rear - 0.62)] {
        m.cuboid2(
            Vec3::new(x0, 0.42, -hw + 0.02),
            Vec3::new(x1, 1.0, hw - 0.02),
            FIRE_RED,
            FIRE_RED,
        );
    }
    m.detail_only(|m| {
        // The gap between cab and body.
        m.cuboid(
            Vec3::new(bx1 - 0.01, 0.9, -hw + 0.12),
            Vec3::new(xb + 0.01, 2.8, hw - 0.12),
            TRIM,
        );
    });
    // Roller shutters: three lockers a side (the middle one over the back wheels), the white band along the top,
    // the lockers' sills.
    let lockers = [
        (rear + 0.62, bx1, 0.5),
        (rear - 0.62, rear + 0.62, 1.06),
        (bx0, rear - 0.62, 0.5),
    ];
    let z = hw + 0.008;
    for &(x0, x1, y0) in &lockers {
        for s in [1.0f32, -1.0] {
            side_quad(&mut m, s, z, (x0 + 0.08, x1 - 0.08), (y0 + 0.05, 2.7), SHUTTER);
        }
        m.detail_only(|m| {
            // Slats: a few in the middle model, all near; the handle bar at the bottom.
            let step = if m.fine { 0.11 } else { 0.42 };
            let mut y = y0 + 0.22;
            while y < 2.62 {
                for s in [1.0f32, -1.0] {
                    side_quad(
                        m,
                        s,
                        z + 0.002,
                        (x0 + 0.1, x1 - 0.1),
                        (y, y + 0.018),
                        shade(SHUTTER, 0.8),
                    );
                }
                y += step;
            }
            for s in [1.0f32, -1.0] {
                side_quad(
                    m,
                    s,
                    z + 0.004,
                    (x0 + 0.1, x1 - 0.1),
                    (y0 + 0.07, y0 + 0.14),
                    shade(SHUTTER, 0.6),
                );
            }
        });
    }
    for s in [1.0f32, -1.0] {
        side_quad(&mut m, s, z, (bx0, bx1), (2.76, 2.92), REFLECT_WHITE);
    }
    m.detail_only(|m| {
        for s in [1.0f32, -1.0] {
            // A red contour line under the white band, the white band along the lockers' feet.
            side_quad(m, s, z + 0.002, (bx0, bx1), (2.72, 2.76), shade(FIRE_RED, 0.7));
            for &(x0, x1, y0) in &lockers {
                if y0 < 1.0 {
                    side_quad(m, s, z, (x0, x1), (0.43, 0.52), REFLECT_WHITE);
                }
            }
        }
    });
    // The back: a roller shutter, red and white blocks at the corners, lamps.
    let xr = bx0 - 0.008;
    end_quad(&mut m, xr, -1.0, (-hw + 0.14, hw - 0.14), (1.05, 2.7), SHUTTER);
    m.detail_only(|m| {
        let step = if m.fine { 0.11 } else { 0.42 };
        let mut y = 1.2;
        while y < 2.62 {
            end_quad(
                m,
                xr - 0.002,
                -1.0,
                (-hw + 0.16, hw - 0.16),
                (y, y + 0.018),
                shade(SHUTTER, 0.8),
            );
            y += step;
        }
        for s in [-1.0f32, 1.0] {
            for k in 0..8 {
                let y = 0.9 + k as f32 * 0.25;
                let col = if k % 2 == 0 { REFLECT_WHITE } else { FIRE_RED };
                end_quad(m, xr, -1.0, (s * hw, s * (hw - 0.13)), (y, y + 0.25), col);
            }
        }
    });
    rear_lamps(&mut m, -hl + 0.004, hw, seed);
    // The roof: a locker and the ladder, the light bar over the windscreen, lights at the back corners.
    m.cuboid2(
        Vec3::new(bx0 + 0.25, top, 0.35),
        Vec3::new(bx0 + 2.0, top + 0.32, hw - 0.12),
        shade(SHUTTER, 0.85),
        SHUTTER,
    );
    let (lx0, lx1, ly) = (bx0 + 0.1, xb + 0.9, top + 0.16);
    if far {
        m.quad_up(
            [
                Vec3::new(lx0, ly, -0.6),
                Vec3::new(lx1, ly, -0.6),
                Vec3::new(lx1, ly, 0.0),
                Vec3::new(lx0, ly, 0.0),
            ],
            palette::lin(SHUTTER),
        );
    } else {
        for z in [-0.58f32, -0.06] {
            m.cuboid(
                Vec3::new(lx0, ly, z - 0.03),
                Vec3::new(lx1, ly + 0.07, z + 0.03),
                SHUTTER,
            );
        }
        let step = if m.fine { 0.3 } else { 0.9 };
        let mut x = lx0 + 0.15;
        while x < lx1 - 0.1 {
            m.cuboid(
                Vec3::new(x - 0.02, ly + 0.02, -0.56),
                Vec3::new(x + 0.02, ly + 0.05, -0.08),
                shade(SHUTTER, 0.9),
            );
            x += step;
        }
        for x in [lx0 + 0.4, bx1 - 0.3] {
            m.cuboid(Vec3::new(x - 0.05, top, -0.4), Vec3::new(x + 0.05, ly, -0.24), TRIM);
        }
    }
    light_bar(&mut m, hl - 0.55, 2.92, hw - 0.25, false);
    for (s, phase) in [(-1.0f32, 0.5), (1.0, 0.0)] {
        let z = s * (hw - 0.18);
        beacon(
            &mut m,
            Vec3::new(bx0 + 0.05, top, z - 0.11),
            Vec3::new(bx0 + 0.3, top + 0.2, z + 0.11),
            phase,
            false,
        );
    }
    grille_flashers(&mut m, hl + 0.01, 1.52, 0.5);
    markers(&mut m, bx0 + 0.3, bx1 - 0.2, 0.55, hw);
    if far {
        return m;
    }
    axle(&mut m, front, hw, false, lod);
    axle(&mut m, rear, hw, true, lod);
    contact_shadow(&mut m, hl, hw);
    m
}

/// The police patrol car (`VehicleClass::PoliceCar`): the estate in white with a broad blue band along the doors,
/// a pale blue line between the wheels, an invented star on the front doors near the camera, the light bar on the
/// roof and flashers in the grille.
pub fn police_car(lod: Lod) -> MeshBuilder {
    let seed = 0x0B01_1CE5;
    let mut m = car_model(POLICE_WHITE, POLICE_ESTATE, seed, lod);
    let (len, wid) = car_size(POLICE_ESTATE);
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let z = hw + 0.004;
    for s in [1.0f32, -1.0] {
        side_quad(&mut m, s, z, (-hl + 0.12, hl - 1.08), (0.72, 0.86), POLICE_BLUE);
    }
    m.detail_only(|m| {
        for s in [1.0f32, -1.0] {
            side_quad(m, s, z, (-hl + 1.22, hl - 1.22), (0.6, 0.66), POLICE_LINE);
        }
        let (x0, x1) = (hl - 1.05, hl - 0.15);
        for s in [1.0f32, -1.0] {
            side_quad(m, s, z, (x1 - 0.2, x1), (0.6, 0.7), POLICE_BLUE);
            side_quad(m, s, z, (x0, x0 + 0.04), (0.72, 0.86), POLICE_BLUE);
        }
        end_quad(m, -hl - 0.012, -1.0, (-hw + 0.2, hw - 0.2), (0.75, 0.82), POLICE_BLUE);
    });
    m.fine_only(|m| {
        // An invented emblem: a white six-pointed star on the blue band of each front door.
        for s in [1.0f32, -1.0] {
            let c = Vec3::new(hl - 1.65, 0.79, s * (z + 0.003));
            let r = 0.055;
            for k in 0..2 {
                let pts: Vec<Vec3> = (0..3)
                    .map(|i| {
                        let a = (i as f32 / 3.0 + k as f32 / 6.0) * std::f32::consts::TAU + std::f32::consts::FRAC_PI_2;
                        c + Vec3::new(a.cos() * r, a.sin() * r, 0.0)
                    })
                    .collect();
                m.tri_facing(pts[0], pts[1], pts[2], Vec3::Z * s, REFLECT_WHITE);
            }
        }
    });
    light_bar(&mut m, hl - 2.2, 1.405, 0.56, false);
    grille_flashers(&mut m, hl + 0.004, 0.42, 0.2);
    m
}

/// The ambulance (`VehicleClass::Ambulance`): a van's cab and a box body behind it reaching a little over the cab
/// roof (the light bar in its front edge), white with a yellow band of red-orange blocks, a red line under the roof,
/// a side door, rear doors with windows, lights at the back corners.
pub fn ambulance(lod: Lod) -> MeshBuilder {
    let mut m = lod.builder(0.0);
    let (len, wid) = dims(VehicleClass::Ambulance);
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let far = lod == Lod::Far;
    let near = lod == Lod::Near;
    let seed = 0x0A3B_0001;
    let wr = 0.36;
    m.cuboid(
        Vec3::new(-hl + 0.05, 0.3, -hw + 0.1),
        Vec3::new(hl - 0.1, 0.58, hw - 0.1),
        TRIM,
    );
    // The cab: a van's short bonnet, raked windscreen and a roof at 2.05 m.
    let cab_back = hl - 1.45;
    let prof = [
        Vec2::new(cab_back, 0.42),
        Vec2::new(hl, 0.42),
        Vec2::new(hl, 0.86),
        Vec2::new(hl - 0.62, 1.14),
        Vec2::new(hl - 1.1, 1.95),
        Vec2::new(cab_back, 2.0),
    ];
    let cw = hw - 0.06;
    extrude(&mut m, &prof, -cw, cw, AMB_WHITE, &|i| match i {
        0 => shade(AMB_WHITE, 0.4),
        1 => shade(AMB_WHITE, 0.86),
        2 => shade(AMB_WHITE, 1.02),
        3 => palette::CAR_GLASS,
        _ => shade(AMB_WHITE, 0.92),
    });
    if !far {
        for s in [1.0f32, -1.0] {
            m.quad_facing(
                [
                    Vec3::new(cab_back + 0.1, 1.16, s * (cw + 0.01)),
                    Vec3::new(hl - 0.7, 1.16, s * (cw + 0.01)),
                    Vec3::new(hl - 1.06, 1.86, s * (cw + 0.01)),
                    Vec3::new(cab_back + 0.1, 1.86, s * (cw + 0.01)),
                ],
                Vec3::Z * s,
                palette::CAR_GLASS,
            );
        }
        end_quad(&mut m, hl + 0.005, 1.0, (-0.55, 0.55), (0.58, 0.8), TRIM);
        m.cuboid2(
            Vec3::new(hl - 0.08, 0.3, -hw),
            Vec3::new(hl + 0.02, 0.54, hw),
            TRIM,
            shade(TRIM, 1.2),
        );
    }
    // The box, and its lip over the cab roof.
    let (bx0, bx1, by0, by1) = (-hl, cab_back, 0.62, 2.78);
    m.cuboid2(
        Vec3::new(bx0, by0, -hw),
        Vec3::new(bx1, by1, hw),
        AMB_WHITE,
        shade(AMB_WHITE, 1.03),
    );
    let lip = cab_back + 0.42;
    m.cuboid2(
        Vec3::new(bx1, 2.08, -hw),
        Vec3::new(lip, by1, hw),
        AMB_WHITE,
        shade(AMB_WHITE, 1.03),
    );
    // The yellow band of blocks along the box and the cab, the red line under the roof.
    blocks(&mut m, (bx0, bx1), (1.0, 1.42), hw + 0.008, 0.5, AMB_YELLOW, AMB_RED);
    for s in [1.0f32, -1.0] {
        side_quad(&mut m, s, cw + 0.012, (bx1, hl - 0.5), (0.9, 1.1), AMB_YELLOW);
        side_quad(&mut m, s, hw + 0.008, (bx0, lip), (2.48, 2.58), AMB_RED);
    }
    end_quad(&mut m, bx0 - 0.01, -1.0, (-hw, hw), (1.0, 1.42), AMB_YELLOW);
    m.detail_only(|m| {
        // Red-orange blocks across the back, the rear doors' seam and windows; the side door and a frosted window.
        for k in 0..5 {
            if k % 2 == 1 {
                let z0 = -hw + k as f32 * wid / 5.0;
                end_quad(m, bx0 - 0.013, -1.0, (z0, z0 + wid / 5.0), (1.0, 1.42), AMB_RED);
            }
        }
        end_quad(
            m,
            bx0 - 0.014,
            -1.0,
            (-0.015, 0.015),
            (by0 + 0.1, by1 - 0.12),
            shade(AMB_WHITE, 0.7),
        );
        for s in [-1.0f32, 1.0] {
            end_quad(
                m,
                bx0 - 0.012,
                -1.0,
                (s * 0.15, s * (hw - 0.3)),
                (1.62, 2.25),
                palette::CAR_GLASS,
            );
        }
        let (dx0, dx1) = (bx1 - 1.2, bx1 - 0.25);
        side_quad(
            m,
            1.0,
            hw + 0.012,
            (dx0 + 0.15, dx1 - 0.15),
            (1.6, 2.2),
            palette::CAR_GLASS,
        );
        side_quad(
            m,
            -1.0,
            hw + 0.012,
            (bx0 + 0.6, bx0 + 1.6),
            (1.65, 2.15),
            shade(AMB_WHITE, 0.84),
        );
        if m.fine {
            for x in [dx0, dx1] {
                side_quad(
                    m,
                    1.0,
                    hw + 0.012,
                    (x - 0.012, x + 0.012),
                    (by0 + 0.05, by1 - 0.1),
                    shade(AMB_WHITE, 0.7),
                );
            }
            side_quad(m, 1.0, hw + 0.014, (dx0 + 0.1, dx0 + 0.28), (1.48, 1.52), TRIM);
            for s in [1.0f32, -1.0] {
                let c = Vec3::new(hl - 1.0, 1.42, s * (hw + 0.1));
                m.cuboid(c - Vec3::new(0.04, 0.14, 0.05), c + Vec3::new(0.04, 0.14, 0.05), TRIM);
            }
        }
    });
    // The lights: the bar in the lip's front edge, lamps at the back corners, flashers in the grille.
    for (s, phase) in [(-1.0f32, 0.0), (1.0, 0.5)] {
        let z = s * (hw - 0.22);
        beacon(
            &mut m,
            Vec3::new(lip - 0.3, by1 - 0.02, z - 0.2),
            Vec3::new(lip + 0.02, by1 + 0.16, z + 0.2),
            phase,
            false,
        );
        beacon(
            &mut m,
            Vec3::new(bx0 + 0.02, by1 - 0.02, z - 0.13),
            Vec3::new(bx0 + 0.28, by1 + 0.14, z + 0.13),
            1.0 - phase,
            false,
        );
    }
    grille_flashers(&mut m, hl + 0.012, 0.66, 0.38);
    plate(&mut m, Vec3::new(hl + 0.026, 0.42, 0.0), Vec3::X, seed);
    plate(&mut m, Vec3::new(bx0 - 0.016, 0.76, 0.0), -Vec3::X, seed);
    for s in [-1.0f32, 1.0] {
        let z = s * (hw - 0.26);
        m.glow(Glow::Headlight, 0.0, |m| {
            m.quad_facing(
                [
                    Vec3::new(hl + 0.006, 0.62, z - 0.16),
                    Vec3::new(hl + 0.006, 0.62, z + 0.16),
                    Vec3::new(hl - 0.02, 0.78, z + 0.16),
                    Vec3::new(hl - 0.02, 0.78, z - 0.16),
                ],
                Vec3::X,
                HEAD,
            )
        });
        m.glow(Glow::TailLight, 0.0, |m| {
            end_quad(m, bx0 - 0.016, -1.0, (z - 0.12, z + 0.12), (0.68, 0.98), TAIL)
        });
    }
    if far {
        return m;
    }
    for x in [hl - 0.75, -hl + 1.0] {
        for s in [-1.0f32, 1.0] {
            wheel(&mut m, Vec3::new(x, wr, s * (hw - 0.16)), wr, 0.24, s, lod);
        }
    }
    if near {
        // The step under the side door.
        m.cuboid(
            Vec3::new(bx1 - 1.2, 0.35, hw - 0.25),
            Vec3::new(bx1 - 0.25, 0.42, hw + 0.02),
            palette::METAL_DARK,
        );
    }
    contact_shadow(&mut m, hl, hw);
    m
}

/// The refuse lorry (`VehicleClass::RefuseLorry`): a cab-over cab and a compactor body in municipal orange with a
/// white band, the tailgate's hopper at the back with the bin lift, amber lights on the cab roof and the tailgate.
pub fn refuse_lorry(lod: Lod) -> MeshBuilder {
    let mut m = lod.builder(0.0);
    let (len, wid) = dims(VehicleClass::RefuseLorry);
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let far = lod == Lod::Far;
    let seed = 0x0E1F_5E01;
    m.detail_only(|m| m.cuboid(Vec3::new(-hl + 0.3, 0.55, -0.48), Vec3::new(hl - 0.3, 0.92, 0.48), TRIM));
    let xb = cab_over(&mut m, hl, hw, 1.9, 2.75, REFUSE_ORANGE, REFLECT_WHITE, seed, lod);
    let gate = -hl + 1.1;
    let (bx0, bx1) = (gate, xb - 0.12);
    // The compactor body: a box with its upper edges cut off.
    let prof = [
        Vec2::new(-hw, 1.0),
        Vec2::new(hw, 1.0),
        Vec2::new(hw, 2.85),
        Vec2::new(hw - 0.3, 3.2),
        Vec2::new(-hw + 0.3, 3.2),
        Vec2::new(-hw, 2.85),
    ];
    for i in 0..prof.len() {
        let (a, b) = (prof[i], prof[(i + 1) % prof.len()]);
        if a.y < 1.01 && b.y < 1.01 {
            continue;
        }
        // The profile runs counter-clockwise in (z, y): outward is to the right of each edge.
        let d = b - a;
        let n = Vec3::new(0.0, -d.x, d.y).normalize_or(Vec3::Y);
        m.quad_facing(
            [
                Vec3::new(bx0, a.y, a.x),
                Vec3::new(bx1, a.y, a.x),
                Vec3::new(bx1, b.y, b.x),
                Vec3::new(bx0, b.y, b.x),
            ],
            n,
            if n.y > 0.5 {
                shade(REFUSE_ORANGE, 1.06)
            } else {
                REFUSE_ORANGE
            },
        );
    }
    for (x, sgn) in [(bx1, 1.0f32), (bx0, -1.0)] {
        for i in 1..prof.len() - 1 {
            let p = |k: usize| Vec3::new(x, prof[k].y, prof[k].x);
            m.tri_facing(p(0), p(i), p(i + 1), Vec3::X * sgn, shade(REFUSE_ORANGE, 0.9));
        }
    }
    for s in [1.0f32, -1.0] {
        side_quad(&mut m, s, hw + 0.006, (bx0, bx1), (1.25, 1.45), REFLECT_WHITE);
    }
    // The tailgate: a wedge sloping back to the hopper's mouth, the bin lift under it.
    let tail = [
        Vec2::new(gate, 0.75),
        Vec2::new(gate, 3.1),
        Vec2::new(gate - 0.5, 3.05),
        Vec2::new(-hl, 1.6),
        Vec2::new(-hl, 0.75),
    ];
    extrude(
        &mut m,
        &tail,
        -hw + 0.04,
        hw - 0.04,
        shade(REFUSE_ORANGE, 0.95),
        &|i| match i {
            3 => TRIM,
            _ => shade(REFUSE_ORANGE, 0.88),
        },
    );
    m.detail_only(|m| {
        // The hopper's dark mouth, the bin lift's arms and comb, the steps for the crew, red and white blocks.
        end_quad(
            m,
            -hl - 0.006,
            -1.0,
            (-hw + 0.2, hw - 0.2),
            (1.0, 1.5),
            shade(TRIM, 0.6),
        );
        m.cuboid(
            Vec3::new(-hl - 0.1, 0.6, -0.8),
            Vec3::new(-hl + 0.02, 0.95, 0.8),
            palette::METAL_DARK,
        );
        for s in [1.0f32, -1.0] {
            m.cuboid(
                Vec3::new(-hl - 0.12, 0.45, s * (hw - 0.05) - 0.25),
                Vec3::new(-hl, 0.52, s * (hw - 0.05) + 0.25),
                palette::GUARDRAIL,
            );
            for k in 0..4 {
                let y = 1.65 + k as f32 * 0.3;
                let col = if k % 2 == 0 { REFLECT_WHITE } else { AMB_RED };
                end_quad(
                    m,
                    gate - 0.52,
                    -1.0,
                    (s * (hw - 0.04), s * (hw - 0.2)),
                    (y, y + 0.3),
                    col,
                );
            }
        }
    });
    light_bar(&mut m, xb + 0.35, 2.75, hw - 0.3, true);
    for (s, phase) in [(-1.0f32, 0.0), (1.0, 0.5)] {
        let z = s * (hw - 0.2);
        beacon(
            &mut m,
            Vec3::new(gate - 0.3, 3.06, z - 0.1),
            Vec3::new(gate - 0.08, 3.24, z + 0.1),
            phase,
            true,
        );
    }
    rear_lamps(&mut m, -hl + 0.004, hw, seed);
    markers(&mut m, bx0 + 0.3, bx1 - 0.2, 1.05, hw);
    if far {
        return m;
    }
    let rear = -hl + 2.1;
    axle(&mut m, hl - 0.9, hw, false, lod);
    axle(&mut m, rear, hw, true, lod);
    side_guards(&mut m, hl - 1.42, rear + 0.55, hw);
    contact_shadow(&mut m, hl, hw);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(m: &MeshBuilder) -> (Vec3, Vec3) {
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        for p in &m.pos {
            min = min.min(Vec3::from(*p));
            max = max.max(Vec3::from(*p));
        }
        (min, max)
    }

    type Model = fn(Lod) -> MeshBuilder;

    fn models() -> [(VehicleClass, Model); 4] {
        [
            (VehicleClass::FireEngine, fire_engine),
            (VehicleClass::PoliceCar, police_car),
            (VehicleClass::Ambulance, ambulance),
            (VehicleClass::RefuseLorry, refuse_lorry),
        ]
    }

    /// Each is drawn at its class's size, on the ground, centred, and every level of detail keeps its lights.
    #[test]
    fn service_vehicles_are_drawn_at_their_class_size_with_their_lights() {
        for (class, f) in models() {
            let mut tris = Vec::new();
            for lod in Lod::ALL {
                let m = f(lod);
                let (min, max) = bounds(&m);
                let [l, w] = class.dims();
                assert!((max.x - min.x - l).abs() <= 0.4, "{class:?} {lod:?} {min} {max}");
                assert!(
                    max.x <= l * 0.5 + 0.12 && min.x >= -l * 0.5 - 0.4,
                    "{class:?} {lod:?} {min} {max}"
                );
                assert!(max.z - min.z <= w + 0.5, "{class:?} {lod:?} {min} {max}");
                assert!(min.y >= -0.001 && max.y < 3.6, "{class:?} {lod:?} {min} {max}");
                assert!(m.pos.iter().all(|p| p.iter().all(|v| v.is_finite())), "{class:?}");
                let lights =
                    m.uv.iter()
                        .filter(|uv| {
                            let k = uv[0].round() as u32;
                            k == Glow::Beacon as u32 || k == Glow::AmberBeacon as u32
                        })
                        .count();
                assert!(lights >= 24, "{class:?} {lod:?}: {lights} light vertices");
                tris.push(m.triangle_count());
                println!("TRI {class:?} {lod:?} {}", m.triangle_count());
            }
            assert!(tris[0] > tris[1] && tris[1] > tris[2], "{class:?} {tris:?}");
            assert!(tris[1] <= 900 && tris[2] <= 260, "{class:?} {tris:?}");
        }
    }
}

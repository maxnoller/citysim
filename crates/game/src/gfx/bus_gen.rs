//! The town's buses (`citysim_sim::transit`): a low-floor single-deck city bus of 12 m and an articulated one of
//! 18 m, in the town transport company's invented livery (ivory with a green skirt and a yellow line), the line
//! number lit on the destination display at the front and beside the front door.
//!
//! Drawn at the class's body size (`balance::VEHICLE_BODY_M`), in the vehicles' frame: along +x (the front at +x),
//! centred, wheels on `y = 0`; traffic drives on the right, so the doors are on the +z side. Three levels of detail:
//! the distant one a body with its window band; the middle one with doors, lamps, wheels and the display's glow; the
//! near one with the number in letters, mirrors, wipers and the bellows' folds. No random numbers.

use bevy::prelude::*;

use super::building_gen::Lod;
use super::glyphs;
use super::lorry_gen::{end_quad, extrude, side_quad};
use super::mesh_util::{Glow, MeshBuilder};
use super::palette::{self, mix, shade};
use super::vehicle_gen::{AMBER, HEAD, TAIL, TRIM, contact_shadow, wheel};

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// The livery: body, skirt, line, roof.
pub const IVORY: Color = c(0xECE7D8);
pub const GREEN: Color = c(0x2E6A50);
pub const LINE_YELLOW: Color = c(0xE0B23A);
const ROOF: Color = c(0xD9D9D4);
const DISPLAY: Color = c(0x1C1E20);
/// The destination display's lit letters.
pub const LED: Color = c(0xFFB43C);

/// Length and width of the 12 m bus and the articulated one, metres.
pub const BUS_SIZE: (f32, f32) = (
    citysim_sim::balance::VEHICLE_BODY_M[6][0],
    citysim_sim::balance::VEHICLE_BODY_M[6][1],
);
pub const ARTIC_SIZE: (f32, f32) = (
    citysim_sim::balance::VEHICLE_BODY_M[7][0],
    citysim_sim::balance::VEHICLE_BODY_M[7][1],
);

/// A bus: articulated or not, showing line `number` (0: none, "Depot").
pub fn bus_model(artic: bool, number: u16, lod: Lod) -> MeshBuilder {
    let (len, width) = if artic { ARTIC_SIZE } else { BUS_SIZE };
    let mut m = lod.builder(0.0);
    let (hl, hw) = (len * 0.5, width * 0.5);
    let far = lod == Lod::Far;
    let top = 2.95;
    let floor = 0.32;
    let glass = palette::CAR_GLASS;
    // The joint of an articulated bus: front section, bellows, rear section.
    let joint = if artic { Some(hl - 11.2) } else { None };
    let sections: Vec<(f32, f32)> = match joint {
        Some(j) => vec![(j + 0.45, hl), (-hl, j - 0.45)],
        None => vec![(-hl, hl)],
    };
    for (k, &(x0, x1)) in sections.iter().enumerate() {
        let front = k == 0;
        // Side profile: square rear, the front's raked windscreen.
        let prof: Vec<Vec2> = if front {
            vec![
                Vec2::new(x0, floor),
                Vec2::new(x1, floor),
                Vec2::new(x1, 1.0),
                Vec2::new(x1 - 0.12, top - 0.1),
                Vec2::new(x1 - 0.35, top),
                Vec2::new(x0, top),
            ]
        } else {
            vec![
                Vec2::new(x0, floor),
                Vec2::new(x1, floor),
                Vec2::new(x1, top),
                Vec2::new(x0 + 0.15, top),
                Vec2::new(x0, top - 0.15),
            ]
        };
        let ends = |i: usize| -> Color {
            match (front, i) {
                (_, 0) => TRIM,
                (true, 3) if far => glass,
                (true, 4) | (false, 2) => ROOF,
                _ => IVORY,
            }
        };
        extrude(&mut m, &prof, -hw, hw, IVORY, &ends);
        // The skirt and the yellow line along both sides, the window band.
        for s in [1.0f32, -1.0] {
            side_quad(
                &mut m,
                s,
                hw + 0.004,
                (x0 + 0.05, x1 - 0.05),
                (floor + 0.02, 0.78),
                GREEN,
            );
            side_quad(&mut m, s, hw + 0.005, (x0 + 0.05, x1 - 0.05), (0.78, 0.86), LINE_YELLOW);
            let (wx0, wx1) = if front {
                (x0 + 0.3, x1 - 1.0)
            } else {
                (x0 + 0.5, x1 - 0.3)
            };
            side_quad(&mut m, s, hw + 0.006, (wx0, wx1), (1.12, 2.55), glass);
        }
        // Roof: the air conditioning pod.
        m.detail_only(|m| {
            let (a, b) = if front {
                (x0 + 1.5, x0 + 4.2)
            } else {
                (x0 + 1.0, x0 + 2.8)
            };
            m.cuboid2(
                Vec3::new(a, top, -hw + 0.45),
                Vec3::new(b, top + 0.26, hw - 0.45),
                shade(ROOF, 0.92),
                ROOF,
            );
        });
    }
    // The bellows between the sections.
    if let Some(j) = joint {
        let folds = if lod == Lod::Near { 7 } else { 1 };
        for f in 0..folds {
            let t = (f as f32 + 0.5) / folds as f32;
            let x = j - 0.45 + 0.9 * t;
            let w = 0.9 / folds as f32 * 0.5;
            m.cuboid(
                Vec3::new(x - w * 0.8, floor + 0.1, -hw + 0.08),
                Vec3::new(x + w * 0.8, top - 0.08, hw - 0.08),
                shade(TRIM, 1.25),
            );
        }
    }
    // Wheels: front axle behind the front overhang, the rear (and middle) axles.
    let mut axles = vec![hl - 2.75];
    match joint {
        Some(j) => {
            axles.push(j + 1.6);
            axles.push(-hl + 2.6);
        }
        None => axles.push(-hl + 3.3),
    }
    if !far {
        for &x in &axles {
            for s in [1.0f32, -1.0] {
                // The arch over the wheel, then the wheel in it.
                side_quad(
                    &mut m,
                    s,
                    hw + 0.008,
                    (x - 0.62, x + 0.62),
                    (floor - 0.01, 1.12),
                    shade(TRIM, 0.7),
                );
                wheel(&mut m, Vec3::new(x, 0.5, s * (hw - 0.17)), 0.5, 0.34, s, lod);
            }
        }
    }
    contact_shadow(&mut m, hl, hw);
    // Doors on the kerb side (+z): front, middle, (rear).
    let doors: Vec<f32> = match joint {
        Some(j) => vec![hl - 1.25, hl - 6.0, j - 1.6, -hl + 1.6],
        None => vec![hl - 1.25, -0.4, -hl + 2.0],
    };
    m.detail_only(|m| {
        for &x in &doors {
            side_quad(
                m,
                1.0,
                hw + 0.012,
                (x - 0.62, x + 0.62),
                (floor + 0.02, 2.62),
                shade(TRIM, 1.4),
            );
            side_quad(m, 1.0, hw + 0.016, (x - 0.56, x - 0.03), (0.42, 2.5), glass);
            side_quad(m, 1.0, hw + 0.016, (x + 0.03, x + 0.56), (0.42, 2.5), glass);
        }
    });
    // Front: windscreen, display, lamps, bumper; rear: lamps, the engine grille.
    m.detail_only(|m| {
        end_quad(m, hl + 0.004, 1.0, (-hw + 0.1, hw - 0.1), (1.05, top - 0.42), glass);
        end_quad(
            m,
            hl - 0.12 + 0.004,
            1.0,
            (-hw + 0.25, hw - 0.25),
            (top - 0.38, top - 0.08),
            DISPLAY,
        );
        end_quad(
            m,
            hl + 0.006,
            1.0,
            (-hw + 0.05, hw - 0.05),
            (0.3, 0.62),
            mix(GREEN, TRIM, 0.4),
        );
        end_quad(
            m,
            -hl - 0.004,
            -1.0,
            (-hw + 0.3, hw - 0.3),
            (0.5, 1.35),
            shade(TRIM, 1.2),
        );
        end_quad(m, -hl - 0.004, -1.0, (-hw + 0.3, hw - 0.3), (1.6, 2.6), glass);
    });
    for s in [-1.0f32, 1.0] {
        m.glow(Glow::Headlight, 0.0, |m| {
            end_quad(m, hl + 0.01, 1.0, (s * (hw - 0.12), s * (hw - 0.5)), (0.66, 0.84), HEAD)
        });
        m.glow(Glow::TailLight, 0.0, |m| {
            end_quad(m, -hl - 0.01, -1.0, (s * (hw - 0.1), s * (hw - 0.32)), (0.8, 1.5), TAIL)
        });
    }
    // The line number, lit: on the front display and beside the front door.
    let text = if number == 0 {
        String::from("Depot")
    } else {
        number.to_string()
    };
    if !far {
        m.glow(Glow::Always, 0.0, |m| {
            end_quad(
                m,
                hl - 0.12 + 0.008,
                1.0,
                (-hw + 0.32, -hw + 0.62),
                (top - 0.32, top - 0.14),
                shade(LED, 0.55),
            )
        });
    }
    m.fine_only(|m| {
        glyphs::draw_centred(
            m,
            Vec3::new(hl - 0.12 + 0.012, top - 0.24, 0.12),
            Vec3::Y.cross(Vec3::X),
            Vec3::Y,
            0.2,
            hw * 1.3,
            &text,
            LED,
            Some(Glow::Always),
        );
        // Beside the front door, in the side windows' top corner.
        glyphs::draw_centred(
            m,
            Vec3::new(hl - 2.4, 2.35, hw + 0.02),
            Vec3::Y.cross(Vec3::Z),
            Vec3::Y,
            0.18,
            0.9,
            &text,
            LED,
            Some(Glow::Always),
        );
        // Mirrors on stalks over the windscreen, indicators.
        for s in [1.0f32, -1.0] {
            m.cuboid(
                Vec3::new(hl + 0.05, 2.3, s * (hw + 0.05) - 0.03),
                Vec3::new(hl + 0.35, 2.36, s * (hw + 0.05) + 0.03),
                TRIM,
            );
            m.cuboid(
                Vec3::new(hl + 0.28, 1.85, s * (hw + 0.05) - 0.06),
                Vec3::new(hl + 0.36, 2.32, s * (hw + 0.05) + 0.06),
                TRIM,
            );
            end_quad(
                m,
                hl + 0.012,
                1.0,
                (s * (hw - 0.52), s * (hw - 0.62)),
                (0.68, 0.8),
                AMBER,
            );
        }
        // Wipers.
        for z in [-0.4f32, 0.5] {
            end_quad(m, hl + 0.01, 1.0, (z - 0.02, z + 0.02), (1.1, 1.75), TRIM);
        }
    });
    m
}

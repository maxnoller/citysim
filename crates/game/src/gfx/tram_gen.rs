//! The town's trams (`citysim_sim::transit`, `Fleet::Tram`): a 30 m low-floor tram of five sections on three
//! bogies, in the transport company's livery (`bus_gen`: ivory, a green skirt, a yellow line), a cab at both ends,
//! the pantograph on the middle section and the line number lit on both destination displays.
//!
//! Drawn at the class's body size (`balance::VEHICLE_BODY_M`), in the vehicles' frame: along +x, centred, rails on
//! `y = 0`; doors on both sides. Three levels of detail as the buses. No random numbers.

use bevy::prelude::*;

use super::building_gen::Lod;
use super::bus_gen::{GREEN, IVORY, LED, LINE_YELLOW};
use super::glyphs;
use super::lorry_gen::{end_quad, extrude, side_quad};
use super::mesh_util::{Glow, MeshBuilder};
use super::palette::{self, shade};
use super::vehicle_gen::{HEAD, TAIL, TRIM, contact_shadow};

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

const ROOF: Color = c(0xCFCFCB);
const DISPLAY: Color = c(0x1C1E20);
const BOGIE: Color = c(0x2A2C2E);
const PANTO: Color = c(0x3A3D40);

/// Length and width of a tram, metres.
pub const TRAM_SIZE: (f32, f32) = (
    citysim_sim::balance::VEHICLE_BODY_M[8][0],
    citysim_sim::balance::VEHICLE_BODY_M[8][1],
);

/// A tram showing line `number` (0: none, "Depot").
pub fn tram_model(number: u16, lod: Lod) -> MeshBuilder {
    let (len, width) = TRAM_SIZE;
    let mut m = lod.builder(0.0);
    let (hl, hw) = (len * 0.5, width * 0.5);
    let far = lod == Lod::Far;
    let near = lod == Lod::Near;
    let top = 3.3;
    let floor = 0.3;
    let glass = palette::CAR_GLASS;
    // Five sections: the cabs (6.6 m), two carried between them (5.0 m), the middle one (5.6 m) with the
    // pantograph; joints 0.4 m.
    let lens = [6.6f32, 5.0, 5.6, 5.0, 6.6];
    let joint = 0.4;
    let total: f32 = lens.iter().sum::<f32>() + joint * 4.0;
    let scale = len / total;
    let mut x = -hl;
    let mut sections = Vec::new();
    for (i, l) in lens.iter().enumerate() {
        let l = l * scale;
        sections.push((x, x + l));
        x += l + if i < 4 { joint * scale } else { 0.0 };
    }
    for (k, &(x0, x1)) in sections.iter().enumerate() {
        let (cab_front, cab_rear) = (k == 4, k == 0);
        // Side profile: the cabs' raked, rounded ends.
        let mut prof = vec![Vec2::new(x0, floor), Vec2::new(x1, floor)];
        if cab_front {
            prof.extend([
                Vec2::new(x1, 1.1),
                Vec2::new(x1 - 0.25, top - 0.2),
                Vec2::new(x1 - 0.55, top),
            ]);
        } else {
            prof.push(Vec2::new(x1, top));
        }
        if cab_rear {
            prof.extend([
                Vec2::new(x0 + 0.55, top),
                Vec2::new(x0 + 0.25, top - 0.2),
                Vec2::new(x0, 1.1),
            ]);
        } else {
            prof.push(Vec2::new(x0, top));
        }
        let n = prof.len();
        let ends = |i: usize| -> Color {
            if i == 0 {
                TRIM
            } else if far && (cab_front && i == 3 || cab_rear && i == n - 2) {
                glass
            } else if prof[i].y >= top - 0.01 && prof[(i + 1) % n].y >= top - 0.01 {
                ROOF
            } else {
                IVORY
            }
        };
        extrude(&mut m, &prof, -hw, hw, IVORY, &ends);
        for s in [1.0f32, -1.0] {
            side_quad(
                &mut m,
                s,
                hw + 0.004,
                (x0 + 0.05, x1 - 0.05),
                (floor + 0.02, 0.7),
                GREEN,
            );
            side_quad(&mut m, s, hw + 0.005, (x0 + 0.05, x1 - 0.05), (0.7, 0.78), LINE_YELLOW);
            let (wx0, wx1) = (
                if cab_rear { x0 + 1.0 } else { x0 + 0.25 },
                if cab_front { x1 - 1.0 } else { x1 - 0.25 },
            );
            side_quad(&mut m, s, hw + 0.006, (wx0, wx1), (1.05, 2.75), glass);
        }
        // Roof equipment: the pantograph's frame on the middle section, boxes on the others.
        m.detail_only(|m| {
            let mid = (x0 + x1) * 0.5;
            if k == 2 {
                m.cuboid(
                    Vec3::new(mid - 1.0, top, -hw + 0.4),
                    Vec3::new(mid + 1.0, top + 0.22, hw - 0.4),
                    shade(ROOF, 0.85),
                );
            } else {
                m.cuboid2(
                    Vec3::new(mid - 1.2, top, -hw + 0.5),
                    Vec3::new(mid + 1.2, top + 0.3, hw - 0.5),
                    shade(ROOF, 0.9),
                    ROOF,
                );
            }
        });
    }
    // The pantograph: two arms up to the contact shoe under the wire (5.6 m over the rails).
    if !far {
        let mid = (sections[2].0 + sections[2].1) * 0.5;
        let (base, shoe) = (top + 0.22, citysim_sim::balance::TRAM_WIRE_HEIGHT_M - 0.05);
        let knee = Vec3::new(mid - 0.9, (base + shoe) * 0.5 + 0.1, 0.0);
        // An arm: a thin bar from `a` to `b` in the tram's middle plane, both faces.
        let arm = |m: &mut MeshBuilder, a: Vec3, b: Vec3| {
            let d = (b - a).normalize_or_zero();
            let p = Vec3::new(-d.y, d.x, 0.0) * 0.035;
            for z in [-0.03f32, 0.03] {
                let o = Vec3::new(0.0, 0.0, z);
                let n = Vec3::new(0.0, 0.0, z.signum());
                m.quad_facing([a - p + o, b - p + o, b + p + o, a + p + o], n, PANTO);
            }
        };
        arm(&mut m, Vec3::new(mid + 0.3, base, 0.0), knee);
        arm(&mut m, knee, Vec3::new(mid, shoe, 0.0));
        m.cuboid(
            Vec3::new(mid - 0.12, shoe - 0.04, -0.95),
            Vec3::new(mid + 0.12, shoe + 0.02, 0.95),
            PANTO,
        );
    }
    // The bellows between sections.
    for w in sections.windows(2) {
        let (a, b) = (w[0].1, w[1].0);
        m.cuboid(
            Vec3::new(a, floor + 0.1, -hw + 0.1),
            Vec3::new(b, top - 0.1, hw - 0.1),
            shade(TRIM, 1.25),
        );
    }
    // Bogies under the cabs and the middle section, skirted (the wheels hardly show).
    if !far {
        for &(x0, x1) in [sections[0], sections[2], sections[4]].iter() {
            let mid = (x0 + x1) * 0.5;
            m.cuboid(
                Vec3::new(mid - 1.0, 0.08, -hw + 0.25),
                Vec3::new(mid + 1.0, floor, hw - 0.25),
                BOGIE,
            );
        }
    }
    contact_shadow(&mut m, hl, hw);
    // Doors on both sides: two on each of the four outer sections, one double door in the middle.
    m.detail_only(|m| {
        let mut doors = Vec::new();
        for (k, &(x0, x1)) in sections.iter().enumerate() {
            let mid = (x0 + x1) * 0.5;
            match k {
                0 => doors.push(x1 - 1.6),
                4 => doors.push(x0 + 1.6),
                2 => doors.push(mid),
                _ => doors.push(mid),
            }
        }
        for &x in &doors {
            for s in [1.0f32, -1.0] {
                side_quad(
                    m,
                    s,
                    hw + 0.012,
                    (x - 0.7, x + 0.7),
                    (floor + 0.02, 2.82),
                    shade(TRIM, 1.4),
                );
                side_quad(m, s, hw + 0.016, (x - 0.64, x - 0.03), (0.4, 2.7), glass);
                side_quad(m, s, hw + 0.016, (x + 0.03, x + 0.64), (0.4, 2.7), glass);
            }
        }
    });
    // Both ends: windscreen, display, lamps (head at the front, tail at the rear as it runs).
    for (end, dir) in [(hl, 1.0f32), (-hl, -1.0)] {
        m.detail_only(|m| {
            end_quad(
                m,
                end + dir * 0.004,
                dir,
                (-hw + 0.15, hw - 0.15),
                (1.15, top - 0.5),
                glass,
            );
            end_quad(
                m,
                end - dir * 0.2 + dir * 0.004,
                dir,
                (-hw + 0.3, hw - 0.3),
                (top - 0.45, top - 0.12),
                DISPLAY,
            );
            end_quad(
                m,
                end + dir * 0.006,
                dir,
                (-hw + 0.05, hw - 0.05),
                (0.3, 0.6),
                shade(GREEN, 0.8),
            );
        });
        for s in [-1.0f32, 1.0] {
            if dir > 0.0 {
                m.glow(Glow::Headlight, 0.0, |m| {
                    end_quad(
                        m,
                        end + 0.01,
                        1.0,
                        (s * (hw - 0.15), s * (hw - 0.5)),
                        (0.75, 0.92),
                        HEAD,
                    )
                });
            } else {
                m.glow(Glow::TailLight, 0.0, |m| {
                    end_quad(
                        m,
                        end - 0.01,
                        -1.0,
                        (s * (hw - 0.15), s * (hw - 0.45)),
                        (0.75, 0.95),
                        TAIL,
                    )
                });
            }
        }
    }
    let text = if number == 0 {
        String::from("Depot")
    } else {
        number.to_string()
    };
    if !far {
        m.glow(Glow::Always, 0.0, |m| {
            end_quad(
                m,
                hl - 0.2 + 0.008,
                1.0,
                (-hw + 0.35, -hw + 0.7),
                (top - 0.4, top - 0.18),
                shade(LED, 0.55),
            )
        });
    }
    m.fine_only(|m| {
        glyphs::draw_centred(
            m,
            Vec3::new(hl - 0.2 + 0.012, top - 0.29, 0.1),
            Vec3::Y.cross(Vec3::X),
            Vec3::Y,
            0.22,
            hw * 1.3,
            &text,
            LED,
            Some(Glow::Always),
        );
        for s in [1.0f32, -1.0] {
            glyphs::draw_centred(
                m,
                Vec3::new(hl - 2.2, 2.5, s * (hw + 0.02)),
                Vec3::Y.cross(Vec3::Z * s),
                Vec3::Y,
                0.2,
                0.9,
                &text,
                LED,
                Some(Glow::Always),
            );
        }
        if near {
            // Wipers.
            for z in [-0.45f32, 0.45] {
                end_quad(m, hl + 0.01, 1.0, (z - 0.02, z + 0.02), (1.2, 1.9), TRIM);
            }
        }
    });
    m
}

//! Low-poly goods vehicles of a European road: the removal van (a van with
//! a box body reaching over the cab), the rigid lorry (a cab-over-engine
//! cab, a box, curtain-side or dropside body, sometimes a tail lift) and the
//! articulated lorry (a cab-over tractor unit with a sleeper roof and a wind
//! deflector, pulling a curtain-side, box, tanker, flatbed or container
//! semi-trailer). The panel van is a car shape (`vehicle_gen::panel_van`).
//!
//! Each is drawn at its class's body size (`balance::VEHICLE_BODY_M`), so
//! what is drawn is what the rules space. Liveries are plain and muted
//! (`palette::TRUCK_LIVERIES`, [`LORRY_LIVERIES`], [`MOVING_LIVERIES`]);
//! near the camera the bodies carry an invented firm's name in the
//! built-in lettering (`glyphs`, `names`) and the plates their characters.
//! Local frame: along +x, centred, wheels on `y = 0`. The models draw no
//! random numbers: what varies comes from their arguments (a seed hashed
//! from them), the same at every level of detail.

use bevy::prelude::*;

use super::building_gen::Lod;
use super::glyphs;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::hash;
use super::palette::{self, mix, shade};
use super::vehicle_gen::{AMBER, HEAD, TAIL, TRIM, contact_shadow, is_light, plate, wheel};

/// Length and width of the rigid lorry, metres (`VehicleClass::Lorry`, the
/// body the simulation spaces it by).
pub const TRUCK_LEN: f32 = citysim_sim::balance::VEHICLE_BODY_M[4][0];
pub const TRUCK_WIDTH: f32 = citysim_sim::balance::VEHICLE_BODY_M[4][1];
/// Rigid lorry bodies: box, curtain-side, dropside.
pub const TRUCK_KINDS: u32 = 3;

/// Length and width of the articulated lorry, metres
/// (`VehicleClass::LongLorry`).
pub const LORRY_LEN: f32 = citysim_sim::balance::VEHICLE_BODY_M[5][0];
pub const LORRY_WIDTH: f32 = citysim_sim::balance::VEHICLE_BODY_M[5][1];
/// The longest class (`VehicleClass::Bus`, drawn as an articulated lorry
/// at its own length).
pub const BUS_LEN: f32 = citysim_sim::balance::VEHICLE_BODY_M[6][0];
pub const BUS_WIDTH: f32 = citysim_sim::balance::VEHICLE_BODY_M[6][1];
/// Semi-trailers: curtain-side, box, tanker, flatbed, container.
pub const LORRY_KINDS: u32 = 5;

/// Length and width of the van (households moving, small deliveries),
/// metres (`VehicleClass::Van`).
pub const MOVING_VAN_SIZE: (f32, f32) = (
    citysim_sim::balance::VEHICLE_BODY_M[3][0],
    citysim_sim::balance::VEHICLE_BODY_M[3][1],
);

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// Hauliers' liveries for the articulated lorries: (cab, body or curtain,
/// band). Plain and muted, the odd coloured cab.
pub const LORRY_LIVERIES: [(Color, Color, Color); 6] = [
    (c(0xEEEDE8), c(0xEEEDE8), c(0x22314D)),
    (c(0x22314D), c(0xD9DCDD), c(0x22314D)),
    (c(0x7A2A28), c(0xE8E6DF), c(0x7A2A28)),
    (c(0xBCC1C5), c(0x2C4538), c(0xEEEDE8)),
    (c(0xEEEDE8), c(0x5A6066), c(0xEEEDE8)),
    (c(0xD27A2C), c(0xC9CDD0), c(0x3D4651)),
];

/// Removal firms' liveries: (cab, box, band).
pub const MOVING_LIVERIES: [(Color, Color, Color); 5] = [
    (c(0xEEEDE8), c(0xEEEDE8), c(0x22314D)),
    (c(0xEEEDE8), c(0xE9E4D4), c(0x7A2A28)),
    (c(0x22314D), c(0xEEEDE8), c(0x22314D)),
    (c(0xEEEDE8), c(0xEEEDE8), c(0x2C5A40)),
    (c(0xEEEDE8), c(0xE8E6DF), c(0xC0702A)),
];

/// Shipping containers' colours (muted, weathered).
const CONTAINERS: [Color; 6] = [
    c(0x8A3B2E),
    c(0x2F577F),
    c(0x3C664A),
    c(0x8E9398),
    c(0xB98535),
    c(0xD9D6CC),
];

/// Wheel radius of lorries and their tyres' width (a rear axle's twin
/// tyres drawn as one wide tyre).
pub(super) const WHEEL_R: f32 = 0.48;
pub(super) const TYRE_W: f32 = 0.3;
pub(super) const TWIN_W: f32 = 0.5;

/// A seed for a model's name and plates from its colours and kind.
pub(super) fn seed_of(colours: [Color; 3], kind: u32) -> u32 {
    colours.iter().fold(hash(kind ^ 0x2545_f491), |h, col| {
        let s = col.to_srgba();
        let rgb = (((s.red * 255.0) as u32) << 16) | (((s.green * 255.0) as u32) << 8) | (s.blue * 255.0) as u32;
        hash(h ^ rgb)
    })
}

/// Extrude a side profile in (x, y), star-shaped from its first point and
/// counter-clockwise seen from +z, between `z0` and `z1`; `around(i)` is
/// the colour of the face along edge `i`.
pub(super) fn extrude(
    m: &mut MeshBuilder,
    prof: &[Vec2],
    z0: f32,
    z1: f32,
    side: Color,
    around: &dyn Fn(usize) -> Color,
) {
    let n = prof.len();
    let p = |i: usize, z: f32| Vec3::new(prof[i].x, prof[i].y, z);
    for i in 1..n - 1 {
        m.tri(p(0, z1), p(i, z1), p(i + 1, z1), side);
        m.tri(p(0, z0), p(i + 1, z0), p(i, z0), side);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        m.quad(p(i, z0), p(j, z0), p(j, z1), p(i, z1), around(i));
    }
}

/// A quad on a side of the vehicle (`s` = +1 the +z side, -1 the other),
/// facing out, from `x0..x1` and `y0..y1` at distance `z` from the middle.
pub(super) fn side_quad(m: &mut MeshBuilder, s: f32, z: f32, (x0, x1): (f32, f32), (y0, y1): (f32, f32), col: Color) {
    m.quad_facing(
        [
            Vec3::new(x0, y0, s * z),
            Vec3::new(x1, y0, s * z),
            Vec3::new(x1, y1, s * z),
            Vec3::new(x0, y1, s * z),
        ],
        Vec3::Z * s,
        col,
    );
}

/// A quad across the vehicle at `x` facing `sgn * x`, from `z0..z1` and
/// `y0..y1`.
pub(super) fn end_quad(m: &mut MeshBuilder, x: f32, sgn: f32, (z0, z1): (f32, f32), (y0, y1): (f32, f32), col: Color) {
    m.quad_facing(
        [
            Vec3::new(x, y0, z0),
            Vec3::new(x, y0, z1),
            Vec3::new(x, y1, z1),
            Vec3::new(x, y1, z0),
        ],
        Vec3::X * sgn,
        col,
    );
}

/// A firm's name along both sides of a body, centred on `(x, y)` at
/// distance `z` from the middle, letters `h` high within `max_w` (near
/// model only).
#[allow(clippy::too_many_arguments)]
pub(super) fn side_name(m: &mut MeshBuilder, name: &str, x: f32, y: f32, z: f32, h: f32, max_w: f32, ink: Color) {
    m.fine_only(|m| {
        for s in [1.0f32, -1.0] {
            let n = Vec3::Z * s;
            let right = Vec3::Y.cross(n);
            glyphs::draw_centred(m, Vec3::new(x, y, s * z), right, Vec3::Y, h, max_w, name, ink, None);
        }
    });
}

/// A prism along x (pipe, tank, coil) of radius `r` round `(cy, cz)` from
/// `x0` to `x1`, with end caps when `caps`.
#[allow(clippy::too_many_arguments)]
pub(super) fn prism_x(
    m: &mut MeshBuilder,
    cy: f32,
    cz: f32,
    r: f32,
    x0: f32,
    x1: f32,
    sides: usize,
    color: Color,
    caps: bool,
) {
    let ring: Vec<Vec2> = (0..sides)
        .map(|i| {
            let a = (i as f32 + 0.5) / sides as f32 * std::f32::consts::TAU;
            Vec2::new(cy + r * a.cos(), cz + r * a.sin())
        })
        .collect();
    for i in 0..sides {
        let (a, b) = (ring[i], ring[(i + 1) % sides]);
        let mid = (a + b) * 0.5 - Vec2::new(cy, cz);
        m.quad_facing(
            [
                Vec3::new(x0, a.x, a.y),
                Vec3::new(x1, a.x, a.y),
                Vec3::new(x1, b.x, b.y),
                Vec3::new(x0, b.x, b.y),
            ],
            Vec3::new(0.0, mid.x, mid.y).normalize(),
            color,
        );
        if caps {
            for (x, n) in [(x0, -Vec3::X), (x1, Vec3::X)] {
                m.tri_facing(
                    Vec3::new(x, cy, cz),
                    Vec3::new(x, a.x, a.y),
                    Vec3::new(x, b.x, b.y),
                    n,
                    shade(color, 0.9),
                );
            }
        }
    }
}

/// A cab-over-engine cab at the front of a lorry `hl` x `hw`: `depth`
/// long, its roof at `top` (a sleeper's high roof above 2.9 m), the flat
/// front with the grille, the windscreen leaning a little, lamps in the
/// bumper, the steps behind the front wheel. Returns the x of its back.
#[allow(clippy::too_many_arguments)]
pub(super) fn cab_over(
    m: &mut MeshBuilder,
    hl: f32,
    hw: f32,
    depth: f32,
    top: f32,
    cab: Color,
    band: Color,
    seed: u32,
    lod: Lod,
) -> f32 {
    let far = lod == Lod::Far;
    let xb = hl - depth;
    let cw = hw - 0.03;
    let sleeper = top > 2.9;
    let roof_front = if sleeper {
        Vec2::new(hl - 0.42, top)
    } else {
        Vec2::new(hl - 0.24, top)
    };
    let (ws0, ws1) = (Vec2::new(hl, 1.55), Vec2::new(hl - 0.1, 2.45));
    // The distant model's cab reaches down over the bumper (one body).
    let floor = if far { 0.35 } else { 1.0 };
    let prof = [
        Vec2::new(xb, floor),
        Vec2::new(hl, floor),
        ws0,
        ws1,
        roof_front,
        Vec2::new(xb, top),
    ];
    let glass = palette::CAR_GLASS;
    extrude(m, &prof, -cw, cw, cab, &|i| match i {
        0 => TRIM,
        2 if far => glass,
        3 => shade(cab, 1.04),
        4 => shade(cab, 1.08),
        5 => shade(cab, 0.8),
        _ => cab,
    });
    // Bumper with the lamps, under the flat front.
    m.detail_only(|m| {
        m.cuboid2(
            Vec3::new(hl - 0.3, 0.32, -hw),
            Vec3::new(hl + 0.03, 1.0, hw),
            mix(cab, TRIM, 0.55),
            mix(cab, TRIM, 0.4),
        )
    });
    let lamp_x = if far { hl + 0.006 } else { hl + 0.036 };
    for s in [-1.0f32, 1.0] {
        m.glow(Glow::Headlight, 0.0, |m| {
            end_quad(m, lamp_x, 1.0, (s * (hw - 0.1), s * (hw - 0.5)), (0.62, 0.8), HEAD)
        });
    }
    plate(m, Vec3::new(hl + 0.038, 0.45, 0.0), Vec3::X, seed);
    m.detail_only(|m| {
        // Windscreen glass framed in the cab colour.
        let n = Vec3::new(ws1.y - ws0.y, ws0.x - ws1.x, 0.0).normalize();
        let (a, b) = (ws0 + (ws1 - ws0) * 0.05, ws1 + (ws0 - ws1) * 0.06);
        let (a, b) = (a.extend(0.0) + n * 0.008, b.extend(0.0) + n * 0.008);
        let zg = cw - 0.08;
        m.quad_facing(
            [
                Vec3::new(a.x, a.y, -zg),
                Vec3::new(a.x, a.y, zg),
                Vec3::new(b.x, b.y, zg),
                Vec3::new(b.x, b.y, -zg),
            ],
            n,
            glass,
        );
        // Grille on the front panel.
        end_quad(
            m,
            hl + 0.005,
            1.0,
            (-hw + 0.42, hw - 0.42),
            (1.1, 1.48),
            shade(cab, 0.42),
        );
        for s in [1.0f32, -1.0] {
            // Steps (and the battery box) behind the front wheel.
            side_quad(m, s, hw - 0.02, (xb + 0.03, hl - 1.38), (0.42, 1.0), TRIM);
            // Door glass, the band low on the door.
            m.quad_facing(
                [
                    Vec3::new(xb + 0.5, 1.68, s * (cw + 0.01)),
                    Vec3::new(hl - 0.16, 1.68, s * (cw + 0.01)),
                    Vec3::new(hl - 0.22, 2.36, s * (cw + 0.01)),
                    Vec3::new(xb + 0.5, 2.36, s * (cw + 0.01)),
                ],
                Vec3::Z * s,
                glass,
            );
            side_quad(m, s, cw + 0.01, (xb + 0.02, hl - 0.02), (1.1, 1.26), band);
        }
    });
    m.fine_only(|m| {
        // Grille slats, indicators, a sun visor, wipers.
        for k in 0..3 {
            let y = 1.18 + k as f32 * 0.1;
            end_quad(
                m,
                hl + 0.008,
                1.0,
                (-hw + 0.45, hw - 0.45),
                (y, y + 0.035),
                shade(cab, 0.9),
            );
        }
        for s in [-1.0f32, 1.0] {
            end_quad(
                m,
                hl + 0.036,
                1.0,
                (s * (hw - 0.52), s * (hw - 0.62)),
                (0.64, 0.78),
                AMBER,
            );
        }
        m.cuboid(
            Vec3::new(hl - 0.2, 2.47, -cw + 0.06),
            Vec3::new(hl + 0.02, 2.52, cw - 0.06),
            shade(cab, 0.7),
        );
        for z in [-0.45f32, 0.35] {
            m.quad_facing(
                [
                    Vec3::new(hl + 0.012, 1.6, z),
                    Vec3::new(hl + 0.012, 1.6, z + 0.6),
                    Vec3::new(hl + 0.004, 1.65, z + 0.6),
                    Vec3::new(hl + 0.004, 1.65, z),
                ],
                Vec3::X,
                TRIM,
            );
        }
        for s in [1.0f32, -1.0] {
            // Mirrors on arms, the door seam and handle, the step treads.
            let c = Vec3::new(hl - 0.12, 1.95, s * (hw + 0.2));
            m.cuboid(c - Vec3::new(0.05, 0.3, 0.05), c + Vec3::new(0.05, 0.12, 0.05), TRIM);
            m.cuboid(
                Vec3::new(hl - 0.16, 2.0, s * (hw + 0.075) - 0.075),
                Vec3::new(hl - 0.1, 2.04, s * (hw + 0.075) + 0.075),
                TRIM,
            );
            side_quad(m, s, cw + 0.012, (xb + 0.42, xb + 0.45), (1.02, 2.4), shade(cab, 0.6));
            side_quad(m, s, cw + 0.014, (xb + 0.55, xb + 0.72), (1.5, 1.54), TRIM);
            for y in [0.55, 0.8] {
                side_quad(m, s, hw + 0.002, (xb + 0.05, hl - 1.4), (y, y + 0.04), shade(TRIM, 1.6));
            }
            if sleeper {
                // The sleeper's small window high behind the door.
                side_quad(m, s, cw + 0.01, (xb + 0.12, xb + 0.38), (2.5, 2.72), glass);
            }
        }
    });
    xb
}

/// The wind deflector on a sleeper cab's roof (cab back `xb`, roof `top`),
/// rising to `to` (the body's top) at the back, with side fairings.
fn deflector(m: &mut MeshBuilder, hl: f32, hw: f32, xb: f32, top: f32, to: f32, cab: Color) {
    let cw = hw - 0.08;
    let x0 = hl - 0.75;
    m.quad_facing(
        [
            Vec3::new(x0, top, -cw),
            Vec3::new(x0, top, cw),
            Vec3::new(xb + 0.02, to, cw),
            Vec3::new(xb + 0.02, to, -cw),
        ],
        Vec3::new(to - top, x0 - xb, 0.0).normalize(),
        shade(cab, 1.05),
    );
    m.detail_only(|m| {
        for s in [1.0f32, -1.0] {
            m.tri_facing(
                Vec3::new(x0, top, s * cw),
                Vec3::new(xb + 0.02, top, s * cw),
                Vec3::new(xb + 0.02, to, s * cw),
                Vec3::Z * s,
                cab,
            );
        }
    });
}

/// Tail lamps on a lamp bar across the back at `x` (with the rear plate
/// between them and the underrun bar below).
pub(super) fn rear_lamps(m: &mut MeshBuilder, x: f32, hw: f32, seed: u32) {
    m.detail_only(|m| {
        m.cuboid(
            Vec3::new(x, 0.55, -hw + 0.06),
            Vec3::new(x + 0.14, 0.86, hw - 0.06),
            TRIM,
        )
    });
    if m.lod {
        end_quad(m, x - 0.002, -1.0, (-hw + 0.06, hw - 0.06), (0.55, 0.86), TRIM);
    }
    for s in [-1.0f32, 1.0] {
        m.glow(Glow::TailLight, 0.0, |m| {
            end_quad(m, x - 0.004, -1.0, (s * (hw - 0.12), s * (hw - 0.5)), (0.62, 0.8), TAIL)
        });
    }
    plate(m, Vec3::new(x - 0.006, 0.7, 0.0), -Vec3::X, seed);
}

/// Side marker lamps (amber, glowing at night) along a body's lower edge.
pub(super) fn markers(m: &mut MeshBuilder, x0: f32, x1: f32, y: f32, hw: f32) {
    m.fine_only(|m| {
        let n = ((x1 - x0) / 1.6).ceil().max(1.0) as usize;
        for k in 0..=n {
            let x = x0 + (x1 - x0) * k as f32 / n as f32;
            for s in [1.0f32, -1.0] {
                m.glow(Glow::Sign, 0.0, |m| {
                    side_quad(m, s, hw + 0.012, (x - 0.05, x + 0.05), (y, y + 0.06), AMBER)
                });
            }
        }
    });
}

/// Wheels of an axle at `x`: single tyres, or twin (one wide tyre).
/// The middle model's wheels are cheap ([`wheel_lite`]): a lorry has many.
pub(super) fn axle(m: &mut MeshBuilder, x: f32, hw: f32, twin: bool, lod: Lod) {
    let w = if twin { TWIN_W } else { TYRE_W };
    for s in [-1.0f32, 1.0] {
        let c = Vec3::new(x, WHEEL_R, s * (hw - 0.02 - w * 0.5));
        if lod == Lod::Near {
            wheel(m, c, WHEEL_R, w, s, lod);
        } else {
            wheel_lite(m, c, WHEEL_R, w, s);
        }
    }
}

/// A six-sided wheel for the middle model: the tread over the top (the
/// rest is under the body or on the road), the outer face, a hub.
pub(super) fn wheel_lite(m: &mut MeshBuilder, c: Vec3, r: f32, w: f32, s: f32) {
    let n = 6;
    let p = |i: usize, rad: f32, z: f32| {
        let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
        Vec3::new(c.x + rad * a.cos(), c.y + rad * a.sin(), z)
    };
    let zo = c.z + s * w * 0.5;
    for i in 0..n {
        let mid = (i as f32 + 1.0) / n as f32 * std::f32::consts::TAU;
        if mid.sin() > -0.3 {
            let j = (i + 1) % n;
            m.quad_facing(
                [
                    p(i, r, c.z - w * 0.5),
                    p(j, r, c.z - w * 0.5),
                    p(j, r, c.z + w * 0.5),
                    p(i, r, c.z + w * 0.5),
                ],
                Vec3::new(mid.cos(), mid.sin(), 0.0),
                palette::TYRE,
            );
        }
    }
    for i in 1..n - 1 {
        m.tri_facing(
            p(0, r, zo),
            p(i, r, zo),
            p(i + 1, r, zo),
            Vec3::Z * s,
            shade(palette::TYRE, 1.3),
        );
    }
    let h = r * 0.42;
    let z = zo + s * 0.006;
    m.quad_facing(
        [
            Vec3::new(c.x - h, c.y - h, z),
            Vec3::new(c.x + h, c.y - h, z),
            Vec3::new(c.x + h, c.y + h, z),
            Vec3::new(c.x - h, c.y + h, z),
        ],
        Vec3::Z * s,
        shade(palette::GUARDRAIL, 0.7),
    );
}

/// Side underrun guards between `x0` and `x1` (two rails a side).
pub(super) fn side_guards(m: &mut MeshBuilder, x0: f32, x1: f32, hw: f32) {
    m.detail_only(|m| {
        for s in [1.0f32, -1.0] {
            for y in [0.5, 0.78] {
                side_quad(m, s, hw - 0.04, (x0, x1), (y, y + 0.07), shade(palette::GUARDRAIL, 0.8));
            }
        }
    });
}

/// A box body from `x0` to `x1`, `y0` to `y1`: panels in `body`, a band low
/// on the sides and the back, rear doors, the firm's name near.
#[allow(clippy::too_many_arguments)]
fn box_body(
    m: &mut MeshBuilder,
    (x0, x1): (f32, f32),
    (y0, y1): (f32, f32),
    hw: f32,
    body: Color,
    band: Color,
    name: &str,
) {
    m.cuboid2(Vec3::new(x0, y0, -hw), Vec3::new(x1, y1, hw), body, shade(body, 1.05));
    for s in [1.0f32, -1.0] {
        side_quad(m, s, hw + 0.01, (x0, x1), (y0 + 0.12, y0 + 0.3), band);
    }
    m.detail_only(|m| end_quad(m, x0 - 0.01, -1.0, (-hw, hw), (y0 + 0.12, y0 + 0.3), band));
    let ink = if is_light(body) { band } else { palette::PLATE };
    side_name(
        m,
        name,
        (x0 + x1) * 0.5,
        (y0 + y1) * 0.5 + 0.2,
        hw + 0.012,
        0.5,
        x1 - x0 - 0.7,
        ink,
    );
    m.detail_only(|m| {
        // Rear door seam.
        end_quad(
            m,
            x0 - 0.012,
            -1.0,
            (-0.03, 0.03),
            (y0 + 0.05, y1 - 0.05),
            shade(body, 0.7),
        );
    });
    m.fine_only(|m| {
        // The roof's edge trim.
        m.cuboid(
            Vec3::new(x0 - 0.01, y1 - 0.06, -hw - 0.01),
            Vec3::new(x1 + 0.01, y1 + 0.01, hw + 0.01),
            shade(body, 0.85),
        );
    });
    m.fine_only(|m| {
        // Corner posts, locking bars and hinges on the doors.
        for s in [1.0f32, -1.0] {
            side_quad(m, s, hw + 0.006, (x0, x0 + 0.08), (y0, y1), shade(body, 0.8));
            side_quad(m, s, hw + 0.006, (x1 - 0.08, x1), (y0, y1), shade(body, 0.8));
        }
        for z in [-0.45f32, -0.2, 0.2, 0.45] {
            end_quad(
                m,
                x0 - 0.016,
                -1.0,
                (z - 0.02, z + 0.02),
                (y0 + 0.2, y1 - 0.2),
                palette::GUARDRAIL,
            );
        }
    });
}

/// A curtain-side body from `x0` to `x1`, `y0` to `y1`: curtains in
/// `curtain` between a floor rail and the roof, straps, the band low on the
/// curtain, the firm's name near.
#[allow(clippy::too_many_arguments)]
fn curtain_body(
    m: &mut MeshBuilder,
    (x0, x1): (f32, f32),
    (y0, y1): (f32, f32),
    hw: f32,
    curtain: Color,
    band: Color,
    name: &str,
) {
    let frame = shade(palette::GUARDRAIL, 0.95);
    m.cuboid2(
        Vec3::new(x0, y0, -hw + 0.03),
        Vec3::new(x1, y1, hw - 0.03),
        curtain,
        frame,
    );
    for s in [1.0f32, -1.0] {
        side_quad(m, s, hw - 0.02, (x0, x1), (y0 + 0.15, y0 + 0.35), band);
    }
    let ink = if is_light(curtain) { band } else { palette::PLATE };
    side_name(
        m,
        name,
        (x0 + x1) * 0.5,
        (y0 + y1) * 0.5 + 0.2,
        hw - 0.018,
        0.5,
        x1 - x0 - 0.7,
        ink,
    );
    m.detail_only(|m| {
        // Floor rail and roof rail.
        m.cuboid(Vec3::new(x0, y0 - 0.06, -hw), Vec3::new(x1, y0 + 0.06, hw), frame);
        m.cuboid(Vec3::new(x0, y1 - 0.12, -hw), Vec3::new(x1, y1, hw), frame);
    });
    // Straps down the curtain: a few in the middle model, all near.
    let strap = |m: &mut MeshBuilder, n: usize| {
        for k in 1..n {
            let x = x0 + (x1 - x0) * k as f32 / n as f32;
            for s in [1.0f32, -1.0] {
                side_quad(
                    m,
                    s,
                    hw - 0.016,
                    (x - 0.025, x + 0.025),
                    (y0 + 0.06, y1 - 0.12),
                    shade(curtain, 0.78),
                );
            }
        }
    };
    m.detail_only(|m| {
        let mark = m.mark();
        strap(m, 3);
        if m.fine {
            m.rollback(mark);
            strap(m, ((x1 - x0) / 0.45) as usize);
        }
    });
}

/// A rigid lorry (`VehicleClass::Lorry`) in its local frame: a cab-over
/// cab in `cab`, a body of `kind` (0 a box, a tail lift on some; 1
/// curtain-side; 2 dropside with pallets) in `body`, a band in `band`.
pub fn truck_model(cab: Color, body: Color, band: Color, kind: u32, lod: Lod) -> MeshBuilder {
    let kind = kind % TRUCK_KINDS;
    let seed = seed_of([cab, body, band], kind);
    let mut m = lod.builder(0.0);
    let (hl, hw) = (TRUCK_LEN * 0.5, TRUCK_WIDTH * 0.5);
    // Chassis rails.
    m.detail_only(|m| {
        m.cuboid(
            Vec3::new(-hl + 0.15, 0.55, -0.48),
            Vec3::new(hl - 0.3, 0.92, 0.48),
            TRIM,
        )
    });
    let xb = cab_over(&mut m, hl, hw, 1.75, 2.75, cab, band, seed, lod);
    let (bx0, bx1) = (-hl, xb - 0.12);
    let floor = 1.06;
    let name = match seed % 3 {
        0 => names::haulier_name(seed),
        1 => names::works_name(seed),
        _ => names::shop_name(seed >> 4, seed),
    };
    match kind {
        1 => curtain_body(&mut m, (bx0, bx1), (floor, 3.3), hw, body, band, &name),
        2 => {
            // Dropside: a platform, low sides in the body colour, a headboard
            // behind the cab, pallets of wrapped goods.
            m.cuboid2(
                Vec3::new(bx0, floor, -hw),
                Vec3::new(bx1, floor + 0.12, hw),
                TRIM,
                shade(palette::EARTH, 0.7),
            );
            let sides = floor + 0.55;
            for s in [1.0f32, -1.0] {
                side_quad(&mut m, s, hw, (bx0, bx1), (floor, sides), body);
            }
            end_quad(&mut m, bx0, -1.0, (-hw, hw), (floor, sides), body);
            m.cuboid(
                Vec3::new(bx1 - 0.08, floor, -hw + 0.02),
                Vec3::new(bx1, 2.4, hw - 0.02),
                shade(body, 0.9),
            );
            let wrap = c(0xDCE3E6);
            let len = (bx1 - 0.15 - bx0 - 0.1) / 2.0;
            for k in 0..2 {
                let x0 = bx0 + 0.1 + k as f32 * len;
                m.cuboid2(
                    Vec3::new(x0 + 0.06, floor + 0.12, -hw + 0.15),
                    Vec3::new(x0 + len - 0.06, floor + 1.05, hw - 0.15),
                    wrap,
                    shade(wrap, 1.05),
                );
            }
            m.detail_only(|m| {
                for s in [1.0f32, -1.0] {
                    // The inner faces of the sides, the band on them.
                    side_quad(
                        m,
                        -s,
                        hw - 0.04,
                        (bx0, bx1 - 0.08),
                        (floor + 0.12, sides),
                        shade(body, 0.7),
                    );
                    side_quad(m, s, hw + 0.006, (bx0, bx1), (floor + 0.3, floor + 0.42), band);
                }
            });
            m.fine_only(|m| {
                // Hinges along the sides, straps over the load.
                for k in 0..2 {
                    let x = bx0 + 0.1 + (k as f32 + 0.5) * len;
                    m.cuboid(
                        Vec3::new(x - 0.04, floor + 0.12, -hw + 0.13),
                        Vec3::new(x + 0.04, floor + 1.07, hw - 0.13),
                        band,
                    );
                }
                for x in [bx0 + 1.2, bx0 + 2.4, bx0 + 3.6] {
                    for s in [1.0f32, -1.0] {
                        side_quad(
                            m,
                            s,
                            hw + 0.008,
                            (x - 0.03, x + 0.03),
                            (floor + 0.05, sides),
                            shade(body, 0.7),
                        );
                    }
                }
            });
        }
        _ => {
            // A box; every other one has a tail lift folded up against the
            // lower half of its doors.
            let lift = seed & 8 != 0;
            let x0 = if lift { bx0 + 0.1 } else { bx0 };
            box_body(&mut m, (x0, bx1), (floor, 3.3), hw, body, band, &name);
            if lift {
                m.cuboid(
                    Vec3::new(bx0, floor - 0.1, -hw + 0.1),
                    Vec3::new(bx0 + 0.08, 2.1, hw - 0.1),
                    palette::GUARDRAIL,
                );
                m.fine_only(|m| {
                    for z in [-hw + 0.25, hw - 0.25] {
                        m.cuboid(
                            Vec3::new(bx0 + 0.02, 0.5, z - 0.05),
                            Vec3::new(bx0 + 0.1, floor, z + 0.05),
                            TRIM,
                        );
                    }
                });
            }
        }
    }
    rear_lamps(&mut m, -hl + 0.004, hw, seed);
    markers(&mut m, bx0 + 0.3, bx1 - 0.2, floor + 0.02, hw);
    if lod == Lod::Far {
        return m;
    }
    let rear = -hl + 1.45;
    axle(&mut m, hl - 0.85, hw, false, lod);
    axle(&mut m, rear, hw, true, lod);
    side_guards(&mut m, hl - 1.38, rear + 0.55, hw);
    contact_shadow(&mut m, hl, hw);
    m
}

/// An articulated lorry (`VehicleClass::LongLorry`) in its local frame:
/// a tractor unit with a sleeper cab in `cab` and a semi-trailer of `kind`
/// (0 curtain-side, 1 box, 2 tanker, 3 flatbed with a load, 4 container)
/// in `body`, a band in `band`.
pub fn lorry_model(cab: Color, body: Color, band: Color, kind: u32, lod: Lod) -> MeshBuilder {
    articulated(LORRY_LEN, LORRY_WIDTH, cab, body, band, kind, lod)
}

/// An articulated lorry `len` x `width` (the long lorry's body, or the
/// bus's: the trailer takes the length).
#[allow(clippy::too_many_arguments)]
pub fn articulated(len: f32, width: f32, cab: Color, body: Color, band: Color, kind: u32, lod: Lod) -> MeshBuilder {
    let kind = kind % LORRY_KINDS;
    let seed = seed_of([cab, body, band], kind + 16);
    let mut m = lod.builder(0.0);
    let (hl, hw) = (len * 0.5, width * 0.5);
    let far = lod == Lod::Far;
    let cab_top = 3.1;
    // Tractor: the chassis behind the cab, the fifth wheel over the drive
    // axle.
    let drive = hl - 2.95;
    m.detail_only(|m| {
        m.cuboid(
            Vec3::new(drive - 0.75, 0.55, -0.48),
            Vec3::new(hl - 0.3, 0.92, 0.48),
            TRIM,
        )
    });
    let xb = cab_over(&mut m, hl, hw, 2.05, cab_top, cab, band, seed, lod);
    // The semi-trailer, its front a little behind the cab.
    let (tx0, tx1) = (-hl, xb - 0.32);
    let floor = 1.22;
    let top = 3.7;
    let name = names::haulier_name(seed);
    m.fine_only(|m| {
        // The fifth wheel, mudguards over the drive axle.
        m.cuboid(
            Vec3::new(drive - 0.45, 0.92, -0.62),
            Vec3::new(drive + 0.4, 1.08, 0.62),
            shade(TRIM, 1.3),
        );
        for s in [1.0f32, -1.0] {
            m.cuboid(
                Vec3::new(drive - 0.6, 1.0, s * (hw - 0.3) - 0.27),
                Vec3::new(drive + 0.6, 1.05, s * (hw - 0.3) + 0.27),
                TRIM,
            );
        }
    });
    let tall = matches!(kind, 0 | 1 | 4);
    let defl_to = if tall { top - 0.05 } else { cab_top + 0.2 };
    deflector(&mut m, hl, hw, xb, cab_top, defl_to, cab);
    match kind {
        0 => curtain_body(&mut m, (tx0, tx1), (floor, top), hw, body, band, &name),
        1 => box_body(&mut m, (tx0, tx1), (floor, top), hw, body, band, &name),
        2 => {
            // Tanker: a polished barrel on the trailer chassis, bands in the
            // livery, a walkway and ladder.
            m.detail_only(|m| m.cuboid(Vec3::new(tx0 + 0.2, 0.95, -0.5), Vec3::new(tx1, floor, 0.5), TRIM));
            let r = hw - 0.12;
            let cy = floor + r - 0.05;
            let sides = if far {
                6
            } else if lod == Lod::Near {
                12
            } else {
                8
            };
            let tank = mix(palette::GUARDRAIL, Color::WHITE, 0.25);
            prism_x(&mut m, cy, 0.0, r, tx0 + 0.1, tx1 - 0.05, sides, tank, true);
            m.detail_only(|m| {
                for x in [tx0 + 0.5, (tx0 + tx1) * 0.5, tx1 - 0.5] {
                    prism_x(m, cy, 0.0, r + 0.02, x - 0.06, x + 0.06, sides, shade(tank, 0.8), false);
                }
                // The band in the livery along the barrel's sides.
                for s in [1.0f32, -1.0] {
                    side_quad(m, s, r + 0.025, (tx0 + 0.7, tx1 - 0.7), (cy - 0.2, cy + 0.2), band);
                }
            });
            let ink = band;
            side_name(
                &mut m,
                &name,
                (tx0 + tx1) * 0.5,
                cy + 0.32,
                r - 0.02,
                0.28,
                tx1 - tx0 - 2.0,
                ink,
            );
            m.fine_only(|m| {
                m.cuboid(
                    Vec3::new(tx0 + 0.4, cy + r - 0.02, -0.25),
                    Vec3::new(tx1 - 0.4, cy + r + 0.04, 0.25),
                    palette::METAL_DARK,
                );
                m.cuboid(
                    Vec3::new(tx0 + 0.02, floor, -0.2),
                    Vec3::new(tx0 + 0.08, cy + r, 0.2),
                    palette::METAL_DARK,
                );
                for x in [tx0 + 1.2, tx1 - 1.2] {
                    m.cylinder(
                        Vec3::new(x, cy + r - 0.02, 0.0),
                        0.22,
                        0.08,
                        8,
                        palette::METAL_DARK,
                        shade(tank, 0.9),
                    );
                }
            });
        }
        3 => {
            // Flatbed: a deck with a load of steel coils, sawn timber or
            // wrapped pallets.
            m.cuboid2(
                Vec3::new(tx0, floor - 0.12, -hw),
                Vec3::new(tx1, floor + 0.06, hw),
                TRIM,
                c(0x8C7458),
            );
            let y = floor + 0.06;
            let span = tx1 - tx0 - 0.4;
            // The load's top and half width (straps go over it).
            let load = match (seed >> 5) % 3 {
                0 => {
                    let steel = c(0x7E858C);
                    // Two heavy coils (three on the long trailer), eyes
                    // fore and aft; the distant ones are square and open.
                    let n = if span > 6.0 { 3 } else { 2 };
                    let sides = if far {
                        4
                    } else if lod == Lod::Near {
                        10
                    } else {
                        6
                    };
                    for k in 0..n {
                        let x = tx0 + 0.2 + span * (k as f32 + 0.5) / n as f32;
                        prism_x(&mut m, y + 0.68, 0.0, 0.66, x - 0.6, x + 0.6, sides, steel, !far);
                        m.fine_only(|m| {
                            prism_x(
                                m,
                                y + 0.68,
                                0.0,
                                0.26,
                                x - 0.61,
                                x + 0.61,
                                sides,
                                shade(steel, 0.5),
                                true,
                            );
                        });
                    }
                    // Coils are chained down: no straps.
                    None
                }
                1 => {
                    let wood = c(0xC9A774);
                    m.cuboid2(
                        Vec3::new(tx0 + 0.2, y, -hw + 0.12),
                        Vec3::new(tx1 - 0.25, y + 1.2, hw - 0.12),
                        wood,
                        shade(wood, 1.08),
                    );
                    m.fine_only(|m| {
                        // Bearers between the packs, the plank ends.
                        for k in 1..4 {
                            let yy = y + k as f32 * 0.3;
                            for s in [1.0f32, -1.0] {
                                side_quad(
                                    m,
                                    s,
                                    hw - 0.115,
                                    (tx0 + 0.2, tx1 - 0.25),
                                    (yy - 0.02, yy),
                                    shade(wood, 0.6),
                                );
                            }
                            end_quad(
                                m,
                                tx0 + 0.195,
                                -1.0,
                                (-hw + 0.12, hw - 0.12),
                                (yy - 0.02, yy),
                                shade(wood, 0.6),
                            );
                        }
                    });
                    Some((y + 1.2, hw - 0.12))
                }
                _ => {
                    let wrap = c(0xDCE3E6);
                    let n = (span / 1.25).floor().max(1.0) as usize;
                    let w = span / n as f32;
                    for k in 0..n {
                        let x0 = tx0 + 0.2 + k as f32 * w;
                        m.cuboid2(
                            Vec3::new(x0 + 0.06, y, -hw + 0.15),
                            Vec3::new(x0 + w - 0.06, y + 1.15, hw - 0.15),
                            wrap,
                            shade(wrap, 1.05),
                        );
                    }
                    Some((y + 1.15, hw - 0.15))
                }
            };
            m.fine_only(|m| {
                // Straps over the load: down its sides and across its top.
                let Some((top, half)) = load else { return };
                let strap = c(0xD9A23A);
                let n = (span / 1.3).ceil() as usize;
                for k in 0..n {
                    let x = tx0 + 0.2 + span * (k as f32 + 0.5) / n as f32;
                    for s in [1.0f32, -1.0] {
                        side_quad(m, s, half + 0.006, (x - 0.025, x + 0.025), (y, top), strap);
                    }
                    m.quad_up(
                        [
                            Vec3::new(x - 0.025, top + 0.006, -half),
                            Vec3::new(x + 0.025, top + 0.006, -half),
                            Vec3::new(x + 0.025, top + 0.006, half),
                            Vec3::new(x - 0.025, top + 0.006, half),
                        ],
                        palette::lin(strap),
                    );
                }
            });
        }
        _ => {
            // Container on a skeletal chassis: ribbed sides, doors at the
            // back with locking bars, its owner's code.
            let col = CONTAINERS[(seed >> 3) as usize % CONTAINERS.len()];
            m.detail_only(|m| {
                m.cuboid(
                    Vec3::new(tx0 + 0.1, 0.95, -0.55),
                    Vec3::new(tx1, floor - 0.06, 0.55),
                    TRIM,
                )
            });
            let (cx0, cx1, cy0) = (tx0 + 0.05, tx1 - 0.05, floor - 0.06);
            m.cuboid2(
                Vec3::new(cx0, cy0, -hw + 0.02),
                Vec3::new(cx1, top, hw - 0.02),
                col,
                shade(col, 1.08),
            );
            let ribs = |m: &mut MeshBuilder, n: usize| {
                for k in 1..n {
                    let x = cx0 + (cx1 - cx0) * k as f32 / n as f32;
                    for s in [1.0f32, -1.0] {
                        side_quad(
                            m,
                            s,
                            hw - 0.012,
                            (x - 0.06, x + 0.06),
                            (cy0 + 0.1, top - 0.1),
                            shade(col, 0.82),
                        );
                    }
                }
            };
            m.detail_only(|m| {
                let mark = m.mark();
                ribs(m, 4);
                if m.fine {
                    m.rollback(mark);
                    ribs(m, ((cx1 - cx0) / 0.3) as usize);
                }
                end_quad(
                    m,
                    cx0 - 0.012,
                    -1.0,
                    (-0.02, 0.02),
                    (cy0 + 0.05, top - 0.05),
                    shade(col, 0.6),
                );
            });
            m.fine_only(|m| {
                for z in [-0.75f32, -0.35, 0.35, 0.75] {
                    end_quad(
                        m,
                        cx0 - 0.016,
                        -1.0,
                        (z - 0.02, z + 0.02),
                        (cy0 + 0.1, top - 0.1),
                        palette::GUARDRAIL,
                    );
                }
                let h = hash(seed);
                let code = format!(
                    "{}{}{}U {:06}",
                    (b'A' + (h % 26) as u8) as char,
                    (b'A' + (h / 26 % 26) as u8) as char,
                    (b'A' + (h / 676 % 26) as u8) as char,
                    (h >> 10) % 1_000_000
                );
                let ink = if is_light(col) { TRIM } else { palette::PLATE };
                for s in [1.0f32, -1.0] {
                    let n = Vec3::Z * s;
                    let at = Vec3::new(cx0 + 1.0, top - 0.3, s * (hw - 0.008));
                    glyphs::draw_centred(m, at, Vec3::Y.cross(n), Vec3::Y, 0.14, 1.6, &code, ink, None);
                }
            });
        }
    }
    rear_lamps(&mut m, -hl + 0.004, hw, seed);
    markers(&mut m, tx0 + 0.3, tx1 - 0.3, floor + 0.02, hw);
    m.fine_only(|m| {
        // Landing legs under the trailer's front.
        for z in [-hw + 0.4, hw - 0.4] {
            m.cuboid(
                Vec3::new(tx1 - 1.5, 0.12, z - 0.06),
                Vec3::new(tx1 - 1.38, floor - 0.1, z + 0.06),
                TRIM,
            );
            m.cuboid(
                Vec3::new(tx1 - 1.56, 0.06, z - 0.1),
                Vec3::new(tx1 - 1.32, 0.12, z + 0.1),
                TRIM,
            );
        }
    });
    if far {
        return m;
    }
    let axles: Vec<f32> = if len > 10.0 {
        vec![tx0 + 0.95, tx0 + 1.95, tx0 + 2.95]
    } else {
        vec![tx0 + 0.85, tx0 + 1.8]
    };
    axle(&mut m, hl - 0.85, hw, false, lod);
    axle(&mut m, drive, hw, true, lod);
    for &x in &axles {
        axle(&mut m, x, hw, true, lod);
    }
    side_guards(&mut m, axles[axles.len() - 1] + 0.55, drive - 0.6, hw);
    contact_shadow(&mut m, hl, hw);
    m
}

/// A removal van (a household moving in or out): a van's cab with a box
/// body reaching over its roof ("Luton"), a band and the removal firm's
/// name, a roller shutter at the back. At the van's body size.
pub fn moving_van(livery: usize, lod: Lod) -> MeshBuilder {
    let (cab, boxc, band) = MOVING_LIVERIES[livery % MOVING_LIVERIES.len()];
    let seed = seed_of([cab, boxc, band], livery as u32 + 40);
    let mut m = lod.builder(0.0);
    let (len, wid) = MOVING_VAN_SIZE;
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let far = lod == Lod::Far;
    let near = lod == Lod::Near;
    let wr = 0.35;
    m.cuboid(
        Vec3::new(-hl + 0.05, 0.3, -hw + 0.1),
        Vec3::new(hl - 0.1, 0.55, hw - 0.1),
        TRIM,
    );
    // Cab: a van's short sloping bonnet and raked windscreen.
    let cab_back = hl - 1.3;
    let prof = [
        Vec2::new(cab_back, 0.4),
        Vec2::new(hl, 0.4),
        Vec2::new(hl, 0.82),
        Vec2::new(hl - 0.62, 1.1),
        Vec2::new(hl - 1.05, 1.74),
        Vec2::new(cab_back, 1.76),
    ];
    let cw = hw - 0.05;
    extrude(&mut m, &prof, -cw, cw, cab, &|i| match i {
        0 => shade(cab, 0.4),
        1 => shade(cab, 0.85),
        2 => shade(cab, 1.05),
        3 => palette::CAR_GLASS,
        _ => shade(cab, 0.9),
    });
    if !far {
        for s in [1.0f32, -1.0] {
            m.quad_facing(
                [
                    Vec3::new(cab_back + 0.08, 1.12, s * (cw + 0.01)),
                    Vec3::new(hl - 0.7, 1.12, s * (cw + 0.01)),
                    Vec3::new(hl - 1.0, 1.66, s * (cw + 0.01)),
                    Vec3::new(cab_back + 0.08, 1.66, s * (cw + 0.01)),
                ],
                Vec3::Z * s,
                palette::CAR_GLASS,
            );
        }
        end_quad(&mut m, hl + 0.005, 1.0, (-0.55, 0.55), (0.56, 0.78), TRIM);
        m.cuboid2(
            Vec3::new(hl - 0.08, 0.3, -hw),
            Vec3::new(hl + 0.02, 0.52, hw),
            TRIM,
            shade(TRIM, 1.2),
        );
    }
    // The box, reaching over the cab roof.
    let (bx0, bx1, by0, by1) = (-hl, hl - 0.78, 0.6, 2.6);
    m.cuboid2(
        Vec3::new(bx0, by0, -hw),
        Vec3::new(cab_back, by1, hw),
        boxc,
        shade(boxc, 1.04),
    );
    m.cuboid2(
        Vec3::new(cab_back, 1.8, -hw),
        Vec3::new(bx1, by1, hw),
        boxc,
        shade(boxc, 1.04),
    );
    if !far {
        // Rounded nose of the overhang.
        m.quad_facing(
            [
                Vec3::new(bx1, 1.8, -hw),
                Vec3::new(bx1, 1.8, hw),
                Vec3::new(bx1 + 0.12, 2.02, hw - 0.02),
                Vec3::new(bx1 + 0.12, 2.02, -hw + 0.02),
            ],
            Vec3::new(1.0, -0.5, 0.0).normalize(),
            shade(boxc, 0.92),
        );
        m.quad_facing(
            [
                Vec3::new(bx1 + 0.12, 2.02, -hw + 0.02),
                Vec3::new(bx1 + 0.12, 2.02, hw - 0.02),
                Vec3::new(bx1, by1, hw),
                Vec3::new(bx1, by1, -hw),
            ],
            Vec3::new(1.0, 0.3, 0.0).normalize(),
            shade(boxc, 0.98),
        );
    }
    // The band on both sides and the back; near the camera the firm's name
    // above it and a round emblem.
    for s in [1.0f32, -1.0] {
        side_quad(&mut m, s, hw + 0.01, (bx0, bx1), (1.2, 1.5), band);
    }
    let xb = bx0 - 0.01;
    end_quad(&mut m, xb, -1.0, (-hw, hw), (1.2, 1.5), band);
    let ink = if is_light(boxc) { band } else { palette::PLATE };
    let name = names::removal_name(seed);
    side_name(
        &mut m,
        &name,
        (bx0 + 0.9 + bx1) * 0.5,
        2.0,
        hw + 0.012,
        0.34,
        bx1 - bx0 - 1.3,
        ink,
    );
    m.detail_only(|m| {
        for s in [1.0f32, -1.0] {
            let lc = Vec3::new(bx0 + 0.5, 2.0, s * (hw + 0.012));
            let ring: Vec<Vec3> = (0..8)
                .map(|i| {
                    let t = i as f32 / 8.0 * std::f32::consts::TAU;
                    lc + Vec3::new(t.cos() * 0.26, t.sin() * 0.26, 0.0)
                })
                .collect();
            for i in 0..8 {
                m.tri_facing(lc, ring[i], ring[(i + 1) % 8], Vec3::Z * s, band);
            }
        }
        // Roller shutter at the back (a few slats in the middle model, all
        // near), a loading step under it.
        let step = if m.fine { 0.18 } else { 0.36 };
        let mut y = by0 + 0.15;
        while y < by1 - 0.1 {
            if !(1.15..1.55).contains(&y) {
                end_quad(
                    m,
                    xb - 0.004,
                    -1.0,
                    (-hw + 0.08, hw - 0.08),
                    (y, y + 0.03),
                    shade(boxc, 0.75),
                );
            }
            y += step;
        }
        m.cuboid(
            Vec3::new(bx0, 0.36, -0.5),
            Vec3::new(bx0 + 0.22, 0.43, 0.5),
            palette::METAL_DARK,
        );
    });
    if near {
        for s in [1.0f32, -1.0] {
            let c = Vec3::new(hl - 1.0, 1.38, s * (hw + 0.1));
            m.cuboid(c - Vec3::new(0.04, 0.13, 0.05), c + Vec3::new(0.04, 0.13, 0.05), TRIM);
        }
    }
    plate(&mut m, Vec3::new(hl + 0.026, 0.41, 0.0), Vec3::X, seed);
    plate(&mut m, Vec3::new(xb - 0.006, 0.72, 0.0), -Vec3::X, seed);
    for s in [-1.0f32, 1.0] {
        let z = s * (hw - 0.25);
        m.glow(Glow::Headlight, 0.0, |m| {
            m.quad_facing(
                [
                    Vec3::new(hl + 0.006, 0.6, z - 0.16),
                    Vec3::new(hl + 0.006, 0.6, z + 0.16),
                    Vec3::new(hl - 0.02, 0.76, z + 0.16),
                    Vec3::new(hl - 0.02, 0.76, z - 0.16),
                ],
                Vec3::X,
                HEAD,
            )
        });
        m.glow(Glow::TailLight, 0.0, |m| {
            end_quad(m, xb - 0.006, -1.0, (z - 0.12, z + 0.12), (0.66, 1.0), TAIL)
        });
    }
    if far {
        return m;
    }
    for x in [hl - 0.72, -hl + 0.85] {
        for s in [-1.0f32, 1.0] {
            wheel(&mut m, Vec3::new(x, wr, s * (hw - 0.15)), wr, 0.24, s, lod);
        }
    }
    contact_shadow(&mut m, hl, hw);
    m
}

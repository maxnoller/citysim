//! Small things that make a lot look lived in: driveways with a parked car,
//! garden sheds, patios with a table and parasol, washing lines, vegetable
//! and flower beds, picnic benches, pallets, bins. All write into a
//! [`MeshBuilder`] in a building model's local frame (front towards +z) and
//! are dropped from the distant level of detail where they are small.

use bevy::prelude::*;

use super::mesh_util::MeshBuilder;
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};
use super::vehicle_gen;

/// Flat paving / earth patch from `(x0, z0)` to `(x1, z1)` at height `y`.
pub fn patch(m: &mut MeshBuilder, x0: f32, z0: f32, x1: f32, z1: f32, y: f32, color: Color) {
    m.quad_up(
        [
            Vec3::new(x0, y, z0),
            Vec3::new(x1, y, z0),
            Vec3::new(x1, y, z1),
            Vec3::new(x0, y, z1),
        ],
        lin(color),
    );
}

/// A parked car (no lights lit) centred at `c` heading along `yaw`.
pub fn parked_car(m: &mut MeshBuilder, rng: &mut Stream, c: Vec3, yaw: f32) {
    // The plates take their characters from the paint's draw (no draw of
    // their own: the lot's later draws stay as they were).
    let draw = rng.next_u32();
    let body = palette::CAR_BODIES[vehicle_gen::paint(draw)];
    let shape = [1, 1, 4, 0, 1, 4, 2, 5][rng.below(8) as usize];
    // The middle building model takes the simple car (it is a few pixels
    // there); up close the detailed one.
    let lod = if m.fine {
        super::building_gen::Lod::Near
    } else {
        super::building_gen::Lod::Far
    };
    let car = vehicle_gen::car_model(body, shape, draw, lod);
    let start = m.pos.len();
    m.append(&car, c, yaw, Vec3::ONE, [1.0; 4]);
    // Parked: its lights stay dark at night.
    for uv in &mut m.uv[start..] {
        *uv = [0.0, 0.0];
    }
}

/// Garden shed with a lean-to roof, its door facing `face` (+1: +z).
pub fn shed(m: &mut MeshBuilder, rng: &mut Stream, c: Vec2, face: f32) {
    let wood = rng.pick(&[
        Color::srgb_u32(0x8A6A4A),
        Color::srgb_u32(0x6F7F5E),
        Color::srgb_u32(0xA6865E),
        Color::srgb_u32(0x7A8A99),
    ]);
    let (w, d) = (rng.range(1.8, 2.4), rng.range(1.5, 1.9));
    let (x0, x1, z0, z1) = (c.x - w * 0.5, c.x + w * 0.5, c.y - d * 0.5, c.y + d * 0.5);
    m.cuboid2(Vec3::new(x0, 0.0, z0), Vec3::new(x1, 1.9, z1), wood, wood);
    // Lean-to roof: higher at the door side.
    let roof = shade(wood, 0.55);
    let (hf, hb) = (2.25, 1.95);
    let (zf, zb) = if face > 0.0 {
        (z1 + 0.15, z0 - 0.15)
    } else {
        (z0 - 0.15, z1 + 0.15)
    };
    let q = [
        Vec3::new(x0 - 0.15, hb, zb),
        Vec3::new(x1 + 0.15, hb, zb),
        Vec3::new(x1 + 0.15, hf, zf),
        Vec3::new(x0 - 0.15, hf, zf),
    ];
    m.quad_facing(q, Vec3::Y, roof);
    m.quad_facing(q, -Vec3::Y, shade(roof, 0.7));
    // Gable triangles closing the gap under the roof.
    for x in [x0, x1] {
        let n = if x == x0 { -Vec3::X } else { Vec3::X };
        m.tri_facing(
            Vec3::new(x, 1.9, zf.clamp(z0, z1)),
            Vec3::new(x, 1.9, zb.clamp(z0, z1)),
            Vec3::new(x, hf - 0.05, zf.clamp(z0, z1)),
            n,
            wood,
        );
    }
    // Door.
    let zd = if face > 0.0 { z1 + 0.02 } else { z0 - 0.02 };
    let n = Vec3::Z * face;
    m.quad_facing(
        [
            Vec3::new(c.x - 0.4, 0.05, zd),
            Vec3::new(c.x + 0.4, 0.05, zd),
            Vec3::new(c.x + 0.4, 1.7, zd),
            Vec3::new(c.x - 0.4, 1.7, zd),
        ],
        n,
        shade(wood, 0.7),
    );
}

/// Paved patio with a table, two chairs and sometimes a parasol.
pub fn patio(m: &mut MeshBuilder, rng: &mut Stream, x0: f32, z0: f32, x1: f32, z1: f32) {
    let stone = mix(palette::PAVING, palette::PATH, rng.f());
    patch(m, x0, z0, x1, z1, 0.06, stone);
    let c = Vec2::new((x0 + x1) * 0.5, (z0 + z1) * 0.5);
    m.detail_only(|m| {
        let wood = Color::srgb_u32(0x9C7650);
        m.cylinder(Vec3::new(c.x, 0.06, c.y), 0.06, 0.7, 5, wood, wood);
        m.cylinder(Vec3::new(c.x, 0.72, c.y), 0.55, 0.06, 8, wood, shade(wood, 1.1));
        for s in [-1.0f32, 1.0] {
            let p = Vec3::new(c.x + s * 0.85, 0.06, c.y);
            m.cuboid(
                p - Vec3::new(0.22, 0.0, 0.22),
                p + Vec3::new(0.22, 0.45, 0.22),
                palette::FENCE,
            );
            m.cuboid(
                p + Vec3::new(s * 0.18, 0.45, -0.22),
                p + Vec3::new(s * 0.24, 0.9, 0.22),
                palette::FENCE,
            );
        }
        if rng.chance(0.55) {
            let cloth = rng.pick(&[
                Color::srgb_u32(0xE0564A),
                Color::srgb_u32(0xF2E6CF),
                Color::srgb_u32(0x2F8FCB),
                Color::srgb_u32(0x3FA66B),
            ]);
            m.cylinder(Vec3::new(c.x, 0.78, c.y), 0.03, 1.5, 4, palette::FENCE, palette::FENCE);
            m.cone(Vec3::new(c.x, 2.05, c.y), 1.25, 0.45, 8, cloth, 0.0);
        }
    });
}

/// Washing line between two posts with a few clothes on it.
pub fn washing_line(m: &mut MeshBuilder, rng: &mut Stream, a: Vec2, b: Vec2) {
    m.detail_only(|m| {
        let post = Color::srgb_u32(0xC9CCCF);
        for p in [a, b] {
            m.cylinder(Vec3::new(p.x, 0.0, p.y), 0.04, 1.9, 4, post, post);
        }
        let d = b - a;
        let len = d.length();
        let yaw = -d.y.atan2(d.x);
        let mid = (a + b) * 0.5;
        m.box_yaw(
            Vec3::new(mid.x, 1.82, mid.y),
            Vec3::new(len, 0.02, 0.02),
            yaw,
            post,
            post,
        );
        let n = 3 + rng.below(3);
        let colors = [
            Color::srgb_u32(0xF7F1E5),
            Color::srgb_u32(0x2F8FCB),
            Color::srgb_u32(0xE0564A),
            Color::srgb_u32(0xF2B33D),
            Color::srgb_u32(0xB8CAD6),
            Color::srgb_u32(0xE7C4B5),
        ];
        for k in 0..n {
            let t = (k as f32 + 0.7) / (n as f32 + 0.4);
            let p = a + d * t;
            let w = rng.range(0.35, 0.6);
            let h = rng.range(0.4, 0.7);
            let col = rng.pick(&colors);
            m.box_yaw(Vec3::new(p.x, 1.8 - h, p.y), Vec3::new(w, h, 0.03), yaw, col, col);
        }
    });
}

/// Raised vegetable beds: earth with rows of green.
pub fn veg_beds(m: &mut MeshBuilder, rng: &mut Stream, x0: f32, z0: f32, x1: f32, z1: f32) {
    let earth = shade(palette::EARTH, 0.62);
    let rows = ((x1 - x0) / 1.1).floor().max(1.0) as usize;
    let w = (x1 - x0) / rows as f32;
    for r in 0..rows {
        let (a, b) = (x0 + w * r as f32 + 0.1, x0 + w * (r + 1) as f32 - 0.1);
        m.cuboid2(
            Vec3::new(a, 0.0, z0),
            Vec3::new(b, 0.22, z1),
            Color::srgb_u32(0x8C6A48),
            earth,
        );
        m.detail_only(|m| {
            let green = mix(palette::HEDGE, palette::GRASS_LIGHT, rng.f());
            let mut z = z0 + 0.35;
            while z < z1 - 0.25 {
                m.cuboid(
                    Vec3::new((a + b) * 0.5 - 0.18, 0.22, z - 0.12),
                    Vec3::new((a + b) * 0.5 + 0.18, 0.42, z + 0.12),
                    green,
                );
                z += 0.5;
            }
        });
    }
}

/// Flower bed strip along x with coloured blooms.
pub fn flower_bed(m: &mut MeshBuilder, rng: &mut Stream, x0: f32, x1: f32, z0: f32, z1: f32) {
    patch(m, x0, z0, x1, z1, 0.05, shade(palette::EARTH, 0.7));
    m.detail_only(|m| {
        let blooms = [
            Color::srgb_u32(0xE86A8A),
            Color::srgb_u32(0xF2C94C),
            Color::srgb_u32(0xB07CD8),
            Color::srgb_u32(0xF7F1E5),
            Color::srgb_u32(0xE0564A),
        ];
        let mut x = x0 + 0.25;
        while x < x1 - 0.2 {
            let z = rng.range(z0 + 0.15, z1 - 0.15);
            let col = rng.pick(&blooms);
            let h = rng.range(0.2, 0.4);
            m.cuboid2(
                Vec3::new(x - 0.12, 0.05, z - 0.12),
                Vec3::new(x + 0.12, h, z + 0.12),
                shade(palette::HEDGE, 0.9),
                col,
            );
            x += rng.range(0.3, 0.5);
        }
    });
}

/// Wheelie bins by the front of a lot.
pub fn bins(m: &mut MeshBuilder, rng: &mut Stream, p: Vec2) {
    m.detail_only(|m| {
        let n = 1 + rng.below(2);
        for k in 0..n {
            let col = [
                Color::srgb_u32(0x2F5D49),
                Color::srgb_u32(0x3F4A55),
                Color::srgb_u32(0x2F6FB5),
            ][k as usize];
            let c = Vec3::new(p.x + k as f32 * 0.65, 0.0, p.y);
            m.cuboid2(
                c - Vec3::new(0.28, 0.0, 0.3),
                c + Vec3::new(0.28, 1.0, 0.3),
                col,
                shade(col, 1.2),
            );
        }
    });
}

/// Stack of pallets (industrial yards).
pub fn pallets(m: &mut MeshBuilder, rng: &mut Stream, c: Vec2) {
    let wood = Color::srgb_u32(0xB89263);
    let n = 1 + rng.below(4);
    for k in 0..n {
        let y = k as f32 * 0.16;
        m.cuboid2(
            Vec3::new(c.x - 0.6, y, c.y - 0.5),
            Vec3::new(c.x + 0.6, y + 0.14, c.y + 0.5),
            shade(wood, 0.85),
            wood,
        );
    }
    if rng.chance(0.5) {
        let y = n as f32 * 0.16;
        let wrap = Color::srgb_u32(0xDCE3E6);
        m.cuboid(
            Vec3::new(c.x - 0.55, y, c.y - 0.45),
            Vec3::new(c.x + 0.55, y + 0.9, c.y + 0.45),
            wrap,
        );
    }
}

/// Café tables in front of a shop whose front runs from `x0` to `x1` at
/// `z` (the wall line; the tables stand towards +z): round tables with
/// chairs; where the café fronts a pedestrian street or a square (`open`)
/// two rows of them under square parasols in `color`, a low screen of
/// planters at the outer edge; elsewhere one row of bistro tables against
/// the wall. One draw from `rng` whichever.
pub fn cafe_seating(m: &mut MeshBuilder, rng: &mut Stream, x0: f32, x1: f32, z: f32, color: Color, open: bool) {
    let mut r = Stream::new(rng.next_u32());
    m.detail_only(|m| {
        let metal = Color::srgb_u32(0x3A3D40);
        let top = Color::srgb_u32(0xE9E4DA);
        let chair = r.pick(&[
            Color::srgb_u32(0x6B4A36),
            Color::srgb_u32(0x2F3A35),
            Color::srgb_u32(0x9C9A94),
        ]);
        let rows: &[f32] = if open { &[1.3, 3.1] } else { &[0.62] };
        let step = if open { 2.3 } else { 1.7 };
        let n = (((x1 - x0) - 0.6) / step).floor().max(1.0) as usize;
        let lead = (x1 - x0 - step * n as f32) * 0.5 + step * 0.5;
        for (ri, &dz) in rows.iter().enumerate() {
            for k in 0..n {
                let x = x0 + lead + step * k as f32 + if ri == 1 { step * 0.15 } else { 0.0 };
                let c = Vec3::new(x, 0.0, z + dz);
                let q = std::f32::consts::FRAC_PI_2;
                let seats: &[f32] = if open {
                    &[0.0, q, 2.0 * q, 3.0 * q]
                } else {
                    &[0.0, 2.0 * q]
                };
                let turns: Vec<f32> = seats.iter().map(|&a| a + r.range(-0.25, 0.25)).collect();
                // Table (a foot, a column, a round top) and chairs round it
                // (a seat, legs as a block, a backrest): near.
                m.fine_only(|m| {
                    m.cylinder(c, 0.22, 0.04, 6, metal, metal);
                    m.cylinder(c, 0.035, 0.72, 4, metal, metal);
                    m.cylinder(c + Vec3::Y * 0.72, 0.36, 0.04, 8, top, top);
                    for &a in &turns {
                        let d = Vec3::new(a.cos(), 0.0, a.sin());
                        let p = c + d * 0.62;
                        let yaw = -a;
                        // A seat on two leg frames and a backrest.
                        m.box_yaw(p + Vec3::Y * 0.42, Vec3::new(0.42, 0.05, 0.42), yaw, chair, chair);
                        let side = Vec3::new(-d.z, 0.0, d.x);
                        for s in [-0.18f32, 0.18] {
                            let leg = Vec3::new(0.38, 0.42, 0.03);
                            m.box_yaw(p + side * s, leg, yaw, metal, metal);
                        }
                        m.box_yaw(
                            p + d * 0.19 + Vec3::Y * 0.47,
                            Vec3::new(0.04, 0.4, 0.42),
                            yaw,
                            chair,
                            chair,
                        );
                    }
                });
                if !m.fine && !open {
                    // From the play height: a table's top.
                    m.cylinder(c + Vec3::Y * 0.7, 0.4, 0.06, 4, top, top);
                }
                if (open && ri == 0 && k % 2 == 0) || (open && ri == 1 && k % 2 == 1) {
                    // A square parasol over the table: pole, four panels and
                    // a valance.
                    let h = 2.35;
                    m.fine_only(|m| m.cylinder(c + Vec3::Y * 0.76, 0.03, h - 0.7, 4, palette::FENCE, palette::FENCE));
                    let s = 1.35;
                    let apex = c + Vec3::Y * (h + 0.45);
                    let corners = [
                        c + Vec3::new(-s, h, -s),
                        c + Vec3::new(s, h, -s),
                        c + Vec3::new(s, h, s),
                        c + Vec3::new(-s, h, s),
                    ];
                    for i in 0..4 {
                        let (p, q) = (corners[i], corners[(i + 1) % 4]);
                        let out = ((p + q) * 0.5 - c).with_y(0.0).normalize_or(Vec3::X);
                        let up = (out * 0.45 + Vec3::Y * s).normalize();
                        m.tri_facing(p, q, apex, up, color);
                        m.fine_only(|m| {
                            m.tri_facing(p, q, apex, -up, shade(color, 0.6));
                            m.quad_facing([p, q, q - Vec3::Y * 0.2, p - Vec3::Y * 0.2], out, shade(color, 0.92));
                        });
                    }
                }
            }
        }
        if open && m.fine {
            // Planters along the outer edge (near).
            let zp = z + rows[rows.len() - 1] + 1.3;
            let mut x = x0 + 0.6;
            while x < x1 - 0.6 {
                let c = Vec3::new(x, 0.0, zp);
                m.cuboid2(
                    c - Vec3::new(0.5, 0.0, 0.2),
                    c + Vec3::new(0.5, 0.45, 0.2),
                    Color::srgb_u32(0x8C8F8A),
                    shade(palette::EARTH, 0.6),
                );
                super::props::bush(m, c + Vec3::Y * 0.4, 0.5, palette::HEDGE, x);
                x += 2.4;
            }
        }
    });
}

/// A bicycle standing at `c`, along `yaw` (wheels, a frame, a saddle).
pub fn bike(m: &mut MeshBuilder, c: Vec3, yaw: f32, color: Color) {
    let dir = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let side = Vec3::new(dir.z, 0.0, -dir.x);
    let tyre = palette::TYRE;
    for s in [-0.52f32, 0.52] {
        let w = c + dir * s + Vec3::Y * 0.34;
        // A wheel: an octagon ring as two quads each way.
        let pts: Vec<Vec3> = (0..8)
            .map(|i| {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                w + dir * (a.cos() * 0.33) + Vec3::Y * (a.sin() * 0.33)
            })
            .collect();
        for i in 0..8 {
            let (p, q) = (pts[i], pts[(i + 1) % 8]);
            let k = (w - p) * 0.18;
            m.quad_facing([p, q, q + (w - q) * 0.18, p + k], side, tyre);
            m.quad_facing([p, q, q + (w - q) * 0.18, p + k], -side, tyre);
        }
    }
    // Frame: a triangle of bars, the bars, the saddle.
    let bar = |m: &mut MeshBuilder, a: Vec3, b: Vec3| {
        let up = Vec3::Y * 0.025;
        m.quad_facing([a - up, b - up, b + up, a + up], side, color);
        m.quad_facing([a - up, b - up, b + up, a + up], -side, color);
    };
    let (rear, front) = (c - dir * 0.52 + Vec3::Y * 0.34, c + dir * 0.52 + Vec3::Y * 0.34);
    let seat = c - dir * 0.12 + Vec3::Y * 0.85;
    let head = c + dir * 0.38 + Vec3::Y * 0.9;
    let crank = c + Vec3::Y * 0.3;
    bar(m, rear, seat);
    bar(m, rear, crank);
    bar(m, crank, seat);
    bar(m, seat, head);
    bar(m, crank, head);
    bar(m, head, front);
    m.box_yaw(
        seat + Vec3::Y * 0.02,
        Vec3::new(0.24, 0.05, 0.1),
        yaw,
        palette::METAL_DARK,
        palette::METAL_DARK,
    );
    m.box_yaw(
        head + Vec3::Y * 0.05,
        Vec3::new(0.05, 0.04, 0.5),
        yaw,
        palette::METAL_DARK,
        palette::METAL_DARK,
    );
}

/// Solar panels on a roof plane: `origin` at the lower-left corner, `u`
/// along the eave, `v` up the slope (both with length), normal `n`.
pub fn solar_panels(m: &mut MeshBuilder, origin: Vec3, u: Vec3, v: Vec3, n: Vec3) {
    let cols = ((u.length() / 1.05).floor() as usize).max(1);
    let rows = ((v.length() / 1.7).floor() as usize).clamp(1, 2);
    let (du, dv) = (u / cols as f32, v / rows as f32);
    let panel = Color::srgb_u32(0x23314A);
    let frame = Color::srgb_u32(0xA9B2BA);
    for i in 0..cols {
        for j in 0..rows {
            let o = origin + du * i as f32 + dv * j as f32 + n * 0.06;
            let (a, b) = (du * 0.06, dv * 0.06);
            m.quad_facing([o, o + du, o + du + dv, o + dv], n, frame);
            let o2 = o + a + b + n * 0.01;
            let (u2, v2) = (du - a * 2.0, dv - b * 2.0);
            m.quad_facing([o2, o2 + u2, o2 + u2 + v2, o2 + v2], n, panel);
        }
    }
}

/// A garden trampoline: a dark mat on a ring of legs, a safety net ring.
pub fn trampoline(m: &mut MeshBuilder, c: Vec3) {
    m.fine_only(|m| {
        let frame = Color::srgb_u32(0x3B6E9E);
        m.cylinder(c + Vec3::Y * 0.55, 1.2, 0.08, 12, frame, shade(palette::TYRE, 1.1));
        for i in 0..6 {
            let a = i as f32 / 6.0 * std::f32::consts::TAU;
            let p = c + Vec3::new(a.cos(), 0.0, a.sin()) * 1.15;
            m.cuboid(p - Vec3::new(0.03, 0.0, 0.03), p + Vec3::new(0.03, 1.7, 0.03), frame);
        }
    });
}

/// A shipping container (6 m) centred at `c`, along x, with door ribs.
pub fn container(m: &mut MeshBuilder, c: Vec3, color: Color, along_x: bool) {
    let (hx, hz) = if along_x { (3.0, 1.2) } else { (1.2, 3.0) };
    m.surface(super::mesh_util::Glow::Cladding, |m| {
        m.cuboid2(
            c - Vec3::new(hx, 0.0, hz),
            c + Vec3::new(hx, 2.55, hz),
            color,
            shade(color, 1.08),
        )
    });
    m.fine_only(|m| {
        let end = if along_x {
            Vec3::X * (hx + 0.01)
        } else {
            Vec3::Z * (hz + 0.01)
        };
        let side = if along_x { Vec3::Z } else { Vec3::X };
        for k in [-0.6f32, 0.0, 0.6] {
            let p = c + end + side * k;
            m.cuboid(
                p - Vec3::new(0.03, -0.1, 0.03),
                p + Vec3::new(0.03, 2.45, 0.03),
                shade(color, 0.7),
            );
        }
    });
}

/// An open skip (builder's waste container) at `c`.
pub fn skip(m: &mut MeshBuilder, c: Vec3, color: Color) {
    let q = [
        c + Vec3::new(-1.3, 1.0, -0.8),
        c + Vec3::new(1.3, 1.0, -0.8),
        c + Vec3::new(1.3, 1.0, 0.8),
        c + Vec3::new(-1.3, 1.0, 0.8),
    ];
    let b = [
        c + Vec3::new(-0.9, 0.0, -0.7),
        c + Vec3::new(0.9, 0.0, -0.7),
        c + Vec3::new(0.9, 0.0, 0.7),
        c + Vec3::new(-0.9, 0.0, 0.7),
    ];
    for i in 0..4 {
        let j = (i + 1) % 4;
        let mid = (q[i] + q[j] + b[i] + b[j]) * 0.25;
        let n = (mid - c).with_y(0.0).normalize_or(Vec3::X);
        m.quad_facing([b[i], b[j], q[j], q[i]], n, color);
    }
    // Rubble inside.
    m.quad_up(
        [
            q[0] + Vec3::new(0.2, -0.25, 0.15),
            q[1] + Vec3::new(-0.2, -0.25, 0.15),
            q[2] + Vec3::new(-0.2, -0.25, -0.15),
            q[3] + Vec3::new(0.2, -0.25, -0.15),
        ],
        lin(Color::srgb_u32(0x8C8577)),
    );
}

/// A forklift at `c`, turned `yaw`.
pub fn forklift(m: &mut MeshBuilder, c: Vec3, yaw: f32) {
    let mut f = MeshBuilder::new();
    let body = Color::srgb_u32(0xE8B83A);
    f.cuboid2(
        Vec3::new(-0.9, 0.2, -0.55),
        Vec3::new(0.5, 1.0, 0.55),
        body,
        shade(body, 1.1),
    );
    // Overhead guard.
    for (x, z) in [(-0.8, -0.5), (0.4, -0.5), (-0.8, 0.5), (0.4, 0.5)] {
        f.cuboid(
            Vec3::new(x - 0.03, 1.0, z - 0.03),
            Vec3::new(x + 0.03, 2.1, z + 0.03),
            palette::METAL_DARK,
        );
    }
    f.cuboid(
        Vec3::new(-0.85, 2.1, -0.55),
        Vec3::new(0.45, 2.16, 0.55),
        palette::METAL_DARK,
    );
    // Mast and forks.
    f.cuboid(
        Vec3::new(0.55, 0.1, -0.4),
        Vec3::new(0.65, 2.3, 0.4),
        palette::METAL_DARK,
    );
    for z in [-0.3, 0.3] {
        f.cuboid(
            Vec3::new(0.65, 0.1, z - 0.06),
            Vec3::new(1.6, 0.16, z + 0.06),
            palette::METAL_DARK,
        );
    }
    for (x, z) in [(-0.6, -0.56), (0.3, -0.56), (-0.6, 0.56), (0.3, 0.56)] {
        f.cylinder(Vec3::new(x, 0.0, z), 0.22, 0.04, 6, palette::TYRE, palette::TYRE);
        let _ = x;
    }
    m.append(&f, c, yaw, Vec3::ONE, [1.0; 4]);
}

/// Further props for the model sheet (each centred on the origin).
pub fn sheet_extras() -> Vec<MeshBuilder> {
    let mut out = Vec::new();
    let mut m = MeshBuilder::new();
    m.fine = true;
    trampoline(&mut m, Vec3::ZERO);
    out.push(m);
    for (i, &c) in palette::CONTAINERS.iter().take(2).enumerate() {
        let mut m = MeshBuilder::new();
        m.fine = true;
        container(&mut m, Vec3::ZERO, c, i == 0);
        out.push(m);
    }
    let mut m = MeshBuilder::new();
    skip(&mut m, Vec3::ZERO, palette::INDUSTRY_STRIPE);
    out.push(m);
    let mut m = MeshBuilder::new();
    forklift(&mut m, Vec3::ZERO, 0.5);
    out.push(m);
    out
}

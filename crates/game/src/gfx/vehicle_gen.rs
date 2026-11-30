//! Low-poly cars of a Western European street, lofted from a side profile:
//! the compact hatchback, the saloon, the five-door liftback, the compact
//! crossover, the estate, the people carrier and the panel van; vans with a
//! box body, rigid lorries and articulated lorries are in `lorry_gen`.
//! Local frame: the vehicle points along +x, centred on the origin, wheels
//! on `y = 0`.
//!
//! A car is the lower body between the sill (cut by round wheel arches
//! with dark liners, the wheels set inside) and the belt line (bonnet,
//! waist, boot, with chamfered top edges), and a glasshouse whose sides
//! lean in (tumblehome) with glass between the pillars. Bumpers, grille,
//! head and tail lights (night glow tags; the tail lights brighten with the
//! `MeshTag` brake bit), number plates of the invented country (white, a
//! teal band at the left, characters by the model's plate seed), and near
//! the camera mirrors, door seams and handles.
//!
//! Three levels of detail ([`Lod`]): near (everything, the plates'
//! characters), mid (no small parts, simpler wheels, plain plates) and far
//! (a body and lights). The models draw no random numbers: what varies
//! comes from their arguments, the same at every level.

use bevy::prelude::*;

use super::building_gen::Lod;
use super::glyphs;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::hash;
use super::palette::{self, lin, shade};

/// Number of car body types (`car_model`'s `shape`): 0 saloon, 1 compact
/// hatchback, 2 people carrier, 3 five-door liftback, 4 estate, 5 compact
/// crossover, 6 panel van, 7 the police estate (an estate at the patrol
/// car's length; `service_gen::police_car` adds the livery).
#[cfg(test)]
pub const SHAPES: u32 = 8;
/// The panel van's shape.
pub const PANEL_VAN: u32 = 6;
/// The police patrol car's body: the estate's shape at the patrol car's
/// length (`VehicleClass::PoliceCar`).
pub const POLICE_ESTATE: u32 = 7;

/// Length and width of a car shape, metres: its class's body
/// (`VehicleClass::dims`, the size the simulation spaces it by).
pub fn car_size(shape: u32) -> (f32, f32) {
    let [l, w] = shape_class(shape).dims();
    (l, w)
}

/// The vehicle class a car shape is drawn for: the hatchback is a compact;
/// saloons, liftbacks and crossovers are cars; estates and people carriers
/// estates; the panel van a van.
pub fn shape_class(shape: u32) -> citysim_sim::VehicleClass {
    use citysim_sim::VehicleClass as C;
    match shape {
        1 => C::Compact,
        2 | 4 => C::Estate,
        PANEL_VAN => C::Van,
        POLICE_ESTATE => C::PoliceCar,
        _ => C::Car,
    }
}

/// Car paints with the shares of a European street (silver, grey, white,
/// black and dark blue are the bulk; dark red and green some; muted
/// colours a few; bright ones rare): index into `palette::CAR_BODIES` for a
/// hash.
pub fn paint(h: u32) -> usize {
    // Weights in per mille, in `CAR_BODIES` order.
    const W: [u32; 12] = [170, 190, 165, 165, 95, 55, 40, 40, 25, 20, 22, 13];
    let total: u32 = W.iter().sum();
    let mut r = h % total;
    for (i, w) in W.iter().enumerate() {
        if r < *w {
            return i;
        }
        r -= w;
    }
    0
}

/// Side profile of a body type: (x, y) points of the belt line from the
/// front bumper to the back, the glasshouse (windscreen base, roof front,
/// roof back, rear window base), heights.
struct Profile {
    /// Ground clearance (sill), wheel radius, wheelbase half.
    sill: f32,
    wheel: f32,
    base: f32,
    /// Belt line from the front: (x, y) points, front first.
    belt: Vec<Vec2>,
    /// Glasshouse outline (convex), counter-clockwise seen from +z:
    /// base front, roof front, roof back, base back (more allowed).
    cabin: Vec<Vec2>,
    /// Which edges of the glasshouse (from `cabin[i]` to `cabin[i + 1]`)
    /// are glass; empty: the steep ones that are not the roof.
    glass: Vec<bool>,
    /// Side glass only below this height (a van's high roof is panel).
    glass_top: f32,
    /// Glasshouse sides lean in by this much at the roof.
    lean: f32,
    /// Front and rear faces: the nose and tail lean back by this at the top.
    nose: f32,
    tail: f32,
}

fn profile(shape: u32, hl: f32) -> Profile {
    let v = Vec2::new;
    let p = |sill, wheel, base, belt, cabin, (lean, nose, tail)| Profile {
        sill,
        wheel,
        base,
        belt,
        cabin,
        glass: Vec::new(),
        glass_top: f32::MAX,
        lean,
        nose,
        tail,
    };
    match shape {
        // Compact hatchback: short bonnet, the roof to the back, a steep
        // tailgate.
        1 => p(
            0.27,
            0.31,
            hl - 0.6,
            vec![v(hl, 0.7), v(hl - 0.72, 0.88), v(-hl + 0.15, 0.93), v(-hl, 0.9)],
            vec![
                v(hl - 0.78, 0.88),
                v(hl - 1.5, 1.43),
                v(-hl + 0.3, 1.44),
                v(-hl + 0.05, 0.93),
            ],
            (0.13, 0.12, 0.05),
        ),
        // People carrier: a short bonnet running into a long raked
        // windscreen, a tall roof to an upright tailgate.
        2 => p(
            0.29,
            0.33,
            hl - 0.75,
            vec![v(hl, 0.74), v(hl - 0.55, 0.96), v(-hl + 0.08, 1.0), v(-hl, 0.98)],
            vec![
                v(hl - 0.6, 0.96),
                v(hl - 1.6, 1.68),
                v(-hl + 0.12, 1.7),
                v(-hl + 0.03, 1.0),
            ],
            (0.1, 0.16, 0.03),
        ),
        // Five-door liftback: a saloon's bonnet, the roof falling in one
        // line to a short tail.
        3 => p(
            0.27,
            0.32,
            hl - 0.76,
            vec![v(hl, 0.68), v(hl - 1.0, 0.87), v(-hl + 0.12, 0.95), v(-hl, 0.9)],
            vec![
                v(hl - 1.05, 0.87),
                v(hl - 1.8, 1.41),
                v(-hl + 1.3, 1.4),
                v(-hl + 0.14, 0.95),
            ],
            (0.14, 0.13, 0.06),
        ),
        // Estate: long roof, near-vertical tailgate.
        4 => p(
            0.27,
            0.32,
            hl - 0.78,
            vec![v(hl, 0.68), v(hl - 1.05, 0.88), v(-hl + 0.15, 0.94), v(-hl, 0.9)],
            vec![
                v(hl - 1.1, 0.88),
                v(hl - 1.85, 1.4),
                v(-hl + 0.22, 1.42),
                v(-hl + 0.05, 0.94),
            ],
            (0.13, 0.12, 0.05),
        ),
        // Compact crossover: a hatchback raised a little, upright.
        5 => p(
            0.34,
            0.35,
            hl - 0.74,
            vec![v(hl, 0.84), v(hl - 0.9, 1.02), v(-hl + 0.12, 1.06), v(-hl, 1.02)],
            vec![
                v(hl - 0.95, 1.02),
                v(hl - 1.68, 1.56),
                v(-hl + 0.32, 1.55),
                v(-hl + 0.08, 1.06),
            ],
            (0.11, 0.1, 0.06),
        ),
        // Panel van: a short sloping bonnet, a raked windscreen, the high
        // roof of the load space, upright sides and back doors; glass only
        // in the cab.
        PANEL_VAN => Profile {
            glass: vec![true, false, false, false, false],
            glass_top: 1.95,
            ..p(
                0.38,
                0.35,
                hl - 0.85,
                vec![v(hl, 0.82), v(hl - 0.72, 1.12), v(-hl + 0.04, 1.18), v(-hl, 1.17)],
                vec![
                    v(hl - 0.78, 1.12),
                    v(hl - 1.42, 1.96),
                    v(hl - 1.9, 2.44),
                    v(-hl + 0.03, 2.46),
                    v(-hl + 0.01, 1.18),
                ],
                (0.03, 0.12, 0.02),
            )
        },
        // Saloon: bonnet, cabin, boot.
        _ => p(
            0.27,
            0.32,
            hl - 0.75,
            vec![
                v(hl, 0.66),
                v(hl - 1.05, 0.86),
                v(-hl + 0.95, 0.92),
                v(-hl + 0.1, 0.93),
                v(-hl, 0.87),
            ],
            vec![
                v(hl - 1.1, 0.86),
                v(hl - 1.85, 1.38),
                v(-hl + 1.4, 1.4),
                v(-hl + 0.88, 0.92),
            ],
            (0.14, 0.14, 0.1),
        ),
    }
}

/// Height of a polyline (x falling along it) at `x`.
fn along(line: &[Vec2], x: f32) -> f32 {
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        if x <= a.x && x >= b.x {
            let t = (a.x - x) / (a.x - b.x).max(1e-5);
            return a.y + (b.y - a.y) * t;
        }
    }
    if x > line[0].x {
        line[0].y
    } else {
        line[line.len() - 1].y
    }
}

/// Bottom edge of the body side at `x`: the sill, round over the arches.
fn sill_at(p: &Profile, x: f32) -> f32 {
    let ra = p.wheel + 0.07;
    let mut y = p.sill;
    for xw in [p.base, -p.base] {
        let d = (x - xw).abs();
        if d < ra {
            y = y.max(p.wheel + (ra * ra - d * d).sqrt());
        }
    }
    y
}

/// Wheel: tyre with a tread and sidewall, a rim and hub on the outer side.
pub(super) fn wheel(m: &mut MeshBuilder, c: Vec3, r: f32, w: f32, outer: f32, lod: Lod) {
    let n = if lod == Lod::Near { 10 } else { 6 };
    let p = |i: usize, rad: f32, z: f32| {
        let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
        Vec3::new(c.x + rad * a.cos(), c.y + rad * a.sin(), z)
    };
    let s = outer;
    let zo = c.z + s * w * 0.5;
    let rim = shade(palette::GUARDRAIL, 0.78);
    let hub = shade(palette::GUARDRAIL, 0.5);
    let wall = shade(palette::TYRE, 1.3);
    let rr = r * 0.62;
    for i in 0..n {
        let j = (i + 1) % n;
        // Tread, facing away from the axle.
        m.quad(
            p(i, r, c.z - w * 0.5),
            p(j, r, c.z - w * 0.5),
            p(j, r, c.z + w * 0.5),
            p(i, r, c.z + w * 0.5),
            palette::TYRE,
        );
        let (a, b) = if s > 0.0 { (i, j) } else { (j, i) };
        // Sidewall round the rim, the rim (dished in near), the hub.
        m.quad(p(a, r, zo), p(b, r, zo), p(b, rr, zo), p(a, rr, zo), wall);
        if lod == Lod::Near {
            let zr = zo - s * 0.03;
            m.quad(
                p(a, rr, zo),
                p(b, rr, zo),
                p(b, rr * 0.92, zr),
                p(a, rr * 0.92, zr),
                rim,
            );
            m.quad(
                p(a, rr * 0.92, zr),
                p(b, rr * 0.92, zr),
                p(b, rr * 0.3, zr),
                p(a, rr * 0.3, zr),
                if i % 2 == 0 { rim } else { shade(rim, 0.7) },
            );
            m.tri(
                Vec3::new(c.x, c.y, zr + s * 0.01),
                p(a, rr * 0.3, zr),
                p(b, rr * 0.3, zr),
                hub,
            );
        } else {
            m.tri(
                Vec3::new(c.x, c.y, zo + s * 0.004),
                p(a, rr, zo + s * 0.004),
                p(b, rr, zo + s * 0.004),
                rim,
            );
        }
    }
}

/// A quad between the two sides of the body at heights / x given by `a`
/// and `b` (profile points), at half widths `wa` and `wb`, facing `out`.
fn across(m: &mut MeshBuilder, a: Vec2, b: Vec2, wa: f32, wb: f32, out: Vec3, color: Color) {
    m.quad_facing(
        [
            Vec3::new(a.x, a.y, -wa),
            Vec3::new(b.x, b.y, -wb),
            Vec3::new(b.x, b.y, wb),
            Vec3::new(a.x, a.y, wa),
        ],
        out,
        color,
    );
}

/// Head and tail lamp colours (the shader lights them by their glow tag).
pub(super) const HEAD: Color = Color::srgb(0.98, 0.96, 0.85);
pub(super) const TAIL: Color = Color::srgb(0.75, 0.12, 0.1);
/// Dark plastic and rubber: bumpers, grilles, mirrors, steps.
pub(super) const TRIM: Color = Color::srgb(0.169, 0.18, 0.2);
/// Amber of indicators and side marker lamps.
pub(super) const AMBER: Color = Color::srgb(0.95, 0.64, 0.24);

/// District codes on the plates of the invented country.
const DISTRICTS: [&str; 16] = [
    "LH", "BR", "KW", "OS", "HV", "RD", "WT", "NM", "AL", "GS", "HL", "SB", "FW", "MK", "EL", "TB",
];

/// The characters on a number plate for a seed, in the invented format:
/// a district of two letters, a hyphen, one or two letters, a space, one
/// to three figures (`LH-K 482`, `RD-AW 17`).
pub fn plate_text(seed: u32) -> String {
    let h = hash(seed ^ 0x6b43_a9b5);
    let district = DISTRICTS[(h % DISTRICTS.len() as u32) as usize];
    // No I, O or Q: they read as figures.
    const LETTERS: &[u8] = b"ABCDEFGHJKLMNPRSTUVWXYZ";
    let letter = |k: u32| LETTERS[(k % LETTERS.len() as u32) as usize] as char;
    let g = hash(h);
    let letters = if g & 3 == 0 {
        letter(g >> 2).to_string()
    } else {
        format!("{}{}", letter(g >> 2), letter(g >> 9))
    };
    let number = 1 + (g >> 16) % 999;
    format!("{district}-{letters} {number}")
}

/// Size of a number plate, metres.
pub(super) const PLATE_SIZE: (f32, f32) = (0.52, 0.11);

/// A number plate centred on `c`, on a face looking along `n` (`+x` at the
/// front, `-x` at the back): in the near model the white plate, the
/// country's band at its left with a small emblem, and the characters of
/// `plate_text(seed)`; in the middle model the plain plate; none far.
pub(super) fn plate(m: &mut MeshBuilder, c: Vec3, n: Vec3, seed: u32) {
    let (w, h) = PLATE_SIZE;
    // Seen from in front of the face: right, up.
    let right = Vec3::Y.cross(n).normalize();
    let up = Vec3::Y;
    let rect = |m: &mut MeshBuilder, c: Vec3, w: f32, h: f32, col: Color| {
        let (r, u) = (right * (w * 0.5), up * (h * 0.5));
        m.quad(c - r - u, c + r - u, c + r + u, c - r + u, col);
    };
    m.detail_only(|m| rect(m, c, w, h, palette::PLATE));
    m.fine_only(|m| {
        let f = c + n * 0.003;
        let band = 0.055;
        rect(
            m,
            f - right * (w * 0.5 - band * 0.5 - 0.004),
            band,
            h - 0.012,
            palette::PLATE_BAND,
        );
        // The emblem: a small white diamond high in the band.
        let e = f + n * 0.001 - right * (w * 0.5 - band * 0.5 - 0.004) + up * 0.022;
        let (r, u) = (right * 0.014, up * 0.017);
        m.quad(e - u, e + r, e + u, e - r, palette::PLATE);
        let text = plate_text(seed);
        let centre = f + right * (band * 0.5 + 0.002);
        glyphs::draw_centred(
            m,
            centre,
            right,
            up,
            0.072,
            w - band - 0.04,
            &text,
            palette::PLATE_INK,
            None,
        );
    });
}

/// A soft contact shadow under a body `hl` x `hw` (a dark quad just above
/// the road).
pub(super) fn contact_shadow(m: &mut MeshBuilder, hl: f32, hw: f32) {
    let sh = lin(Color::srgba(0.0, 0.0, 0.0, 1.0));
    m.quad_up(
        [
            Vec3::new(-hl + 0.1, 0.012, -hw + 0.05),
            Vec3::new(hl - 0.1, 0.012, -hw + 0.05),
            Vec3::new(hl - 0.1, 0.012, hw - 0.05),
            Vec3::new(-hl + 0.1, 0.012, hw - 0.05),
        ],
        [sh[0] + 0.02, sh[1] + 0.02, sh[2] + 0.02, 1.0],
    );
}

/// Car model of body type `shape` in its local frame, its plates reading
/// `plate_text(plate)`.
pub fn car_model(body: Color, shape: u32, plate_seed: u32, lod: Lod) -> MeshBuilder {
    let mut m = lod.builder(0.0);
    let (len, wid) = car_size(shape);
    // The police estate is drawn as an estate (at its own length).
    let shape = if shape == POLICE_ESTATE { 4 } else { shape };
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let p = profile(shape, hl);
    let van = shape == PANEL_VAN;
    let dark = shade(body, 0.7);
    let trim = TRIM;
    let glass = palette::CAR_GLASS;
    let near = lod == Lod::Near;
    let far = lod == Lod::Far;
    let chamfer = if far { 0.0 } else { 0.09 };
    // Sample points along the body: ends, the belt's corners, the arches.
    let mut xs: Vec<f32> = vec![hl, -hl];
    xs.extend(p.belt.iter().map(|v| v.x));
    let ra = p.wheel + 0.07;
    let arch_n = if far {
        2
    } else if near {
        7
    } else {
        3
    };
    for xw in [p.base, -p.base] {
        for k in 0..=arch_n {
            xs.push(xw - ra + 2.0 * ra * k as f32 / arch_n as f32);
        }
    }
    xs.retain(|x| x.abs() <= hl + 1e-4);
    xs.sort_by(|a, b| b.total_cmp(a));
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.02);
    // Nose and tail lean: the side outline's x at a height.
    let bottom = |x: f32| sill_at(&p, x);
    let top = |x: f32| along(&p.belt, x);
    let lean_x = |x: f32, y: f32| {
        if x >= hl - 1e-3 {
            x - p.nose * ((y - p.sill) / (top(hl) - p.sill)).clamp(0.0, 1.0)
        } else if x <= -hl + 1e-3 {
            x + p.tail * ((y - p.sill) / (top(-hl) - p.sill)).clamp(0.0, 1.0)
        } else {
            x
        }
    };
    // Lower body sides: a strip from the sill (round over the arches) up
    // to the belt line, on both sides.
    for s in [1.0f32, -1.0] {
        let z = s * hw;
        for w in xs.windows(2) {
            let (x0, x1) = (w[0], w[1]);
            let q = [
                Vec3::new(lean_x(x0, bottom(x0)), bottom(x0), z),
                Vec3::new(lean_x(x1, bottom(x1)), bottom(x1), z),
                Vec3::new(lean_x(x1, top(x1)), top(x1), z),
                Vec3::new(lean_x(x0, top(x0)), top(x0), z),
            ];
            m.quad_facing(q, Vec3::Z * s, body);
        }
    }
    // Top of the lower body (bonnet, waist under the glass, boot) with
    // chamfered edges; the nose and tail faces.
    for w in p.belt.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = Vec3::new(b.y - a.y, a.x - b.x, 0.0).normalize_or(Vec3::Y);
        let (a2, b2) = (
            Vec2::new(lean_x(a.x, a.y), a.y + chamfer * 0.3),
            Vec2::new(lean_x(b.x, b.y), b.y + chamfer * 0.3),
        );
        across(&mut m, a2, b2, hw - chamfer, hw - chamfer, n, shade(body, 1.04));
        if chamfer > 0.0 {
            for s in [1.0f32, -1.0] {
                let (a1, b1) = (Vec2::new(lean_x(a.x, a.y), a.y), Vec2::new(lean_x(b.x, b.y), b.y));
                m.quad_facing(
                    [
                        Vec3::new(a1.x, a1.y, s * hw),
                        Vec3::new(b1.x, b1.y, s * hw),
                        Vec3::new(b2.x, b2.y, s * (hw - chamfer)),
                        Vec3::new(a2.x, a2.y, s * (hw - chamfer)),
                    ],
                    (n + Vec3::Z * s).normalize(),
                    body,
                );
            }
        }
    }
    for (x, sgn, lean) in [(hl, 1.0f32, p.nose), (-hl, -1.0, p.tail)] {
        let yt = top(x);
        let xt = x - sgn * lean;
        let nrm = Vec3::new(sgn, lean, 0.0).normalize();
        across(&mut m, Vec2::new(x, p.sill), Vec2::new(xt, yt), hw, hw, nrm, body);
        if chamfer > 0.0 {
            // Close the chamfer corners at the top of the nose / tail.
            across(
                &mut m,
                Vec2::new(xt, yt),
                Vec2::new(xt, yt + chamfer * 0.3),
                hw - chamfer,
                hw - chamfer,
                nrm,
                body,
            );
        }
    }
    // Underside, dark (seen past the arches and from low angles).
    m.quad_facing(
        [
            Vec3::new(-hl, p.sill, -hw),
            Vec3::new(hl, p.sill, -hw),
            Vec3::new(hl, p.sill, hw),
            Vec3::new(-hl, p.sill, hw),
        ],
        -Vec3::Y,
        shade(palette::TYRE, 0.8),
    );
    // Glasshouse: its sides lean in; glass between the pillars.
    let belt_y = p.cabin.iter().map(|v| v.y).fold(f32::MAX, f32::min);
    let roof_y = p.cabin.iter().map(|v| v.y).fold(f32::MIN, f32::max);
    let cw = hw - chamfer - 0.01;
    let half = |y: f32| cw - p.lean * ((y - belt_y) / (roof_y - belt_y)).clamp(0.0, 1.0);
    let n = p.cabin.len();
    for i in 0..n {
        let (a, b) = (p.cabin[i], p.cabin[(i + 1) % n]);
        if (a - b).length() < 1e-3 {
            continue;
        }
        let nrm = Vec3::new(b.y - a.y, a.x - b.x, 0.0).normalize_or(Vec3::Y);
        // Front (windscreen) and back edges are glass, framed; the roof is
        // body colour; the bottom edge lies on the lower body.
        let is_roof = nrm.y > 0.9;
        let is_bottom = nrm.y < -0.5;
        if is_bottom {
            continue;
        }
        let glass_edge = p.glass.get(i).copied().unwrap_or(!is_roof && (a.y - b.y).abs() > 0.2);
        if glass_edge && !far {
            across(&mut m, a, b, half(a.y), half(b.y), nrm, body);
            // Glass inset from the frame.
            let (ia, ib) = (a + (b - a) * 0.06, b + (a - b) * 0.06);
            let off = nrm * 0.008;
            let (ha, hb) = (half(ia.y) - 0.07, half(ib.y) - 0.07);
            m.quad_facing(
                [
                    Vec3::new(ia.x, ia.y, -ha) + off,
                    Vec3::new(ib.x, ib.y, -hb) + off,
                    Vec3::new(ib.x, ib.y, hb) + off,
                    Vec3::new(ia.x, ia.y, ha) + off,
                ],
                nrm,
                glass,
            );
        } else {
            across(
                &mut m,
                a,
                b,
                half(a.y),
                half(b.y),
                nrm,
                if glass_edge { glass } else { body },
            );
        }
    }
    // Pillars: the B pillar halfway along the roof (a little forward), the
    // C pillar of long glasshouses, a van's cab back.
    let xb = if van {
        hl - 1.95
    } else if shape == 2 {
        p.cabin[1].x - 0.55
    } else {
        (p.cabin[1].x + p.cabin[2].x) * 0.5 + 0.1
    };
    let xc = match shape {
        2 => Some(-hl + 1.05),
        4 => Some(-hl + 0.95),
        _ => None,
    };
    // Cabin sides: the pillars in body colour, glass panes over them.
    for s in [1.0f32, -1.0] {
        let ring: Vec<Vec3> = p.cabin.iter().map(|v| Vec3::new(v.x, v.y, s * half(v.y))).collect();
        let nrm = (Vec3::Z * s + Vec3::Y * (p.lean / (roof_y - belt_y))).normalize();
        for i in 1..ring.len() - 1 {
            let side_glass = far && !van;
            m.tri_facing(
                ring[0],
                ring[i],
                ring[i + 1],
                nrm,
                if side_glass { glass } else { body },
            );
        }
        if far {
            continue;
        }
        // Glass: the outline shrunk towards its centre, lifted off the side;
        // split by the pillars.
        let c = ring.iter().copied().sum::<Vec3>() / ring.len() as f32;
        let shrink = |v: Vec3, k: f32| c + (v - c) * k + nrm * 0.008;
        let inner: Vec<Vec3> = ring
            .iter()
            .map(|&v| {
                let d = v - c;
                let k = 1.0 - 0.09 / (d.length().max(0.1));
                let mut q = shrink(v, k);
                // Keep the glass above the belt line.
                q.y = q.y.max(belt_y + 0.07);
                q
            })
            .collect();
        let pillar = if near { 0.09 } else { 0.07 };
        // Clip the glass polygon to x ranges: one pane between pillars.
        let panes: Vec<(f32, f32)> = match xc {
            _ if van => vec![(xb + pillar, f32::MAX)],
            Some(xc) => vec![
                (xb + pillar, f32::MAX),
                (xc + pillar, xb - pillar),
                (f32::MIN, xc - pillar),
            ],
            None => vec![(xb + pillar, f32::MAX), (f32::MIN, xb - pillar)],
        };
        for (lo, hi) in panes {
            let poly = clip(&clip(&inner, 0, lo, hi), 1, f32::MIN, p.glass_top);
            if poly.len() >= 3 {
                for i in 1..poly.len() - 1 {
                    m.tri_facing(poly[0], poly[i], poly[i + 1], nrm, glass);
                }
            }
        }
    }
    // Lights: headlights at the front corners, tail lights at the back.
    let yh = top(hl) - 0.16;
    let yt = if van { top(-hl) - 0.3 } else { top(-hl) - 0.14 };
    let (xh, xt) = (lean_x(hl, yh) + 0.006, lean_x(-hl, yt) - 0.006);
    for s in [-1.0f32, 1.0] {
        let z0 = s * (hw - 0.08);
        let z1 = s * (hw - 0.42);
        m.glow(Glow::Headlight, 0.0, |m| {
            m.quad_facing(
                [
                    Vec3::new(xh, yh - 0.08, z0),
                    Vec3::new(xh, yh - 0.08, z1),
                    Vec3::new(xh - 0.02, yh + 0.06, z1),
                    Vec3::new(xh - 0.02, yh + 0.06, z0),
                ],
                Vec3::X,
                HEAD,
            )
        });
        // A van's tail lamps stand upright at the corners.
        let (zt1, ty0, ty1) = if van {
            (s * (hw - 0.2), yt - 0.35, yt + 0.12)
        } else {
            (z1, yt - 0.1, yt + 0.06)
        };
        m.glow(Glow::TailLight, 0.0, |m| {
            m.quad_facing(
                [
                    Vec3::new(xt, ty0, z0),
                    Vec3::new(xt, ty0, zt1),
                    Vec3::new(xt + 0.01, ty1, zt1),
                    Vec3::new(xt + 0.01, ty1, z0),
                ],
                -Vec3::X,
                TAIL,
            )
        });
        // Wrap-round of the lamps onto the sides (mid).
        if !far {
            let zs = s * (hw + 0.004);
            m.glow(Glow::TailLight, 0.0, |m| {
                m.quad_facing(
                    [
                        Vec3::new(-hl + 0.02, ty0, zs),
                        Vec3::new(-hl + 0.2, ty0, zs),
                        Vec3::new(-hl + 0.2, ty1, zs),
                        Vec3::new(-hl + 0.02, ty1, zs),
                    ],
                    Vec3::Z * s,
                    TAIL,
                )
            });
        }
    }
    if far {
        return m;
    }
    // Bumpers (dark plastic on crossovers and vans, else body colour), the
    // grille between the lamps.
    let bumper = if shape == 5 || van { trim } else { shade(body, 0.85) };
    for (x, sgn) in [(hl, 1.0f32), (-hl, -1.0)] {
        let y0 = p.sill - 0.02;
        let y1 = p.sill + 0.2;
        m.cuboid2(
            Vec3::new(if sgn > 0.0 { x - 0.14 } else { x }, y0, -hw - 0.02),
            Vec3::new(if sgn > 0.0 { x } else { x + 0.14 }, y1, hw + 0.02),
            bumper,
            shade(bumper, 1.1),
        );
    }
    let gy = top(hl) - 0.2;
    let gx = lean_x(hl, gy) + 0.008;
    m.quad_facing(
        [
            Vec3::new(gx, p.sill + 0.22, -hw + 0.45),
            Vec3::new(gx, p.sill + 0.22, hw - 0.45),
            Vec3::new(gx - 0.02, gy, hw - 0.45),
            Vec3::new(gx - 0.02, gy, -hw + 0.45),
        ],
        Vec3::X,
        trim,
    );
    // Number plates on the bumpers.
    let py = p.sill + 0.09;
    plate(&mut m, Vec3::new(hl + 0.006, py, 0.0), Vec3::X, plate_seed);
    plate(&mut m, Vec3::new(-hl - 0.006, py, 0.0), -Vec3::X, plate_seed);
    // Wheels inside the arches, dark liners behind them.
    let wz = hw - 0.14;
    for xw in [p.base, -p.base] {
        for s in [1.0f32, -1.0] {
            wheel(&mut m, Vec3::new(xw, p.wheel, s * wz), p.wheel, 0.22, s, lod);
            // Liner: the arch's inside, a dark half-disc in front of the
            // far side and a strip round the arch.
            let zl = s * (hw - 0.3);
            let arch_k = if near { 6 } else { 3 };
            let pts: Vec<Vec2> = (0..=arch_k)
                .map(|k| {
                    let a = k as f32 / arch_k as f32 * std::f32::consts::PI;
                    Vec2::new(xw + ra * a.cos(), (p.wheel + ra * a.sin()).max(p.sill))
                })
                .collect();
            let liner = shade(palette::TYRE, 0.7);
            for w in pts.windows(2) {
                m.tri_facing(
                    Vec3::new(xw, p.sill, zl),
                    Vec3::new(w[0].x, w[0].y, zl),
                    Vec3::new(w[1].x, w[1].y, zl),
                    Vec3::Z * s,
                    liner,
                );
                if near {
                    m.quad_facing(
                        [
                            Vec3::new(w[0].x, w[0].y, zl),
                            Vec3::new(w[1].x, w[1].y, zl),
                            Vec3::new(w[1].x, w[1].y, s * hw),
                            Vec3::new(w[0].x, w[0].y, s * hw),
                        ],
                        -Vec3::Y,
                        liner,
                    );
                    // A crossover's arches have dark cladding round them.
                    if shape == 5 {
                        let out = |q: Vec2| {
                            let d = (q - Vec2::new(xw, p.wheel)).normalize_or(Vec2::Y) * 0.06;
                            Vec3::new(q.x + d.x, q.y + d.y, s * (hw + 0.004))
                        };
                        m.quad_facing(
                            [
                                Vec3::new(w[0].x, w[0].y, s * (hw + 0.004)),
                                Vec3::new(w[1].x, w[1].y, s * (hw + 0.004)),
                                out(w[1]),
                                out(w[0]),
                            ],
                            Vec3::Z * s,
                            trim,
                        );
                    }
                }
            }
        }
    }
    if near {
        // Mirrors at the base of the A pillars (a van's bigger, on arms).
        let a = p.cabin[0];
        let (mh, mx) = if van { (0.14, 0.1) } else { (0.07, 0.22) };
        for s in [1.0f32, -1.0] {
            let c = Vec3::new(a.x - mx, a.y + if van { 0.3 } else { 0.08 }, s * (hw + 0.04));
            m.cuboid2(
                c - Vec3::new(0.06, mh, 0.07),
                c + Vec3::new(0.06, mh, 0.07),
                if van { trim } else { body },
                if van { trim } else { body },
            );
            m.quad_facing(
                [
                    c + Vec3::new(-0.065, -mh * 0.8, -0.08),
                    c + Vec3::new(-0.065, -mh * 0.8, 0.08),
                    c + Vec3::new(-0.065, mh * 0.8, 0.08),
                    c + Vec3::new(-0.065, mh * 0.8, -0.08),
                ],
                -Vec3::X,
                glass,
            );
        }
        // Door seams and handles on both sides.
        let seams: Vec<f32> = match shape {
            1 => vec![p.cabin[0].x - 0.05, xb],
            2 => vec![p.cabin[0].x - 0.05, xb, -hl + 1.0],
            PANEL_VAN => vec![p.cabin[0].x - 0.05, xb, xb - 1.3],
            _ => vec![p.cabin[0].x - 0.05, xb, p.cabin[3].x + 0.1],
        };
        for s in [1.0f32, -1.0] {
            let z = s * (hw + 0.003);
            for &x in &seams {
                let (y0, y1) = (sill_at(&p, x) + 0.05, top(x) - 0.03);
                if y1 - y0 < 0.15 {
                    continue;
                }
                m.quad_facing(
                    [
                        Vec3::new(x - 0.012, y0, z),
                        Vec3::new(x + 0.012, y0, z),
                        Vec3::new(x + 0.012, y1, z),
                        Vec3::new(x - 0.012, y1, z),
                    ],
                    Vec3::Z * s,
                    dark,
                );
            }
            for w in seams.windows(2) {
                let x = w[1] + 0.25;
                let y = top(x) - 0.12;
                m.quad_facing(
                    [
                        Vec3::new(x - 0.07, y, z + s * 0.002),
                        Vec3::new(x + 0.07, y, z + s * 0.002),
                        Vec3::new(x + 0.07, y + 0.035, z + s * 0.002),
                        Vec3::new(x - 0.07, y + 0.035, z + s * 0.002),
                    ],
                    Vec3::Z * s,
                    shade(body, 0.6),
                );
            }
            // Side skirt / rubbing strip.
            let y = p.sill + 0.12;
            m.quad_facing(
                [
                    Vec3::new(-p.base + ra, y, z),
                    Vec3::new(p.base - ra, y, z),
                    Vec3::new(p.base - ra, y + 0.05, z),
                    Vec3::new(-p.base + ra, y + 0.05, z),
                ],
                Vec3::Z * s,
                trim,
            );
            if van {
                // The panel side: the cab door and the sliding door's seams
                // carried up the high side, the sliding door's rail.
                let zs = s * (half(1.6) + 0.004);
                for x in [xb, xb - 1.3] {
                    m.quad_facing(
                        [
                            Vec3::new(x - 0.012, belt_y, zs),
                            Vec3::new(x + 0.012, belt_y, zs),
                            Vec3::new(x + 0.012, 2.25, zs),
                            Vec3::new(x - 0.012, 2.25, zs),
                        ],
                        Vec3::Z * s,
                        dark,
                    );
                }
                m.quad_facing(
                    [
                        Vec3::new(-hl + 0.3, 1.5, zs),
                        Vec3::new(xb - 1.3, 1.5, zs),
                        Vec3::new(xb - 1.3, 1.54, zs),
                        Vec3::new(-hl + 0.3, 1.54, zs),
                    ],
                    Vec3::Z * s,
                    trim,
                );
            }
        }
        if van {
            // Back doors: the seam between them, handles.
            let x = -hl + 0.01 - 0.004;
            m.quad_facing(
                [
                    Vec3::new(x, p.sill + 0.25, -0.012),
                    Vec3::new(x, p.sill + 0.25, 0.012),
                    Vec3::new(x, 2.38, 0.012),
                    Vec3::new(x, 2.38, -0.012),
                ],
                -Vec3::X,
                dark,
            );
            m.quad_facing(
                [
                    Vec3::new(x - 0.002, 1.2, 0.04),
                    Vec3::new(x - 0.002, 1.2, 0.2),
                    Vec3::new(x - 0.002, 1.24, 0.2),
                    Vec3::new(x - 0.002, 1.24, 0.04),
                ],
                -Vec3::X,
                trim,
            );
        }
        // Roof rails on estates, crossovers and people carriers.
        if matches!(shape, 2 | 4 | 5) {
            let (r0, r1) = (p.cabin[2], p.cabin[1]);
            for s in [1.0f32, -1.0] {
                let z = s * (half(roof_y) - 0.06);
                m.cuboid(
                    Vec3::new(r0.x + 0.1, roof_y, z - 0.03),
                    Vec3::new(r1.x - 0.1, roof_y + 0.06, z + 0.03),
                    trim,
                );
            }
        }
    }
    contact_shadow(&mut m, hl, hw);
    m
}

/// A panel van in a firm's colours: the van body in `body`, a band in
/// `band` along the load space and, near the camera, the firm's name
/// above it; plates reading `plate_text(seed)`.
pub fn panel_van(body: Color, band: Color, name: &str, seed: u32, lod: Lod) -> MeshBuilder {
    let mut m = car_model(body, PANEL_VAN, seed, lod);
    if lod == Lod::Far {
        return m;
    }
    let (len, wid) = car_size(PANEL_VAN);
    let (hl, hw) = (len * 0.5, wid * 0.5);
    let p = profile(PANEL_VAN, hl);
    // The load space's side (the glasshouse's, leaning in a little): its
    // distance from the middle at a height, a few millimetres out.
    let belt_y = p.cabin.iter().map(|v| v.y).fold(f32::MAX, f32::min);
    let roof_y = p.cabin.iter().map(|v| v.y).fold(f32::MIN, f32::max);
    let side = |y: f32| hw - 0.1 - p.lean * ((y - belt_y) / (roof_y - belt_y)).clamp(0.0, 1.0) + 0.006;
    let (x0, x1) = (-hl + 0.12, hl - 2.05);
    let ink = if is_light(body) {
        shade(band, 0.9)
    } else {
        palette::PLATE
    };
    for s in [1.0f32, -1.0] {
        let n = Vec3::Z * s;
        let (y0, y1) = (1.3, 1.42);
        m.quad_facing(
            [
                Vec3::new(x0, y0, s * side(y0)),
                Vec3::new(x1, y0, s * side(y0)),
                Vec3::new(x1, y1, s * side(y1)),
                Vec3::new(x0, y1, s * side(y1)),
            ],
            n,
            band,
        );
        m.fine_only(|m| {
            // Read from outside: `right` as a passer-by on that side sees it.
            let right = Vec3::Y.cross(n);
            let up = Vec3::new(0.0, 1.0, -s * p.lean / (roof_y - belt_y)).normalize();
            glyphs::draw_centred(
                m,
                Vec3::new((x0 + x1) * 0.5, 1.82, s * (side(1.82) + 0.002)),
                right,
                up,
                0.26,
                x1 - x0 - 0.3,
                name,
                ink,
                None,
            );
        });
    }
    m
}

/// A light colour (dark lettering reads on it).
pub(super) fn is_light(c: Color) -> bool {
    let c = c.to_srgba();
    0.3 * c.red + 0.55 * c.green + 0.15 * c.blue > 0.5
}

/// Clip a convex polygon to `lo <= p[axis] <= hi`.
fn clip(poly: &[Vec3], axis: usize, lo: f32, hi: f32) -> Vec<Vec3> {
    let clip = |pts: Vec<Vec3>, keep: &dyn Fn(f32) -> bool, edge: f32| -> Vec<Vec3> {
        let mut out = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (ka, kb) = (keep(a[axis]), keep(b[axis]));
            if ka {
                out.push(a);
            }
            if ka != kb {
                let t = (edge - a[axis]) / (b[axis] - a[axis]);
                out.push(a + (b - a) * t);
            }
        }
        out
    };
    let p = clip(poly.to_vec(), &|x| x >= lo, lo);
    if p.len() < 3 {
        return p;
    }
    clip(p, &|x| x <= hi, hi)
}

/// A delivery van (or a hired van for a move) in a firm's livery
/// (`palette::TRUCK_LIVERIES`): the panel van in the cab colour, the band,
/// a shop's or works' name by the seed, plates by the seed.
pub fn delivery_van(livery: usize, seed: u32, lod: Lod) -> MeshBuilder {
    let (body, _, band) = palette::TRUCK_LIVERIES[livery % palette::TRUCK_LIVERIES.len()];
    let h = hash(seed ^ 0x3c6e_f372);
    let name = if h & 1 == 0 {
        names::shop_name(h >> 4, seed)
    } else {
        names::works_name(seed)
    };
    panel_van(body, band, &name, seed, lod)
}

/// Every vehicle model for the model sheet, one row per car body type (a
/// few paints each), then the vans (delivery vans and removal vans), the
/// rigid lorries, the articulated lorries and the services' vehicles (fire
/// engine, police car, ambulance, refuse lorry): (near, mid, far).
pub fn sheet_models() -> Vec<Vec<[MeshBuilder; 3]>> {
    use super::lorry_gen::{
        LORRY_KINDS, LORRY_LIVERIES, MOVING_LIVERIES, TRUCK_KINDS, lorry_model, moving_van, truck_model,
    };
    let mut rows: Vec<Vec<[MeshBuilder; 3]>> = (0..PANEL_VAN)
        .map(|shape| {
            [0usize, 3, 2, 1, 5, 4]
                .iter()
                .map(|&i| {
                    let c = palette::CAR_BODIES[i];
                    Lod::ALL.map(|l| car_model(c, shape, shape * 8 + i as u32, l))
                })
                .collect()
        })
        .collect();
    rows.push(
        (0..3)
            .map(|i| Lod::ALL.map(|l| delivery_van(i, i as u32 * 7 + 1, l)))
            .chain((0..MOVING_LIVERIES.len().min(3)).map(|i| Lod::ALL.map(|l| moving_van(i, l))))
            .collect(),
    );
    rows.push(
        (0..TRUCK_KINDS * 2)
            .map(|i| {
                let (a, b, c) = palette::TRUCK_LIVERIES[i as usize % palette::TRUCK_LIVERIES.len()];
                Lod::ALL.map(|l| truck_model(a, b, c, i % TRUCK_KINDS, l))
            })
            .collect(),
    );
    rows.push(
        (0..LORRY_KINDS + 2)
            .map(|i| {
                let (a, b, c) = LORRY_LIVERIES[i as usize % LORRY_LIVERIES.len()];
                Lod::ALL.map(|l| lorry_model(a, b, c, if i < LORRY_KINDS { i } else { 3 }, l))
            })
            .collect(),
    );
    {
        use super::service_gen::{ambulance, fire_engine, police_car, refuse_lorry};
        let services: [fn(Lod) -> MeshBuilder; 4] = [fire_engine, police_car, ambulance, refuse_lorry];
        rows.push(services.iter().map(|f| Lod::ALL.map(f)).collect());
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::super::lorry_gen::*;
    use super::*;

    fn bounds(m: &MeshBuilder) -> (Vec3, Vec3) {
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        for p in &m.pos {
            min = min.min(Vec3::from(*p));
            max = max.max(Vec3::from(*p));
        }
        (min, max)
    }

    #[test]
    fn cars_fit_a_lane_and_sit_on_the_ground() {
        for shape in 0..SHAPES {
            for lod in Lod::ALL {
                let m = car_model(Color::WHITE, shape, 7, lod);
                let (min, max) = bounds(&m);
                assert!(min.y >= -0.001 && min.y < 0.4, "{shape} {lod:?} {min}");
                let (len, wid) = car_size(shape);
                assert!(
                    max.z - min.z <= wid + 0.3 && max.x - min.x <= len + 0.02,
                    "{shape} {lod:?} {min} {max}"
                );
                // Drawn at its class's length (bumper to bumper).
                assert!((max.x - min.x - len).abs() < 0.05, "{shape} {lod:?} {min} {max}");
                assert!((max.x + min.x).abs() < 0.2, "{shape} {lod:?} off centre {min} {max}");
                assert!(m.pos.iter().all(|p| p.iter().all(|v| v.is_finite())));
            }
            // The detailed model has its wheels on the road.
            let (min, _) = bounds(&car_model(Color::WHITE, shape, 7, Lod::Near));
            assert!(min.y < 0.05, "{shape}");
        }
    }

    #[test]
    fn levels_of_detail_get_cheaper() {
        for shape in 0..SHAPES {
            let t = Lod::ALL.map(|l| car_model(Color::WHITE, shape, 7, l).triangle_count());
            assert!(t[0] > t[1] && t[1] > t[2], "{shape}: {t:?}");
            assert!(t[1] <= 330 && t[2] <= 80, "{shape}: {t:?}");
        }
    }

    #[test]
    fn plates_read_in_the_invented_format_and_vary() {
        let mut seen = std::collections::HashSet::new();
        for seed in 0..500 {
            let t = plate_text(seed);
            let (district, rest) = t.split_once('-').expect("a hyphen after the district");
            assert_eq!(district.len(), 2, "{t}");
            let (letters, number) = rest.split_once(' ').expect("a space before the figures");
            assert!(
                (1..=2).contains(&letters.len()) && letters.chars().all(|c| c.is_ascii_uppercase()),
                "{t}"
            );
            assert!(
                (1..=3).contains(&number.len()) && number.chars().all(|c| c.is_ascii_digit()),
                "{t}"
            );
            assert!(!number.starts_with('0'), "{t}");
            // Every character has a glyph.
            assert!(
                t.chars()
                    .all(|c| c == ' ' || !glyphs::runs(&c.to_string(), 1.0).is_empty()),
                "{t}"
            );
            seen.insert(t);
        }
        assert!(seen.len() > 480, "{}", seen.len());
        // The characters are on the near model only; the middle one has a
        // plain plate, the distant one none.
        let t = Lod::ALL.map(|l| car_model(Color::WHITE, 0, 1, l).triangle_count());
        assert!(t[0] > t[1] + 100, "{t:?}");
        assert_eq!(
            car_model(Color::WHITE, 0, 1, Lod::Mid).pos,
            car_model(Color::WHITE, 0, 2, Lod::Mid).pos
        );
        assert_ne!(
            car_model(Color::WHITE, 0, 1, Lod::Near).pos,
            car_model(Color::WHITE, 0, 2, Lod::Near).pos
        );
    }

    #[test]
    fn paints_cover_the_palette_with_believable_shares() {
        let mut n = [0u32; 12];
        for h in 0..10_000u32 {
            n[paint(super::super::noise::hash(h))] += 1;
        }
        assert_eq!(n.len(), palette::CAR_BODIES.len());
        assert!(n.iter().all(|&k| k > 0), "{n:?}");
        // Whites, silvers, greys and blacks are the bulk, with dark blue
        // nearly nine in ten; the bright ones (the last two) are rare.
        assert!(n[..4].iter().sum::<u32>() > 6_400, "{n:?}");
        assert!(n[..5].iter().sum::<u32>() > 7_600, "{n:?}");
        assert!(n[10..].iter().sum::<u32>() < 500, "{n:?}");
    }

    #[test]
    fn vans_and_lorries_are_drawn_at_their_class_size() {
        use citysim_sim::VehicleClass as C;
        let check = |m: &MeshBuilder, class: C, what: &str| {
            let (min, max) = bounds(m);
            let [l, w] = class.dims();
            assert!((max.x - min.x - l).abs() <= 0.12, "{what} {min} {max}");
            // Mirrors stand out a little past the body.
            assert!(max.z - min.z <= w + 0.5, "{what} {min} {max}");
            assert!(min.y >= -0.001 && (max.x + min.x).abs() < 0.12, "{what} {min} {max}");
            assert!(m.pos.iter().all(|p| p.iter().all(|v| v.is_finite())), "{what}");
        };
        for lod in Lod::ALL {
            for i in 0..MOVING_LIVERIES.len() {
                check(&moving_van(i, lod), C::Van, &format!("removal van {i} {lod:?}"));
            }
            for i in 0..palette::TRUCK_LIVERIES.len() {
                check(&delivery_van(i, i as u32, lod), C::Van, &format!("van {i} {lod:?}"));
            }
            for k in 0..TRUCK_KINDS {
                for (a, b, c) in palette::TRUCK_LIVERIES {
                    check(&truck_model(a, b, c, k, lod), C::Lorry, &format!("lorry {k} {lod:?}"));
                }
            }
            for k in 0..LORRY_KINDS {
                for (a, b, c) in LORRY_LIVERIES {
                    check(
                        &lorry_model(a, b, c, k, lod),
                        C::LongLorry,
                        &format!("artic {k} {lod:?}"),
                    );
                    let bus = articulated(BUS_LEN, BUS_WIDTH, a, b, c, k, lod);
                    check(&bus, C::Bus, &format!("long artic {k} {lod:?}"));
                }
            }
        }
    }

    /// Triangles of the models before the European restyle, (middle,
    /// distant), by the type each replaces: the cars by shape (the pickup's
    /// for the liftback, the SUV's for the crossover, the van's for the
    /// people carrier), the box van for the vans, the delivery truck's box,
    /// box and flatbed for the rigid lorry's box, curtain-side and dropside,
    /// the long-distance lorry's curtain-side, box, tanker, flatbed and box
    /// for the articulated lorry's trailers.
    const BEFORE_CARS: [[usize; 2]; 6] = [[272, 72], [258, 66], [258, 66], [260, 68], [262, 66], [262, 66]];
    const BEFORE_VAN: [usize; 2] = [308, 64];
    const BEFORE_RIGID: [[usize; 2]; 3] = [[204, 54], [214, 70], [236, 88]];
    const BEFORE_ARTIC: [[usize; 2]; 5] = [[240, 52], [210, 54], [288, 62], [242, 88], [220, 70]];

    /// Triangles per type and level of detail, printed (`--nocapture`), and
    /// the budgets: the middle and distant models stay within about 10 % of
    /// what they were before (the near ones may be richer).
    #[test]
    fn triangle_budgets() {
        let row = |name: &str, f: &dyn Fn(Lod) -> MeshBuilder, before: [usize; 2]| {
            let t = Lod::ALL.map(|l| f(l).triangle_count());
            println!("TRI {name:<16} near {:>5} mid {:>5} far {:>5}", t[0], t[1], t[2]);
            assert!(t[1] as f32 <= before[0] as f32 * 1.1, "{name} mid {t:?} > {before:?}");
            assert!(t[2] as f32 <= before[1] as f32 * 1.1, "{name} far {t:?} > {before:?}");
        };
        let cars = [
            "saloon",
            "hatchback",
            "people carrier",
            "liftback",
            "estate",
            "crossover",
        ];
        for (shape, name) in cars.into_iter().enumerate() {
            row(
                name,
                &|l| car_model(Color::WHITE, shape as u32, 3, l),
                BEFORE_CARS[shape],
            );
        }
        row("panel van", &|l| delivery_van(0, 3, l), BEFORE_VAN);
        row("removal van", &|l| moving_van(0, l), BEFORE_VAN);
        for (k, name) in ["rigid box", "rigid curtain", "rigid dropside"].into_iter().enumerate() {
            for (a, b, c) in palette::TRUCK_LIVERIES {
                row(name, &|l| truck_model(a, b, c, k as u32, l), BEFORE_RIGID[k]);
            }
        }
        let artics = [
            "artic curtain",
            "artic box",
            "artic tanker",
            "artic flatbed",
            "artic container",
        ];
        for (k, name) in artics.into_iter().enumerate() {
            for (a, b, c) in LORRY_LIVERIES {
                row(name, &|l| lorry_model(a, b, c, k as u32, l), BEFORE_ARTIC[k]);
            }
        }
    }
}

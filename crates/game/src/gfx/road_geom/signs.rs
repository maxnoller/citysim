//! Continental road signs in the low-poly, vertex-coloured look: give way, priority road, the 30 zone, the
//! pedestrian zone, parking and the bus stop's "H", each a few flat polygons on a grey pole (lettering from
//! `glyphs`). Where they stand is decided by the callers from the road graph and the junction control the sim
//! publishes (`signals` at junctions, `furniture` along segments); here only how they look.
//!
//! A [`Plate`] is the plane of a sign: its centre, the way its face looks (towards the driver) and its right as
//! the driver sees it. Layers stack a millimetre or so apart in front of the plate so rims, fields and symbols
//! never fight; the back is one grey polygon of the outline.

use super::*;
use crate::gfx::glyphs;

/// Height of a sign's centre above the pavement.
pub const SIGN_Y: f32 = 2.25;
/// Radius of a sign pole.
const POLE_R: f32 = 0.045;
/// Spacing of the layers in front of the plate.
const LAYER: f32 = 0.004;

/// The plane of a sign (see the module docs).
#[derive(Debug, Clone, Copy)]
pub struct Plate {
    pub c: Vec3,
    /// Unit normal of the face, towards whoever reads it.
    pub f: Vec3,
    /// The reader's right, in the plane.
    pub r: Vec3,
}

impl Plate {
    /// A plate centred at `c`, its face looking along `face` (xz).
    pub fn new(c: Vec3, face: Vec2) -> Plate {
        let f = Vec3::new(face.x, 0.0, face.y).normalize_or(Vec3::Z);
        Plate {
            c,
            f,
            r: Vec3::Y.cross(f),
        }
    }

    /// The point `(x, y)` in the plate (metres, right and up from its centre), `layer` layers in front.
    pub fn at(&self, p: Vec2, layer: f32) -> Vec3 {
        self.c + self.r * p.x + Vec3::Y * p.y + self.f * (layer * LAYER)
    }

    /// A convex polygon in the plate, facing the reader.
    pub fn poly(&self, m: &mut MeshBuilder, pts: &[Vec2], layer: f32, col: Color) {
        for i in 1..pts.len().saturating_sub(1) {
            m.tri_facing(
                self.at(pts[0], layer),
                self.at(pts[i], layer),
                self.at(pts[i + 1], layer),
                self.f,
                col,
            );
        }
    }

    /// The back of the sign: the outline in grey behind the plate, facing away.
    pub fn back(&self, m: &mut MeshBuilder, pts: &[Vec2]) {
        for i in 1..pts.len().saturating_sub(1) {
            m.tri_facing(
                self.at(pts[0], -1.0),
                self.at(pts[i], -1.0),
                self.at(pts[i + 1], -1.0),
                -self.f,
                palette::SIGN_BACK,
            );
        }
    }

    /// A ring between radii `r0` and `r1` round `c` in the plate.
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, m: &mut MeshBuilder, c: Vec2, r0: f32, r1: f32, n: usize, layer: f32, col: Color) {
        let (inner, outer) = (circle(c, r0, n), circle(c, r1, n));
        for i in 0..n {
            let j = (i + 1) % n;
            m.quad_facing(
                [inner[i], inner[j], outer[j], outer[i]].map(|p| self.at(p, layer)),
                self.f,
                col,
            );
        }
    }

    /// Text centred at `c` in the plate, letters `h` high (shrunk to `max_w`).
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, m: &mut MeshBuilder, c: Vec2, h: f32, max_w: f32, text: &str, layer: f32, col: Color) {
        glyphs::draw_centred(m, self.at(c, layer), self.r, Vec3::Y, h, max_w, text, col, None);
    }
}

/// `n` points round a circle (counter-clockwise).
pub fn circle(c: Vec2, r: f32, n: usize) -> Vec<Vec2> {
    (0..n)
        .map(|k| c + Vec2::from_angle(k as f32 / n as f32 * TAU + PI / n as f32) * r)
        .collect()
}

/// A rectangle centred at `c`, `w` by `h`.
pub fn rect(c: Vec2, w: f32, h: f32) -> [Vec2; 4] {
    let (x, y) = (w * 0.5, h * 0.5);
    [
        c + Vec2::new(-x, -y),
        c + Vec2::new(x, -y),
        c + Vec2::new(x, y),
        c + Vec2::new(-x, y),
    ]
}

/// A grey sign pole standing on `foot`, `height` tall.
pub fn pole(m: &mut MeshBuilder, foot: Vec3, height: f32) {
    m.cylinder(foot, POLE_R, height, 5, palette::SIGN_POLE, palette::SIGN_POLE);
}

/// A pole at `foot` with a sign on it at [`SIGN_Y`], facing `face`, drawn by `draw` on its plate; the plate
/// stands just in front of the pole.
pub fn on_pole(m: &mut MeshBuilder, foot: Vec3, face: Vec2, draw: impl FnOnce(&mut MeshBuilder, &Plate)) {
    pole(m, foot, SIGN_Y + 0.42);
    let f = Vec3::new(face.x, 0.0, face.y).normalize_or(Vec3::Z);
    draw(m, &Plate::new(foot + Vec3::Y * SIGN_Y + f * (POLE_R + 0.01), face));
}

/// Give way: a white triangle with a red rim, point down.
pub fn give_way(m: &mut MeshBuilder, p: &Plate) {
    let tri = |s: f32, dy: f32| {
        [
            Vec2::new(-0.42 * s, 0.24 * s + dy),
            Vec2::new(0.0, -0.49 * s + dy),
            Vec2::new(0.42 * s, 0.24 * s + dy),
        ]
    };
    let outer = tri(1.0, 0.0);
    p.back(m, &outer);
    m.glow(Glow::Sign, 0.0, |m| p.poly(m, &outer, 0.0, palette::SIGN_RED));
    p.poly(m, &tri(0.64, -0.015), 1.0, palette::SIGN_WHITE);
}

/// Priority road: a yellow diamond in a white rim with a thin black line between.
pub fn priority_road(m: &mut MeshBuilder, p: &Plate) {
    let diamond = |r: f32| {
        [
            Vec2::new(0.0, -r),
            Vec2::new(r, 0.0),
            Vec2::new(0.0, r),
            Vec2::new(-r, 0.0),
        ]
    };
    p.back(m, &diamond(0.4));
    p.poly(m, &diamond(0.4), 0.0, palette::SIGN_WHITE);
    p.poly(m, &diamond(0.31), 1.0, palette::SIGN_BLACK);
    p.poly(m, &diamond(0.28), 2.0, palette::SIGN_YELLOW);
}

/// The 30 zone: a white board, a red ring with a black "30" in it and "ZONE" beneath.
pub fn zone_30(m: &mut MeshBuilder, p: &Plate) {
    let board = rect(Vec2::ZERO, 0.62, 0.78);
    p.back(m, &board);
    p.poly(m, &board, 0.0, palette::SIGN_WHITE);
    let c = Vec2::new(0.0, 0.08);
    m.glow(Glow::Sign, 0.0, |m| p.ring(m, c, 0.2, 0.26, 12, 1.0, palette::SIGN_RED));
    p.text(m, c, 0.17, 0.3, "30", 1.0, palette::SIGN_BLACK);
    p.text(m, Vec2::new(0.0, -0.28), 0.1, 0.5, "ZONE", 1.0, palette::SIGN_BLACK);
}

/// A walking figure `h` tall standing at `foot` in the plate (head, body, legs apart).
fn figure(m: &mut MeshBuilder, p: &Plate, foot: Vec2, h: f32, layer: f32, col: Color) {
    let k = h / 0.3;
    let leg = |dx: f32| {
        [
            foot + Vec2::new(dx - 0.012, 0.0) * k,
            foot + Vec2::new(dx + 0.012, 0.0) * k,
            foot + Vec2::new(0.012, 0.13) * k,
            foot + Vec2::new(-0.012, 0.13) * k,
        ]
    };
    p.poly(m, &leg(-0.035), layer, col);
    p.poly(m, &leg(0.035), layer, col);
    p.poly(
        m,
        &rect(foot + Vec2::new(0.0, 0.19) * k, 0.06 * k, 0.12 * k),
        layer,
        col,
    );
    p.poly(m, &circle(foot + Vec2::new(0.0, 0.27) * k, 0.03 * k, 6), layer, col);
}

/// The pedestrian zone: a white board with a blue disc (an adult and a child walking) and "ZONE" beneath.
pub fn pedestrian_zone(m: &mut MeshBuilder, p: &Plate) {
    let board = rect(Vec2::ZERO, 0.62, 0.78);
    p.back(m, &board);
    p.poly(m, &board, 0.0, palette::SIGN_WHITE);
    let c = Vec2::new(0.0, 0.08);
    p.poly(m, &circle(c, 0.26, 12), 1.0, palette::SIGN_BLUE);
    figure(m, p, c + Vec2::new(-0.06, -0.17), 0.32, 2.0, palette::SIGN_WHITE);
    figure(m, p, c + Vec2::new(0.09, -0.17), 0.21, 2.0, palette::SIGN_WHITE);
    p.text(m, Vec2::new(0.0, -0.28), 0.1, 0.5, "ZONE", 1.0, palette::SIGN_BLACK);
}

/// Parking: a blue square with a white rim and a white "P".
pub fn parking(m: &mut MeshBuilder, p: &Plate) {
    let board = rect(Vec2::ZERO, 0.56, 0.56);
    p.back(m, &board);
    p.poly(m, &board, 0.0, palette::SIGN_WHITE);
    p.poly(m, &rect(Vec2::ZERO, 0.5, 0.5), 1.0, palette::SIGN_BLUE);
    p.text(m, Vec2::new(0.02, 0.0), 0.36, 0.4, "P", 2.0, palette::SIGN_WHITE);
}

/// A bus stop: a yellow disc with a green rim and a green "H", on a white board for the timetable below.
pub fn bus_stop(m: &mut MeshBuilder, p: &Plate) {
    let c = Vec2::new(0.0, 0.35);
    p.back(m, &circle(c, 0.3, 12));
    p.poly(m, &circle(c, 0.3, 12), 0.0, palette::BUS_GREEN);
    p.poly(m, &circle(c, 0.25, 12), 1.0, palette::SIGN_YELLOW);
    p.text(m, c, 0.28, 0.3, "H", 2.0, palette::BUS_GREEN);
    let table = rect(Vec2::new(0.0, -0.25), 0.36, 0.5);
    p.back(m, &table);
    p.poly(m, &table, 0.0, palette::SIGN_WHITE);
    for k in 0..4 {
        let y = -0.08 - k as f32 * 0.1;
        p.poly(m, &rect(Vec2::new(0.0, y), 0.26, 0.03), 1.0, palette::SIGN_BACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_faces_its_reader_and_has_a_back() {
        let face = Vec2::new(0.6, 0.8);
        let f = Vec3::new(face.x, 0.0, face.y);
        let signs: [fn(&mut MeshBuilder, &Plate); 6] =
            [give_way, priority_road, zone_30, pedestrian_zone, parking, bus_stop];
        for draw in signs {
            let mut m = MeshBuilder::new();
            draw(&mut m, &Plate::new(Vec3::new(10.0, 2.0, 5.0), face));
            assert!(m.triangle_count() > 2);
            let (mut front, mut back) = (0, 0);
            for n in &m.nrm {
                let d = Vec3::from(*n).dot(f);
                assert!(d.abs() > 0.99, "a sign is flat in its plate: {n:?}");
                if d > 0.0 {
                    front += 1;
                } else {
                    back += 1;
                }
            }
            assert!(front > back && back > 0);
        }
    }
}

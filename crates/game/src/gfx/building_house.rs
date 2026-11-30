//! The houses zone's houses: detached houses and semi-detached pairs, as
//! at the edge of a German town with touches from its neighbours. White or
//! light render (some pale pastel, a few in brick), red or brown tiled
//! roofs at 40-52°, roof windows set in the slope, dormers on some, a
//! garage or carport beside the house, a low wall or hedge along the
//! street, a paved path to the door, a shed behind on a deep lot.
//!
//! Better houses differ by level:
//! * level 1: a one-and-a-half-storey house (one floor and a knee wall,
//!   rooms in the steep roof lit by roof windows and the gables);
//! * level 2: two storeys with a garage (a carport on a shallow lot);
//! * level 3: a larger two-storey house with dormers or a cross gable and
//!   a carport.
//!
//! A semi-detached lot draws the pair (a row of four on a wide lot at
//! level 1), each half with its own door, path, colour and boundary.
//!
//! Everything stays inside the lot (issue #89): bodies keep clear of the
//! lot's edges by more than their eaves, and trees are sized and placed by
//! the reach of their crowns ([`tree_in`]). See `building_gen` for the frame
//! and the levels of detail.

use bevy::prelude::*;

use super::building_gen::{
    Face, Rect, Roof, Win, body, chimney_c, flat_patch, hedge, lot_ground, pitched, spread, wrand,
};
use super::lot_props;
use super::mesh_util::{Glow, MeshBuilder};
use super::noise::Stream;
use super::palette::{self, mix, shade};
use super::props;

/// Storey height of a house, metres.
const SH: f32 = 2.75;
/// Ground floor above the garden.
const FLOOR: f32 = 0.35;
/// Eaves overhang of a house roof.
const OVER: f32 = 0.4;
/// Highest ridge of a house.
const MAX_RIDGE: f32 = 10.2;
/// Height of a garage or carport.
const GARAGE_H: f32 = 2.65;

/// The look of one house (or one half of a pair).
#[derive(Debug, Clone, Copy)]
pub(super) struct Look {
    pub wall: Color,
    /// Brick (else render).
    pub brick: bool,
    pub roof: Color,
    pub frame: Color,
    pub door: Color,
    /// Shutters (a rare accent from the neighbours).
    pub shutters: Option<Color>,
    /// Glazing bars.
    pub bars: u8,
}

impl Look {
    fn finish(&self) -> Option<Glow> {
        self.brick.then_some(Glow::Brick)
    }

    fn win(&self, fine: bool) -> Win {
        Win {
            frame: self.frame,
            glass: palette::WINDOW,
            sill: fine.then_some(if self.brick {
                palette::STONE
            } else {
                shade(self.wall, 0.9)
            }),
            bars: self.bars,
            shutters: self.shutters,
        }
    }
}

/// A house's look: mostly white render, some pale pastel, a few in brick.
pub(super) fn look(rng: &mut Stream) -> Look {
    let k = rng.below(20);
    let wall = match k {
        0..=10 => rng.pick(&palette::EDGE_WHITES),
        11..=17 => rng.pick(&palette::EDGE_PASTELS),
        _ => rng.pick(&palette::EDGE_BRICKS),
    };
    let frame = if rng.chance(0.7) {
        palette::WINDOW_FRAME
    } else {
        palette::ANTHRACITE
    };
    let door = rng.pick(&[
        palette::ANTHRACITE,
        palette::DOORS[0],
        palette::DOORS[1],
        palette::DOORS[2],
        palette::DOORS[3],
        palette::DOORS[4],
        Color::srgb_u32(0x8A6A4A),
    ]);
    let shutters = rng.chance(0.1);
    let shutter = rng.pick(&palette::SHUTTERS);
    Look {
        wall,
        brick: k >= 18,
        roof: rng.pick(&palette::EDGE_ROOFS),
        frame,
        door,
        shutters: shutters.then_some(shutter),
        bars: [0, 0, 1, 4][rng.below(4) as usize],
    }
}

fn lawn(rng: &mut Stream) -> Color {
    mix(palette::GRASS_LIGHT, palette::GRASS, rng.range(0.0, 0.6))
}

// ------------------------------------------------------------ parts

/// A window with a roller blind part way down on some (near).
fn window(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, w: f32, h: f32, win: &Win) {
    f.window_s(m, a, b, w, h, win);
    m.fine_only(|m| {
        let r = wrand(f.at(a, b + 0.3, 0.0));
        if r < 0.35 {
            let down = h * (0.15 + r * 1.6).min(0.85);
            let blind = Color::srgb_u32(if r < 0.17 { 0x8E9296 } else { 0xD8D4CA });
            f.rect(m, a - w * 0.5, a + w * 0.5, b + h - down, b + h, 0.05, blind);
            let mut y = b + h - down + 0.12;
            while y < b + h - 0.04 {
                f.rect(m, a - w * 0.5, a + w * 0.5, y, y + 0.02, 0.052, shade(blind, 0.8));
                y += 0.14;
            }
        }
    });
}

/// What the walls of a house carry.
struct Walls {
    storeys: u32,
    /// Knee wall above the top floor (a living attic).
    knee: f32,
    /// Front door at this distance along the front.
    door: Option<f32>,
    /// Faces with windows (front, right, back, left).
    faces: [bool; 4],
    /// The gables (attic windows): the sides when the ridge runs along x,
    /// else the front and back.
    along_x: bool,
    /// Ridge rise (for fitting attic windows into the gables).
    rise: f32,
}

/// The walls of a house over `r`: plinth, render or brick, windows on
/// every storey and in the gables, the door. Returns the eave height.
fn walls(m: &mut MeshBuilder, r: Rect, look: &Look, w: &Walls) -> f32 {
    let eave = FLOOR + w.storeys as f32 * SH + w.knee;
    body(m, r, 0.0, eave, look.wall, look.wall, look.finish());
    let faces = Face::of(r, 0.0);
    let win = look.win(m.fine);
    let plinth = if look.brick {
        shade(look.wall, 0.75)
    } else {
        palette::PLINTH
    };
    for (fi, f) in faces.iter().enumerate() {
        // Plinth band (not far).
        if !m.lod {
            f.rect(m, -0.02, f.width + 0.02, 0.0, FLOOR + 0.12, 0.02, plinth);
        }
        // The distant model keeps the windows of the front and back.
        if !w.faces[fi] || (m.lod && fi % 2 == 1) {
            continue;
        }
        let per = (((f.width - 0.8) / 2.3).round() as usize).clamp(1, 4);
        for s in 0..w.storeys {
            let base = FLOOR + s as f32 * SH + 0.9;
            for (k, a) in spread(f.width, per).into_iter().enumerate() {
                if fi == 0 && s == 0 && w.door.is_some_and(|d| (a - d).abs() < 1.25) {
                    continue;
                }
                // A garden door at the back of the ground floor.
                if fi == 2 && s == 0 && k == per / 2 {
                    window(m, f, a, FLOOR + 0.05, 1.0, 2.05, &win);
                    continue;
                }
                window(m, f, a, base, 1.0, 1.25, &win);
            }
        }
        // Attic windows in the gables.
        let gable = if w.along_x { fi % 2 == 1 } else { fi % 2 == 0 };
        if gable && w.rise > 1.6 {
            let floor = FLOOR + w.storeys as f32 * SH;
            let (b, h) = (floor + 0.85, 1.05);
            // Half the gable's width at the window head.
            let half = f.width * 0.5 * (1.0 - (b + h + 0.2 - eave).max(0.0) / w.rise);
            let n = if half > 2.1 { 2 } else { usize::from(half > 0.7) };
            for a in spread(1.6 * n as f32, n) {
                window(m, f, f.width * 0.5 - 0.8 * n as f32 + a, b, 0.9, h, &win);
            }
        }
    }
    if let Some(a) = w.door {
        let f = faces[0];
        f.door(m, a, FLOOR, 1.0, 2.15, look.frame, look.door, palette::PAVERS);
    }
    eave
}

/// A tiled roof over `r` from `eave`: gabled, its ridge along x (eaves to
/// the street) or along z (gable to the street).
fn roof(m: &mut MeshBuilder, r: Rect, eave: f32, rise: f32, along_x: bool, look: &Look) {
    pitched(
        m,
        r,
        eave,
        rise,
        &Roof {
            along_x,
            hip: false,
            over: OVER,
            color: look.roof,
            wall: look.wall,
            finish: Glow::Roof,
        },
    );
}

/// The slope frame of a gabled roof over `r`: maps (along the ridge,
/// across, height) to the lot.
#[derive(Clone, Copy)]
struct Slope {
    r: Rect,
    eave: f32,
    rise: f32,
    along_x: bool,
}

impl Slope {
    fn half(&self) -> f32 {
        if self.along_x {
            self.r.d() * 0.5
        } else {
            self.r.w() * 0.5
        }
    }

    fn p(&self, a: f32, b: f32, y: f32) -> Vec3 {
        if self.along_x {
            Vec3::new(a, y, b)
        } else {
            Vec3::new(b, y, a)
        }
    }

    fn cb(&self) -> f32 {
        if self.along_x { self.r.cz() } else { self.r.cx() }
    }

    /// Across-coordinate of the slope on `side` (+1 front or right) at
    /// `t` of the way from the eave (0) to the ridge (1).
    fn b_at(&self, side: f32, t: f32) -> f32 {
        self.cb() + side * self.half() * (1.0 - t)
    }

    /// Unit vector up the slope and the slope's outward normal.
    fn axes(&self, side: f32) -> (Vec3, Vec3) {
        let (h, r) = (self.half(), self.rise);
        let up = self.p(0.0, -side * h, r).normalize();
        let n = self.p(0.0, side * r, h).normalize();
        (up, n)
    }

    fn along(&self) -> Vec3 {
        if self.along_x { Vec3::X } else { Vec3::Z }
    }
}

/// A roof window set in the slope on `side` at `a` along the ridge, `t` of
/// the way up: glass in a dark frame, lit at night.
fn roof_window(m: &mut MeshBuilder, s: &Slope, side: f32, a: f32, t: f32, w: f32, l: f32) {
    if m.lod {
        return;
    }
    let (up, n) = s.axes(side);
    let c = s.p(a, s.b_at(side, t), s.eave + s.rise * t);
    let u = s.along();
    let quad = |w: f32, l: f32, off: f32| {
        let c = c + n * off;
        [
            c - u * w * 0.5 - up * l * 0.5,
            c + u * w * 0.5 - up * l * 0.5,
            c + u * w * 0.5 + up * l * 0.5,
            c - u * w * 0.5 + up * l * 0.5,
        ]
    };
    let glass = mix(palette::WINDOW, palette::ANTHRACITE, 0.3);
    let lit = wrand(c);
    if m.fine {
        m.quad_facing(quad(w + 0.14, l + 0.14, 0.06), n, palette::ANTHRACITE);
        m.glow(Glow::Window, lit, |m| m.quad_facing(quad(w, l, 0.08), n, glass));
        // Flashing along the top.
        let top = quad(w + 0.2, 0.08, 0.07);
        let shift = up * (l * 0.5 + 0.1);
        m.quad_facing(top.map(|p| p + shift), n, shade(palette::ANTHRACITE, 1.3));
    } else {
        m.glow(Glow::Window, lit, |m| {
            m.quad_facing(quad(w + 0.1, l + 0.1, 0.06), n, mix(glass, palette::ANTHRACITE, 0.35))
        });
    }
}

/// A shed dormer on the front slope of a roof with its ridge along x,
/// centred at `x`, `w` wide: a rendered front with a window under a
/// shallow roof that runs back into the main slope.
fn shed_dormer(m: &mut MeshBuilder, s: &Slope, x: f32, w: f32, look: &Look) {
    let k = 0.28;
    let zf = s.b_at(1.0, k);
    let y0 = s.eave + s.rise * k;
    let ridge = s.eave + s.rise;
    let h = (1.45f32).min(ridge - y0 - 0.55);
    if h < 0.9 {
        return;
    }
    let y1 = y0 + h;
    // The dormer's roof meets the main slope 0.3 m above its front edge.
    let t_back = (y1 + 0.3 - s.eave) / s.rise;
    let zb = s.b_at(1.0, t_back);
    let (x0, x1) = (x - w * 0.5, x + w * 0.5);
    let wall = look.wall;
    // Front and cheeks.
    m.quad_facing(
        [
            Vec3::new(x0, y0 - 0.15, zf),
            Vec3::new(x1, y0 - 0.15, zf),
            Vec3::new(x1, y1, zf),
            Vec3::new(x0, y1, zf),
        ],
        Vec3::Z,
        wall,
    );
    for (xx, n) in [(x0, -Vec3::X), (x1, Vec3::X)] {
        m.tri_facing(
            Vec3::new(xx, y0 - 0.15, zf),
            Vec3::new(xx, y1, zf),
            Vec3::new(xx, y1 + 0.3, zb),
            n,
            shade(wall, 0.92),
        );
    }
    // Roof: a little overhang at the front and sides.
    let o = 0.18;
    let roof = [
        Vec3::new(x0 - o, y1 + 0.02, zf + o),
        Vec3::new(x1 + o, y1 + 0.02, zf + o),
        Vec3::new(x1 + o, y1 + 0.34, zb),
        Vec3::new(x0 - o, y1 + 0.34, zb),
    ];
    let n = (roof[1] - roof[0]).cross(roof[3] - roof[0]).normalize();
    m.surface(Glow::Roof, |m| m.quad_facing(roof, n, look.roof));
    if !m.lod {
        m.quad_facing(
            [
                Vec3::new(x0 - o, y1 - 0.1, zf + o),
                Vec3::new(x1 + o, y1 - 0.1, zf + o),
                Vec3::new(x1 + o, y1 + 0.02, zf + o),
                Vec3::new(x0 - o, y1 + 0.02, zf + o),
            ],
            Vec3::Z,
            shade(look.roof, 0.7),
        );
    }
    let f = Face {
        origin: Vec3::new(x0, 0.0, zf),
        u: Vec3::X,
        n: Vec3::Z,
        width: w,
    };
    let mut win = look.win(m.fine);
    win.shutters = None;
    win.sill = None;
    let ww = (w - 0.6).clamp(0.8, 2.2);
    window(m, &f, w * 0.5, y0 + 0.25, ww, h - 0.5, &win);
}

/// A cross gable on the front of a house whose ridge runs along x: a bay
/// that rises through the eave with its own gable to the street, its roof
/// running back into the main slope. Returns its rect.
#[allow(clippy::too_many_arguments)]
fn cross_gable(m: &mut MeshBuilder, s: &Slope, eave: f32, x: f32, w: f32, proj: f32, look: &Look, pitch: f32) -> Rect {
    let r = s.r;
    let wrise = w * 0.5 * pitch;
    // Buried far enough in the main roof that its ridge meets the slope.
    let depth = (wrise / s.rise * s.half() + 0.4).min(r.d() * 0.5);
    let g = Rect {
        x0: x - w * 0.5,
        x1: x + w * 0.5,
        z0: r.z1 - depth,
        z1: r.z1 + proj,
    };
    body(m, g, 0.0, eave, look.wall, look.wall, look.finish());
    if !m.lod {
        let f = Face::of(g, 0.0)[0];
        let plinth = if look.brick {
            shade(look.wall, 0.75)
        } else {
            palette::PLINTH
        };
        f.rect(m, -0.02, f.width + 0.02, 0.0, FLOOR + 0.12, 0.02, plinth);
    }
    pitched(
        m,
        g,
        eave,
        wrise,
        &Roof {
            along_x: false,
            hip: false,
            over: 0.3,
            color: look.roof,
            wall: look.wall,
            finish: Glow::Roof,
        },
    );
    g
}

/// A chimney stack (a plain box in the distant model).
fn chimney(m: &mut MeshBuilder, x: f32, z: f32, y0: f32, y1: f32, col: Color, pots: u32) {
    if m.lod {
        let hw = 0.24 + 0.17 * (pots - 1) as f32;
        m.cuboid(Vec3::new(x - hw, y0, z - 0.3), Vec3::new(x + hw, y1, z + 0.3), col);
    } else {
        chimney_c(m, x, z, y0, y1, col, pots);
    }
}

/// A garage on `r` (front towards +z): rendered walls, a flat roof with
/// a fascia, a sectional door.
fn garage(m: &mut MeshBuilder, r: Rect, look: &Look) {
    let wall = if look.brick {
        look.wall
    } else {
        mix(look.wall, palette::EDGE_WHITES[1], 0.5)
    };
    if m.lod {
        body(m, r, 0.0, GARAGE_H + 0.18, wall, palette::ROOF_FLAT, None);
    } else {
        body(m, r, 0.0, GARAGE_H, wall, wall, look.finish());
        m.cuboid2(
            Vec3::new(r.x0 - 0.06, GARAGE_H, r.z0 - 0.06),
            Vec3::new(r.x1 + 0.06, GARAGE_H + 0.18, r.z1 + 0.06),
            shade(palette::ANTHRACITE, 1.2),
            palette::ROOF_FLAT,
        );
    }
    let f = Face::of(r, 0.0)[0];
    let door = if look.frame == palette::ANTHRACITE {
        palette::ANTHRACITE
    } else {
        Color::srgb_u32(0xE4E2DC)
    };
    f.rect(m, 0.2, f.width - 0.2, 0.0, 2.15, 0.03, door);
    m.fine_only(|m| {
        let mut y = 0.45;
        while y < 2.1 {
            f.rect(m, 0.2, f.width - 0.2, y, y + 0.025, 0.035, shade(door, 0.8));
            y += 0.45;
        }
        f.rect(
            m,
            f.width * 0.5 - 0.15,
            f.width * 0.5 + 0.15,
            0.25,
            0.3,
            0.04,
            palette::METAL_DARK,
        );
    });
}

/// A carport on `r`: a flat roof on posts (on the open side; `wall_side`
/// -1 / +1 leans on a wall at x0 / x1, 0 stands free).
fn carport(m: &mut MeshBuilder, r: Rect, wall_side: i32, timber: bool) {
    let post = if timber {
        Color::srgb_u32(0x8A6A4A)
    } else {
        palette::ANTHRACITE
    };
    let xs: &[f32] = match wall_side {
        -1 => &[r.x1 - 0.08],
        1 => &[r.x0 + 0.08],
        _ => &[r.x0 + 0.08, r.x1 - 0.08],
    };
    if !m.lod {
        for &x in xs {
            for z in [r.z0 + 0.15, r.z1 - 0.15] {
                m.cuboid(
                    Vec3::new(x - 0.07, 0.0, z - 0.07),
                    Vec3::new(x + 0.07, GARAGE_H - 0.1, z + 0.07),
                    post,
                );
            }
        }
    }
    m.cuboid2(
        Vec3::new(r.x0, GARAGE_H - 0.1, r.z0),
        Vec3::new(r.x1, GARAGE_H + 0.12, r.z1),
        post,
        if timber {
            shade(palette::ROOF_FLAT, 0.9)
        } else {
            palette::ROOF_FLAT
        },
    );
    m.fine_only(|m| {
        // A store at the back.
        m.cuboid2(
            Vec3::new(r.x0 + 0.1, 0.0, r.z0 + 0.1),
            Vec3::new(r.x1 - 0.1, 2.0, r.z0 + 0.9),
            shade(post, 1.15),
            shade(post, 1.3),
        );
    });
}

/// A garden tree or shrub near `p`, kept inside `lot`: its crown's reach
/// is known before it is drawn, so it is moved in from the edges or made
/// smaller until it fits (the cause of issue #89: crowns placed at fixed
/// spots near the edge reached up to 1.4 m past the lot). Always draws
/// the same numbers.
pub(super) fn tree_in(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, p: Vec2, size: f32) {
    let canopy = rng.pick(&palette::CANOPIES);
    let kind = rng.below(5);
    let mut s = size * rng.range(0.8, 1.1);
    let yaw = rng.range(0.0, 6.0);
    // Reach of the crown per unit of size (lumpy crowns up to 14 % more).
    let per = match kind {
        3 => 2.05,
        4 => 0.8 * 1.8,
        _ => match props::species_of(yaw) {
            1 | 2 => 1.5 * 1.14,
            3 => 3.0 * 1.14,
            _ => 2.3 * 1.14,
        },
    } + 0.02;
    let room = (lot.w().min(lot.d()) * 0.5 - 0.1).max(0.0);
    s = s.min(room / per);
    let reach = per * s;
    let c = Vec2::new(
        p.x.clamp(lot.x0 + reach, lot.x1 - reach),
        p.y.clamp(lot.z0 + reach, lot.z1 - reach),
    );
    if s < 0.25 {
        return;
    }
    let base = Vec3::new(c.x, 0.0, c.y);
    match kind {
        4 => props::bush(m, base, s * 1.8, shade(canopy, 1.05), yaw),
        // The distant model: a cheaper crown of the same reach.
        3 if m.lod => m.cone(base + Vec3::Y * 0.6 * s, 1.8 * s, 4.6 * s, 5, canopy, 0.0),
        _ if m.lod => props::round_tree_far(m, base, s, canopy, yaw),
        _ => props::garden_tree(m, base, s, canopy, yaw, kind),
    }
}

/// A columnar conifer (thuja, cypress) in a front garden: a few cones.
fn column(m: &mut MeshBuilder, p: Vec2, h: f32) {
    let c = Color::srgb_u32(0x3E6B3A);
    let base = Vec3::new(p.x, 0.0, p.y);
    m.detail_only(|m| m.cone(base + Vec3::Y * 0.2, 0.42, h, 6, c, 0.1));
    m.fine_only(|m| m.cone(base + Vec3::Y * h * 0.35, 0.36, h * 0.7, 6, shade(c, 1.1), 0.6));
}

/// How a front garden meets the street.
#[derive(Clone, Copy, PartialEq)]
enum Boundary {
    Hedge,
    /// A low rendered wall with a coping.
    Wall,
    /// The wall with a hedge behind it.
    WallHedge,
    /// A dark metal bar fence on a low base, a hedge behind.
    Bars,
    /// Open lawn to the pavement.
    Open,
}

fn boundary_kind(rng: &mut Stream) -> Boundary {
    match rng.below(20) {
        0..=6 => Boundary::Hedge,
        7..=11 => Boundary::Wall,
        12..=14 => Boundary::WallHedge,
        15..=16 => Boundary::Bars,
        _ => Boundary::Open,
    }
}

/// The boundary along the front of the lot from `x0` to `x1` at `z`, with
/// gaps for the path and drive.
fn front_line(m: &mut MeshBuilder, kind: Boundary, x0: f32, x1: f32, z: f32, gaps: &[(f32, f32)], wall: Color) {
    let mut runs = vec![(x0, x1)];
    for &(g0, g1) in gaps {
        runs = runs
            .into_iter()
            .flat_map(|(a, b)| [(a, b.min(g0)), (a.max(g1), b)])
            .filter(|(a, b)| b - a > 0.35)
            .collect();
    }
    // Too small to read from far away.
    if m.lod {
        return;
    }
    let coping = palette::STONE;
    for (a, b) in runs {
        match kind {
            Boundary::Hedge => hedge(m, Vec2::new(a + 0.22, z), Vec2::new(b - 0.22, z), 0.85),
            Boundary::Wall | Boundary::WallHedge | Boundary::Bars => {
                let h = if kind == Boundary::Bars { 0.3 } else { 0.7 };
                m.cuboid2(
                    Vec3::new(a, 0.0, z - 0.12),
                    Vec3::new(b, h, z + 0.12),
                    wall,
                    shade(wall, 1.04),
                );
                if !m.lod {
                    m.cuboid2(
                        Vec3::new(a - 0.03, h, z - 0.15),
                        Vec3::new(b + 0.03, h + 0.06, z + 0.15),
                        shade(coping, 0.9),
                        coping,
                    );
                }
                if kind == Boundary::Bars && !m.lod {
                    let q = [
                        Vec3::new(a, h + 0.06, z),
                        Vec3::new(b, h + 0.06, z),
                        Vec3::new(b, 1.2, z),
                        Vec3::new(a, 1.2, z),
                    ];
                    m.surface(Glow::Cladding, |m| {
                        m.quad_facing(q, Vec3::Z, palette::ANTHRACITE);
                        m.quad_facing(q, -Vec3::Z, palette::ANTHRACITE);
                    });
                }
                if kind != Boundary::Wall {
                    m.detail_only(|m| {
                        hedge(m, Vec2::new(a + 0.22, z - 0.5), Vec2::new(b - 0.22, z - 0.5), 1.1);
                    });
                }
            }
            Boundary::Open => {
                // A kerb of edging stones (near).
                m.fine_only(|m| {
                    m.cuboid(
                        Vec3::new(a, 0.0, z - 0.05),
                        Vec3::new(b, 0.1, z + 0.05),
                        palette::PAVERS,
                    )
                });
            }
        }
    }
}

/// Bins by the drive or path (near): grey, brown, blue, yellow.
fn bins(m: &mut MeshBuilder, p: Vec2, n: u32) {
    m.fine_only(|m| {
        let cols = [0x4A4E52, 0x6B4A33, 0x2F5FA0, 0xD9B92E];
        for k in 0..n.min(4) {
            let col = Color::srgb_u32(cols[k as usize]);
            let c = Vec3::new(p.x + k as f32 * 0.62, 0.0, p.y);
            m.cuboid2(
                c - Vec3::new(0.28, 0.0, 0.32),
                c + Vec3::new(0.28, 1.0, 0.32),
                col,
                shade(col, 1.15),
            );
        }
    });
}

/// Where a row of `n` bins starts beside a path at `px`, towards `inward`.
fn bins_x(px: f32, inward: f32, n: u32) -> f32 {
    if inward > 0.0 {
        px + 0.9
    } else {
        px - 0.9 - 0.62 * (n.min(4) - 1) as f32
    }
}

/// A letterbox on a post by the gate (near).
fn letterbox(m: &mut MeshBuilder, p: Vec2, color: Color) {
    m.fine_only(|m| {
        let c = Vec3::new(p.x, 0.0, p.y);
        m.cuboid(
            c - Vec3::new(0.03, 0.0, 0.03),
            c + Vec3::new(0.03, 0.95, 0.03),
            palette::METAL_DARK,
        );
        m.cuboid2(
            c + Vec3::new(-0.17, 0.95, -0.12),
            c + Vec3::new(0.17, 1.25, 0.12),
            color,
            shade(color, 1.1),
        );
    });
}

/// A rotary washing line in the garden (near).
fn rotary_line(m: &mut MeshBuilder, p: Vec2) {
    m.fine_only(|m| {
        let c = Vec3::new(p.x, 0.0, p.y);
        m.cylinder(c, 0.03, 1.8, 4, palette::GUARDRAIL, palette::GUARDRAIL);
        for k in 0..4 {
            let a = k as f32 * std::f32::consts::FRAC_PI_2 + 0.4;
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            let tip = c + d * 1.3 + Vec3::Y * 1.75;
            m.cuboid(
                (c + Vec3::Y * 1.75).min(tip) - Vec3::splat(0.015),
                (c + Vec3::Y * 1.8).max(tip) + Vec3::splat(0.015),
                palette::GUARDRAIL,
            );
        }
    });
}

/// A terrace behind the house and what stands in the back garden: a shed,
/// trees, a rotary line, beds. `back` is the garden; `house` the body.
fn back_garden(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, back: Rect, house: Rect) {
    let terrace = rng.chance(0.8);
    let tw = rng.range(2.6, 3.8).min(house.w() - 0.4);
    let shed = rng.chance(0.7);
    let shed_left = rng.chance(0.5);
    let line = rng.chance(0.5);
    let beds = rng.chance(0.4);
    let trees = 1 + rng.below(2);
    if back.d() < 2.0 {
        return;
    }
    if terrace {
        let x0 = house.cx() - tw * 0.5;
        let z1 = house.z0 - 0.02;
        let z0 = z1 - back.d().min(2.6);
        lot_props::patch(m, x0, z0, x0 + tw, z1, 0.05, palette::PAVERS);
        m.fine_only(|m| {
            // A table and two chairs.
            let c = Vec3::new(x0 + tw * 0.5, 0.0, (z0 + z1) * 0.5);
            m.cylinder(c, 0.04, 0.72, 4, palette::METAL_DARK, palette::METAL_DARK);
            m.cylinder(
                c + Vec3::Y * 0.72,
                0.45,
                0.04,
                8,
                palette::WINDOW_FRAME,
                palette::WINDOW_FRAME,
            );
            for dx in [-0.75, 0.75] {
                m.cuboid(
                    c + Vec3::new(dx - 0.2, 0.0, -0.2),
                    c + Vec3::new(dx + 0.2, 0.45, 0.2),
                    palette::ANTHRACITE,
                );
            }
        });
    }
    if back.d() < 4.5 {
        return;
    }
    if shed {
        let x = if shed_left { back.x0 + 1.45 } else { back.x1 - 1.45 };
        m.detail_only(|m| lot_props::shed(m, rng, Vec2::new(x, back.z0 + 1.25), 1.0));
    } else {
        rng.next_u32();
        rng.f();
        rng.f();
    }
    if line && back.w() > 3.0 {
        let x = (back.cx() + if shed_left { 1.2 } else { -1.2 }).clamp(back.x0 + 1.4, back.x1 - 1.4);
        rotary_line(m, Vec2::new(x, back.z0 + back.d() * 0.45));
    }
    if beds && back.w() > 6.0 {
        let x0 = if shed_left { back.x1 - 3.0 } else { back.x0 + 0.3 };
        m.detail_only(|m| lot_props::veg_beds(m, rng, x0, back.z0 + 0.4, x0 + 2.6, back.z0 + 2.4));
    }
    for k in 0..trees {
        let x = if (k == 0) == shed_left {
            back.x1 - 1.5
        } else {
            back.x0 + 1.5
        };
        tree_in(m, rng, lot, Vec2::new(x, back.z0 + 1.2 + k as f32 * 0.8), 0.75);
    }
}

// ------------------------------------------------------------ detached

/// What stands beside a house.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Nothing,
    /// An open parking pad.
    Pad,
    Garage,
    Carport,
}

/// A detached house of `level` on `lot` (see the module).
pub(super) fn detached(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, level: u8) {
    let level = level.clamp(1, 3);
    lot_ground(m, lot, lawn(rng));
    let look = look(rng);
    let wide = lot.w() > 12.0;
    let deep = lot.d() > 12.0;
    // Draws, the same at every level of detail.
    let gable_street = rng.chance(match level {
        1 => 0.35,
        2 => 0.2,
        _ => 0.1,
    });
    let pitch_deg = match level {
        1 => rng.range(45.0, 52.0),
        2 => rng.range(38.0, 45.0),
        _ => rng.range(40.0, 47.0),
    };
    let pitch = pitch_deg.to_radians().tan();
    let knee = match level {
        1 => rng.range(0.7, 1.05),
        2 => rng.range(0.15, 0.4),
        _ => rng.range(0.35, 0.7),
    };
    let beside_roll = rng.f();
    let beside = match level {
        // (As many level-1 houses have a space of their own as had one before
        // the houses differed by level: about two in three on a narrow lot,
        // seven in eight on a wide one; the sim parks their cars there.)
        1 if wide && beside_roll < 0.5 => Beside::Carport,
        1 if beside_roll < if wide { 0.875 } else { 0.66 } => Beside::Pad,
        1 => Beside::Nothing,
        2 if deep || wide => Beside::Garage,
        2 => Beside::Carport,
        _ if wide && beside_roll < 0.3 => Beside::Garage,
        _ => Beside::Carport,
    };
    let left = rng.chance(0.5);
    let front_yard = match level {
        1 => rng.range(2.2, 3.0),
        2 => rng.range(2.6, 3.6),
        _ => rng.range(3.0, 4.2),
    }
    .min(lot.d() * 0.3);
    let hd_want = match level {
        1 => rng.range(7.2, 8.6),
        2 => rng.range(7.6, 9.0),
        _ => rng.range(8.6, 10.2),
    };
    let hw_want = match level {
        1 => rng.range(7.0, 8.6),
        2 => rng.range(7.6, 9.4),
        _ => rng.range(9.6, 11.6),
    };
    let side_w = rng.range(2.8, 3.2);
    let dormers = level == 3 && rng.chance(0.65);
    let cross = level >= 2 && !dormers && rng.chance(if level == 3 { 0.9 } else { 0.25 });
    let skylights = match level {
        1 => 1 + rng.below(2),
        2 => rng.below(3),
        _ => rng.below(2),
    };
    let dormer1 = level == 1 && rng.chance(0.3);
    let stack = rng.chance(0.4);
    let solar = rng.chance(0.2);
    let canopy = rng.chance(0.55);
    let boundary = boundary_kind(rng);
    let thuja = rng.chance(0.35);
    let front_tree = rng.chance(0.4);
    let timber = rng.chance(0.4);

    // Layout across: the house, and beside it (on the side `left`) the
    // garage, carport or pad against the lot's edge.
    let edge = 0.5;
    let has_side = beside != Beside::Nothing;
    let sw = if has_side { side_w.min(lot.w() * 0.36) } else { 0.0 };
    let room = lot.w() - 2.0 * edge - if has_side { sw + 0.15 - edge + 0.1 } else { 0.0 };
    let hw = hw_want.min(room);
    let hd = hd_want.min(lot.d() - front_yard - 0.6);
    let x0 = if !has_side {
        lot.cx() - hw * 0.5
    } else if left {
        lot.x1 - edge - hw
    } else {
        lot.x0 + edge
    };
    let house = Rect {
        x0,
        x1: x0 + hw,
        z0: lot.z1 - front_yard - hd,
        z1: lot.z1 - front_yard,
    };
    // The side strip (garage, carport or pad) at the lot's edge.
    let (sx0, sx1) = if left {
        (lot.x0 + 0.1, lot.x0 + 0.1 + sw)
    } else {
        (lot.x1 - 0.1 - sw, lot.x1 - 0.1)
    };
    let along_x = !gable_street;
    let span = if along_x { hd } else { hw };
    let storeys = if level == 1 { 1 } else { 2 };
    // Houses stay under about 11 m to the ridge (a wide gable flattens).
    let rise = (span * 0.5 * pitch).min(MAX_RIDGE - (FLOOR + storeys as f32 * SH + knee));
    // The door: on the side of the front towards the garage, or by
    // chance.
    let door = if has_side {
        if left { 1.1 } else { hw - 1.1 }
    } else {
        hw * if left { 0.3 } else { 0.7 }
    };
    let eave = walls(
        m,
        house,
        &look,
        &Walls {
            storeys,
            knee,
            door: Some(door),
            faces: [true; 4],
            along_x,
            rise,
        },
    );
    let slope = Slope {
        r: house,
        eave,
        rise,
        along_x,
    };
    roof(m, house, eave, rise, along_x, &look);
    // A cross gable away from the door, or dormers, on the front slope.
    let mut used_front = Vec::new();
    if along_x && cross && hw > 7.0 {
        let gw = (hw * 0.38).clamp(2.8, 4.0);
        let gx = if door < hw * 0.5 {
            house.x1 - gw * 0.5 - 0.8
        } else {
            house.x0 + gw * 0.5 + 0.8
        };
        let g = cross_gable(m, &slope, eave, gx, gw, 0.6, &look, pitch * 1.05);
        // Its windows: two storeys and the gable.
        let f = Face::of(g, 0.0)[0];
        let win = look.win(m.fine);
        for s in 0..storeys {
            window(m, &f, f.width * 0.5, FLOOR + s as f32 * SH + 0.9, 1.4, 1.25, &win);
        }
        window(m, &f, f.width * 0.5, eave + 0.15, 0.8, 0.9, &win);
        used_front.push((g.x0 - 0.3, g.x1 + 0.3));
    } else if along_x && (dormers || dormer1) {
        let n = if hw > 9.0 && dormers { 2 } else { 1 };
        let w = if n == 2 { 2.2 } else { (hw * 0.4).clamp(2.0, 3.2) };
        for a in spread(hw - 1.6, n) {
            let x = house.x0 + 0.8 + a;
            shed_dormer(m, &slope, x, w, &look);
            used_front.push((x - w * 0.5 - 0.3, x + w * 0.5 + 0.3));
        }
    }
    // Roof windows on the front slope (eaves to the street) or the right
    // slope (gable to the street), clear of dormers.
    let (rw, rl) = (0.78, 1.18);
    let along_len = if along_x { hw } else { hd };
    let start = if along_x { house.x0 } else { house.z0 };
    let mut placed = 0;
    for k in 0..4 {
        if placed >= skylights {
            break;
        }
        let a = start + along_len * (0.2 + 0.6 * k as f32 / 3.0);
        if used_front.iter().any(|&(u0, u1)| a > u0 - 0.5 && a < u1 + 0.5) {
            continue;
        }
        roof_window(m, &slope, 1.0, a, if level == 1 { 0.32 } else { 0.4 }, rw, rl);
        placed += 1;
    }
    // A roof window or two on the back slope.
    roof_window(m, &slope, -1.0, start + along_len * 0.35, 0.4, rw, rl);
    if solar && along_x {
        // Panels on the back slope.
        let (up, n) = slope.axes(-1.0);
        let e = Vec3::new(house.x0 + hw * 0.3, eave + rise * 0.12 + 0.05, slope.b_at(-1.0, 0.12));
        m.detail_only(|m| {
            lot_props::solar_panels(m, e, Vec3::X * (hw * 0.4), up * (rise.hypot(hd * 0.5) * 0.55), n);
        });
    }
    if stack {
        // A slim rendered stack near the ridge.
        let x = house.x0 + hw * if door < hw * 0.5 { 0.72 } else { 0.28 };
        let (cx, cz) = if along_x {
            (x, house.cz() - 0.5)
        } else {
            (house.cx() - 0.5, house.z0 + hd * 0.35)
        };
        let col = if look.brick {
            look.wall
        } else {
            mix(look.wall, palette::PLINTH, 0.35)
        };
        chimney(m, cx, cz, eave + rise * 0.6, eave + rise + 0.6, col, 1);
    }
    // A canopy over the door (not far).
    if canopy && !m.lod {
        let f = Face::of(house, 0.0)[0];
        f.slab(
            m,
            door - 0.9,
            door + 0.9,
            FLOOR + 2.4,
            FLOOR + 2.5,
            1.0,
            palette::ANTHRACITE,
            mix(palette::GLASS, palette::WINDOW_FRAME, 0.5),
        );
    }
    // Beside the house.
    let mut gaps = Vec::new();
    let dz1 = lot.z1;
    match beside {
        Beside::Garage => {
            let gd = 6.0f32.min(lot.d() - 0.6);
            // On a deep lot the garage stands back with room for the car in
            // front; else at the front of the house.
            let gz1 = if lot.d() - gd > 6.5 {
                house.z1 - 0.5
            } else {
                lot.z1 - 0.4
            };
            let g = Rect {
                x0: sx0,
                x1: sx1,
                z0: (gz1 - gd).max(lot.z0 + 0.1),
                z1: gz1.min(lot.z1 - 0.3),
            };
            garage(m, g, &look);
            let room = dz1 - g.z1;
            let spot = if room > 5.0 {
                Vec2::new(g.cx(), g.z1 + room * 0.5)
            } else {
                Vec2::new(g.cx(), g.z1 - 2.6)
            };
            m.spots.push((spot, Vec2::Y));
        }
        Beside::Carport => {
            let cd = 5.6f32.min(lot.d() - 0.6);
            let cz1 = (house.z1 + 0.6).min(lot.z1 - 0.2);
            let c = Rect {
                x0: sx0,
                x1: sx1,
                z0: (cz1 - cd).max(lot.z0 + 0.1),
                z1: cz1,
            };
            carport(m, c, if left { 1 } else { -1 }, timber);
            m.spots.push((Vec2::new(c.cx(), c.cz()), Vec2::Y));
        }
        Beside::Pad => {
            let z = (lot.z1 - 2.5).min(house.z1 + 0.5 - 2.3).max(lot.z0 + 2.3);
            m.spots.push((Vec2::new((sx0 + sx1) * 0.5, z), Vec2::Y));
        }
        Beside::Nothing => {}
    }
    if has_side {
        let dz0 = match beside {
            Beside::Pad => (lot.z1 - 5.2).max(lot.z0 + 0.1),
            _ => house.z1 - 0.2,
        };
        lot_props::patch(m, sx0, dz0.min(lot.z1 - 1.0), sx1, lot.z1, 0.045, palette::PAVERS);
        m.driveways.push((sx0, sx1));
        gaps.push((sx0 - 0.1, sx1 + 0.1));
    }
    // The path to the door.
    let px = house.x0 + door;
    flat_patch(
        m,
        Rect {
            x0: px - 0.55,
            x1: px + 0.55,
            z0: house.z1,
            z1: lot.z1,
        },
        0.05,
        palette::PAVERS,
    );
    gaps.push((px - 0.65, px + 0.65));
    front_line(
        m,
        boundary,
        lot.x0 + 0.25,
        lot.x1 - 0.25,
        lot.z1 - 0.3,
        &gaps,
        if look.brick {
            look.wall
        } else {
            mix(look.wall, palette::EDGE_WHITES[0], 0.5)
        },
    );
    // Front garden: a column or two, a small tree or shrub.
    let fz = (house.z1 + lot.z1) * 0.5;
    let free_x = if door < hw * 0.5 {
        house.x1 - 0.9
    } else {
        house.x0 + 0.9
    };
    if thuja && front_yard > 2.4 {
        column(m, Vec2::new(free_x, fz - 0.2), 2.6 + level as f32 * 0.3);
    }
    if front_tree && front_yard > 2.8 {
        tree_in(m, rng, lot, Vec2::new(free_x, fz), 0.45);
    } else {
        rng.f();
        rng.f();
        rng.f();
        rng.f();
    }
    let n = 2 + u32::from(level > 1);
    let inward = if px > lot.cx() { -1.0 } else { 1.0 };
    bins(m, Vec2::new(bins_x(px, inward, n), lot.z1 - 0.95), n);
    letterbox(m, Vec2::new(px - inward * 0.85, lot.z1 - 0.5), look.door);
    // Back garden on a deep lot.
    let back = Rect {
        x0: lot.x0 + 0.4,
        x1: lot.x1 - 0.4,
        z0: lot.z0 + 0.4,
        z1: house.z0 - 0.3,
    };
    back_garden(m, rng, lot, back, house);
    // Downpipes (near).
    super::building_gen::downpipe(m, house.x0 + 0.1, house.z1 + 0.07, eave - 0.1);
    super::building_gen::downpipe(m, house.x1 - 0.1, house.z1 + 0.07, eave - 0.1);
}

// ------------------------------------------------------------ pairs

/// A semi-detached pair of `level` on `lot` (a row of four on a wide
/// level-1 lot), see the module.
pub(super) fn semi(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, level: u8) {
    let level = level.clamp(1, 3);
    lot_ground(m, lot, lawn(rng));
    let wide = lot.w() > 12.0;
    let units: u32 = if wide && level == 1 { 4 } else { 2 };
    let first = look(rng);
    let same = rng.chance(0.6);
    let gable_street = units == 2 && level >= 2 && rng.chance(0.3);
    let pitch_deg = match level {
        1 => rng.range(44.0, 50.0),
        _ => rng.range(38.0, 46.0),
    };
    let pitch = pitch_deg.to_radians().tan();
    let knee = match level {
        1 => rng.range(0.6, 0.95),
        2 => rng.range(0.15, 0.4),
        _ => rng.range(0.35, 0.6),
    };
    let front_yard = rng.range(2.4, 3.4).min(lot.d() * 0.3);
    let hd_want = rng.range(7.4, 9.0);
    let side_room = wide && level >= 2;
    let garages = side_room && rng.chance(0.55);
    let boundary = boundary_kind(rng);
    let own_boundary = rng.chance(0.3);
    let stack = rng.chance(0.3);
    let timber = rng.chance(0.4);
    let dormers = rng.chance(if level == 3 { 0.6 } else { 0.25 }) && level != 2;

    // The pair (or row) across the lot, garages or carports at its ends.
    let edge = 0.5;
    let sw = if side_room { 3.0 } else { 0.0 };
    let x0 = lot.x0 + edge + if side_room { sw + 0.15 - edge + 0.1 } else { 0.0 };
    let x1 = lot.x1 - edge - if side_room { sw + 0.15 - edge + 0.1 } else { 0.0 };
    let hd = hd_want.min(lot.d() - front_yard - 0.6);
    let row = Rect {
        x0,
        x1,
        z0: lot.z1 - front_yard - hd,
        z1: lot.z1 - front_yard,
    };
    let uw = row.w() / units as f32;
    let along_x = !gable_street;
    let span = if along_x { hd } else { row.w() };
    let storeys = if level == 1 { 1 } else { 2 };
    // Houses stay under about 11 m to the ridge (a wide gable flattens).
    let rise = (span * 0.5 * pitch).min(MAX_RIDGE - (FLOOR + storeys as f32 * SH + knee));
    let mut looks = Vec::new();
    let mut eave = 0.0;
    let mut gaps = Vec::new();
    for u in 0..units {
        let mut lk = if u == 0 { first } else { look(rng) };
        if u > 0 {
            lk.roof = first.roof;
            if same {
                lk.wall = first.wall;
                lk.brick = first.brick;
                lk.frame = first.frame;
            }
        }
        let own = if own_boundary { boundary_kind(rng) } else { boundary };
        let ux0 = row.x0 + uw * u as f32;
        let r = Rect {
            x0: ux0,
            x1: ux0 + uw,
            ..row
        };
        // Doors at the outer ends of a pair; along a row, mirrored.
        let door = if u % 2 == 0 {
            (uw * 0.28).max(0.75)
        } else {
            uw - (uw * 0.28).max(0.75)
        };
        let faces = [true, u == units - 1, true, u == 0];
        eave = walls(
            m,
            r,
            &lk,
            &Walls {
                storeys,
                knee,
                door: Some(door),
                faces,
                along_x,
                // A pair's gable spans both halves: its attic windows are
                // set below.
                rise: if along_x { rise } else { 0.0 },
            },
        );
        // The party wall (near): a downpipe.
        if u > 0 {
            super::building_gen::downpipe(m, r.x0, r.z1 + 0.07, eave - 0.1);
        }
        let px = r.x0 + door;
        flat_patch(
            m,
            Rect {
                x0: px - 0.5,
                x1: px + 0.5,
                z0: r.z1,
                z1: lot.z1,
            },
            0.05,
            palette::PAVERS,
        );
        let mut ugaps = vec![(px - 0.6, px + 0.6)];
        if !side_room && units == 2 && uw > 3.0 {
            // A parking pad in front of each half (no room beside).
            let (d0, d1) = if u == 0 {
                (r.x0 + door + 0.7, r.x1 - 0.1)
            } else {
                (r.x0 + 0.1, r.x0 + door - 0.7)
            };
            if d1 - d0 > 2.3 && front_yard > 2.0 {
                lot_props::patch(m, d0, r.z1 + 0.1, d1, lot.z1, 0.045, palette::PAVERS);
                m.driveways.push((d0, d1));
                ugaps.push((d0 - 0.05, d1 + 0.05));
            }
        }
        let wall = if lk.brick {
            lk.wall
        } else {
            mix(lk.wall, palette::EDGE_WHITES[0], 0.5)
        };
        let (bx0, bx1) = (
            if u == 0 { lot.x0 + 0.25 } else { r.x0 + 0.05 },
            if u == units - 1 { lot.x1 - 0.25 } else { r.x1 - 0.05 },
        );
        gaps.extend(ugaps.iter().copied());
        looks.push((lk, own, wall, bx0, bx1, ugaps, px));
    }
    let first_look = looks[0].0;
    roof(m, row, eave, rise, along_x, &first_look);
    // The far gable in its own half's colour.
    if let Some(&(lk, ..)) = looks.last()
        && lk.wall != first_look.wall
        && along_x
    {
        let (wb, x) = (row.d() * 0.5, row.x1 + 0.006);
        m.tri_facing(
            Vec3::new(x, eave, row.cz() + wb),
            Vec3::new(x, eave, row.cz() - wb),
            Vec3::new(x, eave + rise, row.cz()),
            Vec3::X,
            lk.wall,
        );
    }
    let slope = Slope {
        r: row,
        eave,
        rise,
        along_x,
    };
    if !along_x {
        // Attic windows in the shared gables, one per half.
        for fi in [0, 2] {
            let f = Face::of(row, 0.0)[fi];
            let win = first_look.win(m.fine);
            for a in [f.width * 0.5 - 0.9, f.width * 0.5 + 0.9] {
                window(m, &f, a, eave + 0.3, 0.9, 1.05, &win);
            }
        }
    }
    // Per unit: dormers or roof windows on the front, one behind.
    for u in 0..units {
        let cx = row.x0 + uw * (u as f32 + 0.5);
        if along_x {
            let lk = looks[u as usize].0;
            if dormers && uw > 3.2 {
                shed_dormer(m, &slope, cx, (uw * 0.5).clamp(1.8, 2.8), &lk);
            } else {
                roof_window(m, &slope, 1.0, cx, 0.35, 0.78, 1.18);
            }
            roof_window(m, &slope, -1.0, cx, 0.4, 0.78, 1.18);
        } else {
            let side = if u == 0 { -1.0 } else { 1.0 };
            roof_window(m, &slope, side, row.cz(), 0.4, 0.78, 1.18);
        }
    }
    if stack {
        let z = if along_x { row.cz() - 0.5 } else { row.cz() };
        let x = row.cx();
        let col = mix(first_look.wall, palette::PLINTH, 0.35);
        chimney(m, x, z, eave + rise * 0.6, eave + rise + 0.6, col, 2);
    }
    // Garages or carports at the ends of the pair.
    if side_room {
        for (u, (sx0, sx1)) in [
            (0, (lot.x0 + 0.1, lot.x0 + 0.1 + sw)),
            (1, (lot.x1 - 0.1 - sw, lot.x1 - 0.1)),
        ] {
            let lk = looks[u].0;
            if garages && lot.d() > 12.0 {
                let gd = 6.0;
                let g = Rect {
                    x0: sx0,
                    x1: sx1,
                    z0: row.z1 - 0.5 - gd,
                    z1: row.z1 - 0.5,
                };
                garage(m, g, &lk);
                m.spots.push((Vec2::new(g.cx(), (g.z1 + lot.z1) * 0.5), Vec2::Y));
            } else {
                let c = Rect {
                    x0: sx0,
                    x1: sx1,
                    z0: (row.z1 + 0.6 - 5.6).max(lot.z0 + 0.1),
                    z1: (row.z1 + 0.6).min(lot.z1 - 0.2),
                };
                carport(m, c, if u == 0 { 1 } else { -1 }, timber);
                m.spots.push((Vec2::new(c.cx(), c.cz()), Vec2::Y));
            }
            lot_props::patch(m, sx0, row.z1 - 0.2, sx1, lot.z1, 0.045, palette::PAVERS);
            m.driveways.push((sx0, sx1));
            gaps.push((sx0 - 0.1, sx1 + 0.1));
        }
    }
    // Front boundaries per unit, with every gap.
    for (lk, own, wall, bx0, bx1, _, px) in &looks {
        front_line(m, *own, *bx0, *bx1, lot.z1 - 0.3, &gaps, *wall);
        let inward = if *px > lot.cx() { -1.0 } else { 1.0 };
        bins(m, Vec2::new(bins_x(*px, inward, 2), lot.z1 - 0.95), 2);
        letterbox(m, Vec2::new(px - inward * 0.8, lot.z1 - 0.5), lk.door);
    }
    // Back gardens: a hedge between them, the rest per unit.
    let back = row.z0 - 0.3 - (lot.z0 + 0.4);
    if back > 2.0 {
        for u in 0..units {
            let ux0 = row.x0 + uw * u as f32;
            let house = Rect {
                x0: ux0,
                x1: ux0 + uw,
                ..row
            };
            let b = Rect {
                x0: if u == 0 { lot.x0 + 0.4 } else { ux0 + 0.3 },
                x1: if u == units - 1 { lot.x1 - 0.4 } else { ux0 + uw - 0.3 },
                z0: lot.z0 + 0.4,
                z1: row.z0 - 0.3,
            };
            back_garden(m, rng, lot, b, house);
            if u > 0 {
                // A privacy screen by the terraces, a hedge beyond.
                if !m.lod {
                    m.cuboid(
                        Vec3::new(ux0 - 0.04, 0.0, row.z0 - 2.4),
                        Vec3::new(ux0 + 0.04, 1.8, row.z0),
                        Color::srgb_u32(0x8A6A4A),
                    );
                }
                if row.z0 - 2.6 > lot.z0 + 0.8 {
                    m.detail_only(|m| hedge(m, Vec2::new(ux0, lot.z0 + 0.5), Vec2::new(ux0, row.z0 - 2.6), 1.2));
                }
            }
        }
    }
}

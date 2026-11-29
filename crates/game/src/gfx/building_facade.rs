//! Façade parts of the town fabric (town terraces, rows and corners of
//! perimeter blocks, the town centre's houses, shop rows; the building
//! itself is put together in `building_town`).
//!
//! * Walls with real openings: near the camera a front is built round its
//!   windows and doors ([`wall`]), each opening has reveal faces and its
//!   glass set back in the wall ([`window`], [`front_door`],
//!   [`shop_front`]); the middle and distant models keep a flat wall with
//!   the glass on it.
//! * Roofs as rings ([`RoofShape`]): pitched, hipped, mansard, a flat top
//!   over a deep body, chamfered corners, gable walls where a side does not
//!   slope; dormers set into them ([`dormer`]); corner turrets ([`turret`]).
//! * Balconies with iron railings, hanging signs with a trade's symbol,
//!   window displays by trade.
//!
//! Nothing here draws random numbers: what varies comes in through the
//! arguments (and `wrand` of a position), so every level of detail is the
//! same building.

use bevy::prelude::*;

use super::building_gen::{Face, wrand};
use super::glyphs;
use super::mesh_util::{Glow, MeshBuilder};
use super::palette::{self, lin, mix, shade};
use super::props;

// ------------------------------------------------------------------ walls

/// A horizontal band of a wall (face-local heights), its colour and
/// surface pattern.
#[derive(Debug, Clone, Copy)]
pub(super) struct Band {
    pub b0: f32,
    pub b1: f32,
    pub color: Color,
    pub finish: Option<Glow>,
}

impl Band {
    pub fn new(b0: f32, b1: f32, color: Color, finish: Option<Glow>) -> Band {
        Band { b0, b1, color, finish }
    }
}

/// An opening in a wall (face-local), `depth` metres deep.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hole {
    pub a0: f32,
    pub a1: f32,
    pub b0: f32,
    pub b1: f32,
}

/// Where the ground's baked shade fades out: bands crossing it are split
/// there so a tall wall is not shaded all the way up.
const AO_SPLIT: f32 = 1.8;

/// A wall on face `f` from `a0` to `a1` in horizontal `bands`. The near
/// model leaves `holes` open (whatever fills them is drawn by the opening);
/// the others are flat.
pub(super) fn wall(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, bands: &[Band], holes: &[Hole]) {
    let put = |m: &mut MeshBuilder, x0: f32, x1: f32, y0: f32, y1: f32, band: &Band| {
        if x1 - x0 < 1e-3 || y1 - y0 < 1e-3 {
            return;
        }
        let draw = |m: &mut MeshBuilder, y0: f32, y1: f32| match band.finish {
            Some(k) => m.surface(k, |m| f.rect(m, x0, x1, y0, y1, 0.0, band.color)),
            None => f.rect(m, x0, x1, y0, y1, 0.0, band.color),
        };
        if f.origin.y + y0 < 0.5 && y1 - y0 > 3.0 {
            draw(m, y0, AO_SPLIT);
            draw(m, AO_SPLIT, y1);
        } else {
            draw(m, y0, y1);
        }
    };
    if m.lod {
        // The distant model: one quad in the wall's main colour.
        if let Some(main) = bands.iter().max_by(|a, b| (a.b1 - a.b0).total_cmp(&(b.b1 - b.b0))) {
            let (b0, b1) = (
                bands.iter().map(|b| b.b0).fold(f32::MAX, f32::min),
                bands.iter().map(|b| b.b1).fold(f32::MIN, f32::max),
            );
            f.rect(m, a0, a1, b0, b1, 0.0, main.color);
        }
        return;
    }
    let holes: Vec<Hole> = if m.fine {
        holes.iter().copied().filter(|h| h.a1 > a0 && h.a0 < a1).collect()
    } else {
        Vec::new()
    };
    if holes.is_empty() {
        for b in bands {
            put(m, a0, a1, b.b0, b.b1, b);
        }
        return;
    }
    let mut xs = vec![a0, a1];
    for h in &holes {
        xs.push(h.a0.max(a0));
        xs.push(h.a1.min(a1));
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    for s in xs.windows(2) {
        let (x0, x1) = (s[0], s[1]);
        let mid = (x0 + x1) * 0.5;
        let mut cuts: Vec<(f32, f32)> = holes
            .iter()
            .filter(|h| h.a0 < mid && mid < h.a1)
            .map(|h| (h.b0, h.b1))
            .collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for band in bands {
            let mut y = band.b0;
            for &(c0, c1) in &cuts {
                if c1 <= y {
                    continue;
                }
                if c0 >= band.b1 {
                    break;
                }
                if c0 > y {
                    put(m, x0, x1, y, c0.min(band.b1), band);
                }
                y = y.max(c1);
            }
            if y < band.b1 {
                put(m, x0, x1, y, band.b1, band);
            }
        }
    }
}

/// The four inner faces of an opening, from `from` (proud of the wall:
/// a surround) back to `-depth`.
pub(super) fn reveal(m: &mut MeshBuilder, f: &Face, h: &Hole, from: f32, depth: f32, color: Color) {
    let d = -depth;
    let p = |a: f32, b: f32, o: f32| f.at(a, b, o);
    m.quad_facing(
        [
            p(h.a0, h.b0, from),
            p(h.a0, h.b0, d),
            p(h.a0, h.b1, d),
            p(h.a0, h.b1, from),
        ],
        f.u,
        shade(color, 0.88),
    );
    m.quad_facing(
        [
            p(h.a1, h.b0, from),
            p(h.a1, h.b0, d),
            p(h.a1, h.b1, d),
            p(h.a1, h.b1, from),
        ],
        -f.u,
        shade(color, 0.88),
    );
    m.quad_facing(
        [
            p(h.a0, h.b1, from),
            p(h.a1, h.b1, from),
            p(h.a1, h.b1, d),
            p(h.a0, h.b1, d),
        ],
        -Vec3::Y,
        shade(color, 0.7),
    );
    m.quad_facing(
        [
            p(h.a0, h.b0, from),
            p(h.a1, h.b0, from),
            p(h.a1, h.b0, d),
            p(h.a0, h.b0, d),
        ],
        Vec3::Y,
        shade(color, 1.04),
    );
}

/// A rectangular frame ring on the face, `t` wide, at `off`.
#[allow(clippy::too_many_arguments)]
fn ring(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, b0: f32, b1: f32, t: f32, off: f32, color: Color) {
    f.rect(m, a0 - t, a1 + t, b1, b1 + t, off, color);
    if b0 > t {
        f.rect(m, a0 - t, a1 + t, b0 - t, b0, off, color);
    }
    f.rect(m, a0 - t, a0, b0, b1, off, color);
    f.rect(m, a1, a1 + t, b0, b1, off, color);
}

/// Glass from `a0..a1`, `b0..b1` at `off`, darker at the top (the shade of
/// the lintel), lit at night as a window.
#[allow(clippy::too_many_arguments)]
fn glass(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, b0: f32, b1: f32, off: f32, color: Color, kind: Glow) {
    let r = wrand(f.at((a0 + a1) * 0.5, b0, 0.0));
    let (lo, hi) = (lin(shade(color, 1.08)), lin(shade(color, 0.62)));
    m.glow(kind, r, |m| {
        m.quad_c(
            [
                f.at(a0, b0, off),
                f.at(a1, b0, off),
                f.at(a1, b1, off),
                f.at(a0, b1, off),
            ],
            [lo, lo, hi, hi],
        )
    });
}

// ------------------------------------------------------------------ windows

/// How the town's windows are dressed.
#[derive(Debug, Clone, Copy)]
pub(super) struct WinStyle {
    pub frame: Color,
    pub glass: Color,
    /// Stone surround (architrave), else a plain opening.
    pub surround: Option<Color>,
    pub sill: Color,
    /// The reveal's colour (the wall's).
    pub reveal: Color,
    /// Glazing: 0 a T (mullion under a transom), 1 a cross, 2 six panes,
    /// 3 two leaves.
    pub bars: u8,
}

/// What crowns a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Head {
    Plain,
    /// A straight cornice over it.
    Hood,
    /// A triangular pediment.
    Pediment,
    /// A keystone in the surround.
    Keystone,
}

/// Depth of a window's reveal (the glass this far back in the wall).
pub(super) const REVEAL: f32 = 0.2;
/// Width of a stone surround and how far it stands out.
const SURROUND_W: f32 = 0.15;
const SURROUND_OUT: f32 = 0.06;

/// A window centred at `a`, its opening from `b` up `h`, `w` wide; adds its
/// hole to `holes`.
#[allow(clippy::too_many_arguments)]
pub(super) fn window(
    m: &mut MeshBuilder,
    f: &Face,
    holes: &mut Vec<Hole>,
    a: f32,
    b: f32,
    w: f32,
    h: f32,
    st: &WinStyle,
    head: Head,
) {
    let (a0, a1, b1) = (a - w * 0.5, a + w * 0.5, b + h);
    let hole = Hole { a0, a1, b0: b, b1 };
    holes.push(hole);
    if m.lod {
        glass(m, f, a0, a1, b, b1, 0.05, mix(st.glass, st.frame, 0.2), Glow::Window);
        return;
    }
    let sw = SURROUND_W;
    if !m.fine {
        // Middle model: the surround, the glass (shaded at the top) with a
        // hint of its frame, the sill and the head.
        match st.surround {
            // (The surround's foot reads as the sill.)
            Some(s) => f.rect(m, a0 - sw, a1 + sw, (b - sw).max(0.0), b1 + sw, 0.02, s),
            None if b > 0.3 => f.ledge(m, a0 - 0.1, a1 + 0.1, b - 0.1, b - 0.02, 0.1, st.sill),
            None => {}
        }
        glass(m, f, a0, a1, b, b1, 0.04, mix(st.glass, st.frame, 0.1), Glow::Window);
        match head {
            Head::Hood => f.ledge(m, a0 - sw - 0.08, a1 + sw + 0.08, b1 + sw, b1 + sw + 0.1, 0.1, st.sill),
            Head::Pediment => m.tri_facing(
                f.at(a0 - sw - 0.1, b1 + sw, 0.06),
                f.at(a1 + sw + 0.1, b1 + sw, 0.06),
                f.at(a, b1 + sw + 0.42, 0.06),
                f.n,
                st.sill,
            ),
            Head::Plain | Head::Keystone => {}
        }
        return;
    }
    // Near: the reveal from the surround's face back to the glass.
    let out = if st.surround.is_some() { SURROUND_OUT } else { 0.0 };
    reveal(m, f, &hole, out, REVEAL, st.reveal);
    let d = -REVEAL;
    glass(m, f, a0, a1, b, b1, d + 0.005, st.glass, Glow::Window);
    // Curtains behind some.
    let r = wrand(f.at(a, b + 0.3, 0.0));
    if r > 0.45 {
        let cw = w * (0.09 + 0.1 * r);
        let cur = mix(Color::srgb_u32(0xE6DCC8), st.glass, 0.45);
        f.rect(m, a0, a0 + cw, b + 0.05, b1, d + 0.012, cur);
        f.rect(m, a1 - cw, a1, b + 0.05, b1, d + 0.012, cur);
    }
    // Frame and glazing bars.
    let t = 0.07;
    let fo = d + 0.03;
    f.rect(m, a0, a1, b1 - t, b1, fo, st.frame);
    f.rect(m, a0, a1, b, b + t, fo, st.frame);
    f.rect(m, a0, a0 + t, b, b1, fo, st.frame);
    f.rect(m, a1 - t, a1, b, b1, fo, st.frame);
    let bar = 0.05;
    let bo = fo + 0.01;
    let tr = b + h * 0.72;
    match st.bars {
        0 => {
            f.rect(m, a0, a1, tr - bar, tr + bar, bo, st.frame);
            f.rect(m, a - bar, a + bar, b, tr, bo, st.frame);
        }
        1 => {
            f.rect(m, a0, a1, tr - bar, tr + bar, bo, st.frame);
            f.rect(m, a - bar, a + bar, b, b1, bo, st.frame);
        }
        2 => {
            for y in [b + h * 0.36, tr] {
                f.rect(m, a0, a1, y - bar * 0.7, y + bar * 0.7, bo, st.frame);
            }
            f.rect(m, a - bar, a + bar, b, b1, bo, st.frame);
        }
        _ => f.rect(m, a - bar, a + bar, b, b1, bo, st.frame),
    }
    // Surround: its face and outer sides.
    if let Some(s) = st.surround {
        ring(m, f, a0, a1, b, b1, sw, out, s);
        let edge = shade(s, 0.86);
        let side = |m: &mut MeshBuilder, x: f32, n: Vec3| {
            m.quad_facing(
                [
                    f.at(x, (b - sw).max(0.0), 0.0),
                    f.at(x, b1 + sw, 0.0),
                    f.at(x, b1 + sw, out),
                    f.at(x, (b - sw).max(0.0), out),
                ],
                n,
                edge,
            )
        };
        side(m, a0 - sw, -f.u);
        side(m, a1 + sw, f.u);
        m.quad_facing(
            [
                f.at(a0 - sw, b1 + sw, 0.0),
                f.at(a1 + sw, b1 + sw, 0.0),
                f.at(a1 + sw, b1 + sw, out),
                f.at(a0 - sw, b1 + sw, out),
            ],
            Vec3::Y,
            shade(s, 1.05),
        );
    }
    // Sill (not under a door).
    if b > 0.3 {
        f.ledge(
            m,
            a0 - sw - 0.06,
            a1 + sw + 0.06,
            b - sw - 0.1,
            b - sw + 0.02,
            0.12,
            st.sill,
        );
    }
    let top = b1 + if st.surround.is_some() { sw } else { 0.0 };
    match head {
        Head::Hood => {
            f.ledge(m, a0 - sw - 0.1, a1 + sw + 0.1, top + 0.08, top + 0.2, 0.16, st.sill);
            f.rect(m, a0 - sw, a1 + sw, top, top + 0.08, 0.05, shade(st.sill, 0.95));
        }
        Head::Pediment => {
            let (l, r_, y0, y1, o) = (a0 - sw - 0.12, a1 + sw + 0.12, top + 0.04, top + 0.5, 0.16);
            let apex = |o: f32| f.at(a, y1, o);
            m.tri_facing(f.at(l, y0, o), f.at(r_, y0, o), apex(o), f.n, st.sill);
            let up = shade(st.sill, 1.06);
            for (x, s) in [(l, -1.0), (r_, 1.0)] {
                let n = (Vec3::Y + f.u * s * ((y1 - y0) / (a - l).abs().max(0.1))).normalize();
                m.quad_facing([f.at(x, y0, 0.0), f.at(x, y0, o), apex(o), apex(0.0)], n, up);
            }
            m.quad_facing(
                [f.at(l, y0, 0.0), f.at(r_, y0, 0.0), f.at(r_, y0, o), f.at(l, y0, o)],
                -Vec3::Y,
                shade(st.sill, 0.7),
            );
        }
        Head::Keystone => {
            f.slab_out(m, a - 0.12, a + 0.12, b1 - 0.05, top + 0.08, 0.0, out + 0.05, st.sill);
        }
        Head::Plain => {}
    }
}

/// A window drawn on the wall's face, not in an opening (in a gable or on
/// a turret, which are not walls with holes): the middle model's window
/// with the near model's frame and bars over it.
#[allow(clippy::too_many_arguments)]
pub(super) fn flat_window(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, w: f32, h: f32, st: &WinStyle) {
    let fine = m.fine;
    m.fine = false;
    let mut holes = Vec::new();
    window(m, f, &mut holes, a, b, w, h, st, Head::Plain);
    m.fine = fine;
    m.fine_only(|m| {
        let o = 0.055;
        let t = 0.06;
        let (a0, a1, b1) = (a - w * 0.5, a + w * 0.5, b + h);
        f.rect(m, a0, a1, b1 - t, b1, o, st.frame);
        f.rect(m, a0, a1, b, b + t, o, st.frame);
        f.rect(m, a0, a0 + t, b, b1, o, st.frame);
        f.rect(m, a1 - t, a1, b, b1, o, st.frame);
        f.rect(m, a - 0.03, a + 0.03, b, b1, o, st.frame);
        f.rect(m, a0, a1, b + h * 0.7 - 0.03, b + h * 0.7 + 0.03, o, st.frame);
    });
}

// ------------------------------------------------------------------ doors

/// A front door at `a` (`w` wide, `h` high, a fanlight over it), set back
/// in a stone surround, with `steps` steps up to it. Adds its hole.
#[allow(clippy::too_many_arguments)]
pub(super) fn front_door(
    m: &mut MeshBuilder,
    f: &Face,
    holes: &mut Vec<Hole>,
    a: f32,
    w: f32,
    h: f32,
    leaf: Color,
    trim: Color,
    wall: Color,
) {
    let (a0, a1) = (a - w * 0.5, a + w * 0.5);
    let fan = 0.55;
    let hole = Hole {
        a0,
        a1,
        b0: 0.0,
        b1: h + fan,
    };
    holes.push(hole);
    f.entrance(m, a);
    if m.lod {
        f.rect(m, a0, a1, 0.0, h + fan, 0.05, shade(leaf, 0.8));
        return;
    }
    let sw = 0.22;
    if !m.fine {
        f.rect(m, a0 - sw, a1 + sw, 0.0, h + fan + sw, 0.02, trim);
        f.rect(m, a0, a1, 0.0, h, 0.04, leaf);
        glass(m, f, a0, a1, h + 0.05, h + fan, 0.04, palette::TOWN_GLASS, Glow::Window);
        f.ledge(m, a0 - 0.3, a1 + 0.3, 0.0, 0.16, 0.5, trim);
        return;
    }
    let depth = 0.45;
    reveal(m, f, &hole, SURROUND_OUT, depth, wall);
    let d = -depth + 0.01;
    // Two panelled leaves, glazed above.
    let mid = a;
    for (x0, x1) in [(a0, mid - 0.015), (mid + 0.015, a1)] {
        f.rect(m, x0, x1, 0.0, h, d, leaf);
        let dark = shade(leaf, 0.78);
        f.rect(m, x0 + 0.08, x1 - 0.08, 0.15, h * 0.42, d + 0.012, dark);
        glass(
            m,
            f,
            x0 + 0.1,
            x1 - 0.1,
            h * 0.5,
            h - 0.15,
            d + 0.012,
            palette::TOWN_GLASS,
            Glow::Window,
        );
    }
    f.rect(m, a0, a1, h, h + 0.06, d + 0.01, shade(leaf, 0.7));
    glass(m, f, a0, a1, h + 0.06, h + fan, d, palette::TOWN_GLASS, Glow::Window);
    f.rect(
        m,
        mid + 0.06,
        mid + 0.1,
        h * 0.45,
        h * 0.52,
        d + 0.03,
        palette::GUARDRAIL,
    );
    // Stone surround with a cornice, a step.
    ring(m, f, a0, a1, 0.0, h + fan, sw, SURROUND_OUT, trim);
    f.ledge(
        m,
        a0 - sw - 0.12,
        a1 + sw + 0.12,
        h + fan + sw,
        h + fan + sw + 0.16,
        0.2,
        trim,
    );
    f.slab(m, a0 - 0.35, a1 + 0.35, 0.0, 0.16, 0.55, trim, shade(trim, 1.05));
    // House number plate and a bell panel.
    f.rect(m, a1 + sw + 0.1, a1 + sw + 0.32, 1.9, 2.08, 0.02, palette::SIGN_BLUE);
    f.rect(m, a1 + sw + 0.1, a1 + sw + 0.24, 1.1, 1.5, 0.02, palette::GUARDRAIL);
}

// ------------------------------------------------------------------ shops

/// What a shop sells: the index of its trade words in `names` (`TRADES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trade {
    Cafe = 0,
    Grocer = 1,
    Florist = 2,
    Fashion = 3,
    Bakery = 4,
    Hardware = 5,
    Butcher = 6,
    Books = 7,
    Optician = 8,
    Pharmacy = 9,
    Hairdresser = 10,
    Shoes = 11,
}

impl Trade {
    pub const ALL: [Trade; 12] = [
        Trade::Cafe,
        Trade::Grocer,
        Trade::Florist,
        Trade::Fashion,
        Trade::Bakery,
        Trade::Hardware,
        Trade::Butcher,
        Trade::Books,
        Trade::Optician,
        Trade::Pharmacy,
        Trade::Hairdresser,
        Trade::Shoes,
    ];

    /// The colour the goods read as from the play height (a band at the
    /// foot of the window, middle model).
    fn goods(self) -> Color {
        Color::srgb_u32(match self {
            Trade::Cafe => 0xC9A27A,
            Trade::Grocer => 0x9DA44E,
            Trade::Florist => 0xB8728A,
            Trade::Fashion => 0x8C8F99,
            Trade::Bakery => 0xC08A4E,
            Trade::Hardware => 0x6F7E8A,
            Trade::Butcher => 0xC9B8B0,
            Trade::Books => 0x8A6F5A,
            Trade::Optician => 0xDAD6CE,
            Trade::Pharmacy => 0xE2E4E0,
            Trade::Hairdresser => 0xA89A8E,
            Trade::Shoes => 0x6E5446,
        })
    }

    /// The symbol on its hanging sign (7 x 7, `#` set, top row first).
    fn symbol(self) -> [&'static str; 7] {
        match self {
            Trade::Cafe => [
                ".......", "#####..", "#####.#", "#####.#", "######.", ".###...", "#######",
            ],
            Trade::Grocer => [
                "...#...", "..#....", ".##.##.", "#######", "#######", ".#####.", "..#.#..",
            ],
            Trade::Florist => [
                "..#.#..", ".#####.", "..###..", "...#...", ".#.#.#.", "..###..", "...#...",
            ],
            Trade::Fashion => [
                "..#.#..", "#######", "#######", ".#####.", ".#####.", ".#####.", ".......",
            ],
            Trade::Bakery => [
                ".##.##.", "#..#..#", "#..#..#", ".#####.", "..#.#..", ".#...#.", "#.....#",
            ],
            Trade::Hardware => [
                ".......", ".###...", "#...###", "#...#.#", ".###..#", ".......", ".......",
            ],
            Trade::Butcher => [
                "#.....#", "##...##", ".#####.", ".#.#.#.", ".#####.", "..###..", "...#...",
            ],
            Trade::Books => [
                "###.###", "#.#.#.#", "###.###", "#.#.#.#", "###.###", "#######", ".......",
            ],
            Trade::Optician => [
                ".......", ".......", "###.###", "#.###.#", "###.###", ".......", ".......",
            ],
            Trade::Pharmacy => [
                "..###..", "..###..", "#######", "#######", "#######", "..###..", "..###..",
            ],
            Trade::Hairdresser => [
                "#.....#", ".#...#.", "..#.#..", "...#...", "..#.#..", "##...##", "##...##",
            ],
            Trade::Shoes => [
                "..##...", "..##...", "..##...", "..####.", ".######", "#######", ".......",
            ],
        }
    }
}

/// Draw a 7 x 7 symbol centred at `c` on a plane (`right`, `up`), `s` high.
fn symbol(m: &mut MeshBuilder, c: Vec3, right: Vec3, up: Vec3, s: f32, rows: [&str; 7], color: Color) {
    let cell = s / 7.0;
    let o = c - right * (s * 0.5) - up * (s * 0.5);
    for (row, line) in rows.iter().enumerate() {
        let y1 = (7 - row) as f32 * cell;
        let bytes = line.as_bytes();
        let mut col = 0;
        while col < bytes.len() {
            if bytes[col] != b'#' {
                col += 1;
                continue;
            }
            let start = col;
            while col < bytes.len() && bytes[col] == b'#' {
                col += 1;
            }
            let (x0, x1) = (start as f32 * cell, col as f32 * cell);
            m.quad(
                o + right * x0 + up * (y1 - cell),
                o + right * x1 + up * (y1 - cell),
                o + right * x1 + up * y1,
                o + right * x0 + up * y1,
                color,
            );
        }
    }
}

/// A shop front in the ground floor of face `f`: the opening from `a0`
/// to `a1`, `h` high, a recessed door at `door` (centre); a stall riser, the
/// display behind the frame (goods by trade, near), the glass at the back
/// of the display. Adds its hole.
#[allow(clippy::too_many_arguments)]
pub(super) fn shop_front(
    m: &mut MeshBuilder,
    f: &Face,
    holes: &mut Vec<Hole>,
    a0: f32,
    a1: f32,
    h: f32,
    door: Option<f32>,
    frame: Color,
    trade: Option<Trade>,
    kind: Glow,
) {
    let hole = Hole { a0, a1, b0: 0.0, b1: h };
    holes.push(hole);
    let riser = 0.5;
    let goods = trade.map_or(shade(palette::GLASS, 0.8), Trade::goods);
    let dw = 1.05;
    if m.lod {
        glass(m, f, a0, a1, riser, h, 0.05, palette::GLASS, kind);
        return;
    }
    if !m.fine {
        f.rect(m, a0, a1, 0.0, riser, 0.03, frame);
        glass(m, f, a0, a1, riser, h, 0.04, palette::GLASS, kind);
        f.rect(m, a0 + 0.1, a1 - 0.1, riser, riser + 0.45, 0.045, goods);
        if let Some(d) = door {
            f.rect(m, d - dw * 0.5, d + dw * 0.5, 0.0, h - 0.5, 0.05, shade(frame, 0.7));
        }
        // Mullions.
        let n = ((a1 - a0) / 1.8).round().max(1.0) as usize;
        for k in 1..n {
            let x = a0 + (a1 - a0) * k as f32 / n as f32;
            f.rect(m, x - 0.05, x + 0.05, riser, h, 0.05, frame);
        }
        return;
    }
    let depth = 0.55;
    reveal(m, f, &hole, 0.0, depth, frame);
    let back = -depth + 0.01;
    let front = -0.1;
    // The door's recess: its own deeper reveal, the glazed door at the back.
    let span = door.map(|d| (d - dw * 0.5, d + dw * 0.5));
    let dh = h - 0.5;
    if let Some((d0, d1)) = span {
        let dd = -1.1;
        m.quad_facing(
            [
                f.at(d0, 0.0, back),
                f.at(d0, 0.0, dd),
                f.at(d0, dh, dd),
                f.at(d0, dh, back),
            ],
            f.u,
            shade(frame, 0.85),
        );
        m.quad_facing(
            [
                f.at(d1, 0.0, back),
                f.at(d1, 0.0, dd),
                f.at(d1, dh, dd),
                f.at(d1, dh, back),
            ],
            -f.u,
            shade(frame, 0.85),
        );
        m.quad_facing(
            [
                f.at(d0, dh, back),
                f.at(d1, dh, back),
                f.at(d1, dh, dd),
                f.at(d0, dh, dd),
            ],
            -Vec3::Y,
            shade(frame, 0.6),
        );
        f.rect(m, d0, d1, 0.0, dh, dd + 0.01, frame);
        glass(
            m,
            f,
            d0 + 0.12,
            d1 - 0.12,
            0.25,
            dh - 0.12,
            dd + 0.02,
            palette::GLASS,
            kind,
        );
        f.rect(m, d1 - 0.25, d1 - 0.2, 0.9, 1.3, dd + 0.04, palette::GUARDRAIL);
        // The threshold and the floor of the recess.
        m.quad_facing(
            [
                f.at(d0, 0.04, 0.0),
                f.at(d1, 0.04, 0.0),
                f.at(d1, 0.04, dd),
                f.at(d0, 0.04, dd),
            ],
            Vec3::Y,
            palette::STONE,
        );
        f.rect(m, d0, d1, dh, h, back, frame);
        glass(
            m,
            f,
            d0 + 0.05,
            d1 - 0.05,
            dh + 0.08,
            h - 0.08,
            back + 0.01,
            palette::GLASS,
            kind,
        );
    }
    // Stall riser and the display floor; glass at the back of the display.
    let parts: Vec<(f32, f32)> = match span {
        Some((d0, d1)) => vec![(a0, d0), (d1, a1)],
        None => vec![(a0, a1)],
    };
    for &(x0, x1) in &parts {
        if x1 - x0 < 0.05 {
            continue;
        }
        f.rect(m, x0, x1, 0.0, riser, front, frame);
        m.quad_facing(
            [
                f.at(x0, riser, front),
                f.at(x1, riser, front),
                f.at(x1, riser, back),
                f.at(x0, riser, back),
            ],
            Vec3::Y,
            Color::srgb_u32(0xB89A74),
        );
        m.quad_facing(
            [
                f.at(x0, 0.0, 0.0),
                f.at(x1, 0.0, 0.0),
                f.at(x1, 0.0, front),
                f.at(x0, 0.0, front),
            ],
            Vec3::Y,
            palette::STONE,
        );
        glass(m, f, x0, x1, riser, h, back, shade(palette::GLASS, 0.85), kind);
        // The frame in front of the display: mullions and a transom.
        let n = ((x1 - x0) / 1.6).round().max(1.0) as usize;
        for k in 0..=n {
            let x = x0 + (x1 - x0) * k as f32 / n as f32;
            f.slab_out(m, x - 0.05, x + 0.05, riser, h, front - 0.04, front + 0.02, frame);
        }
        f.slab_out(m, x0, x1, h - 0.45, h - 0.38, front - 0.04, front + 0.02, frame);
        f.slab_out(m, x0, x1, h - 0.08, h, front - 0.04, front + 0.02, frame);
        if let Some(t) = trade {
            display(m, f, x0 + 0.12, x1 - 0.12, riser, back + 0.06, front - 0.06, t);
        }
    }
}

/// Goods in a shop window between `a0` and `a1` on a display floor at `y`,
/// from `back` to `front` (face offsets), by trade (near).
#[allow(clippy::too_many_arguments)]
fn display(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, y: f32, back: f32, front: f32, trade: Trade) {
    let depth = front - back;
    let mid_o = (front + back) * 0.5;
    let at = |a: f32, b: f32, o: f32| f.at(a, b, o);
    let boxed = |m: &mut MeshBuilder, a: f32, w: f32, b: f32, h: f32, o: f32, d: f32, c: Color| {
        f.slab_out(m, a - w * 0.5, a + w * 0.5, b, b + h, o - d * 0.5, o + d * 0.5, c);
    };
    let n = ((a1 - a0) / 0.45).floor().max(1.0) as usize;
    let step = (a1 - a0) / n as f32;
    let r = |k: usize| wrand(at(a0 + k as f32 * 1.37, y + 0.3, 0.0));
    match trade {
        Trade::Bakery => {
            // Loaves on two shelves, a tray of pretzels in front.
            for shelf in [0.0, 0.55] {
                boxed(
                    m,
                    (a0 + a1) * 0.5,
                    a1 - a0,
                    y + shelf + 0.3,
                    0.04,
                    back + 0.15,
                    0.25,
                    palette::FENCE,
                );
                for k in 0..n {
                    let c = mix(Color::srgb_u32(0xB97A3C), Color::srgb_u32(0xD9A964), r(k));
                    let p = at(a0 + step * (k as f32 + 0.5), y + shelf + 0.34, back + 0.15);
                    props::blob(m, p + Vec3::Y * 0.06, Vec3::new(0.14, 0.08, 0.1), c, 0.3);
                }
            }
            boxed(
                m,
                (a0 + a1) * 0.5,
                (a1 - a0) * 0.7,
                y,
                0.05,
                front - 0.12,
                0.2,
                Color::srgb_u32(0xC08A4E),
            );
        }
        Trade::Cafe => {
            // A cake counter.
            boxed(
                m,
                (a0 + a1) * 0.5,
                a1 - a0,
                y,
                0.25,
                back + 0.15,
                0.25,
                Color::srgb_u32(0x6B4A36),
            );
            for k in 0..n {
                let c = [0xF2E4D0, 0xC98F6A, 0xE8B4B8, 0x7A4E36][k % 4];
                let p = at(a0 + step * (k as f32 + 0.5), y + 0.25, back + 0.15);
                m.cylinder(p, 0.12, 0.1, 6, Color::srgb_u32(c), shade(Color::srgb_u32(c), 1.08));
            }
        }
        Trade::Grocer | Trade::Florist => {
            // Crates or buckets on a stepped stand.
            for k in 0..n {
                let a = a0 + step * (k as f32 + 0.5);
                let c = if trade == Trade::Grocer {
                    [0xB8473A, 0xD9A23A, 0x7E9E3E, 0xD97A34][(k + (r(0) * 4.0) as usize) % 4]
                } else {
                    [0xD8708E, 0xE8D06A, 0xA27CC0, 0xF0EBE0][(k + (r(0) * 4.0) as usize) % 4]
                };
                let lift = if k % 2 == 0 { 0.0 } else { 0.18 };
                boxed(
                    m,
                    a,
                    step * 0.85,
                    y,
                    0.18 + lift,
                    mid_o,
                    depth * 0.7,
                    Color::srgb_u32(0x9C7A52),
                );
                props::blob(
                    m,
                    at(a, y + 0.2 + lift, mid_o) + Vec3::Y * 0.05,
                    Vec3::new(step * 0.36, 0.09, depth * 0.3),
                    Color::srgb_u32(c),
                    a,
                );
            }
        }
        Trade::Fashion => {
            // Two or three dressed figures on stands.
            let k_n = ((a1 - a0) / 1.1).floor().max(1.0) as usize;
            for k in 0..k_n {
                let a = a0 + (a1 - a0) * (k as f32 + 0.5) / k_n as f32;
                let c = [0x3E4A5C, 0x8E3B34, 0xD8CFC0, 0x4F6B4A, 0x2A2D31][(k + (r(1) * 5.0) as usize) % 5];
                let p = at(a, y, mid_o);
                m.cylinder(p, 0.12, 0.05, 6, palette::METAL_DARK, palette::METAL_DARK);
                m.cylinder(p, 0.025, 0.7, 4, palette::METAL_DARK, palette::METAL_DARK);
                boxed(m, a, 0.36, y + 0.7, 0.65, mid_o, 0.2, Color::srgb_u32(c));
                boxed(m, a, 0.12, y + 1.35, 0.08, mid_o, 0.1, Color::srgb_u32(0xE8DCCB));
                props::blob(
                    m,
                    p + Vec3::Y * 1.55,
                    Vec3::new(0.1, 0.12, 0.1),
                    Color::srgb_u32(0xE8DCCB),
                    0.0,
                );
            }
        }
        Trade::Hardware => {
            for k in 0..n {
                let a = a0 + step * (k as f32 + 0.5);
                let c = [0x2F6FA3, 0xC9A23A, 0x8C9399, 0xA8483A][k % 4];
                if k % 2 == 0 {
                    let p = at(a, y, mid_o);
                    m.cylinder(p, 0.14, 0.3, 6, Color::srgb_u32(c), shade(Color::srgb_u32(c), 0.6));
                } else {
                    boxed(m, a, 0.3, y, 0.22, mid_o, 0.25, Color::srgb_u32(c));
                    boxed(m, a, 0.26, y + 0.22, 0.2, mid_o, 0.22, Color::srgb_u32(0xB8A27E));
                }
            }
        }
        Trade::Butcher => {
            boxed(m, (a0 + a1) * 0.5, a1 - a0, y, 0.3, mid_o, depth * 0.8, palette::FENCE);
            for k in 0..n {
                let a = a0 + step * (k as f32 + 0.5);
                let c = [0xA8443E, 0xC77A70, 0x8E3B34, 0xD9A08E][k % 4];
                boxed(m, a, step * 0.7, y + 0.3, 0.07, mid_o, depth * 0.5, Color::srgb_u32(c));
            }
        }
        Trade::Books => {
            // Stacks and books standing on a stepped stand.
            for k in 0..n {
                let a = a0 + step * (k as f32 + 0.5);
                let lift = (k % 3) as f32 * 0.12;
                boxed(
                    m,
                    a,
                    step * 0.9,
                    y,
                    lift + 0.05,
                    mid_o,
                    depth * 0.7,
                    Color::srgb_u32(0x6B4A36),
                );
                for j in 0..3 {
                    let c = [0x8E3B34, 0x2E3F5C, 0xD9C9A0, 0x2F5A46, 0x5C6168][(k * 3 + j) % 5];
                    let x = a - step * 0.3 + j as f32 * step * 0.3;
                    boxed(m, x, 0.06, y + lift + 0.05, 0.28, mid_o, 0.2, Color::srgb_u32(c));
                }
            }
        }
        Trade::Optician => {
            // Frames on white stands.
            for k in 0..n {
                let a = a0 + step * (k as f32 + 0.5);
                let hgt = 0.25 + (k % 2) as f32 * 0.2;
                boxed(m, a, 0.28, y, hgt, mid_o, 0.25, palette::FENCE);
                let c = f.at(a, y + hgt + 0.05, mid_o);
                for s in [-0.07, 0.07] {
                    m.cuboid(
                        c + f.u * s - Vec3::new(0.05, 0.0, 0.05),
                        c + f.u * s + Vec3::new(0.05, 0.05, 0.05),
                        palette::METAL_DARK,
                    );
                }
            }
        }
        Trade::Pharmacy => {
            for shelf in [0.0, 0.45, 0.9] {
                boxed(
                    m,
                    (a0 + a1) * 0.5,
                    a1 - a0,
                    y + shelf,
                    0.04,
                    back + 0.12,
                    0.22,
                    palette::FENCE,
                );
                for k in 0..n {
                    let a = a0 + step * (k as f32 + 0.5);
                    let c = [0xF2F2EE, 0x9CC4D9, 0xF2F2EE, 0x8CC49A][(k + (shelf * 3.0) as usize) % 4];
                    boxed(m, a, 0.16, y + shelf + 0.04, 0.2, back + 0.12, 0.12, Color::srgb_u32(c));
                }
            }
        }
        Trade::Hairdresser => {
            let a = (a0 + a1) * 0.5;
            boxed(m, a, 0.5, y, 0.45, mid_o, 0.4, palette::METAL_DARK);
            boxed(m, a, 0.5, y + 0.45, 0.5, back + 0.08, 0.06, palette::METAL_DARK);
            f.rect(
                m,
                a0 + 0.1,
                a0 + 0.7,
                y + 0.3,
                y + 1.5,
                back + 0.02,
                Color::srgb_u32(0xC9D6DE),
            );
            props::bush(m, at(a1 - 0.25, y, mid_o), 0.45, palette::HEDGE, a);
        }
        Trade::Shoes => {
            for shelf in [0.0, 0.3, 0.6] {
                boxed(
                    m,
                    (a0 + a1) * 0.5,
                    a1 - a0,
                    y + shelf,
                    0.03,
                    back + 0.15 + shelf * 0.2,
                    0.2,
                    palette::FENCE,
                );
                for k in 0..n {
                    let a = a0 + step * (k as f32 + 0.5);
                    let c = [0x6E5446, 0x2A2D31, 0xA8483A, 0xD9CDB8][(k + (shelf * 10.0) as usize) % 4];
                    for s in [-0.06, 0.06] {
                        boxed(
                            m,
                            a + s,
                            0.09,
                            y + shelf + 0.03,
                            0.08,
                            back + 0.15 + shelf * 0.2,
                            0.22,
                            Color::srgb_u32(c),
                        );
                    }
                }
            }
        }
    }
}

/// A sign hanging from a wrought-iron bracket at `a`, its board `y` up:
/// the trade's symbol on both sides (a lit green cross for a pharmacy).
#[allow(clippy::too_many_arguments)]
pub(super) fn hanging_sign(m: &mut MeshBuilder, f: &Face, a: f32, y: f32, trade: Trade, board: Color, ink: Color) {
    m.detail_only(|m| {
        let arm = 1.0;
        // Bracket: an arm, a stay and a scroll (near).
        f.slab_out(m, a - 0.03, a + 0.03, y + 0.6, y + 0.66, 0.0, arm, palette::METAL_DARK);
        let s = 0.7;
        let c = f.at(a, y, arm * 0.55);
        if trade == Trade::Pharmacy {
            // A lit box cross, both faces.
            let g = palette::PHARMACY_GREEN;
            m.glow(Glow::Sign, 0.0, |m| {
                for (w, h) in [(0.62, 0.22), (0.22, 0.62)] {
                    m.box_yaw(
                        c - Vec3::Y * (h * 0.5),
                        Vec3::new(0.12, h, w),
                        if f.n.z.abs() > 0.5 {
                            0.0
                        } else {
                            std::f32::consts::FRAC_PI_2
                        },
                        g,
                        g,
                    );
                }
            });
            return;
        }
        let yaw = if f.n.z.abs() > 0.5 {
            0.0
        } else {
            std::f32::consts::FRAC_PI_2
        };
        if !m.fine {
            // Middle model: a board.
            m.box_yaw(c - Vec3::Y * (s * 0.5), Vec3::new(0.06, s, s), yaw, board, board);
            return;
        }
        // The board: a disc-like octagon in the board colour, the symbol on
        // both faces.
        let ring: Vec<Vec3> = (0..8)
            .map(|i| {
                let t = (i as f32 + 0.5) / 8.0 * std::f32::consts::TAU;
                c + Vec3::Y * (t.sin() * s * 0.5) + f.n * (t.cos() * s * 0.5)
            })
            .collect();
        for side in [1.0f32, -1.0] {
            let off = f.u * (0.03 * side);
            for i in 0..8 {
                m.tri_facing(c + off, ring[i] + off, ring[(i + 1) % 8] + off, f.u * side, board);
            }
        }
        for i in 0..8 {
            let (p, q) = (ring[i], ring[(i + 1) % 8]);
            let n = ((p + q) * 0.5 - c).normalize_or(Vec3::Y);
            m.quad_facing(
                [p - f.u * 0.03, q - f.u * 0.03, q + f.u * 0.03, p + f.u * 0.03],
                n,
                shade(board, 0.8),
            );
        }
        // Chains up to the arm.
        f.slab_out(
            m,
            a - 0.01,
            a + 0.01,
            y + s * 0.5,
            y + 0.6,
            arm * 0.3,
            arm * 0.32,
            palette::METAL_DARK,
        );
        f.slab_out(
            m,
            a - 0.01,
            a + 0.01,
            y + s * 0.5,
            y + 0.6,
            arm * 0.78,
            arm * 0.8,
            palette::METAL_DARK,
        );
        m.fine_only(|m| {
            for side in [1.0f32, -1.0] {
                let right = f.n * -side;
                symbol(
                    m,
                    c + f.u * (0.035 * side),
                    right,
                    Vec3::Y,
                    s * 0.6,
                    trade.symbol(),
                    ink,
                );
            }
        });
    });
}

/// Letters on a fascia: `text` centred between `a0` and `a1` at `b0..b1`,
/// `off` out, glowing at night; the middle and far models keep a light bar
/// where the words are (the letters are under a pixel there).
#[allow(clippy::too_many_arguments)]
pub(super) fn letters(
    m: &mut MeshBuilder,
    f: &Face,
    a0: f32,
    a1: f32,
    b0: f32,
    b1: f32,
    off: f32,
    ink: Color,
    text: &str,
) {
    let h = b1 - b0;
    if !m.fine {
        let w = glyphs::width(text, h).min(a1 - a0);
        let mid = (a0 + a1) * 0.5;
        m.glow(Glow::Sign, 0.0, |m| {
            f.rect(
                m,
                mid - w * 0.5,
                mid + w * 0.5,
                b0 + h * 0.2,
                b1 - h * 0.2,
                off,
                mix(ink, Color::WHITE, 0.1),
            )
        });
        return;
    }
    glyphs::draw_centred(
        m,
        f.at((a0 + a1) * 0.5, (b0 + b1) * 0.5, off),
        f.u,
        Vec3::Y,
        h,
        a1 - a0,
        text,
        ink,
        Some(Glow::Sign),
    );
}

/// A retractable awning on face `f` from `a0` to `a1`, its roller at `y`,
/// out `out` metres: plain or striped cloth, a scalloped valance near.
#[allow(clippy::too_many_arguments)]
pub(super) fn awning(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, y: f32, out: f32, color: Color, stripes: bool) {
    let drop = out * 0.42;
    let light = mix(color, Color::srgb_u32(0xEFE8D8), 0.8);
    let n = if stripes && m.fine {
        ((a1 - a0) / 0.5).round().max(1.0) as usize
    } else {
        1
    };
    let w = (a1 - a0) / n as f32;
    let vh = 0.24;
    for i in 0..n {
        let (s0, s1) = (a0 + w * i as f32, a0 + w * (i + 1) as f32);
        let c = if stripes && i % 2 == 1 {
            light
        } else if stripes && !m.fine {
            // From the play height the stripes blend.
            mix(color, light, 0.4)
        } else {
            color
        };
        let p = [
            f.at(s0, y, 0.08),
            f.at(s1, y, 0.08),
            f.at(s1, y - drop, out),
            f.at(s0, y - drop, out),
        ];
        let up = (Vec3::Y * out + f.n * drop).normalize();
        m.quad_facing(p, up, c);
        if !m.lod {
            m.quad_facing(p, -up, shade(c, 0.62));
            let v = shade(c, 0.9);
            let q = [p[3], p[2], p[2] - Vec3::Y * vh, p[3] - Vec3::Y * vh];
            m.quad_facing(q, f.n, v);
            m.quad_facing(q, -f.n, shade(v, 0.7));
            if m.fine {
                let mid = (p[2] + p[3]) * 0.5 - Vec3::Y * (vh + 0.09);
                m.tri_facing(q[3], q[2], mid, f.n, v);
                m.tri_facing(q[3], q[2], mid, -f.n, shade(v, 0.7));
            }
        }
    }
    if !m.lod {
        // Roller box and the folding arms (near).
        m.fine_only(|m| {
            f.slab_out(m, a0, a1, y - 0.05, y + 0.12, 0.0, 0.16, shade(color, 0.55));
            for s in [a0 + 0.2, a1 - 0.2] {
                let p0 = f.at(s, y - drop - 0.4, 0.02);
                let p1 = f.at(s, y - drop + 0.02, out - 0.05);
                let d = (p1 - p0).normalize();
                let side = f.u * 0.02;
                m.quad_facing(
                    [p0 - side, p1 - side, p1 + side, p0 + side],
                    d.cross(f.u),
                    palette::METAL_DARK,
                );
            }
        });
    }
}

// ------------------------------------------------------------------ balconies

/// A balcony on face `f` from `a0` to `a1`, its floor at `y`, `out` deep: a
/// stone slab on two brackets and an iron railing (bars near, a panel
/// further out).
#[allow(clippy::too_many_arguments)]
pub(super) fn balcony(m: &mut MeshBuilder, f: &Face, a0: f32, a1: f32, y: f32, out: f32, slab: Color, rail: Color) {
    m.detail_only(|m| {
        let top = y + 0.95;
        if !m.fine {
            f.ledge(m, a0, a1, y - 0.16, y, out, slab);
            // A dark panel each way: the railing from the play height.
            let r = shade(rail, 1.25);
            f.rect(m, a0, a1, y, top, out, r);
            for (x, n) in [(a0, -f.u), (a1, f.u)] {
                m.quad_facing(
                    [f.at(x, y, 0.0), f.at(x, y, out), f.at(x, top, out), f.at(x, top, 0.0)],
                    n,
                    r,
                );
            }
            return;
        }
        f.slab(m, a0, a1, y - 0.16, y, out, slab, shade(slab, 1.06));
        // Brackets under the slab.
        for x in [a0 + 0.25, a1 - 0.25] {
            let q = [
                f.at(x, y - 0.16, 0.0),
                f.at(x, y - 0.16, out * 0.55),
                f.at(x, y - 0.55, 0.0),
            ];
            m.tri_facing(q[0], q[1], q[2], f.u, shade(slab, 0.85));
            m.tri_facing(q[0], q[1], q[2], -f.u, shade(slab, 0.85));
        }
        // Rails and bars.
        let o = out - 0.06;
        f.slab_out(m, a0 + 0.04, a1 - 0.04, top - 0.05, top, o - 0.03, o + 0.03, rail);
        f.slab_out(m, a0 + 0.04, a1 - 0.04, y + 0.08, y + 0.12, o - 0.02, o + 0.02, rail);
        for (x, n) in [(a0 + 0.06, f.u), (a1 - 0.06, -f.u)] {
            let _ = n;
            f.slab_out(m, x - 0.02, x + 0.02, top - 0.05, top, 0.0, o, rail);
            f.slab_out(m, x - 0.02, x + 0.02, y + 0.08, y + 0.12, 0.0, o, rail);
        }
        let nb = ((a1 - a0) / 0.14).floor() as usize;
        for k in 0..=nb {
            let x = a0 + 0.05 + (a1 - a0 - 0.1) * k as f32 / nb.max(1) as f32;
            let q = [
                f.at(x - 0.012, y, o),
                f.at(x + 0.012, y, o),
                f.at(x + 0.012, top, o),
                f.at(x - 0.012, top, o),
            ];
            m.quad_facing(q, f.n, rail);
            m.quad_facing(q, -f.n, rail);
        }
        // A pot of flowers on some.
        if wrand(f.at(a0, y, 0.0)) > 0.5 {
            let c = f.at(a0 + 0.35, y, out * 0.5);
            m.cuboid(
                c - Vec3::new(0.12, 0.0, 0.12),
                c + Vec3::new(0.12, 0.22, 0.12),
                Color::srgb_u32(0xB0684A),
            );
            props::blob(
                m,
                c + Vec3::Y * 0.32,
                Vec3::new(0.2, 0.16, 0.2),
                [Color::srgb_u32(0xC8485A), palette::HEDGE][(wrand(c) * 2.0) as usize % 2],
                0.0,
            );
        }
    });
}

// ------------------------------------------------------------------ roofs

/// A roof over a (possibly chamfered) rectangle, as rings stepping in and
/// up by a profile: pitched, hipped, mansard, a flat top over a deep body.
/// A side that does not slope rises as a gable wall.
#[derive(Debug, Clone)]
pub(super) struct RoofShape {
    pub x0: f32,
    pub x1: f32,
    pub z0: f32,
    pub z1: f32,
    pub eave: f32,
    /// Sides that slope: front (+z), right (+x), back (-z), left (-x).
    pub sloped: [bool; 4],
    /// Overhang of each sloped side.
    pub over: [f32; 4],
    /// `(inset from the wall line, height over the eave)` from `(0, 0)`
    /// up; where it ends before the slopes meet, a flat top.
    pub profile: Vec<(f32, f32)>,
    /// Chamfered corners: legs at front-left, front-right, back-right,
    /// back-left.
    pub cut: [f32; 4],
    pub color: Color,
    pub wall: Color,
}

/// One ring of a roof: 8 points round (a rectangle with cut corners).
struct RoofRing {
    pts: [Vec3; 8],
}

impl RoofShape {
    /// Where the slopes meet: the deepest useful inset.
    fn max_inset(&self) -> f32 {
        let (w, d) = (self.x1 - self.x0, self.z1 - self.z0);
        let pair = |a: bool, b: bool, span: f32| match (a, b) {
            (true, true) => span * 0.5,
            (true, false) | (false, true) => span * 0.9,
            _ => f32::MAX,
        };
        pair(self.sloped[0], self.sloped[2], d).min(pair(self.sloped[1], self.sloped[3], w))
    }

    /// The profile cut where the slopes meet (the last point is the ridge
    /// or the edge of the flat top).
    fn steps(&self) -> Vec<(f32, f32)> {
        let smax = self.max_inset();
        let mut out = vec![(0.0, 0.0)];
        for w in self.profile.windows(2) {
            let ((s0, y0), (s1, y1)) = (w[0], w[1]);
            if s1 >= smax - 1e-3 {
                let t = ((smax - s0) / (s1 - s0).max(1e-4)).clamp(0.0, 1.0);
                out.push((smax, y0 + (y1 - y0) * t));
                return out;
            }
            out.push((s1, y1));
        }
        out
    }

    /// Height over the eave at inset `s` (flat beyond the profile).
    fn profile_at(&self, s: f32) -> f32 {
        let st = self.steps();
        if s <= 0.0 {
            return 0.0;
        }
        for w in st.windows(2) {
            let ((s0, y0), (s1, y1)) = (w[0], w[1]);
            if s <= s1 {
                return y0 + (y1 - y0) * (s - s0) / (s1 - s0).max(1e-4);
            }
        }
        st.last().map_or(0.0, |p| p.1)
    }

    /// The ridge height.
    pub fn top(&self) -> f32 {
        self.eave + self.steps().last().map_or(0.0, |p| p.1)
    }

    /// Height of the roof surface over `(x, z)`.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let mut d = f32::MAX;
        for (i, dist) in [self.z1 - z, self.x1 - x, z - self.z0, x - self.x0]
            .into_iter()
            .enumerate()
        {
            if self.sloped[i] {
                d = d.min(dist);
            }
        }
        self.eave + self.profile_at(d)
    }

    /// The inset on a sloped side where the surface reaches `h` over the
    /// eave (the edge of the profile if it never does).
    pub fn inset_for(&self, h: f32) -> f32 {
        let st = self.steps();
        for w in st.windows(2) {
            let ((s0, y0), (s1, y1)) = (w[0], w[1]);
            if h <= y1 + 1e-4 && y1 > y0 {
                return s0 + (s1 - s0) * ((h - y0) / (y1 - y0)).clamp(0.0, 1.0);
            }
        }
        st.last().map_or(0.0, |p| p.0)
    }

    fn ring(&self, s: f32, y: f32, first: bool) -> RoofRing {
        let ins = |i: usize| {
            if !self.sloped[i] {
                0.0
            } else if first {
                -self.over[i]
            } else {
                s
            }
        };
        let (x0, x1, z0, z1) = (self.x0 + ins(3), self.x1 - ins(1), self.z0 + ins(2), self.z1 - ins(0));
        // A cut corner between two sloped sides steps in with them.
        let k = 2.0 - std::f32::consts::SQRT_2;
        let leg = |c: usize, a: usize, b: usize| {
            let c0 = self.cut[c];
            if c0 <= 0.0 {
                0.0
            } else if self.sloped[a] && self.sloped[b] {
                let s = if first { -self.over[a].max(self.over[b]) } else { s };
                (c0 - s * k).max(0.0)
            } else {
                c0
            }
        };
        let (fl, fr, br, bl) = (leg(0, 0, 3), leg(1, 0, 1), leg(2, 2, 1), leg(3, 2, 3));
        let p = |x: f32, z: f32| Vec3::new(x, y, z);
        RoofRing {
            pts: [
                p(x0 + fl, z1),
                p(x1 - fr, z1),
                p(x1, z1 - fr),
                p(x1, z0 + br),
                p(x1 - br, z0),
                p(x0 + bl, z0),
                p(x0, z0 + bl),
                p(x0, z1 - fl),
            ],
        }
    }
}

/// Draw a roof (`RoofShape`): tiled slopes, gable walls, the fascia and
/// soffit under the eaves, a ridge cap, gutters near.
pub(super) fn ring_roof(m: &mut MeshBuilder, r: &RoofShape) {
    let steps = r.steps();
    let Some(&(s_last, h_last)) = steps.last() else { return };
    // The first ring sits at the overhang, as far below the eave as the
    // first slope falls over it.
    let (s1, y1) = steps.get(1).copied().unwrap_or((1.0, 0.0));
    let slope0 = if s1 > 1e-3 { y1 / s1 } else { 1.0 };
    let over = r
        .over
        .iter()
        .zip(r.sloped)
        .filter(|(_, s)| *s)
        .map(|(o, _)| *o)
        .fold(0.0, f32::max);
    let y0 = r.eave - (over * slope0).min(0.35);
    let mut rings = vec![r.ring(0.0, y0, true)];
    for &(s, h) in &steps[1..] {
        rings.push(r.ring(s, r.eave + h, false));
    }
    let centre = Vec3::new((r.x0 + r.x1) * 0.5, r.eave + h_last * 0.3, (r.z0 + r.z1) * 0.5);
    let wall = r.wall;
    let roof = r.color;
    let face = |m: &mut MeshBuilder, q: [Vec3; 4]| {
        let e0 = q[1].distance(q[0]);
        let e1 = q[2].distance(q[3]);
        if e0 < 1e-3 && e1 < 1e-3 {
            return;
        }
        let n = if e0 >= 1e-3 {
            (q[1] - q[0]).cross(q[3] - q[0])
        } else {
            (q[2] - q[3]).cross(q[0] - q[3])
        };
        let mid = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        let n = if n.dot(mid - centre) < 0.0 { -n } else { n }.normalize_or(Vec3::Y);
        if n.y.abs() < 0.08 {
            // A gable wall.
            if e0 < 1e-3 {
                m.tri_facing(q[0], q[2], q[3], n, wall);
            } else if e1 < 1e-3 {
                m.tri_facing(q[0], q[1], q[2], n, wall);
            } else {
                m.quad_facing(q, n, wall);
            }
            return;
        }
        let c = shade(roof, 0.9 + 0.1 * n.y);
        m.surface(Glow::Roof, |m| {
            if e0 < 1e-3 {
                m.tri_facing(q[0], q[2], q[3], n, c);
            } else if e1 < 1e-3 {
                m.tri_facing(q[0], q[1], q[2], n, c);
            } else {
                m.quad_facing(q, n, c);
            }
        });
    };
    for k in 0..rings.len() - 1 {
        let (a, b) = (&rings[k].pts, &rings[k + 1].pts);
        for e in 0..8 {
            let e1 = (e + 1) % 8;
            face(m, [a[e], a[e1], b[e1], b[e]]);
        }
    }
    // Gable walls under the first ring (from the eave's wall line down to
    // the overhang's height) are inside the walls; a flat top closes the
    // last ring.
    let last = &rings[rings.len() - 1].pts;
    let (w_top, d_top) = (last[2].x - last[6].x, last[0].z - last[4].z);
    if w_top > 0.05 && d_top > 0.05 {
        let ys = last[0].y;
        let c = Vec3::new((last[2].x + last[6].x) * 0.5, ys, (last[0].z + last[4].z) * 0.5);
        let flat = shade(roof, 0.82);
        m.surface(Glow::Roof, |m| m.fan_up(c, last, lin(flat)));
    }
    if m.lod {
        return;
    }
    // Fascia boards under the eaves of sloped sides, the soffit.
    let first = &rings[0].pts;
    let dark = shade(roof, 0.6);
    let t = 0.16;
    for (i, e) in [(0usize, 0usize), (1, 2), (2, 4), (3, 6)] {
        if !r.sloped[i] {
            continue;
        }
        let (p, q) = (first[e], first[e + 1]);
        let n = match i {
            0 => Vec3::Z,
            1 => Vec3::X,
            2 => Vec3::NEG_Z,
            _ => Vec3::NEG_X,
        };
        m.quad_facing([p, q, q - Vec3::Y * t, p - Vec3::Y * t], n, dark);
        if m.fine && i % 2 == 0 {
            // Gutter.
            let g = palette::METAL_DARK;
            let o = n * 0.07;
            let (a, b) = (p + o - Vec3::Y * 0.16, q + o - Vec3::Y * 0.04);
            m.cuboid(a.min(b), a.max(b), g);
        }
    }
    let soffit = shade(wall, 0.72);
    let yl = first[0].y - t;
    let ring_low: Vec<Vec3> = first.iter().map(|p| p.with_y(yl)).collect();
    let c = Vec3::new((r.x0 + r.x1) * 0.5, yl, (r.z0 + r.z1) * 0.5);
    for i in 0..8 {
        let (a, b) = (ring_low[i], ring_low[(i + 1) % 8]);
        if a.distance(b) > 1e-3 {
            m.tri_facing(c, a, b, -Vec3::Y, soffit);
        }
    }
    // Ridge cap along a ridge line.
    let cap = shade(roof, 0.72);
    if s_last >= r.max_inset() - 1e-3 {
        let (w, h) = (0.13, 0.09);
        if d_top <= 0.05 && w_top > 0.1 {
            let (xa, xb, z, y) = (last[6].x, last[2].x, last[0].z, last[0].y);
            for s in [1.0, -1.0] {
                m.quad_facing(
                    [
                        Vec3::new(xa, y - 0.03, z + s * w),
                        Vec3::new(xb, y - 0.03, z + s * w),
                        Vec3::new(xb, y + h, z),
                        Vec3::new(xa, y + h, z),
                    ],
                    Vec3::new(0.0, 1.0, s).normalize(),
                    cap,
                );
            }
        } else if w_top <= 0.05 && d_top > 0.1 {
            let (za, zb, x, y) = (last[4].z, last[0].z, last[0].x, last[0].y);
            for s in [1.0, -1.0] {
                m.quad_facing(
                    [
                        Vec3::new(x + s * w, y - 0.03, za),
                        Vec3::new(x + s * w, y - 0.03, zb),
                        Vec3::new(x, y + h, zb),
                        Vec3::new(x, y + h, za),
                    ],
                    Vec3::new(s, 1.0, 0.0).normalize(),
                    cap,
                );
            }
        }
    } else {
        // A flat top: a metal edge round it (near).
        m.fine_only(|m| {
            for i in 0..8 {
                let (a, b) = (last[i], last[(i + 1) % 8]);
                if a.distance(b) > 1e-3 {
                    let n = Vec3::new((a + b).x * 0.5 - c.x, 0.0, (a + b).z * 0.5 - c.z).normalize_or(Vec3::Y);
                    m.quad_facing([a, b, b + Vec3::Y * 0.08, a + Vec3::Y * 0.08], n, palette::METAL_DARK);
                }
            }
        });
    }
}

/// How a dormer is roofed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DormerRoof {
    /// A little gable facing out.
    Gable,
    /// A flat top with a cornice (on a mansard).
    Flat,
    /// One slope back into the roof.
    Shed,
}

/// A dormer in side `side` (0 front, 1 right, 2 back, 3 left) of roof `r`
/// at `a` along that side (the world x of a front or back dormer, the
/// world z of a side one), `w` wide, a window `wh` high; its front stands
/// `s0` in from the wall line.
#[allow(clippy::too_many_arguments)]
pub(super) fn dormer(
    m: &mut MeshBuilder,
    r: &RoofShape,
    side: usize,
    a: f32,
    w: f32,
    wh: f32,
    s0: f32,
    kind: DormerRoof,
    cheek: Color,
    front: Color,
    win: &WinStyle,
) {
    // The side's outward normal, the way along it seen from outside, and
    // the point at `a` on its wall line.
    let (n, u, base) = match side {
        0 => (Vec3::Z, Vec3::X, Vec3::new(a, 0.0, r.z1)),
        1 => (Vec3::X, Vec3::NEG_Z, Vec3::new(r.x1, 0.0, a)),
        2 => (Vec3::NEG_Z, Vec3::NEG_X, Vec3::new(a, 0.0, r.z0)),
        _ => (Vec3::NEG_X, Vec3::Z, Vec3::new(r.x0, 0.0, a)),
    };
    let at = |da: f32, s: f32, y: f32| base + u * da - n * s + Vec3::Y * y;
    let yb = r.eave + r.profile_at(s0);
    let yt = yb + wh + 0.45;
    let rise = match kind {
        DormerRoof::Gable => w * 0.5 * 0.9,
        DormerRoof::Flat => 0.18,
        DormerRoof::Shed => 0.25,
    };
    let s_back = r.inset_for(yt + rise - r.eave + 0.15);
    if s_back <= s0 + 0.3 || yt + 0.2 > r.top() {
        return;
    }
    let (a0, a1) = (-w * 0.5, w * 0.5);
    let low = yb - 0.35;
    if m.lod {
        // The distant model: a box under a slope.
        m.quad_facing(
            [at(a0, s0, low), at(a1, s0, low), at(a1, s0, yt), at(a0, s0, yt)],
            n,
            front,
        );
        let top = if kind == DormerRoof::Gable { yt + rise * 0.5 } else { yt };
        m.quad_facing(
            [at(a0, s0, yt), at(a1, s0, yt), at(a1, s_back, top), at(a0, s_back, top)],
            Vec3::Y,
            r.color,
        );
        return;
    }
    // Front: a little wall with the window (a real opening near).
    let fr = Face {
        origin: at(a0, s0, 0.0),
        u,
        n,
        width: w,
    };
    let mut holes = Vec::new();
    let mut st = *win;
    st.surround = None;
    window(
        m,
        &fr,
        &mut holes,
        w * 0.5,
        yb + 0.25,
        (w - 0.45).max(0.5),
        wh,
        &st,
        Head::Plain,
    );
    wall(m, &fr, 0.0, w, &[Band::new(low, yt, front, None)], &holes);
    // Cheeks clad like the roof.
    m.surface(Glow::Roof, |m| {
        for (x, nn) in [(a0, -u), (a1, u)] {
            m.quad_facing(
                [at(x, s0, low), at(x, s_back, low), at(x, s_back, yt), at(x, s0, yt)],
                nn,
                cheek,
            );
        }
    });
    let o = 0.12;
    match kind {
        DormerRoof::Gable => {
            let apex = |s: f32| at(0.0, s, yt + rise);
            m.surface(Glow::Roof, |m| {
                for (x, sgn) in [(a0 - o, -1.0), (a1 + o, 1.0)] {
                    let nn = (Vec3::Y * (w * 0.5) + u * sgn * rise).normalize();
                    m.quad_facing(
                        [
                            at(x, s0 - o, yt - 0.08),
                            at(x, s_back, yt - 0.08),
                            apex(s_back),
                            apex(s0 - o),
                        ],
                        nn,
                        r.color,
                    );
                }
            });
            m.tri_facing(at(a0, s0, yt), at(a1, s0, yt), apex(s0), n, front);
        }
        DormerRoof::Flat | DormerRoof::Shed => {
            let back_y = if kind == DormerRoof::Shed { yt + rise } else { yt };
            let fy = if kind == DormerRoof::Shed { yt - 0.05 } else { yt + rise };
            let c = if kind == DormerRoof::Shed {
                r.color
            } else {
                shade(r.color, 0.7)
            };
            m.surface(Glow::Roof, |m| {
                m.quad_facing(
                    [
                        at(a0 - o, s0 - o, fy),
                        at(a1 + o, s0 - o, fy),
                        at(a1 + o, s_back, back_y),
                        at(a0 - o, s_back, back_y),
                    ],
                    Vec3::Y,
                    c,
                )
            });
            if !m.lod {
                let ff = Face {
                    origin: at(a0 - o, s0 - o, 0.0),
                    u,
                    n,
                    width: w + 2.0 * o,
                };
                let edge = if kind == DormerRoof::Flat {
                    win.sill
                } else {
                    shade(r.color, 0.6)
                };
                ff.rect(m, 0.0, w + 2.0 * o, fy - 0.16, fy, 0.0, edge);
            }
        }
    }
}

/// A roof light flush in side `side` (0 front, 2 back) of roof `r` at `x`,
/// its lower edge `s` in from the wall line.
pub(super) fn roof_light(m: &mut MeshBuilder, r: &RoofShape, side: usize, x: f32, s: f32) {
    m.detail_only(|m| {
        let (w, l) = (0.75, 1.1);
        let sg = if side == 0 { 1.0 } else { -1.0 };
        let z_of = |s: f32| if side == 0 { r.z1 - s } else { r.z0 + s };
        let s1 = r.inset_for(r.profile_at(s) + l * 0.6).max(s + 0.5);
        let p = |x: f32, s: f32| {
            let z = z_of(s);
            Vec3::new(x, r.height_at(x, z) + 0.04, z)
        };
        let q = [
            p(x - w * 0.5, s),
            p(x + w * 0.5, s),
            p(x + w * 0.5, s1),
            p(x - w * 0.5, s1),
        ];
        let n = (q[1] - q[0]).cross(q[3] - q[0]).normalize_or(Vec3::Y);
        let n = if n.y < 0.0 { -n } else { n };
        let _ = sg;
        m.quad_facing(q, n, palette::METAL_DARK);
        let inset = |v: Vec3, c: Vec3| v + (c - v) * 0.15 + n * 0.01;
        let c = (q[0] + q[2]) * 0.5;
        let g = q.map(|v| inset(v, c));
        m.glow(Glow::Window, wrand(c), |m| m.quad_facing(g, n, palette::TOWN_GLASS));
    });
}

/// A chimney stack from `y0` to `y1` at `(x, z)`: rendered or brick, a
/// stone cap (not far) and pots (near).
pub(super) fn stack(m: &mut MeshBuilder, x: f32, z: f32, y0: f32, y1: f32, color: Color, brick: bool) {
    let (hw, hd) = (0.42, 0.3);
    let body = |m: &mut MeshBuilder| {
        m.cuboid2(
            Vec3::new(x - hw, y0, z - hd),
            Vec3::new(x + hw, y1, z + hd),
            color,
            shade(color, 0.45),
        )
    };
    if brick {
        m.surface(Glow::Brick, body);
    } else {
        body(m);
    }
    if m.lod {
        return;
    }
    let cap = palette::TOWN_TRIMS[2];
    m.quad_up(
        [
            Vec3::new(x - hw - 0.07, y1 + 0.1, z - hd - 0.07),
            Vec3::new(x + hw + 0.07, y1 + 0.1, z - hd - 0.07),
            Vec3::new(x + hw + 0.07, y1 + 0.1, z + hd + 0.07),
            Vec3::new(x - hw - 0.07, y1 + 0.1, z + hd + 0.07),
        ],
        lin(shade(cap, 0.8)),
    );
    m.fine_only(|m| {
        m.cuboid2(
            Vec3::new(x - hw - 0.07, y1, z - hd - 0.07),
            Vec3::new(x + hw + 0.07, y1 + 0.1, z + hd + 0.07),
            cap,
            shade(cap, 0.8),
        );
        let pot = Color::srgb_u32(0xB0684A);
        for k in [-0.18, 0.18] {
            m.cylinder(Vec3::new(x + k, y1 + 0.1, z), 0.09, 0.3, 6, pot, shade(pot, 0.4));
        }
    });
}

// ------------------------------------------------------------------ turrets

/// How a corner turret is crowned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Crown {
    /// A pointed spire.
    Spire,
    /// A bell-shaped cap with a lantern spike.
    Bell,
}

/// A corner turret: an oriel of `sides` facets round `c` (radius `rad`)
/// from `y0` (a corbel under it) to `y1`, windows on the facets facing
/// `out` (within 100 degrees), a crowned roof.
#[allow(clippy::too_many_arguments)]
pub(super) fn turret(
    m: &mut MeshBuilder,
    c: Vec2,
    rad: f32,
    sides: u32,
    y0: f32,
    y1: f32,
    floors: &[(f32, f32)],
    out: Vec2,
    crown: Crown,
    wall: Color,
    trim: Color,
    roof: Color,
    win: &WinStyle,
) {
    let n = sides as usize;
    let phase = out.y.atan2(out.x);
    let pt = |i: usize, r: f32| {
        let a = phase + (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
        Vec2::new(c.x + r * a.cos(), c.y + r * a.sin())
    };
    let ring: Vec<Vec2> = (0..n).map(|i| pt(i, rad)).collect();
    // The drum.
    m.prism(&ring, y0, y1, wall, None);
    // Corbel: a cone narrowing down to the wall (a stepped one far).
    let apex = Vec3::new(c.x, y0 - rad * 1.1, c.y);
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        let (p, q) = (Vec3::new(p.x, y0, p.y), Vec3::new(q.x, y0, q.y));
        let nn = ((p + q) * 0.5 - Vec3::new(c.x, y0, c.y)).normalize_or(Vec3::X) - Vec3::Y * 0.7;
        m.tri_facing(p, q, apex, nn, shade(trim, 0.9));
    }
    // Bands at each floor (near) and a cornice at the top (not far).
    m.fine_only(|m| {
        for &(fy, _) in floors.iter().skip(1) {
            let band: Vec<Vec2> = (0..n).map(|i| pt(i, rad + 0.06)).collect();
            m.prism(&band, fy - 0.12, fy, trim, None);
        }
    });
    if !m.lod {
        let top: Vec<Vec2> = (0..n).map(|i| pt(i, rad + 0.1)).collect();
        m.prism(&top, y1 - 0.25, y1, trim, None);
    }
    // Windows on the facets facing out.
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        let mid = (p + q) * 0.5;
        let dir = (mid - c).normalize_or(Vec2::X);
        if dir.dot(out.normalize_or(Vec2::X)) < -0.2 {
            continue;
        }
        let width = p.distance(q);
        // (Rightwards seen from outside: from `q` round to `p`.)
        let f = Face {
            origin: Vec3::new(q.x, 0.0, q.y),
            u: Vec3::new(p.x - q.x, 0.0, p.y - q.y) / width,
            n: Vec3::new(dir.x, 0.0, dir.y),
            width,
        };
        for &(fy, fh) in floors {
            let ww = (width - 0.3).clamp(0.4, 0.9);
            let mut st = *win;
            st.surround = None;
            flat_window(m, &f, width * 0.5, fy + 0.8, ww, fh, &st);
        }
    }
    // The crown.
    let base = Vec3::new(c.x, y1, c.y);
    let r0 = rad + 0.1;
    let profile: &[(f32, f32)] = match crown {
        Crown::Spire => &[(1.0, 0.0), (0.0, 2.6)],
        Crown::Bell => &[(1.0, 0.0), (0.8, 0.7), (0.3, 1.35), (0.0, 2.3)],
    };
    let h = rad * 2.3;
    let pts = |k: usize| -> Vec<Vec3> {
        let (rr, yy) = profile[k];
        (0..n)
            .map(|i| {
                let p = pt(i, r0 * rr);
                Vec3::new(p.x, base.y + yy * h * 0.5, p.y)
            })
            .collect()
    };
    m.surface(Glow::Roof, |m| {
        for k in 0..profile.len() - 1 {
            let (lo, hi) = (pts(k), pts(k + 1));
            for i in 0..n {
                let j = (i + 1) % n;
                let mid = (lo[i] + lo[j]) * 0.5;
                let nn = Vec3::new(mid.x - c.x, 0.4, mid.z - c.y).normalize();
                if profile[k + 1].0 < 1e-3 {
                    m.tri_facing(lo[i], lo[j], hi[i], nn, roof);
                } else {
                    m.quad_facing([lo[i], lo[j], hi[j], hi[i]], nn, roof);
                }
            }
        }
    });
    // Finial (near).
    let tip = base.y + profile[profile.len() - 1].1 * h * 0.5;
    m.fine_only(|m| {
        m.cylinder(
            Vec3::new(c.x, tip - 0.1, c.y),
            0.04,
            0.9,
            4,
            palette::METAL_DARK,
            palette::METAL_DARK,
        );
        props::blob(
            m,
            Vec3::new(c.x, tip + 0.45, c.y),
            Vec3::splat(0.1),
            Color::srgb_u32(0xC9A23A),
            0.0,
        )
    });
}

#[cfg(test)]
mod tests {
    use super::super::building_gen::{CORNER_LEFT, END_LEFT, END_RIGHT, Lod, ModelKey, OPEN_FRONT, VARIANTS, generate};
    use citysim_sim::{Form, Zone};

    /// The forms and levels of the town fabric: (name, kind, form, level,
    /// mean triangles of the middle and distant models before the
    /// restyle).
    const CASES: [(&str, Zone, Form, u8, [usize; 2]); 17] = [
        ("terrace L1", Zone::Residential, Form::Terrace, 1, [449, 191]),
        ("terrace L2", Zone::Residential, Form::Terrace, 2, [511, 206]),
        ("terrace L3", Zone::Residential, Form::Terrace, 3, [525, 208]),
        ("block row L1", Zone::Residential, Form::Row, 1, [561, 339]),
        ("block row L3", Zone::Residential, Form::Row, 3, [559, 336]),
        ("block corner L3", Zone::Residential, Form::Corner, 3, [578, 350]),
        ("town house L1", Zone::Mixed, Form::Row, 1, [380, 141]),
        ("town house L2", Zone::Mixed, Form::Row, 2, [543, 215]),
        ("town house L3", Zone::Mixed, Form::Row, 3, [765, 347]),
        ("town corner L1", Zone::Mixed, Form::Corner, 1, [387, 148]),
        ("town corner L2", Zone::Mixed, Form::Corner, 2, [550, 224]),
        ("town corner L3", Zone::Mixed, Form::Corner, 3, [786, 364]),
        ("shop row L1", Zone::Commercial, Form::Row, 1, [332, 104]),
        ("shop row L2", Zone::Commercial, Form::Row, 2, [521, 176]),
        ("shop corner L1", Zone::Commercial, Form::Corner, 1, [334, 106]),
        ("shop corner L2", Zone::Commercial, Form::Corner, 2, [533, 184]),
        ("shop L2", Zone::Commercial, Form::Detached, 2, [482, 160]),
    ];

    /// Mean triangles (near, mid, far) over every variant of a case on
    /// lots one and two cells wide, two deep.
    fn mean(kind: Zone, form: Form, level: u8, flags: u8, ends: u8) -> [usize; 3] {
        let mut t = [0usize; 3];
        let mut n = 0;
        for cells in [(1, 2), (2, 2)] {
            for variant in 0..VARIANTS as u8 {
                let key = ModelKey {
                    form,
                    ends,
                    ..ModelKey::of(kind, cells, level, variant | flags)
                };
                for (i, l) in Lod::ALL.into_iter().enumerate() {
                    t[i] += generate(key, l).triangle_count();
                }
                n += 1;
            }
        }
        t.map(|x| x / n)
    }

    /// Triangles per form and level, printed (`--nocapture`), with the
    /// budget: the middle and distant models stay within about 10 % of what
    /// they were before (the near ones may be richer).
    #[test]
    fn town_triangle_budgets() {
        let mut over = Vec::new();
        for (name, kind, form, level, before) in CASES {
            // Every flag set (a corner on its left, a café's tables out,
            // both ends of the row standing free) stays in the budget.
            for (flags, ends) in [(0, 0), (CORNER_LEFT | OPEN_FRONT, 0), (0, END_LEFT | END_RIGHT)] {
                let t = mean(kind, form, level, flags, ends);
                println!(
                    "TRI {name:<16} {flags:>3} {ends} near {:>6} mid {:>6} ({:>4}) far {:>6} ({:>4})",
                    t[0], t[1], before[0], t[2], before[1]
                );
                if t[1] as f32 > before[0] as f32 * 1.1 || t[2] as f32 > before[1] as f32 * 1.1 {
                    over.push(name);
                }
            }
        }
        assert!(over.is_empty(), "over budget: {over:?}");
    }
}

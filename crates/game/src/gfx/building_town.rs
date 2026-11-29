//! The town fabric's buildings, put together from `building_facade`'s
//! parts: rows and corners of perimeter blocks of flats (`Kind::Block`),
//! the town centre's houses with a shop, café or office below
//! (`Kind::Town`), shop rows (`Kind::ShopRow`) and town terraces
//! (`Kind::Terrace`).
//!
//! What a street of them shares and what varies:
//! * the same storey heights for a kind and level (ground floor, upper
//!   floors, the plinth), so the eaves and plinths line up along a street;
//!   storeys come from the level, never from the seed;
//! * by seed: the render (pastel ochre, cream, pink, pale green, white; a
//!   few in brick), the stone trim, the plinth, the window axes' rhythm,
//!   the heads of the windows, a projecting centre bay (risalit) with a
//!   gabled wall dormer on some, an oriel on others, balconies, the roof
//!   (a mansard with dormers, a steep pitched roof with dormers or roof
//!   lights, a gable to the street on the narrow town houses), chimneys;
//! * a corner building turns the corner with a turret (a round or
//!   polygonal oriel under a spire or a bell cap) or a cut corner; fronts
//!   on both streets.
//!
//! Every random number is drawn before anything is drawn and whatever the
//! level of detail, the corner's side or a café's street: the doors (which
//! the simulation knows from `walk/door_table.rs`) depend only on the
//! lot, the level and the variant's seed.

use bevy::prelude::*;

use super::building_facade::{
    self as fa, Band, Crown, DormerRoof, Head, Hole, RoofShape, Trade, WinStyle, balcony, front_door, ring_roof,
    shop_front, window,
};
use super::building_gen::{
    Face, Rect, chimney_c, fence, flat_patch, flat_roof, garden_wall, hedge, lot_ground, roof_details,
};
use super::lot_props;
use super::mesh_util::{Glow, MeshBuilder};
use super::names;
use super::noise::Stream;
use super::palette::{self, mix, shade};

/// What a town building is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Terraced houses behind small front gardens.
    Terrace,
    /// A row of a perimeter block of flats.
    Block,
    /// A town-centre house: a shop, café or office below, flats above.
    Town,
    /// A row of shops (one or two storeys).
    ShopRow,
}

/// What is on the ground floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ground {
    Flats,
    Shop,
    Office,
}

/// A town building to make.
#[derive(Debug, Clone, Copy)]
pub(super) struct Spec {
    pub kind: Kind,
    pub storeys: u32,
    pub ground: Ground,
    /// Joined to its neighbours (else free-standing with a margin).
    pub joined: bool,
    /// On a corner lot: fronts on the side street too.
    pub corner: bool,
    /// The corner's side street is on the left (`-x`), else the right.
    pub left: bool,
    /// Fronts a pedestrian street or a square (café tables out front).
    pub open: bool,
    /// A joined building's party walls (left `-x`, right `+x`) that no
    /// neighbour stands against: windows, the plinth and the cornice run
    /// round the end of the row.
    pub free: [bool; 2],
}

/// Ground floor height, upper storey height and plinth of a kind: the same
/// for every building of the kind, so a street's eaves line up.
fn heights(kind: Kind) -> (f32, f32, f32) {
    match kind {
        Kind::Terrace => (3.1, 2.9, 0.5),
        Kind::Block => (3.8, 3.1, 0.9),
        Kind::Town | Kind::ShopRow => (3.8, 3.1, 0.35),
    }
}

/// Eave height of a kind with `storeys` floors (a one-storey shop row has
/// a parapet).
pub(super) fn eave_of(kind: Kind, storeys: u32) -> f32 {
    let (gh, uh, _) = heights(kind);
    if kind == Kind::ShopRow && storeys <= 1 {
        gh + 0.75
    } else {
        gh + (storeys.max(1) - 1) as f32 * uh
    }
}

/// Window axes across `span`: about `spacing` apart, an odd number if
/// asked (a centre axis).
fn axes(span: f32, spacing: f32, odd: bool) -> Vec<f32> {
    let mut n = ((span - 0.8) / spacing).round().max(1.0) as usize;
    if odd && n.is_multiple_of(2) {
        n = if (span - 0.8) / spacing > n as f32 {
            n + 1
        } else {
            n - 1
        }
        .max(1);
    }
    (0..n).map(|k| span * (k as f32 + 0.5) / n as f32).collect()
}

/// One wall of the building: a face, its span, bands, and the openings
/// put in it (holes the near model leaves open).
struct Wall {
    f: Face,
    a0: f32,
    a1: f32,
    bands: Vec<Band>,
    holes: Vec<Hole>,
}

impl Wall {
    fn new(f: Face, a0: f32, a1: f32, bands: Vec<Band>) -> Wall {
        Wall {
            f,
            a0,
            a1,
            bands,
            holes: Vec::new(),
        }
    }

    fn draw(&self, m: &mut MeshBuilder) {
        fa::wall(m, &self.f, self.a0, self.a1, &self.bands, &self.holes);
    }
}

/// A face along `u` from `origin` (outward normal `u x Y`).
fn face(origin: Vec3, u: Vec3, width: f32) -> Face {
    Face {
        origin,
        u,
        n: u.cross(Vec3::Y),
        width,
    }
}

/// Window head for floor `s` of `storeys` in heads style `style`.
fn head_of(style: u32, s: u32, storeys: u32) -> Head {
    let top = s + 1 == storeys && storeys >= 3;
    match (style, s) {
        (_, 0) => {
            if style == 2 {
                Head::Keystone
            } else {
                Head::Plain
            }
        }
        (0, 1) => Head::Pediment,
        (0, _) if !top => Head::Hood,
        (1, _) if !top => Head::Hood,
        (2, _) => Head::Keystone,
        _ => Head::Plain,
    }
}

/// Make the building `spec` on `lot`.
pub(super) fn build(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, spec: Spec) {
    if spec.kind == Kind::Terrace {
        terrace(m, rng, lot, spec.storeys, spec.free);
        return;
    }
    let (gh, uh, ph) = heights(spec.kind);
    let storeys = spec.storeys.max(1);
    // ---- every draw, first.
    let brick = rng.chance(match spec.kind {
        Kind::Block => 0.14,
        Kind::Town => 0.08,
        _ => 0.15,
    });
    let render = rng.pick(&palette::TOWN_RENDERS);
    let brick_col = rng.pick(&palette::BRICKS);
    let trim_k = rng.below(10);
    let sandstone = rng.pick(&palette::TOWN_TRIMS);
    let plinth = rng.pick(&palette::PLINTHS);
    let roof_col = rng.pick(&palette::TOWN_ROOFS);
    let dark_frames = rng.chance(0.15);
    let frame_dark = rng.pick(&[
        Color::srgb_u32(0x5A4030),
        Color::srgb_u32(0x2F4A3A),
        Color::srgb_u32(0x5C6168),
    ]);
    let door_col = rng.pick(&palette::DOORS);
    let bars = rng.below(4) as u8;
    let heads = rng.below(3);
    let surround = rng.chance(0.85);
    let spacing = rng.range(2.55, 3.0);
    let risalit_on = rng.chance(0.45);
    let oriel_on = rng.chance(0.35);
    let street_balc = rng.chance(0.5);
    let yard_balc = rng.chance(0.7);
    let roof_k = rng.below(10);
    let rise = rng.range(4.3, 5.0);
    let dormer_k = rng.below(3);
    let wall_dormer = rng.chance(0.65);
    let chimneys = rng.below(3);
    let rustic = rng.chance(0.6);
    let trade = Trade::ALL[rng.below(Trade::ALL.len() as u32) as usize];
    let name_seed = rng.next_u32();
    let cafe_extra = rng.chance(0.12);
    let door_t = rng.f();
    let flats_left = rng.chance(0.5);
    let awning_on = rng.chance(0.65);
    let awning_col = rng.pick(&palette::AWNINGS);
    let stripes = rng.chance(0.4);
    let hang = rng.chance(0.6);
    let shop_col = rng.pick(&palette::SHOP_FRONTS);
    let ink_k = rng.below(2);
    let wall_letters = rng.chance(0.3);
    let turret_on = rng.chance(0.6);
    let crown = if rng.chance(0.5) { Crown::Spire } else { Crown::Bell };
    let turret_sides = if rng.chance(0.5) { 8 } else { 6 };
    let cafe_open = rng.chance(0.18);

    // ---- the look.
    let wall_c = if brick { brick_col } else { render };
    let finish = brick.then_some(Glow::Brick);
    let trim = if brick {
        sandstone
    } else {
        match trim_k {
            0..=5 => sandstone,
            6..=7 => mix(render, palette::WINDOW_FRAME, 0.6),
            _ => palette::TOWN_TRIMS[3],
        }
    };
    let frame = if dark_frames { frame_dark } else { palette::WINDOW_FRAME };
    let win = WinStyle {
        frame,
        glass: palette::TOWN_GLASS,
        surround: surround.then_some(trim),
        sill: trim,
        reveal: if brick { shade(trim, 0.92) } else { shade(render, 0.95) },
        bars,
    };
    let shop = spec.ground == Ground::Shop;
    let office = spec.ground == Ground::Office;
    // A pedestrian street or a square draws cafés.
    let trade = if shop && ((cafe_extra && spec.kind == Kind::Town) || (cafe_open && spec.open)) {
        Trade::Cafe
    } else {
        trade
    };
    let one_storey = spec.kind == Kind::ShopRow && storeys == 1;

    // ---- the body.
    let side_m = if spec.joined { 0.0 } else { 0.6 };
    let front_set = if spec.joined { 0.4 } else { 1.4 };
    let depth = match spec.kind {
        Kind::ShopRow if one_storey => 11.0,
        Kind::ShopRow => 12.0,
        _ => 12.5,
    };
    let z1 = lot.z1 - front_set;
    let mut r = Rect {
        x0: lot.x0 + side_m,
        x1: lot.x1 - side_m,
        z0: (z1 - depth).max(lot.z0 + 0.3),
        z1,
    };
    if spec.corner {
        r.z0 = lot.z0 + 0.3;
    }
    let (w, d) = (r.w(), r.d());
    let eave = eave_of(spec.kind, storeys);
    let floor_y = |s: u32| if s == 0 { 0.0 } else { gh + (s - 1) as f32 * uh };
    let corner = spec.corner;
    let right = corner && !spec.left;
    let left = corner && spec.left;
    let cut = if corner && !turret_on && !one_storey {
        2.2f32.min(w * 0.3)
    } else {
        0.0
    };
    let turret = corner && turret_on && storeys >= 3;
    // The ends of the row that stand free (not the corner's side street).
    let free_l = spec.joined && spec.free[0] && !left;
    let free_r = spec.joined && spec.free[1] && !right;
    let faces = Face::of(r, 0.0);
    let front = faces[0];

    lot_ground(m, lot, palette::PAVING);
    // The courtyard behind: setts.
    if r.z0 - lot.z0 > 0.6 {
        flat_patch(
            m,
            Rect {
                x0: lot.x0,
                x1: lot.x1,
                z0: lot.z0,
                z1: r.z0,
            },
            0.04,
            mix(palette::PAVING, palette::PLINTHS[2], 0.45),
        );
    }

    // ---- bands of the fronts, the back, the party walls.
    // (A one-storey shop's parapet tops its walls.)
    let wall_top = if one_storey { eave - 0.4 } else { eave };
    let upper = Band::new(gh, wall_top, wall_c, finish);
    let ground_col = if brick {
        shade(plinth, 1.08)
    } else if rustic {
        mix(render, trim, 0.55)
    } else {
        render
    };
    let ground_finish = if rustic || brick { Some(Glow::Siding) } else { None };
    let front_bands: Vec<Band> = match spec.kind {
        Kind::Block => vec![
            Band::new(0.0, ph, plinth, Some(Glow::Siding)),
            Band::new(ph, gh, ground_col, ground_finish),
            upper,
        ],
        _ if one_storey => vec![
            Band::new(0.0, ph, plinth, None),
            Band::new(ph, wall_top, wall_c, finish),
        ],
        _ => vec![
            Band::new(0.0, ph, plinth, None),
            Band::new(ph, gh, ground_col, ground_finish),
            upper,
        ],
    };
    let back_bands = vec![
        Band::new(0.0, 0.4, shade(plinth, 0.92), None),
        Band::new(0.4, wall_top, wall_c, finish),
    ];
    let plain_bands = vec![Band::new(0.0, wall_top, wall_c, finish)];

    // ---- the front: axes, a projecting centre bay, an oriel.
    let ax = axes(w, spacing, corner);
    let n = ax.len();
    let ax_w = w / n as f32;
    let k_door = n / 2;
    let risalit = risalit_on && !corner && !one_storey && n >= 3 && storeys >= 3;
    let rd = 0.35;
    let (ra0, ra1) = if n % 2 == 1 {
        (ax[n / 2] - ax_w * 0.5 - 0.25, ax[n / 2] + ax_w * 0.5 + 0.25)
    } else {
        (ax[n / 2 - 1] - ax_w * 0.5 - 0.2, ax[n / 2] + ax_w * 0.5 + 0.2)
    };
    let oriel = oriel_on && !risalit && !corner && storeys >= 3 && n >= 3;
    let k_oriel = n / 2;
    // The corner end of the front (turret or cut): axes too near it stay
    // blank above the ground floor.
    let corner_end = |a: f32| -> bool {
        if !corner {
            return false;
        }
        let from = if right { w - a } else { a };
        (turret && from < 2.7) || (cut > 0.0 && from < cut + 0.75)
    };
    // Faces of the front: the main wall (cut short at a chamfer), the bay
    // and its returns.
    let (fa0, fa1) = if right {
        (0.0, w - cut)
    } else if left {
        (cut, w)
    } else {
        (0.0, w)
    };
    let mut walls: Vec<Wall> = Vec::new();
    walls.push(Wall::new(front, fa0, fa1, front_bands.clone()));
    // Over a shop the bay starts above the ground floor.
    let bay_from = if spec.ground == Ground::Flats { 0.0 } else { gh };
    let bay_bands: Vec<Band> = front_bands
        .iter()
        .copied()
        .filter(|b| b.b0 >= bay_from - 1e-3)
        .collect();
    let bay = risalit.then(|| {
        let f = face(front.at(ra0, 0.0, rd), Vec3::X, ra1 - ra0);
        walls.push(Wall::new(f, 0.0, ra1 - ra0, bay_bands.clone()));
        let l = face(front.at(ra0, 0.0, 0.0), Vec3::Z, rd);
        let rr = face(front.at(ra1, 0.0, rd), Vec3::NEG_Z, rd);
        walls.push(Wall::new(l, 0.0, rd, bay_bands.clone()));
        walls.push(Wall::new(rr, 0.0, rd, bay_bands.clone()));
        if bay_from > 0.0 {
            m.quad_facing(
                [
                    front.at(ra0, bay_from, 0.0),
                    front.at(ra1, bay_from, 0.0),
                    front.at(ra1, bay_from, rd),
                    front.at(ra0, bay_from, rd),
                ],
                -Vec3::Y,
                shade(trim, 0.7),
            );
        }
        f
    });
    // The wall an opening at `a` along the front goes in (index into
    // `walls`) and its position there.
    let on_front = |a: f32| -> (usize, f32) {
        if risalit && a > ra0 && a < ra1 {
            (1, a - ra0)
        } else {
            (0, a)
        }
    };

    // ---- ground floor of the front.
    let mut doors_at: Vec<f32> = Vec::new();
    let mut shop_span: Option<(f32, f32, f32)> = None;
    match spec.ground {
        Ground::Flats => {
            for (k, &a) in ax.iter().enumerate() {
                let (wi, aa) = on_front(a);
                let wl = &mut walls[wi];
                if k == k_door {
                    front_door(m, &wl.f, &mut wl.holes, aa, 1.3, 2.55, door_col, trim, ground_col);
                    doors_at.push(a);
                } else if !(cut > 0.0 && corner_end(a)) {
                    window(
                        m,
                        &wl.f,
                        &mut wl.holes,
                        aa,
                        ph + 0.75,
                        1.15,
                        1.65,
                        &win,
                        head_of(heads, 0, storeys),
                    );
                }
            }
        }
        Ground::Shop | Ground::Office => {
            // The flats' own door at one end (town houses of two storeys
            // and up; a corner's is round the side).
            let flats_door = spec.kind == Kind::Town && storeys >= 2 && !corner;
            let (mut s0, mut s1): (f32, f32) = (0.45, w - 0.45);
            if flats_door {
                let a = if flats_left { 0.95 } else { w - 0.95 };
                let wl = &mut walls[0];
                front_door(m, &wl.f, &mut wl.holes, a, 1.1, 2.4, door_col, trim, ground_col);
                if flats_left {
                    s0 = 2.05;
                } else {
                    s1 = w - 2.05;
                }
            }
            if right {
                s1 = s1.min(w - cut - 0.45);
            }
            if left {
                s0 = s0.max(cut + 0.45);
            }
            let door = if corner {
                w * 0.5
            } else {
                s0 + 0.75 + door_t * (s1 - s0 - 1.5).max(0.0)
            };
            front.entrance(m, door);
            let wl = &mut walls[0];
            let t = shop.then_some(trade);
            shop_front(
                m,
                &wl.f,
                &mut wl.holes,
                s0,
                s1,
                3.0,
                Some(door),
                shop_col,
                t,
                Glow::Shop,
            );
            shop_span = Some((s0, s1, door));
        }
    }

    // ---- upper floors of the front.
    let balc_axes: Vec<usize> = if !street_balc || storeys < 3 {
        Vec::new()
    } else if risalit {
        vec![n / 2]
    } else if n >= 5 {
        vec![1, n - 2]
    } else if n == 3 && !oriel {
        vec![1]
    } else {
        Vec::new()
    };
    let balc_top = if risalit { storeys - 1 } else { 3.min(storeys - 1) };
    let mut balconies: Vec<(usize, f32, f32, f32)> = Vec::new();
    for s in 1..storeys {
        let y = floor_y(s);
        let top = s + 1 == storeys && storeys >= 4;
        let wh = if top {
            1.6
        } else if s == 1 {
            2.0
        } else {
            1.9
        };
        for (k, &a) in ax.iter().enumerate() {
            if corner_end(a) {
                continue;
            }
            if oriel && k == k_oriel && s + 1 < storeys {
                continue;
            }
            let (wi, aa) = on_front(a);
            let wl = &mut walls[wi];
            let balc = (balc_axes.contains(&k) && s < balc_top) || (oriel && k == k_oriel && s + 1 == storeys);
            if balc {
                window(
                    m,
                    &wl.f,
                    &mut wl.holes,
                    aa,
                    y + 0.05,
                    1.2,
                    2.45,
                    &win,
                    head_of(heads, s, storeys),
                );
                if !(oriel && k == k_oriel) {
                    balconies.push((wi, aa, y, 0.9));
                }
            } else {
                window(
                    m,
                    &wl.f,
                    &mut wl.holes,
                    aa,
                    y + 0.85,
                    1.15,
                    wh,
                    &win,
                    head_of(heads, s, storeys),
                );
            }
        }
    }
    // One-storey shops: a clerestory band over the fascia is the parapet.

    // ---- the side street (corner) or the free sides.
    let mut side_idx: Vec<usize> = if corner {
        vec![if right { 1 } else { 3 }]
    } else if !spec.joined {
        vec![1, 3]
    } else {
        Vec::new()
    };
    // (Ends of the row standing free: windows a little further apart than
    // the front's.)
    let free_idx: Vec<usize> = [(free_r, 1usize), (free_l, 3)]
        .into_iter()
        .filter_map(|(f, i)| f.then_some(i))
        .collect();
    side_idx.extend(&free_idx);
    let street_fi = corner.then_some(if right { 1 } else { 3 });
    for &fi in &side_idx {
        let f = faces[fi];
        let street = street_fi == Some(fi);
        let free_end = free_idx.contains(&fi);
        // Distance from the front corner to `a` along this face.
        let from_front = |a: f32| if fi == 1 { a } else { d - a };
        let (sa0, sa1) = if street && cut > 0.0 {
            if fi == 1 { (cut, d) } else { (0.0, d - cut) }
        } else {
            (0.0, d)
        };
        let bands = if street || free_end {
            front_bands.clone()
        } else {
            back_bands.clone()
        };
        let mut wl = Wall::new(f, sa0, sa1, bands);
        let sax = axes(d, if free_end { spacing * 1.6 } else { spacing }, false);
        let blank = |a: f32| {
            let t = from_front(a);
            street && ((turret && t < 2.7) || (cut > 0.0 && t < cut + 0.75))
        };
        // Ground floor: a shop front over the first part from the corner,
        // then the flats' door and windows.
        let shop_side = street && spec.ground != Ground::Flats;
        let shop_to = (d * 0.55).min(9.0);
        if shop_side {
            let (t0, t1) = (cut + 0.45, shop_to);
            let (b0, b1) = if fi == 1 { (t0, t1) } else { (d - t1, d - t0) };
            let t = shop.then_some(trade);
            shop_front(m, &wl.f, &mut wl.holes, b0, b1, 3.0, None, shop_col, t, Glow::Shop);
            if spec.kind == Kind::Town && storeys >= 2 {
                let a = if fi == 1 { shop_to + 1.1 } else { d - shop_to - 1.1 };
                front_door(m, &wl.f, &mut wl.holes, a, 1.1, 2.4, door_col, trim, ground_col);
            }
        }
        for s in 0..storeys {
            for &a in &sax {
                let t = from_front(a);
                if s > 0 && blank(a) {
                    continue;
                }
                if s == 0 {
                    if (street && cut > 0.0 && t < cut + 0.75) || (shop_side && t < shop_to + 2.0) {
                        continue;
                    }
                    if spec.ground != Ground::Flats && free_end {
                        // (The shop's back room: a blank wall.)
                        continue;
                    }
                    if spec.ground != Ground::Flats && !street {
                        // A free-standing shop's sides: high windows.
                        window(m, &wl.f, &mut wl.holes, a, 1.6, 1.1, 1.3, &win, Head::Plain);
                        continue;
                    }
                    let head = if free_end {
                        Head::Plain
                    } else {
                        head_of(heads, 0, storeys)
                    };
                    window(m, &wl.f, &mut wl.holes, a, ph + 0.75, 1.15, 1.65, &win, head);
                    continue;
                }
                let top = s + 1 == storeys && storeys >= 4;
                let wh = if top {
                    1.6
                } else if s == 1 {
                    2.0
                } else {
                    1.9
                };
                // (An end wall's windows are plainer than the fronts'.)
                let head = if free_end {
                    Head::Plain
                } else {
                    head_of(heads, s, storeys)
                };
                window(m, &wl.f, &mut wl.holes, a, floor_y(s) + 0.85, 1.15, wh, &win, head);
            }
        }
        walls.push(wl);
    }
    // ---- the cut corner's face.
    if cut > 0.0 {
        let (p, q) = if right {
            (Vec3::new(r.x1 - cut, 0.0, r.z1), Vec3::new(r.x1, 0.0, r.z1 - cut))
        } else {
            (Vec3::new(r.x0, 0.0, r.z1 - cut), Vec3::new(r.x0 + cut, 0.0, r.z1))
        };
        let cw = p.distance(q);
        let f = face(p, (q - p) / cw, cw);
        let mut wl = Wall::new(f, 0.0, cw, front_bands.clone());
        if spec.ground == Ground::Flats {
            window(
                m,
                &wl.f,
                &mut wl.holes,
                cw * 0.5,
                ph + 0.75,
                1.15,
                1.65,
                &win,
                Head::Keystone,
            );
        } else {
            // The corner shop's entrance (the front door is the one the
            // simulation uses).
            shop_front(
                m,
                &wl.f,
                &mut wl.holes,
                0.35,
                cw - 0.35,
                3.0,
                Some(cw * 0.5),
                shop_col,
                None,
                Glow::Shop,
            );
        }
        for s in 1..storeys {
            if street_balc && s + 1 < storeys {
                window(
                    m,
                    &wl.f,
                    &mut wl.holes,
                    cw * 0.5,
                    floor_y(s) + 0.05,
                    1.2,
                    2.45,
                    &win,
                    Head::Hood,
                );
                balconies.push((walls.len(), cw * 0.5, floor_y(s), 0.8));
            } else {
                window(
                    m,
                    &wl.f,
                    &mut wl.holes,
                    cw * 0.5,
                    floor_y(s) + 0.85,
                    1.15,
                    1.9,
                    &win,
                    head_of(heads, s, storeys),
                );
            }
        }
        walls.push(wl);
    }

    // ---- the back (the courtyard or the garden).
    {
        let f = faces[2];
        let mut wl = Wall::new(f, 0.0, w, back_bands.clone());
        // The back face runs from right to left seen from outside.
        let bax: Vec<f32> = ax.iter().map(|a| w - a).collect();
        for s in 0..storeys {
            for (k, &a) in bax.iter().enumerate() {
                if s == 0 {
                    if k == k_door {
                        // The way out to the courtyard (not a street door).
                        if !m.lod {
                            wl.f.rect(m, a - 0.55, a + 0.55, 0.0, 2.3, 0.04, shade(door_col, 0.9));
                        }
                        continue;
                    }
                    if spec.ground != Ground::Flats && !one_storey {
                        window(m, &wl.f, &mut wl.holes, a, 1.6, 1.0, 1.2, &win, Head::Plain);
                    } else if !one_storey {
                        window(m, &wl.f, &mut wl.holes, a, ph + 0.75, 1.15, 1.65, &win, Head::Plain);
                    } else {
                        window(m, &wl.f, &mut wl.holes, a, 1.4, 1.0, 1.4, &win, Head::Plain);
                    }
                    continue;
                }
                let y = floor_y(s);
                if k == k_door && storeys >= 3 {
                    // The stair: windows between the floors.
                    window(
                        m,
                        &wl.f,
                        &mut wl.holes,
                        a,
                        y - uh * 0.5 + 0.75,
                        0.9,
                        1.5,
                        &win,
                        Head::Plain,
                    );
                    continue;
                }
                let balc = yard_balc && k % 2 == 0 && spec.kind != Kind::ShopRow;
                if balc {
                    window(m, &wl.f, &mut wl.holes, a, y + 0.05, 1.1, 2.4, &win, Head::Plain);
                    balconies.push((walls.len(), a, y, 1.2));
                } else {
                    window(m, &wl.f, &mut wl.holes, a, y + 0.85, 1.1, 1.75, &win, Head::Plain);
                }
            }
        }
        walls.push(wl);
    }
    // ---- party walls (blank: a neighbour stands against them).
    if spec.joined {
        for fi in [1usize, 3] {
            if side_idx.contains(&fi) {
                continue;
            }
            let f = faces[fi];
            walls.push(Wall::new(f, 0.0, d, plain_bands.clone()));
        }
    }

    // ---- draw the walls, the bay's top.
    for wl in &walls {
        wl.draw(m);
    }
    if risalit {
        m.quad_facing(
            [
                front.at(ra0, eave, 0.0),
                front.at(ra1, eave, 0.0),
                front.at(ra1, eave, rd),
                front.at(ra0, eave, rd),
            ],
            Vec3::Y,
            trim,
        );
    }
    // Balconies.
    for &(wi, a, y, out) in &balconies {
        let f = walls[wi].f;
        balcony(m, &f, a - 0.95, a + 0.95, y, out, trim, palette::METAL_DARK);
    }

    // ---- the oriel.
    if oriel {
        let a = ax[k_oriel];
        let ow = (ax_w * 0.95).max(1.9);
        let od = 0.7;
        let (oa0, oa1) = (a - ow * 0.5, a + ow * 0.5);
        let y0 = gh - 0.1;
        let y1 = floor_y(storeys - 1) - 0.05;
        let of = face(front.at(oa0, 0.0, od), Vec3::X, ow);
        let bands = vec![Band::new(y0, y1, wall_c, finish)];
        let mut wl = Wall::new(of, 0.0, ow, bands.clone());
        for s in 1..storeys - 1 {
            window(
                m,
                &wl.f,
                &mut wl.holes,
                ow * 0.5,
                floor_y(s) + 0.85,
                (ow - 0.7).min(1.3),
                1.9,
                &win,
                Head::Plain,
            );
        }
        wl.draw(m);
        let l = face(front.at(oa0, 0.0, 0.0), Vec3::Z, od);
        let rr = face(front.at(oa1, 0.0, od), Vec3::NEG_Z, od);
        for f in [l, rr] {
            fa::wall(m, &f, 0.0, od, &bands, &[]);
        }
        // Corbel under it and its cornice.
        let p = |x: f32, y: f32, o: f32| front.at(x, y, o);
        m.quad_facing(
            [
                p(oa0, y0, od),
                p(oa1, y0, od),
                p(oa1, y0 - 0.9, 0.0),
                p(oa0, y0 - 0.9, 0.0),
            ],
            Vec3::new(0.0, -0.6, 1.0).normalize(),
            shade(trim, 0.85),
        );
        for x in [oa0, oa1] {
            m.tri_facing(
                p(x, y0, 0.0),
                p(x, y0, od),
                p(x, y0 - 0.9, 0.0),
                Vec3::X,
                shade(trim, 0.8),
            );
            m.tri_facing(
                p(x, y0, 0.0),
                p(x, y0, od),
                p(x, y0 - 0.9, 0.0),
                -Vec3::X,
                shade(trim, 0.8),
            );
        }
        for s in 1..storeys - 1 {
            of.ledge(m, -0.05, ow + 0.05, floor_y(s) - 0.12, floor_y(s) + 0.02, 0.06, trim);
        }
        balcony(
            m,
            &front,
            oa0 - 0.05,
            oa1 + 0.05,
            y1 + 0.16,
            od + 0.1,
            trim,
            palette::METAL_DARK,
        );
    }

    // ---- string course and cornice on the street fronts.
    // (On a free end of the row the string course, frieze and cornice are
    // near only.)
    let mut street_faces: Vec<(Face, f32, f32, bool)> = vec![(front, fa0, fa1, false)];
    if let Some(bf) = bay {
        street_faces.push((bf, 0.0, ra1 - ra0, false));
    }
    for &fi in &side_idx {
        street_faces.push((faces[fi], 0.0, d, free_idx.contains(&fi)));
    }
    if cut > 0.0
        && let Some(wl) = walls.iter().find(|wl| wl.f.n.x.abs() > 0.3 && wl.f.n.z.abs() > 0.3)
    {
        street_faces.push((wl.f, 0.0, wl.f.width, false));
    }
    for &(f, a0, a1, end) in &street_faces {
        if one_storey {
            continue;
        }
        let trim_lod = if end { !m.fine } else { m.lod };
        if !trim_lod {
            f.ledge(m, a0, a1, gh - 0.16, gh + 0.02, 0.1, trim);
        }
        // Frieze and a moulded cornice under the eaves.
        if !trim_lod {
            f.rect(m, a0, a1, eave - 0.85, eave - 0.32, 0.02, mix(wall_c, trim, 0.5));
        }
        if !end || m.fine {
            f.ledge(m, a0, a1, eave - 0.32, eave - 0.06, 0.3, trim);
        }
        m.fine_only(|m| f.ledge(m, a0, a1, eave - 0.45, eave - 0.32, 0.16, shade(trim, 0.92)));
    }

    // ---- the shop's sign, awning, hanging sign; a café's tables.
    if let Some((s0, s1, door)) = shop_span {
        let ink = if wall_letters {
            [palette::SIGN_INKS[2], palette::SIGN_INKS[0]][ink_k as usize]
        } else if shop_col == palette::SHOP_FRONTS[3] {
            palette::SIGN_INKS[2]
        } else {
            [palette::SIGN_INKS[0], palette::SIGN_INKS[1]][ink_k as usize]
        };
        let text = if office {
            names::office_name(name_seed)
        } else {
            names::shop_name(trade as u32, name_seed)
        };
        // Pilasters either side and the fascia over the shop front.
        for (x0, x1) in [(s0 - 0.3, s0), (s1, s1 + 0.3)] {
            if m.fine {
                front.slab_out(m, x0, x1, 0.0, 3.7, 0.0, 0.1, shop_col);
            } else {
                front.rect(m, x0, x1, 0.0, 3.7, 0.03, shop_col);
            }
        }
        let sign_faces: Vec<(Face, f32, f32)> = {
            let mut v = vec![(front, s0, s1)];
            if corner {
                let f = faces[if right { 1 } else { 3 }];
                let shop_to = (d * 0.55).min(9.0);
                let (t0, t1) = (cut + 0.45, shop_to);
                v.push(if right { (f, t0, t1) } else { (f, d - t1, d - t0) });
            }
            v
        };
        for &(f, a0, a1) in &sign_faces {
            let off = if wall_letters {
                0.03
            } else if m.fine {
                f.slab(m, a0 - 0.1, a1 + 0.1, 3.05, 3.65, 0.12, shop_col, shade(shop_col, 1.1));
                0.13
            } else {
                f.rect(m, a0 - 0.1, a1 + 0.1, 3.05, 3.65, 0.06, shop_col);
                0.07
            };
            fa::letters(m, &f, a0 + 0.3, a1 - 0.3, 3.17, 3.53, off, ink, &text);
            if shop && awning_on {
                // (Round the corner the awning stays inside the lot.)
                let out = if f.n.z > 0.5 { 1.35 } else { 0.95 };
                fa::awning(m, &f, a0 + 0.05, a1 - 0.05, 3.0, out, awning_col, stripes);
            }
        }
        if shop && (hang || trade == Trade::Pharmacy) {
            let a = if corner {
                if right { s1 + 0.15 } else { s0 - 0.15 }
            } else if door > (s0 + s1) * 0.5 {
                s0 + 0.15
            } else {
                s1 - 0.15
            };
            fa::hanging_sign(m, &front, a, 4.45, trade, shop_col, ink);
        }
        if shop && trade == Trade::Cafe {
            lot_props::cafe_seating(m, rng, r.x0 + s0, r.x0 + s1, r.z1 + 0.15, awning_col, spec.open);
        }
        let _ = door;
    }

    // ---- the roof.
    if one_storey {
        flat_roof(m, r, wall_top, wall_c, palette::ROOF_FLAT, 0.4);
        front.ledge(m, 0.0, w, wall_top - 0.2, wall_top, 0.12, trim);
        roof_details(m, rng, r.inset(0.5), wall_top);
        return;
    }
    let gable_street = spec.kind != Kind::Block && w <= 8.5 && roof_k < 4 && !corner && storeys <= 3;
    let mansard = !gable_street && roof_k >= 5;
    let mut sloped = if gable_street {
        [false, true, false, true]
    } else if !spec.joined {
        [true; 4]
    } else {
        [true, false, true, false]
    };
    if right {
        sloped[1] = true;
    }
    if left {
        sloped[3] = true;
    }
    // A mansard turns round a free end; a pitched roof shows its gable.
    if mansard {
        if free_r {
            sloped[1] = true;
        }
        if free_l {
            sloped[3] = true;
        }
    }
    let ov = 0.4;
    let over = sloped.map(|s| if s && !gable_street { ov } else { 0.0 });
    let profile = if gable_street {
        vec![(0.0, 0.0), (w * 0.5, w * 0.5 * 1.15)]
    } else if mansard {
        let top = if corner { 3.3 } else { d * 0.5 };
        vec![(0.0, 0.0), (0.85, 2.6), (top, 2.6 + (top - 0.85) * 0.3)]
    } else if corner {
        vec![(0.0, 0.0), (4.2, 4.4)]
    } else {
        vec![(0.0, 0.0), (d * 0.5, rise)]
    };
    // A cut corner's roof is cut with it; behind a turret the roof's corner
    // steps back into the drum.
    let roof_cut = if turret { 1.9 } else { cut };
    let mut cuts = [0.0; 4];
    if right {
        cuts[1] = roof_cut;
    }
    if left {
        cuts[0] = roof_cut;
    }
    let roof = RoofShape {
        x0: r.x0,
        x1: r.x1,
        z0: r.z0,
        z1: r.z1,
        eave,
        sloped,
        over,
        profile,
        cut: cuts,
        color: roof_col,
        wall: wall_c,
    };
    ring_roof(m, &roof);

    // A gabled wall dormer over the centre bay.
    let zwerch = risalit && wall_dormer && !gable_street;
    if zwerch && let Some(bf) = bay {
        wall_dormer_on(m, &roof, &bf, ra0, ra1, rd, &win, trim, wall_c, finish, roof_col);
    }
    // Dormers (or roof lights) on the street fronts and the back.
    let dkind = match (mansard, dormer_k) {
        (true, 0) => DormerRoof::Flat,
        (true, _) => DormerRoof::Gable,
        (false, 0) => DormerRoof::Gable,
        (false, 1) => DormerRoof::Shed,
        _ => DormerRoof::Gable,
    };
    let lights = !mansard && dormer_k == 2;
    let s0 = if mansard { 0.25 } else { 0.9 };
    let wh = if mansard { 1.35 } else { 1.15 };
    let cheek = roof_col;
    let dfront = if brick {
        trim
    } else {
        mix(render, palette::WINDOW_FRAME, 0.3)
    };
    if gable_street {
        // Windows in the gable to the street.
        let apex = eave + w * 0.5 * 1.15;
        for a in [w * 0.5 - 1.15, w * 0.5 + 1.15] {
            fa::flat_window(m, &front, a, eave + 0.45, 0.95, 1.35, &win);
        }
        fa::flat_window(m, &front, w * 0.5, (eave + apex) * 0.5 + 0.7, 0.7, 0.95, &win);
        // Roof lights on the slopes.
        let _ = apex;
    } else {
        for (k, &a) in ax.iter().enumerate() {
            if zwerch && a > ra0 - 0.4 && a < ra1 + 0.4 {
                continue;
            }
            if corner_end(a) {
                continue;
            }
            let x = r.x0 + a;
            if lights {
                if k % 2 == 0 {
                    fa::roof_light(m, &roof, 0, x, 1.4);
                }
            } else if mansard || k % 2 == 1 || n <= 2 {
                fa::dormer(m, &roof, 0, x, 1.5, wh, s0, dkind, cheek, dfront, &win);
            }
            // The back: mansards have dormers all round, pitched roofs roof
            // lights.
            if mansard && (k % 2 == 1 || n <= 2) {
                fa::dormer(m, &roof, 2, x, 1.5, wh, s0, dkind, cheek, dfront, &win);
            } else if k % 2 == 0 {
                fa::roof_light(m, &roof, 2, x, 1.4);
            }
        }
        if corner {
            let fi = if right { 1 } else { 3 };
            for &a in &axes(d, spacing, false) {
                let t = if fi == 1 { a } else { d - a };
                if (turret && t < 3.0) || t < cut + 1.4 || t > d - 1.4 {
                    continue;
                }
                let z = r.z1 - t;
                if right {
                    fa::dormer(m, &roof, 1, z, 1.5, wh, s0, dkind, cheek, dfront, &win);
                } else {
                    fa::dormer(m, &roof, 3, z, 1.5, wh, s0, dkind, cheek, dfront, &win);
                }
            }
        }
    }
    // Windows in a free end's gable (the attic).
    // (Near only: from the play height the end wall's windows below say
    // enough.)
    if !gable_street && !mansard {
        m.fine_only(|m| {
            for &fi in &free_idx {
                let f = faces[fi];
                for a in [d * 0.5 - 1.25, d * 0.5 + 1.25] {
                    fa::flat_window(m, &f, a, eave + 0.55, 0.9, 1.25, &win);
                }
                if rise >= 4.6 {
                    fa::flat_window(m, &f, d * 0.5, eave + 2.55, 0.6, 0.8, &win);
                }
            }
        });
    }
    // Chimneys on the party walls at the ridge (or on the flat top).
    let stack = mix(Color::srgb_u32(0x8E5A46), wall_c, 0.25);
    let top = roof.top();
    for k in 0..chimneys.min(2) + u32::from(chimneys == 0 && !mansard) {
        let x = match (k, right, left) {
            (0, false, _) => r.x1 - 0.55,
            (0, true, _) => r.x0 + 0.55,
            (_, _, true) => r.x1 - 0.55,
            _ => r.x0 + 0.55,
        };
        let z = if gable_street { r.z1 - d * 0.45 } else { r.cz() + 0.4 };
        let at = roof.height_at(x, z);
        fa::stack(m, x, z, at - 0.5, top + 0.85, stack, brick || k == 1);
    }
    // ---- the corner turret.
    if turret {
        let rad = 1.75;
        let p = 0.85;
        let (cx, ox) = if right {
            (r.x1 - (rad - p), 1.0)
        } else {
            (r.x0 + (rad - p), -1.0)
        };
        let c = Vec2::new(cx, r.z1 - (rad - p));
        let floors: Vec<(f32, f32)> = (1..storeys).map(|s| (floor_y(s), 1.7)).collect();
        fa::turret(
            m,
            c,
            rad,
            turret_sides,
            gh - 0.2,
            eave + 2.3,
            &floors,
            Vec2::new(ox, 1.0),
            crown,
            wall_c,
            trim,
            shade(roof_col, 0.9),
            &win,
        );
    }
}

/// A gabled wall dormer (Zwerchhaus) over the bay from `ra0` to `ra1` (its
/// face `bf`, `rd` proud of the front): the bay's wall rises a storey
/// through the eaves under a gable of its own, a roof running back into
/// the main one.
#[allow(clippy::too_many_arguments)]
fn wall_dormer_on(
    m: &mut MeshBuilder,
    roof: &RoofShape,
    bf: &Face,
    ra0: f32,
    ra1: f32,
    rd: f32,
    win: &WinStyle,
    trim: Color,
    wall: Color,
    finish: Option<Glow>,
    roof_col: Color,
) {
    let bw = ra1 - ra0;
    let eave = roof.eave;
    let hz = 2.5;
    let rise = bw * 0.5 * 1.1;
    let y1 = eave + hz;
    let apex = y1 + rise;
    if apex > roof.top() + 0.6 {
        return;
    }
    let s_back = roof.inset_for(apex - eave + 0.2) + 0.3;
    let zf = roof.z1 + rd;
    let zb = roof.z1 - s_back;
    let x0 = roof.x0 + ra0;
    let x1 = roof.x0 + ra1;
    // Front wall with its window(s), the gable over it.
    let mut holes = Vec::new();
    let n_w = if bw > 4.0 { 2 } else { 1 };
    for k in 0..n_w {
        let a = bw * (k as f32 + 0.5) / n_w as f32;
        window(m, bf, &mut holes, a, eave + 0.45, 1.05, 1.55, win, Head::Plain);
    }
    fa::wall(m, bf, 0.0, bw, &[Band::new(eave, y1, wall, finish)], &holes);
    m.tri_facing(
        Vec3::new(x0, y1, zf),
        Vec3::new(x1, y1, zf),
        Vec3::new((x0 + x1) * 0.5, apex, zf),
        Vec3::Z,
        wall,
    );
    fa::flat_window(m, bf, bw * 0.5, y1 + rise * 0.25, 0.55, 0.7, win);
    // Cheeks back into the roof.
    for (x, nx) in [(x0, -1.0), (x1, 1.0)] {
        m.quad_facing(
            [
                Vec3::new(x, eave, zf),
                Vec3::new(x, eave, zb),
                Vec3::new(x, y1, zb),
                Vec3::new(x, y1, zf),
            ],
            Vec3::X * nx,
            wall,
        );
    }
    // Its roof: two slopes from a little overhang back to the main roof.
    let o = 0.25;
    m.surface(Glow::Roof, |m| {
        for (x, nx) in [(x0 - o, -1.0f32), (x1 + o, 1.0)] {
            let n = Vec3::new(nx * rise, bw * 0.5, 0.0).normalize();
            m.quad_facing(
                [
                    Vec3::new(x, y1 - o * 1.1, zf + o),
                    Vec3::new(x, y1 - o * 1.1, zb),
                    Vec3::new((x0 + x1) * 0.5, apex, zb),
                    Vec3::new((x0 + x1) * 0.5, apex, zf + o),
                ],
                n,
                roof_col,
            );
        }
    });
    if !m.lod {
        // Verge boards and a cornice across the gable's foot.
        let f = face(Vec3::new(x0, 0.0, zf), Vec3::X, bw);
        f.ledge(m, -0.1, bw + 0.1, y1 - 0.12, y1 + 0.02, 0.18, trim);
        let dark = shade(roof_col, 0.6);
        for (x, s) in [(x0 - o, -1.0f32), (x1 + o, 1.0)] {
            let a = Vec3::new(x, y1 - o * 1.1, zf + o + 0.01);
            let b = Vec3::new((x0 + x1) * 0.5, apex, zf + o + 0.01);
            let t = Vec3::new(0.0, -0.16, 0.0);
            let _ = s;
            m.quad_facing([a, b, b + t, a + t], Vec3::Z, dark);
        }
    }
}

// ------------------------------------------------------------------ terraces

/// Terraced houses of the town: the full width of the lot, a small front
/// garden behind a low wall, a hedge or railings; each house in its own
/// pastel render with a stone plinth, two or three window axes, a door up
/// a step; one steep (45-50 degree) tiled roof over the row with dormers or
/// roof lights and chimneys on the party walls; a back garden.
fn terrace(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, free: [bool; 2]) {
    let (gh, uh, ph) = heights(Kind::Terrace);
    let storeys = storeys.max(1);
    // ---- draws.
    let lawn = mix(palette::GRASS, palette::GRASS_LIGHT, rng.f());
    let units = ((lot.w() / 6.0).round() as u32).max(1);
    let garden = rng.range(2.6, 3.4).min(lot.d() * 0.25);
    let roof_col = rng.pick(&palette::TOWN_ROOFS);
    let pitch = rng.range(0.95, 1.15);
    let plinth = rng.pick(&palette::PLINTHS);
    let trim = rng.pick(&palette::TOWN_TRIMS);
    let surround = rng.chance(0.55);
    let bars = rng.below(4) as u8;
    let dormer_k = rng.below(3);
    let boundary = rng.below(3);
    let brick_row = rng.chance(0.1);
    let row_brick = rng.pick(&palette::BRICKS);
    let mut unit_look: Vec<(Color, Color, bool)> = Vec::new();
    for _ in 0..units {
        let wall = rng.pick(&palette::TOWN_RENDERS);
        let door = rng.pick(&palette::DOORS);
        let door_left = rng.chance(0.5);
        unit_look.push((if brick_row { row_brick } else { wall }, door, door_left));
    }
    let eave = gh + (storeys - 1) as f32 * uh;
    let depth = 9.5f32
        .min(lot.d() - garden - 2.0)
        .max((lot.d() - garden - 0.3).min(6.0));
    let r = Rect {
        x0: lot.x0,
        x1: lot.x1,
        z0: lot.z1 - garden - depth,
        z1: lot.z1 - garden,
    };
    let uw = r.w() / units as f32;
    let finish = brick_row.then_some(Glow::Brick);
    lot_ground(m, lot, lawn);
    let faces = Face::of(r, 0.0);
    for u in 0..units {
        let (wall, door_col, door_left) = unit_look[u as usize];
        let ua0 = uw * u as f32;
        let win = WinStyle {
            frame: palette::WINDOW_FRAME,
            glass: palette::TOWN_GLASS,
            surround: surround.then_some(trim),
            sill: trim,
            reveal: shade(wall, 0.95),
            bars,
        };
        let bands = vec![Band::new(0.0, ph, plinth, None), Band::new(ph, eave, wall, finish)];
        // Front: the door at one side, windows on the other axes.
        let n_ax = ((uw - 0.6) / 2.3).round().clamp(2.0, 3.0) as usize;
        let ax: Vec<f32> = (0..n_ax).map(|k| ua0 + uw * (k as f32 + 0.5) / n_ax as f32).collect();
        let kd = if door_left { 0 } else { n_ax - 1 };
        let mut wl = Wall::new(faces[0], ua0, ua0 + uw, bands.clone());
        for s in 0..storeys {
            for (k, &a) in ax.iter().enumerate() {
                if s == 0 && k == kd {
                    front_door(m, &wl.f, &mut wl.holes, a, 1.05, 2.25, door_col, trim, wall);
                    continue;
                }
                let y = if s == 0 {
                    ph + 0.6
                } else {
                    gh + (s - 1) as f32 * uh + 0.75
                };
                window(m, &wl.f, &mut wl.holes, a, y, 1.05, 1.45, &win, Head::Plain);
            }
        }
        wl.draw(m);
        faces[0].ledge(m, ua0, ua0 + uw, ph - 0.08, ph + 0.04, 0.06, plinth);
        // Back: a garden door, windows.
        let back = faces[2];
        let mut bw = Wall::new(back, r.w() - ua0 - uw, r.w() - ua0, bands.clone());
        for s in 0..storeys {
            for (k, &a) in ax.iter().enumerate() {
                let a = r.w() - a;
                if s == 0 && k == kd {
                    window(m, &bw.f, &mut bw.holes, a, 0.05, 1.0, 2.2, &win, Head::Plain);
                    continue;
                }
                let y = if s == 0 {
                    ph + 0.6
                } else {
                    gh + (s - 1) as f32 * uh + 0.75
                };
                window(m, &bw.f, &mut bw.holes, a, y, 1.0, 1.35, &win, Head::Plain);
            }
        }
        bw.draw(m);
        // The front garden: a path to the door, the boundary with a gap.
        let px = r.x0 + ax[kd];
        flat_patch(
            m,
            Rect {
                x0: px - 0.55,
                x1: px + 0.55,
                z0: r.z1,
                z1: lot.z1,
            },
            0.05,
            mix(palette::PATH, palette::STONE, 0.3),
        );
        let fz = lot.z1 - 0.25;
        let (b0, b1) = (r.x0 + ua0 + 0.1, r.x0 + ua0 + uw - 0.1);
        for (s0, s1) in [(b0, px - 0.7), (px + 0.7, b1)] {
            if s1 - s0 < 0.4 {
                continue;
            }
            match boundary {
                0 => garden_wall(m, Vec2::new(s0, fz), Vec2::new(s1, fz), plinth),
                1 => hedge(m, Vec2::new(s0, fz), Vec2::new(s1, fz), 0.75),
                _ => fence(m, Vec2::new(s0, fz), Vec2::new(s1, fz)),
            }
        }
        lot_props::bins(
            m,
            rng,
            Vec2::new(if door_left { px + 0.9 } else { px - 1.55 }, r.z1 + 0.7),
        );
        // Party walls between the houses rise above nothing: the row's
        // ends are joined to the neighbours.
    }
    // The row's ends: blank against a neighbour; standing free, windows
    // in the end wall and the gable.
    let end_win = |wall: Color| WinStyle {
        frame: palette::WINDOW_FRAME,
        glass: palette::TOWN_GLASS,
        surround: surround.then_some(trim),
        sill: trim,
        reveal: shade(wall, 0.95),
        bars,
    };
    for fi in [1usize, 3] {
        let f = faces[fi];
        let (wall, _, _) = unit_look[if fi == 1 { units as usize - 1 } else { 0 }];
        if !free[if fi == 1 { 1 } else { 0 }] {
            fa::wall(m, &f, 0.0, r.d(), &[Band::new(0.0, eave, wall, finish)], &[]);
            continue;
        }
        let win = end_win(wall);
        let bands = vec![Band::new(0.0, ph, plinth, None), Band::new(ph, eave, wall, finish)];
        let mut wl = Wall::new(f, 0.0, r.d(), bands);
        let d = r.d();
        for s in 0..storeys {
            for a in [d * 0.3, d * 0.7] {
                let y = if s == 0 {
                    ph + 0.6
                } else {
                    gh + (s - 1) as f32 * uh + 0.75
                };
                window(m, &wl.f, &mut wl.holes, a, y, 1.0, 1.4, &win, Head::Plain);
            }
        }
        wl.draw(m);
        fa::flat_window(m, &f, d * 0.5, eave + 0.6, 0.85, 1.15, &win);
    }
    // ---- the roof over the row.
    let roof = RoofShape {
        x0: r.x0,
        x1: r.x1,
        z0: r.z0,
        z1: r.z1,
        eave,
        sloped: [true, false, true, false],
        over: [0.35, 0.0, 0.35, 0.0],
        profile: vec![(0.0, 0.0), (r.d() * 0.5, r.d() * 0.5 * pitch)],
        cut: [0.0; 4],
        color: roof_col,
        wall: unit_look[0].0,
    };
    ring_roof(m, &roof);
    for u in 0..units {
        let cx = r.x0 + uw * (u as f32 + 0.5);
        let (wall, _, _) = unit_look[u as usize];
        let win = WinStyle {
            frame: palette::WINDOW_FRAME,
            glass: palette::TOWN_GLASS,
            surround: None,
            sill: trim,
            reveal: shade(wall, 0.95),
            bars,
        };
        match dormer_k {
            0 => fa::dormer(
                m,
                &roof,
                0,
                cx,
                1.5,
                1.1,
                1.0,
                DormerRoof::Gable,
                roof_col,
                palette::WINDOW_FRAME,
                &win,
            ),
            1 => {
                fa::roof_light(m, &roof, 0, cx - uw * 0.2, 1.5);
                fa::roof_light(m, &roof, 0, cx + uw * 0.2, 1.5);
            }
            _ => fa::dormer(
                m,
                &roof,
                0,
                cx,
                (uw * 0.5).min(2.6),
                1.0,
                1.0,
                DormerRoof::Shed,
                roof_col,
                wall,
                &win,
            ),
        }
        fa::roof_light(m, &roof, 2, cx, 1.5);
        // A chimney on each party wall.
        if u > 0 {
            let x = r.x0 + uw * u as f32;
            let z = r.cz() + 0.35;
            let stack = mix(Color::srgb_u32(0x8E5A46), wall, 0.2);
            chimney_c(m, x, z, roof.height_at(x, z) - 0.5, roof.top() + 0.7, stack, 2);
        }
    }
    if units == 1 {
        let x = r.x1 - 0.5;
        let z = r.cz() + 0.35;
        chimney_c(
            m,
            x,
            z,
            roof.height_at(x, z) - 0.5,
            roof.top() + 0.7,
            Color::srgb_u32(0x8E5A46),
            2,
        );
    }
    // ---- back gardens: a terrace of paving, a shed or a washing line.
    let back = r.z0;
    if back - lot.z0 > 2.5 {
        for u in 0..units {
            let x0 = lot.x0 + uw * u as f32;
            let x1 = x0 + uw;
            lot_props::patch(
                m,
                x0 + 0.3,
                back - 1.8,
                x1 - 0.3,
                back - 0.05,
                0.05,
                mix(palette::PAVING, palette::PATH, 0.5),
            );
            if back - lot.z0 > 5.0 && rng.chance(0.4) {
                lot_props::shed(m, rng, Vec2::new((x0 + x1) * 0.5, lot.z0 + 1.4), 1.0);
            } else if rng.chance(0.4) {
                lot_props::washing_line(
                    m,
                    rng,
                    Vec2::new(x0 + 0.5, (lot.z0 + back) * 0.5),
                    Vec2::new(x1 - 0.5, (lot.z0 + back) * 0.5 + 0.3),
                );
            }
            if u > 0 {
                fence(m, Vec2::new(x0, back), Vec2::new(x0, lot.z0 + 0.3));
            }
        }
    }
}

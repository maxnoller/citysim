//! Homes: detached houses (level 1), terraces (big level-1 lots and level
//! 2) and blocks of flats (level 3+). See `building_gen` for the frame and
//! the levels of detail.

use bevy::prelude::*;

use super::building_gen::{
    Face, Rect, Roof, Win, body, chimney_c, dormer, downpipe, fence, flat_patch, garden_wall, hedge, lot_ground,
    pitched, roof_height, spread,
};
use super::lot_props;
use super::mesh_util::{Glow, MeshBuilder};
use super::noise::Stream;
use super::palette::{self, mix, shade};

/// Storey height of a house, metres.
const SH: f32 = 2.7;
/// Ground floor level (top of the plinth).
const PLINTH: f32 = 0.35;

/// The look of one house (or one unit of a terrace).
#[derive(Debug, Clone, Copy)]
pub(super) struct HouseStyle {
    pub wall: Color,
    pub roof: Color,
    pub trim: Color,
    pub door: Color,
    /// Surface pattern of the walls (render has none).
    pub finish: Option<Glow>,
    pub shutters: Option<Color>,
    /// Glazing bars of the windows.
    pub bars: u8,
    /// Stone sills (else painted, in the trim colour).
    pub stone: bool,
}

impl HouseStyle {
    pub fn win(&self) -> Win {
        Win {
            frame: self.trim,
            glass: palette::WINDOW,
            sill: Some(if self.stone {
                palette::STONE
            } else {
                shade(self.trim, 0.92)
            }),
            bars: self.bars,
            shutters: self.shutters,
        }
    }
}

pub(super) fn house_style(rng: &mut Stream) -> HouseStyle {
    // Render in the house colours, weatherboard, or brick.
    let finish = rng.below(10);
    let (wall, finish) = match finish {
        0..=5 => (rng.pick(&palette::HOUSE_WALLS), None),
        6..=7 => (rng.pick(&palette::HOUSE_WALLS), Some(Glow::Siding)),
        _ => (rng.pick(&palette::BRICKS), Some(Glow::Brick)),
    };
    let trim = if rng.chance(0.7) {
        palette::WINDOW_FRAME
    } else {
        shade(wall, 0.8)
    };
    let shutters = rng.chance(0.25).then(|| rng.pick(&palette::SHUTTERS));
    HouseStyle {
        wall,
        roof: rng.pick(&palette::HOUSE_ROOFS),
        trim,
        door: rng.pick(&palette::DOORS),
        finish,
        shutters,
        bars: [0, 1, 2, 2, 3, 4][rng.below(6) as usize],
        stone: rng.chance(0.5),
    }
}

/// What a house body gets besides walls, windows and a roof.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct HouseOpts {
    /// Front door at this distance along the front face.
    pub door: Option<f32>,
    /// Hipped roof (else gabled).
    pub hip: bool,
    /// Ridge along x (else along z: the gable faces the street).
    pub along_x: bool,
    /// Roof pitch: rise per half span.
    pub pitch: f32,
    /// Dormers on the front slope (ridge along x only).
    pub dormers: u32,
    /// Porch over the door (posts and a little roof), else a canopy (or
    /// nothing) by chance.
    pub porch: bool,
    /// Faces that get windows (front, right, back, left).
    pub faces: [bool; 4],
    /// Chimney: 0 none, 1 left end, 2 right end.
    pub chimney: u8,
    /// Leave the solar panels off.
    pub no_solar: bool,
    /// No roof (a terrace puts one roof over the whole row).
    pub no_roof: bool,
}

/// What `house_body` built, for things that go round it.
#[derive(Debug, Clone, Copy)]
pub(super) struct HouseBuilt {
    /// Eave height.
    pub top: f32,
}

/// A pitched-roof house body occupying `r` with `storeys` floors (a
/// half-storey in the roof when it has dormers). The door is on the front
/// (+z) at `opts.door` along the front face (if any).
pub(super) fn house_body(
    m: &mut MeshBuilder,
    rng: &mut Stream,
    r: Rect,
    storeys: u32,
    st: &HouseStyle,
    opts: &HouseOpts,
) -> HouseBuilt {
    let top = storeys as f32 * SH + 0.3;
    // Plinth.
    let plinth = shade(
        if st.finish == Some(Glow::Brick) {
            st.wall
        } else {
            mix(st.wall, palette::STONE, 0.3)
        },
        0.72,
    );
    m.cuboid(
        Vec3::new(r.x0 - 0.04, 0.0, r.z0 - 0.04),
        Vec3::new(r.x1 + 0.04, PLINTH, r.z1 + 0.04),
        plinth,
    );
    body(m, r, PLINTH, top, st.wall, st.wall, st.finish);
    let faces = Face::of(r, 0.0);
    let win = st.win();
    let door_a = opts.door;
    for (fi, f) in faces.iter().enumerate() {
        if !opts.faces[fi] {
            continue;
        }
        let per = ((f.width / 2.3).floor() as usize).clamp(1, 4);
        for s in 0..storeys {
            let base = 0.3 + s as f32 * SH + 0.95;
            for a in spread(f.width, per) {
                if fi == 0 && s == 0 && door_a.is_some_and(|d| (a - d).abs() < 1.2) {
                    continue;
                }
                f.window_s(m, a, base, 0.8, 1.15, &win);
            }
        }
        // Corner boards / quoins (near).
        m.fine_only(|m| {
            let q = if st.finish == Some(Glow::Brick) {
                palette::STONE
            } else {
                st.trim
            };
            if st.finish != Some(Glow::Brick) || st.stone {
                for a in [0.0, f.width - 0.16] {
                    f.rect(m, a, a + 0.16, PLINTH, top, 0.012, q);
                }
            }
        });
        // Band between the storeys (mid).
        if storeys > 1 && !m.lod {
            f.rect(
                m,
                0.0,
                f.width,
                0.3 + SH - 0.08,
                0.3 + SH + 0.06,
                0.015,
                shade(st.wall, 0.86),
            );
        }
    }
    if let Some(a) = door_a {
        let f = faces[0];
        f.door(m, a, PLINTH, 0.95, 2.1, st.trim, st.door, plinth);
        if opts.porch {
            porch(m, r, a, st);
        } else if rng.chance(0.55) && !m.lod {
            // Canopy on brackets.
            f.slab(m, a - 0.85, a + 0.85, 2.62, 2.72, 0.75, shade(st.roof, 0.8), st.roof);
            m.fine_only(|m| {
                for x in [a - 0.75, a + 0.75] {
                    f.slab(m, x - 0.04, x + 0.04, 2.3, 2.62, 0.6, st.trim, st.trim);
                }
            });
        } else {
            rng.chance(0.0);
        }
    }
    let span = if opts.along_x { r.d() } else { r.w() };
    let rise = span * 0.5 * opts.pitch;
    if opts.no_roof {
        downpipe(m, r.x0 + 0.12, r.z1 + 0.08, top - 0.05);
        return HouseBuilt { top };
    }
    let roof = Roof {
        along_x: opts.along_x,
        hip: opts.hip,
        over: 0.35,
        color: st.roof,
        wall: st.wall,
        finish: Glow::Roof,
    };
    pitched(m, r, top, rise, &roof);
    // Gable attic window on a street-facing gable.
    if !opts.along_x && !opts.hip && rise > 1.4 && !m.lod {
        let f = faces[0];
        let mut w = st.win();
        w.shutters = None;
        f.window_s(m, f.width * 0.5, top + 0.35, 0.6, 0.75, &w);
    }
    // Dormers on the front slope.
    if opts.dormers > 0 && opts.along_x {
        for a in spread(r.w(), opts.dormers as usize) {
            let mut w = st.win();
            w.shutters = None;
            dormer(m, r, top, rise, r.x0 + a, 1.25, true, st.roof, st.trim, &w);
        }
    }
    let solar = !opts.no_solar && opts.along_x && opts.dormers == 0 && r.w() > 4.2 && rng.chance(0.3);
    if solar {
        // On the front slope, inset from the ends (more on a hipped roof).
        let inset = if opts.hip { 0.5 + span * 0.5 } else { 0.6 };
        let (x0, x1) = (r.x0 + inset, r.x1 - inset);
        if x1 - x0 > 1.2 {
            let e = Vec3::new(x0, top, r.z1);
            let ridge = Vec3::new(x0, top + rise, r.cz());
            let up = ridge - e;
            let n = Vec3::X.cross(up).normalize();
            let n = if n.y < 0.0 { -n } else { n };
            m.detail_only(|m| {
                lot_props::solar_panels(m, e + up * 0.15, Vec3::X * (x1 - x0), up * 0.65, n);
            });
        }
    }
    if opts.chimney > 0 {
        let x = if opts.chimney == 1 { r.x0 + 0.7 } else { r.x1 - 0.7 };
        let z = if opts.along_x { r.cz() - span * 0.12 } else { r.cz() };
        let ridge_y = top + rise;
        let at = roof_height(r, top, rise, opts.along_x, x, z);
        let brick = if st.finish == Some(Glow::Brick) {
            st.wall
        } else {
            mix(palette::BRICK, Color::srgb_u32(0x7A6A60), 0.45)
        };
        chimney_c(m, x, z, at - 0.6, ridge_y + 0.7, brick, 1 + u32::from(r.w() > 6.0));
    }
    // Downpipes at the front corners (near).
    downpipe(m, r.x0 + 0.12, r.z1 + 0.08, top - 0.05);
    downpipe(m, r.x1 - 0.12, r.z1 + 0.08, top - 0.05);
    HouseBuilt { top }
}

/// A porch over the door at `a` on the front of `r`: two posts on a
/// platform and a little gabled roof facing the street.
fn porch(m: &mut MeshBuilder, r: Rect, a: f32, st: &HouseStyle) {
    let x = r.x0 + a;
    let (hw, depth) = (0.95, 1.3);
    let pr = Rect {
        x0: x - hw,
        x1: x + hw,
        z0: r.z1 - 0.3,
        z1: r.z1 + depth,
    };
    let deck = shade(mix(st.wall, palette::STONE, 0.5), 0.85);
    m.cuboid2(
        Vec3::new(pr.x0, 0.0, r.z1),
        Vec3::new(pr.x1, PLINTH, pr.z1),
        shade(deck, 0.85),
        deck,
    );
    for px in [pr.x0 + 0.12, pr.x1 - 0.12] {
        m.cuboid(
            Vec3::new(px - 0.07, PLINTH, pr.z1 - 0.2),
            Vec3::new(px + 0.07, 2.55, pr.z1 - 0.06),
            st.trim,
        );
    }
    pitched(
        m,
        pr,
        2.55,
        0.55,
        &Roof {
            along_x: false,
            hip: false,
            over: 0.1,
            color: st.roof,
            wall: st.trim,
            finish: Glow::Roof,
        },
    );
    m.fine_only(|m| {
        // Railing between the posts and the wall.
        for px in [pr.x0 + 0.12, pr.x1 - 0.12] {
            m.cuboid(
                Vec3::new(px - 0.03, PLINTH + 0.8, r.z1),
                Vec3::new(px + 0.03, PLINTH + 0.86, pr.z1 - 0.13),
                st.trim,
            );
        }
    });
}

/// A bay window on the ground floor of the front of `r` centred at `x`:
/// a shallow box with glass on three sides and a little lead roof.
fn bay(m: &mut MeshBuilder, r: Rect, x: f32, w: f32, st: &HouseStyle) {
    let out = 0.6;
    let b = Rect {
        x0: x - w * 0.5,
        x1: x + w * 0.5,
        z0: r.z1 - 0.1,
        z1: r.z1 + out,
    };
    let base = shade(st.wall, 0.85);
    m.cuboid2(Vec3::new(b.x0, 0.0, b.z0), Vec3::new(b.x1, 0.95, b.z1), base, base);
    m.cuboid2(
        Vec3::new(b.x0, 0.95, b.z0),
        Vec3::new(b.x1, 2.45, b.z1),
        st.trim,
        st.trim,
    );
    let f = Face::of(b, 0.0);
    let mut win = st.win();
    win.shutters = None;
    win.sill = None;
    win.frame = st.trim;
    f[0].window_s(m, b.w() * 0.5, 1.05, b.w() - 0.35, 1.2, &win);
    if !m.lod {
        for side in [1, 3] {
            f[side].window_s(m, f[side].width * 0.5 + 0.05, 1.05, 0.3, 1.2, &win);
        }
    }
    // Lead roof: a shallow hip.
    super::building_gen::pitched_roof(m, b, 2.45, 0.35, true, true, 0.08, palette::METAL_DARK, st.trim);
}

fn lawn_color(rng: &mut Stream) -> Color {
    mix(palette::GRASS_LIGHT, palette::GRASS, rng.range(0.0, 0.6))
}

/// Terraced houses of the town: the full width of the lot, a small front
/// garden behind a low wall, rendered in the town's pastels under a steep
/// red or brown roof, joined to the next lot's.
pub(super) fn town_terrace(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    terrace_with(m, rng, lot, storeys, true);
}

fn terrace_with(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32, joined: bool) {
    lot_ground(m, lot, lawn_color(rng));
    let units = if joined {
        ((lot.w() / 6.0).round() as u32).max(1)
    } else if lot.w() > 12.0 {
        4
    } else {
        2
    };
    let front_yard = if joined {
        rng.range(0.8, 1.4)
    } else {
        rng.range(1.4, 2.0)
    };
    let depth = (lot.d() - front_yard - 1.0).min(if joined { 9.0 } else { 6.0 });
    let side = if joined { 0.0 } else { 0.4 };
    let inner = lot.w() - 2.0 * side;
    let uw = inner / units as f32;
    let roof = if joined {
        rng.pick(&palette::TOWN_ROOFS)
    } else {
        rng.pick(&palette::HOUSE_ROOFS)
    };
    let front_gables = !joined && rng.chance(0.4);
    let hip_ends = !front_gables && !joined && rng.chance(0.4);
    let pitch = if joined {
        rng.range(1.0, 1.25)
    } else {
        rng.range(0.75, 1.0)
    };
    // The whole row shares a finish: all brick, or rendered in colours.
    let brick_row = rng.chance(if joined { 0.1 } else { 0.35 });
    let row_brick = rng.pick(&palette::BRICKS);
    let bays = rng.chance(0.5);
    let dormers = storeys == 2 && !front_gables && rng.chance(0.35);
    let boundary = rng.below(3);
    for u in 0..units {
        let x0 = lot.x0 + side + uw * u as f32;
        let body_r = Rect {
            x0,
            x1: x0 + uw,
            z0: lot.z1 - front_yard - depth,
            z1: lot.z1 - front_yard,
        };
        let mut st = house_style(rng);
        st.roof = roof;
        if brick_row {
            st.wall = row_brick;
            st.finish = Some(Glow::Brick);
        } else if joined {
            st.finish = None;
            st.wall = rng.pick(&palette::TOWN_RENDERS);
        } else if st.finish == Some(Glow::Brick) {
            st.finish = None;
            st.wall = rng.pick(&palette::HOUSE_WALLS);
        }
        let door = if u % 2 == 0 { 0.8 } else { uw - 0.8 };
        let end = u == 0 || u == units - 1;
        let _ = end;
        let opts = HouseOpts {
            door: Some(door),
            hip: false,
            along_x: !front_gables,
            pitch,
            dormers: 0,
            porch: false,
            faces: [true, u == units - 1, true, u == 0],
            chimney: 0,
            no_solar: true,
            // One roof over the row unless each unit has its own gable.
            no_roof: !front_gables,
        };
        let built = house_body(m, rng, body_r, storeys, &st, &opts);
        if !front_gables && u == units - 1 {
            // The row's roof: hipped or gabled ends, dormers per unit,
            // chimney stacks on the party walls.
            let row = Rect {
                x0: lot.x0 + side,
                x1: lot.x0 + side + inner,
                ..body_r
            };
            let rise = row.d() * 0.5 * pitch;
            pitched(
                m,
                row,
                built.top,
                rise,
                &Roof {
                    along_x: true,
                    hip: hip_ends,
                    over: 0.35,
                    color: roof,
                    wall: st.wall,
                    finish: Glow::Roof,
                },
            );
            if dormers {
                let mut w = st.win();
                w.shutters = None;
                for k in 0..units {
                    let cx = row.x0 + uw * (k as f32 + 0.5);
                    if hip_ends && (k == 0 || k == units - 1) && uw < rise * 1.6 {
                        continue;
                    }
                    super::building_gen::dormer(m, row, built.top, rise, cx, 1.2, true, roof, st.trim, &w);
                }
            }
            let stack = shade(mix(palette::BRICK, Color::srgb_u32(0x7A6A60), 0.45), 0.95);
            for k in (1..units).step_by(2) {
                let x = row.x0 + uw * k as f32;
                let z = row.cz() - 0.3;
                let at = roof_height(row, built.top, rise, true, x, z);
                chimney_c(m, x, z, at - 0.5, built.top + rise + 0.7, stack, 2);
            }
        }
        if bays && !m.lod && uw > 3.4 {
            let bx = if u % 2 == 0 {
                body_r.x1 - uw * 0.38
            } else {
                body_r.x0 + uw * 0.38
            };
            bay(m, body_r, bx, (uw * 0.45).min(2.0), &st);
        }
        let px = body_r.x0 + door;
        flat_patch(
            m,
            Rect {
                x0: px - 0.45,
                x1: px + 0.45,
                z0: body_r.z1,
                z1: lot.z1,
            },
            0.05,
            mix(palette::PATH, palette::STONE, 0.3),
        );
        // Front boundary of this unit, with a gap for the path.
        let fz = lot.z1 - 0.25;
        let (a0, a1) = (x0 + 0.1, x0 + uw - 0.1);
        let segs = [(a0, px - 0.6), (px + 0.6, a1)];
        for (s0, s1) in segs {
            if s1 - s0 < 0.4 {
                continue;
            }
            match boundary {
                0 => garden_wall(m, Vec2::new(s0, fz), Vec2::new(s1, fz), row_brick),
                1 => hedge(m, Vec2::new(s0, fz), Vec2::new(s1, fz), 0.7),
                _ => fence(m, Vec2::new(s0, fz), Vec2::new(s1, fz)),
            }
        }
        lot_props::bins(
            m,
            rng,
            Vec2::new(if u % 2 == 0 { px + 0.7 } else { px - 1.35 }, lot.z1 - 0.85),
        );
    }
    // Back gardens per unit: patio, sometimes a shed, fences between.
    let back = lot.z1 - front_yard - depth;
    if back - lot.z0 > 3.0 {
        for u in 0..units {
            let x0 = lot.x0 + 0.4 + uw * u as f32;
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
            if back - lot.z0 > 6.0 && rng.chance(0.4) {
                lot_props::shed(m, rng, Vec2::new((x0 + x1) * 0.5, lot.z0 + 1.4), 1.0);
            } else if rng.chance(0.4) {
                lot_props::washing_line(
                    m,
                    rng,
                    Vec2::new(x0 + 0.5, (lot.z0 + back) * 0.5),
                    Vec2::new(x1 - 0.5, (lot.z0 + back) * 0.5 + 0.4),
                );
            }
            if u > 0 {
                fence(m, Vec2::new(x0, back), Vec2::new(x0, lot.z0 + 0.3));
            }
        }
    }
    let e = 0.3;
    hedge(
        m,
        Vec2::new(lot.x0 + e, lot.z0 + e),
        Vec2::new(lot.x1 - e, lot.z0 + e),
        0.8,
    );
}

//! The post-war slab block in green space (town housing standing free at
//! level 3 and up): four to eight storeys of prefabricated panels under a
//! flat roof, one section per lot with its stairwell to the street (a
//! strip of glass rising half a floor out of step with the windows), the
//! entrance under a canopy, regular windows to the street, recessed
//! loggias behind, blank gable ends. Pale render or panel colours, an
//! accent on some (the stairwell, the gable ends, a band under the roof).
//! Lawn round it, a tree, a bin shelter, a lay-by for a few cars.
//!
//! The section runs (nearly) the width of its lot, so slab lots side by
//! side read as one long slab with a joint between sections.

use bevy::prelude::*;

use super::building_gen::{Face, Rect, Win, body, flat_patch, hedge, lot_ground, spread, wrand};
use super::building_house::tree_in;
use super::mesh_util::{Glow, MeshBuilder};
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};

/// Storey height of a slab block.
const SH: f32 = 2.8;
/// The ground floor (raised over a basement).
const BASE: f32 = 0.9;

/// A slab section on `lot`, two storeys more than `storeys` (the
/// dispatcher's count for a block of flats), four to eight.
pub(super) fn slab(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, storeys: u32) {
    let storeys = (storeys + 2).clamp(4, 8);
    lot_ground(m, lot, mix(palette::GRASS_LIGHT, palette::GRASS, rng.range(0.2, 0.7)));
    let panel = rng.pick(&palette::SLAB_PANELS);
    let accent = rng.pick(&palette::SLAB_ACCENTS);
    let accent_stair = rng.chance(0.5);
    let accent_gable = rng.chance(0.35);
    let accent_top = rng.chance(0.3);
    let joints = rng.chance(0.6);
    let gable_windows = rng.chance(0.4);
    let loggia_accent = rng.chance(0.5);
    let tree_left = rng.chance(0.5);
    let frame = if rng.chance(0.75) {
        palette::WINDOW_FRAME
    } else {
        palette::ANTHRACITE
    };

    let wide = lot.w() > 12.0;
    let front = rng.range(5.2, 5.8).min(lot.d() * 0.4);
    let depth = (lot.d() - front - 1.2).min(11.5);
    let r = Rect {
        x0: lot.x0 + 0.3,
        x1: lot.x1 - 0.3,
        z0: lot.z1 - front - depth,
        z1: lot.z1 - front,
    };
    let top = BASE + storeys as f32 * SH;
    body(m, r, 0.0, top, panel, palette::ROOF_FLAT, None);
    let faces = Face::of(r, 0.0);
    // A darker basement plinth (not far).
    if !m.lod {
        for f in &faces {
            f.rect(m, -0.02, f.width + 0.02, 0.0, BASE - 0.05, 0.02, shade(panel, 0.72));
        }
    }
    let win = Win {
        frame,
        glass: palette::WINDOW,
        sill: m.fine.then_some(shade(panel, 0.85)),
        bars: 1,
        shutters: None,
    };
    let stair_col = if accent_stair { accent } else { shade(panel, 0.9) };
    // The street side: windows either side of the stairwell.
    let f = faces[0];
    let stair = f.width * 0.5;
    let per_side = if wide { 2 } else { 1 };
    let side_w = stair - 0.9;
    for s in 0..storeys {
        let y = BASE + s as f32 * SH + 0.85;
        for k0 in [0.0, stair + 0.9] {
            for a in spread(side_w, per_side) {
                window(m, &f, k0 + a, y, if wide { 1.5 } else { 1.7 }, 1.4, &win);
            }
        }
        // Panel joints at each floor (mid).
        if joints && s > 0 && !m.lod {
            let y = BASE + s as f32 * SH;
            f.rect(m, 0.0, f.width, y - 0.03, y + 0.03, 0.03, shade(panel, 0.86));
        }
    }
    // The stairwell: a projecting strip with glass half a floor up.
    f.slab(
        m,
        stair - 0.8,
        stair + 0.8,
        BASE - 0.2,
        top + 0.25,
        0.25,
        stair_col,
        shade(stair_col, 1.05),
    );
    let sf = Face {
        origin: f.origin + Vec3::Z * 0.25,
        ..f
    };
    for s in 0..storeys {
        let y = BASE + s as f32 * SH + SH * 0.5 + 0.3;
        if y + 1.2 > top {
            break;
        }
        let lit = wrand(sf.at(stair, y, 0.0));
        m.glow(Glow::Window, lit, |m| {
            sf.rect(
                m,
                stair - 0.55,
                stair + 0.55,
                y,
                y + 1.2,
                0.03,
                mix(palette::GLASS, frame, 0.15),
            )
        });
    }
    // The entrance: glass doors in the stairwell's foot, a canopy, steps.
    sf.lit_rect(m, Glow::Shop, stair - 0.6, stair + 0.6, 0.0, 2.3, 0.03, palette::GLASS);
    sf.entrance(m, stair);
    sf.slab(
        m,
        stair - 1.1,
        stair + 1.1,
        2.45,
        2.6,
        1.3,
        palette::ANTHRACITE,
        shade(panel, 0.8),
    );
    m.fine_only(|m| {
        sf.rect(m, stair - 0.03, stair + 0.03, 0.0, 2.3, 0.04, palette::METAL_DARK);
        sf.slab(
            m,
            stair - 1.0,
            stair + 1.0,
            0.0,
            0.3,
            1.0,
            palette::PAVERS,
            palette::PAVERS,
        );
        // House number and bells.
        sf.rect(m, stair + 0.7, stair + 0.95, 1.1, 1.6, 0.04, palette::METAL_DARK);
        sf.rect(m, stair - 0.3, stair + 0.3, 2.65, 2.95, 0.04, palette::WINDOW_FRAME);
    });
    // The garden side: recessed loggias by every flat, a window between.
    let b = faces[2];
    let n = if wide { 3 } else { 2 };
    let back_col = if loggia_accent { accent } else { shade(panel, 0.8) };
    for s in 0..storeys {
        let y = BASE + s as f32 * SH;
        for (k, a) in spread(b.width, n).into_iter().enumerate() {
            let lw = (b.width / n as f32 - 1.4).clamp(2.0, 3.4);
            if k % 2 == 1 && !wide {
                window(m, &b, a, y + 0.85, 1.4, 1.4, &win);
                continue;
            }
            // The loggia: a dark recess, its back wall, a parapet panel.
            b.rect(
                m,
                a - lw * 0.5,
                a + lw * 0.5,
                y + 0.05,
                y + SH - 0.25,
                0.01,
                shade(panel, 0.45),
            );
            if !m.lod {
                b.lit_rect(
                    m,
                    Glow::Window,
                    a - 0.5,
                    a + 0.3,
                    y + 0.15,
                    y + 2.25,
                    0.015,
                    palette::WINDOW,
                );
            }
            b.slab(
                m,
                a - lw * 0.5,
                a + lw * 0.5,
                y + 0.05,
                y + 1.05,
                0.06,
                back_col,
                shade(back_col, 1.1),
            );
            m.fine_only(|m| {
                // Side walls of the recess and a dish on some.
                for x in [a - lw * 0.5, a + lw * 0.5 - 0.12] {
                    b.slab(m, x, x + 0.12, y, y + SH - 0.25, 0.1, panel, panel);
                }
                // A hand rail over the parapet.
                b.slab_out(
                    m,
                    a - lw * 0.5,
                    a + lw * 0.5,
                    y + 1.05,
                    y + 1.1,
                    0.0,
                    0.08,
                    palette::METAL_DARK,
                );
                if wrand(b.at(a, y, 0.0)) < 0.25 {
                    let p = b.at(a + lw * 0.3, y + 1.7, 0.15);
                    m.cylinder(p, 0.28, 0.06, 6, palette::WINDOW_FRAME, palette::WINDOW_FRAME);
                }
            });
        }
        if joints && s > 0 && !m.lod {
            b.rect(m, 0.0, b.width, y - 0.03, y + 0.03, 0.02, shade(panel, 0.86));
        }
    }
    // Gable ends: blank or a column of small windows; an accent on some.
    for g in [faces[1], faces[3]] {
        if accent_gable {
            g.rect(m, 0.4, g.width - 0.4, BASE + SH, top - 0.4, 0.015, accent);
        }
        if gable_windows {
            for s in 0..storeys {
                window(m, &g, g.width * 0.5, BASE + s as f32 * SH + 0.85, 0.7, 1.2, &win);
            }
        }
    }
    // Flat roof: a parapet band (an accent on some), the stair's roof
    // housing; a real coping near.
    for f in &faces {
        let c = if accent_top { accent } else { shade(panel, 0.88) };
        f.rect(m, -0.01, f.width + 0.01, top - 0.55, top, 0.02, c);
    }
    m.cuboid2(
        Vec3::new(r.x0 + stair - 1.4, top, r.z1 - 3.4),
        Vec3::new(r.x0 + stair + 1.4, top + 1.6, r.z1 - 0.6),
        shade(panel, 0.9),
        palette::ROOF_FLAT,
    );
    m.fine_only(|m| {
        let t = 0.25;
        let cap = shade(panel, 0.8);
        for (min, max) in [
            (Vec3::new(r.x0, top, r.z0), Vec3::new(r.x1, top + 0.35, r.z0 + t)),
            (Vec3::new(r.x0, top, r.z1 - t), Vec3::new(r.x1, top + 0.35, r.z1)),
            (Vec3::new(r.x0, top, r.z0), Vec3::new(r.x0 + t, top + 0.35, r.z1)),
            (Vec3::new(r.x1 - t, top, r.z0), Vec3::new(r.x1, top + 0.35, r.z1)),
        ] {
            m.cuboid2(min, max, panel, cap);
        }
        m.surface(Glow::Membrane, |m| {
            flat_patch(m, r.inset(t), top + 0.02, Color::srgb_u32(0x8E8F8A))
        });
        // Vents and aerials.
        for k in 0..3 {
            let p = Vec3::new(r.x0 + 1.0 + k as f32 * (r.w() - 2.0) * 0.5, top, r.z0 + 1.5);
            m.cylinder(p, 0.15, 0.8, 6, palette::ROOF_DETAIL, palette::ROOF_DETAIL);
        }
    });
    // In front: the path, a lay-by for cars at the street, lawn, a hedge,
    // a tree and the bin shelter.
    let px = r.x0 + stair;
    flat_patch(
        m,
        Rect {
            x0: px - 0.8,
            x1: px + 0.8,
            z0: r.z1,
            z1: lot.z1,
        },
        0.05,
        palette::PAVERS,
    );
    let bay_d = 2.4;
    let lay = Rect {
        x0: lot.x0 + 0.2,
        x1: lot.x1 - 0.2,
        z0: lot.z1 - bay_d,
        z1: lot.z1,
    };
    // One car each side of the path on a wide lot, one on a narrow one.
    let runs: Vec<(f32, f32)> = if wide {
        vec![(lay.x0, px - 1.0), (px + 1.0, lay.x1)]
    } else {
        vec![(px + 1.0, lay.x1)]
    };
    let white = lin(palette::MARKING);
    for (a0, a1) in runs {
        if a1 - a0 < 5.0 {
            continue;
        }
        let asphalt = mix(palette::ASPHALT, palette::PAVERS, 0.35);
        flat_patch(
            m,
            Rect {
                x0: a0,
                x1: a1,
                z0: lay.z0,
                z1: lay.z1,
            },
            0.045,
            asphalt,
        );
        let cars = ((a1 - a0) / 5.6).floor().max(1.0) as usize;
        let step = (a1 - a0) / cars as f32;
        for k in 0..cars {
            let x = a0 + step * (k as f32 + 0.5);
            m.spots.push((Vec2::new(x, lay.z0 + bay_d * 0.5), Vec2::X));
            if !m.lod {
                let xe = a0 + step * k as f32;
                m.quad_up(
                    [
                        Vec3::new(xe - 0.05, 0.055, lay.z0 + 0.1),
                        Vec3::new(xe + 0.05, 0.055, lay.z0 + 0.1),
                        Vec3::new(xe + 0.05, 0.055, lay.z1 - 0.2),
                        Vec3::new(xe - 0.05, 0.055, lay.z1 - 0.2),
                    ],
                    white,
                );
            }
        }
        m.driveways.push((a0, a1));
    }
    // A low hedge along the lawn behind the lay-by.
    let hz = lay.z0 - 0.4;
    m.detail_only(|m| {
        hedge(m, Vec2::new(lot.x0 + 0.5, hz), Vec2::new(px - 1.2, hz), 0.7);
        hedge(m, Vec2::new(px + 1.2, hz), Vec2::new(lot.x1 - 0.5, hz), 0.7);
    });
    // Bin shelter beside the path.
    let bx = if tree_left { px + 1.6 } else { px - 3.6 };
    let bz = r.z1 + 0.6;
    m.cuboid2(
        Vec3::new(bx, 0.0, bz),
        Vec3::new(bx + 2.0, 1.3, bz + 1.1),
        shade(panel, 0.85),
        palette::ROOF_FLAT,
    );
    m.fine_only(|m| {
        let f = Face::of(
            Rect {
                x0: bx,
                x1: bx + 2.0,
                z0: bz,
                z1: bz + 1.1,
            },
            0.0,
        )[0];
        for (k, c) in [0x4A4E52u32, 0x2F5FA0, 0xD9B92E].into_iter().enumerate() {
            let a = 0.35 + k as f32 * 0.65;
            f.rect(m, a - 0.25, a + 0.25, 0.0, 1.05, 0.04, Color::srgb_u32(c));
        }
    });
    // Trees on the lawn and behind.
    let tx = if tree_left { lot.x0 + 2.0 } else { lot.x1 - 2.0 };
    tree_in(m, rng, lot, Vec2::new(tx, (r.z1 + hz) * 0.5), 0.75);
    tree_in(m, rng, lot, Vec2::new(lot.cx(), lot.z0 + 0.8), 0.9);
}

/// A window of the slab: a plain pane (a frame and sill near), with a
/// roller blind part way down on some (near).
fn window(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, w: f32, h: f32, win: &Win) {
    f.window_s(m, a, b, w, h, win);
    m.fine_only(|m| {
        let r = wrand(f.at(a, b + 0.2, 0.0));
        if r < 0.3 {
            let down = h * (0.2 + r * 2.0).min(0.9);
            f.rect(
                m,
                a - w * 0.5,
                a + w * 0.5,
                b + h - down,
                b + h,
                0.05,
                Color::srgb_u32(0xA9A9A2),
            );
        }
    });
}

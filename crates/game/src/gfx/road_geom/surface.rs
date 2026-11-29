//! Road surfaces with coordinates for the city shader: asphalt that knows its lanes (wheel tracks, patches, a
//! gutter at the kerb, darker junction boxes), pavements of slabs with granite kerbs, dropped kerbs with tactile
//! paving where people cross, and worn paint.
//!
//! Every surface is tagged (`Glow::Asphalt`, `AsphaltOpen`, `Paving`, `Kerb`, `Paint`) and carries two
//! coordinates per vertex (`uv.y` and the colour's alpha; see `MeshBuilder::tri_surf`). The pattern itself is
//! drawn in `city.wesl`, so a road costs no more triangles for its detail: a new road kind gets the look by
//! meshing its carriageway with [`asphalt`] and its pavements with [`pavement`].

use super::*;

/// Lane coordinate of a junction box (and dead-end caps, wedges, rings): no lanes, no tracks; the shader darkens
/// it and adds oil stains.
pub const BOX_LANE: f32 = -100.0;
/// Top of a dropped kerb, just above the asphalt.
pub const DROP_Y: f32 = ROAD_Y + 0.025;
/// Length of the ramp each side of a dropped kerb, metres along.
pub const RAMP: f32 = 1.0;
/// Width of a highway's hard shoulder beyond the edge line.
pub const SHOULDER: f32 = 1.5;

/// Width of one lane of a road style (kerb or shoulder line to median or centre line, shared by its lanes).
pub fn lane_w(st: &Style) -> f32 {
    ((st.h - st.median) / f32::from(st.lanes.max(1))).max(1.0)
}

/// The surface tag of a style's asphalt.
pub fn asphalt_tag(st: &Style) -> Glow {
    if st.highway {
        Glow::AsphaltOpen
    } else if st.paved {
        // Setts, no asphalt wear.
        Glow::Setts
    } else {
        Glow::Asphalt
    }
}

/// The carriageway of a frame between `t0` and `t1`: two halves (so the lane coordinate, counted from each kerb,
/// is linear in each), and a highway's hard shoulders.
pub fn asphalt(m: &mut MeshBuilder, f: &Frame, t0: f32, t1: f32, st: &Style) {
    if t1 - t0 < 1e-4 {
        return;
    }
    let col = lin(if st.highway {
        palette::ASPHALT_HIGHWAY
    } else if st.paved {
        palette::PAVING
    } else {
        palette::ASPHALT
    });
    let lw = lane_w(st);
    // Lanes; on a paved street metres across from the gutter (a band of
    // darker setts along each kerb, `SETTS_GUTTER` wide).
    let lane = |o: f32| {
        if st.paved {
            st.h - o.abs() - SETTS_GUTTER
        } else {
            (st.h - o.abs()) / lw
        }
    };
    let mut halves = vec![(-st.h, 0.0), (0.0, st.h)];
    if st.highway {
        halves.push((-st.h - SHOULDER, -st.h));
        halves.push((st.h, st.h + SHOULDER));
    }
    m.glow(asphalt_tag(st), 0.0, |m| {
        for (o0, o1) in halves {
            ribbon(m, f, t0, t1, o0, o1, ROAD_Y, col, |t, o| [t, lane(o)]);
        }
    });
}

/// Upward ribbon along `f` from `t0` to `t1` between offsets `o0` and `o1`, each vertex's coordinates from
/// `data(t, o)`. Uses the builder's current tag.
#[allow(clippy::too_many_arguments)]
pub fn ribbon(
    m: &mut MeshBuilder,
    f: &Frame,
    t0: f32,
    t1: f32,
    o0: f32,
    o1: f32,
    y: f32,
    c: [f32; 4],
    data: impl Fn(f32, f32) -> [f32; 2],
) {
    if t1 - t0 < 1e-4 {
        return;
    }
    let steps = f.steps(t0, t1);
    for w in steps.windows(2) {
        let v = |t: f32, o: f32| (lift(f.at(t, o), y), c, data(t, o));
        m.quad_surf_up([v(w[0], o0), v(w[1], o0), v(w[1], o1), v(w[0], o1)]);
    }
}

/// Width of the verge drawn beyond a road's edge, metres.
pub const VERGE_W: f32 = 1.8;
/// Height of a verge: under every lot, yard and park, so it shows only on open land.
pub const VERGE_Y: f32 = 0.012;

/// Grass verges along both sides of a road where it runs through open land: darker, longer grass by the
/// pavement fading into the ground's own grass (its colour at each point, so the join does not show).
pub fn verges(m: &mut MeshBuilder, f: &Frame, t0: f32, t1: f32, st: &Style) {
    if t1 - t0 < 1e-3 {
        return;
    }
    let edge = if st.highway { st.h + SHOULDER + 1.0 } else { st.outer() };
    let grass = |p: Vec2| crate::gfx::palette::lin(crate::gfx::scene::grass_color(p.x, p.y));
    m.glow(Glow::Ground, crate::gfx::mesh_util::GROUND_VERGE, |m| {
        for side in [1.0f32, -1.0] {
            let steps = f.steps(t0, t1);
            for w in steps.windows(2) {
                let v = |t: f32, o: f32, a: f32| {
                    let p = f.at(t, side * o);
                    (lift(p, VERGE_Y), grass(p), [crate::gfx::mesh_util::GROUND_VERGE, a])
                };
                m.quad_surf_up([
                    v(w[0], edge - 0.05, 0.0),
                    v(w[1], edge - 0.05, 0.0),
                    v(w[1], edge + VERGE_W, 1.0),
                    v(w[0], edge + VERGE_W, 1.0),
                ]);
            }
        }
    });
}

/// A junction box (or cap, wedge, ring carriageway): a fan of asphalt without lanes.
pub fn box_fan(m: &mut MeshBuilder, center: Vec2, ring: &[Vec2], col: [f32; 4], open: bool) {
    let tag = if open { Glow::AsphaltOpen } else { Glow::Asphalt };
    m.glow(tag, 0.0, |m| {
        let c = (lift(center, ROAD_Y), col, [0.0, BOX_LANE]);
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a - center).perp_dot(b - center).abs() > 1e-6 {
                m.tri_surf_up([
                    c,
                    (lift(a, ROAD_Y), col, [0.0, BOX_LANE]),
                    (lift(b, ROAD_Y), col, [0.0, BOX_LANE]),
                ]);
            }
        }
    });
}

/// Width of the band of darker setts along a paved street's kerbs.
pub const SETTS_GUTTER: f32 = 0.48;

/// A paved junction box (every arm a pedestrian street): setts in world coordinates.
pub fn setts_fan(m: &mut MeshBuilder, center: Vec2, ring: &[Vec2]) {
    let col = lin(palette::PAVING);
    m.glow(Glow::Setts, 0.0, |m| {
        let v = |p: Vec2| (lift(p, ROAD_Y), col, [p.x, p.y]);
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a - center).perp_dot(b - center).abs() > 1e-6 {
                m.tri_surf_up([v(center), v(a), v(b)]);
            }
        }
    });
}

/// A red cycle track beside a footway on side `side` (+1 right of `a -> b`), from offset `o` outwards, `w` wide,
/// level with the pavement: tagged `Glow::Cycle` (`uv.y` metres along, alpha 0..1 across from the footway) for
/// its surface, edge line and bicycle symbols.
pub fn cycle_track(m: &mut MeshBuilder, f: &Frame, t0: f32, t1: f32, side: f32, o: f32, w: f32) {
    let col = lin(palette::CYCLE_TRACK);
    let (a, b) = (side * o, side * (o + w));
    m.glow(Glow::Cycle, 0.0, |m| {
        ribbon(m, f, t0, t1, a.min(b), a.max(b), WALK_Y, col, |t, off| {
            // Across runs from the footway; `t` counts along travel on
            // this side (traffic on the right: `a -> b` on the right).
            let across = ((off.abs() - o) / w).clamp(0.0, 1.0);
            [if side > 0.0 { t } else { -t }, across]
        });
    });
    let edge = side * (o + w);
    let steps = f.line_at(t0, t1, edge);
    for k in 0..steps.len().saturating_sub(1) {
        let (_, d) = f.pose(t0 + (t1 - t0) * (k as f32 + 0.5) / (steps.len() - 1) as f32);
        vface(
            m,
            steps[k],
            steps[k + 1],
            0.0,
            WALK_Y,
            perp(d) * side,
            shade(palette::KERB, 0.92),
        );
    }
}

/// Painted markings drawn by `f` get the worn-paint look.
pub fn paint(m: &mut MeshBuilder, f: impl FnOnce(&mut MeshBuilder)) {
    m.glow(Glow::Paint, 0.0, f);
}

/// How far the kerb is dropped at `s` metres along (0 full height .. 1 dropped), for crossings at `drops`
/// (`(from, to)` metres along, fully dropped between, ramps of [`RAMP`] outside).
pub fn drop_at(drops: &[(f32, f32)], s: f32) -> f32 {
    drops
        .iter()
        .map(|&(lo, hi)| {
            if s < lo {
                1.0 - ((lo - s) / RAMP).min(1.0)
            } else if s > hi {
                1.0 - ((s - hi) / RAMP).min(1.0)
            } else {
                1.0
            }
        })
        .fold(0.0, f32::max)
}

/// One cross-section of a pavement: the kerb point, the outer point and the distance along.
#[derive(Debug, Clone, Copy)]
pub struct PaveAt {
    pub kerb: Vec2,
    pub outer: Vec2,
    pub along: f32,
}

/// A pavement of `width` beside a frame, between `t0` and `t1`, its kerb at offset `o_kerb` and its outer edge at
/// `o_outer` (either side), dropped at `drops` (metres along the frame).
#[allow(clippy::too_many_arguments)]
pub fn pavement_along(
    m: &mut MeshBuilder,
    f: &Frame,
    t0: f32,
    t1: f32,
    o_kerb: f32,
    o_outer: f32,
    drops: &[(f32, f32)],
) {
    let pts: Vec<PaveAt> = f
        .steps(t0, t1)
        .into_iter()
        .map(|t| PaveAt {
            kerb: f.at(t, o_kerb),
            outer: f.at(t, o_outer),
            along: t,
        })
        .collect();
    pavement(m, &pts, drops);
}

/// A pavement following paired kerb / outer points, metres along counted along the kerb from `along0`.
pub fn pavement_poly(m: &mut MeshBuilder, kerb: &[Vec2], outer: &[Vec2], along0: f32, drops: &[(f32, f32)]) {
    let mut s = along0;
    let mut pts = Vec::with_capacity(kerb.len());
    for k in 0..kerb.len().min(outer.len()) {
        if k > 0 {
            s += kerb[k].distance(kerb[k - 1]);
        }
        pts.push(PaveAt {
            kerb: kerb[k],
            outer: outer[k],
            along: s,
        });
    }
    pavement(m, &pts, drops);
}

/// Length of a polyline.
pub fn poly_len(p: &[Vec2]) -> f32 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// `pts` with cross-sections added where a dropped kerb starts or ends its ramp.
fn refined(pts: &[PaveAt], drops: &[(f32, f32)]) -> Vec<PaveAt> {
    if drops.is_empty() || pts.len() < 2 {
        return pts.to_vec();
    }
    let mut cuts: Vec<f32> = drops
        .iter()
        .flat_map(|&(lo, hi)| [lo - RAMP, lo, hi, hi + RAMP])
        .collect();
    cuts.sort_by(f32::total_cmp);
    let mut out = Vec::with_capacity(pts.len() + cuts.len());
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        out.push(a);
        let (lo, hi) = (a.along.min(b.along), a.along.max(b.along));
        let span = b.along - a.along;
        if span.abs() < 1e-5 {
            continue;
        }
        let mut inside: Vec<f32> = cuts
            .iter()
            .copied()
            .filter(|&c| c > lo + 1e-3 && c < hi - 1e-3)
            .collect();
        if span < 0.0 {
            inside.reverse();
        }
        for c in inside {
            let u = (c - a.along) / span;
            out.push(PaveAt {
                kerb: a.kerb.lerp(b.kerb, u),
                outer: a.outer.lerp(b.outer, u),
                along: c,
            });
        }
    }
    if let Some(&last) = pts.last() {
        out.push(last);
    }
    out
}

/// The pavement through cross-sections `pts`: granite kerb stones on top and down to the asphalt, slabs behind
/// them, the outer edge face. Where `drops` lower the kerb the pavement ramps down to it, and the shader lays
/// tactile paving behind it (its first 0.6 m).
pub fn pavement(m: &mut MeshBuilder, pts: &[PaveAt], drops: &[(f32, f32)]) {
    let pts = refined(pts, drops);
    let walk = lin(palette::SIDEWALK);
    let kerb_col = lin(palette::KERB);
    let kerb_face = lin(shade(palette::KERB, 0.9));
    let height = |d: f32| WALK_Y - d * (WALK_Y - DROP_Y);
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (k0, k1, o0, o1) = (a.kerb, b.kerb, a.outer, b.outer);
        let w0 = (o0 - k0).length().max(1e-4);
        let w1 = (o1 - k1).length().max(1e-4);
        let m0 = k0 + (o0 - k0) * (KERB_W / w0).min(1.0);
        let m1 = k1 + (o1 - k1) * (KERB_W / w1).min(1.0);
        let (d0, d1) = (drop_at(drops, a.along), drop_at(drops, b.along));
        let (y0, y1) = (height(d0), height(d1));
        let tactile = d0 > 0.999 && d1 > 0.999;
        let across = |d: f32| if tactile { -(d + 1.0) } else { d };
        let to_road = ((k0 + k1) - (o0 + o1)).normalize_or_zero();
        m.glow(Glow::Kerb, 0.0, |m| {
            m.quad_surf_up([
                (lift(k0, y0), kerb_col, [a.along, 0.0]),
                (lift(k1, y1), kerb_col, [b.along, 0.0]),
                (lift(m1, y1), kerb_col, [b.along, 0.0]),
                (lift(m0, y0), kerb_col, [a.along, 0.0]),
            ]);
            if (k1 - k0).length_squared() > 1e-8 {
                m.quad_surf_facing(
                    [
                        (lift(k0, ROAD_Y - 0.02), kerb_face, [a.along, 1.0]),
                        (lift(k1, ROAD_Y - 0.02), kerb_face, [b.along, 1.0]),
                        (lift(k1, y1), kerb_face, [b.along, 1.0]),
                        (lift(k0, y0), kerb_face, [a.along, 1.0]),
                    ],
                    Vec3::new(to_road.x, 0.0, to_road.y),
                );
            }
        });
        m.glow(Glow::Paving, 0.0, |m| {
            m.quad_surf_up([
                (lift(m0, y0), walk, [a.along, across(KERB_W)]),
                (lift(m1, y1), walk, [b.along, across(KERB_W)]),
                (lift(o1, WALK_Y), walk, [b.along, across(w1)]),
                (lift(o0, WALK_Y), walk, [a.along, across(w0)]),
            ]);
        });
        vface(m, o0, o1, 0.0, WALK_Y, -to_road, shade(palette::KERB, 0.92));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kerb_drops_over_a_ramp_and_stays_down_across_the_crossing() {
        let drops = [(10.0, 13.0)];
        assert_eq!(drop_at(&drops, 5.0), 0.0);
        assert!((drop_at(&drops, 9.5) - 0.5).abs() < 1e-5);
        assert_eq!(drop_at(&drops, 11.0), 1.0);
        assert!((drop_at(&drops, 13.5) - 0.5).abs() < 1e-5);
        assert_eq!(drop_at(&drops, 14.5), 0.0);
    }

    #[test]
    fn a_dropped_pavement_meets_the_crossing_just_above_the_asphalt() {
        let f = Frame::line(Vec2::ZERO, Vec2::new(30.0, 0.0));
        let mut m = MeshBuilder::new();
        pavement_along(&mut m, &f, 0.0, 30.0, 2.75, 4.0, &[(10.0, 13.0)]);
        // Kerb-edge vertices (offset 2.75) inside the crossing sit at the dropped height, away from it at the top
        // of the pavement; nothing lies between the two except on the ramps.
        let mut low = 0;
        for p in &m.pos {
            if (p[2] - 2.75).abs() < 1e-4 && p[1] > ROAD_Y {
                if (10.0..=13.0).contains(&p[0]) {
                    assert!((p[1] - DROP_Y).abs() < 1e-4, "{p:?}");
                    low += 1;
                } else if !(9.0..=14.0).contains(&p[0]) {
                    assert!((p[1] - WALK_Y).abs() < 1e-4, "{p:?}");
                }
            }
        }
        assert!(low > 0);
        // Tactile paving is coded in the dropped stretch only.
        for (p, c) in m.pos.iter().zip(&m.col) {
            if c[3] < 0.0 {
                assert!((10.0..=13.0).contains(&p[0]), "{p:?}");
            }
        }
    }

    #[test]
    fn lane_coordinates_count_lanes_from_each_kerb() {
        let st = style(RoadKind::Avenue);
        let f = Frame::line(Vec2::ZERO, Vec2::new(20.0, 0.0));
        let mut m = MeshBuilder::new();
        asphalt(&mut m, &f, 0.0, 20.0, &st);
        for (p, c) in m.pos.iter().zip(&m.col) {
            let o = p[2].abs();
            assert!((c[3] - (st.h - o) / lane_w(&st)).abs() < 1e-4);
        }
        // The kerb-side lane's centre is at lane coordinate 0.5.
        let o = RoadKind::Avenue.lane_offset_m(0);
        assert!(((st.h - o) / lane_w(&st) - 0.5).abs() < 1e-3);
    }
}

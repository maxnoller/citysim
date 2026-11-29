//! Segment meshes: carriageway, kerbs, pavements and lane markings along a segment's frame.

use super::*;

/// Dashed line along `f` at offset `off`, between `t0` and `t1`.
#[allow(clippy::too_many_arguments)]
pub(super) fn dashes(
    m: &mut MeshBuilder,
    f: &Frame,
    off: f32,
    t0: f32,
    t1: f32,
    dash: f32,
    gap: f32,
    width: f32,
    c: [f32; 4],
) {
    let span = t1 - t0;
    if span < dash * 0.5 {
        return;
    }
    // Centre the pattern within the span.
    let count = ((span + gap) / (dash + gap)).floor().max(1.0);
    let used = count * dash + (count - 1.0) * gap;
    let mut t = t0 + (span - used) * 0.5;
    surface::paint(m, |m| {
        for _ in 0..count as usize {
            let (s, e) = (t.max(t0), (t + dash).min(t1));
            strip(m, f, s, e, off - width * 0.5, off + width * 0.5, MARK_Y, c);
            t += dash + gap;
        }
    });
}

/// The road surface of a segment between its two cuts.
pub fn mesh_segment(m: &mut MeshBuilder, s: &SegLayout) {
    mesh_segment_with(m, s, true);
}

/// `mesh_segment`, optionally without lamps and gantries (tool ghosts).
pub fn mesh_segment_with(m: &mut MeshBuilder, s: &SegLayout, furniture: bool) {
    let f = &s.frame;
    let (t0, t1) = s.span();
    if t1 - t0 < 1e-3 {
        return;
    }
    let st = s.style;
    let h = st.h;
    // Mid-block zebras: white bars across the carriageway, over the lane
    // markings.
    let half = citysim_sim::balance::ZEBRA_WIDTH_M * 0.5;
    surface::paint(m, |m| {
        for &z in &s.zebras {
            let (p, d) = f.pose(z);
            let n = perp(d);
            let white = lin(palette::MARKING);
            let mut o = -h + 0.45;
            while o + 0.5 <= h - 0.45 + 1e-3 {
                let q = [
                    p + d * half + n * o,
                    p - d * half + n * o,
                    p - d * half + n * (o + 0.5),
                    p + d * half + n * (o + 0.5),
                ];
                m.quad_up(q.map(|v| lift(v, MARK_Y + 0.004)), white);
                o += 1.0;
            }
        }
    });
    surface::asphalt(m, f, t0, t1, &st);
    surface::verges(m, f, t0, t1, &st);
    if st.walk > 0.0 {
        for side in [1.0f32, -1.0] {
            let bays = &s.bays[usize::from(side > 0.0)];
            if bays.is_empty() {
                surface::pavement_along(m, f, t0, t1, side * h, side * (h + st.walk), &s.drops);
                if st.cycle > 0.0 {
                    surface::cycle_track(m, f, t0, t1, side, h + st.walk, st.cycle);
                }
                continue;
            }
            // The kerb steps out round the bays (build-outs at their ends).
            let ts = bay_steps(f, t0, t1, bays);
            let out = |t: f32| citysim_sim::parking::bay_out(bays, t);
            let kerb: Vec<Vec2> = ts.iter().map(|&t| f.at(t, side * (h + out(t)))).collect();
            let outer: Vec<Vec2> = ts.iter().map(|&t| f.at(t, side * (h + st.walk + out(t)))).collect();
            surface::pavement_poly(m, &kerb, &outer, ts[0], &s.drops);
            bay_surface(m, f, &ts, side, h, bays, lin(palette::ASPHALT));
        }
    } else {
        // Highway: hard shoulders (in the asphalt), a gravel verge, exposed
        // slab edges and guard rails.
        let gravel = lin(palette::GRAVEL);
        let edge = h + surface::SHOULDER;
        for side in [1.0f32, -1.0] {
            let (a, b) = (side * edge, side * (edge + 1.0));
            m.glow(Glow::Soil, 1.0, |m| {
                strip(m, f, t0, t1, a.min(b), a.max(b), 0.025, gravel)
            });
            side_face(m, f, t0, t1, side * edge, 0.0, ROAD_Y, side, palette::KERB);
            guardrail(m, f, side, edge + 0.45, t0, t1);
        }
    }
    if furniture && st.walk > 0.0 {
        street_lamps(m, s);
    } else if furniture && s.id.is_none() && s.len() > 60.0 {
        // The road out of town: a sign gantry just past the map edge.
        let (p, d) = f.pose(s.len() - 35.0);
        sign_gantry(m, p, d, h);
    }
    // Markings stop short of a junction's cut and of a dead end.
    let white = lin(palette::MARKING);
    let margin = |deg: usize, boxed: bool| {
        if boxed {
            0.3
        } else if deg <= 1 {
            1.2
        } else {
            0.0
        }
    };
    let (m0, m1) = (t0 + margin(s.deg_a, s.box_a), t1 - margin(s.deg_b, s.box_b));
    if m1 <= m0 {
        return;
    }
    if st.highway {
        // Motorway: a concrete barrier on the centre line with a solid line
        // each side, solid edge lines to the hard shoulders, broken lane
        // lines (6 m line, 12 m gap). All white.
        surface::paint(m, |m| {
            for side in [1.0f32, -1.0] {
                let (a, b) = (side * 0.32, side * 0.47);
                strip(m, f, m0, m1, a.min(b), a.max(b), MARK_Y, white);
                let (a, b) = (side * (h - 0.05), side * (h + 0.2));
                strip(m, f, m0, m1, a.min(b), a.max(b), MARK_Y, white);
            }
        });
        for side in [1.0f32, -1.0] {
            dashes(m, f, side * h * 0.5, m0, m1, 6.0, 12.0, 0.15, white);
        }
        centre_barrier(m, f, m0, m1);
    } else if st.median > 0.0 {
        // Avenue: raised planted median (cut into turn pockets), lane
        // lines, turn arrows.
        let (md0, md1) = s.median_span();
        let (q0, q1) = ((m0 + 0.4).max(md0), (m1 - 0.4).min(md1));
        if q1 - q0 > 1.0 {
            median_strip(m, f, st.median, q0, q1);
        }
        let lane_line = (lane_offset(s.kind, 0) + lane_offset(s.kind, 1)) * 0.5;
        for side in [1.0f32, -1.0] {
            dashes(m, f, side * lane_line, m0, m1, 3.0, 5.0, 0.14, white);
        }
        for (k, pocket) in s.pockets.iter().enumerate() {
            if let Some(&(lo, hi)) = pocket.as_ref() {
                surface::paint(m, |m| turn_pocket_marks(m, s, k == 0, lo.max(m0), hi.min(m1), white));
            }
        }
        for (at_a, deg) in [(true, s.deg_a), (false, s.deg_b)] {
            if deg < 3 || m1 - m0 < 16.0 {
                continue;
            }
            // Arriving at this end: travel direction and the right of it.
            let t = if at_a { m0 + 7.0 } else { m1 - 7.0 };
            let (p, d) = f.pose(t);
            let travel = if at_a { -d } else { d };
            let right = perp(travel);
            // With a turn pocket the inner lane goes straight on only.
            let pocket = s.pockets[usize::from(at_a)].is_some();
            for (lane, turn) in [(0u8, 1.0f32), (1, if pocket { 0.0 } else { -1.0 })] {
                surface::paint(m, |m| {
                    turn_arrow(m, p + right * lane_offset(s.kind, lane), travel, turn, white)
                });
            }
        }
    } else if st.centre_line {
        // A broken centre line (3 m line, 5 m gap), as on European town
        // streets.
        dashes(m, f, 0.0, m0, m1, 3.0, 5.0, 0.12, white);
    }
}

/// Frame stations from `t0` to `t1` with the bays' ends and ramps (and every
/// few metres along them, for curves).
fn bay_steps(f: &Frame, t0: f32, t1: f32, bays: &[(f32, f32)]) -> Vec<f32> {
    let r = citysim_sim::balance::KERB_RAMP_M;
    let mut ts = f.steps(t0, t1);
    for &(a, b) in bays {
        ts.extend([a, a + r, b - r, b]);
        let mut t = a + r;
        while t < b - r {
            ts.push(t);
            t += 4.0;
        }
    }
    ts.retain(|&t| t >= t0 && t <= t1);
    ts.sort_by(|x, y| x.total_cmp(y));
    ts.dedup_by(|x, y| (*x - *y).abs() < 0.01);
    ts
}

/// The bays' surface between the carriageway and the stepped kerb, a line
/// along the carriageway's edge and a mark between every two spaces.
fn bay_surface(m: &mut MeshBuilder, f: &Frame, ts: &[f32], side: f32, h: f32, bays: &[(f32, f32)], asphalt: [f32; 4]) {
    use citysim_sim::balance::{KERB_RAMP_M, KERB_SPOT_M};
    let out = |t: f32| citysim_sim::parking::bay_out(bays, t);
    let bay = [asphalt[0] * 1.06, asphalt[1] * 1.06, asphalt[2] * 1.08, asphalt[3]];
    for w in ts.windows(2) {
        let (o0, o1) = (out(w[0]), out(w[1]));
        if o0 <= 0.0 && o1 <= 0.0 {
            continue;
        }
        let q = [
            f.at(w[0], side * h),
            f.at(w[1], side * h),
            f.at(w[1], side * (h + o1)),
            f.at(w[0], side * (h + o0)),
        ];
        m.quad_up(q.map(|p| lift(p, ROAD_Y + 0.002)), bay);
    }
    let white = lin(palette::MARKING);
    // (Painted: the worn-paint look of every marking.)
    surface::paint(m, |m| {
        for &(a, b) in bays {
            let usable = b - a - 2.0 * KERB_RAMP_M;
            let n = (usable / KERB_SPOT_M).floor() as usize;
            if n == 0 {
                continue;
            }
            let pad = (usable - n as f32 * KERB_SPOT_M) * 0.5 + KERB_RAMP_M;
            let (s0, s1) = (a + pad, a + pad + n as f32 * KERB_SPOT_M);
            // Along the carriageway's edge, broken.
            dashes(m, f, side * (h + 0.08), s0, s1, 1.0, 0.6, 0.1, white);
            // Between the spaces: a short mark from the edge.
            for k in 0..=n {
                let t = s0 + k as f32 * KERB_SPOT_M;
                let (p, d) = f.pose(t);
                let nrm = perp(d) * side;
                let (i, o) = (p + nrm * (h + 0.05), p + nrm * (h + 0.75));
                let w = d * 0.06;
                m.quad_up([i - w, i + w, o + w, o - w].map(|v| lift(v, MARK_Y)), white);
            }
        }
    });
}

/// A concrete step barrier along the centre line of a motorway.
fn centre_barrier(m: &mut MeshBuilder, f: &Frame, t0: f32, t1: f32) {
    let c = palette::BARRIER;
    let top = lin(shade(c, 1.06));
    for side in [1.0f32, -1.0] {
        // Foot, sloped face, upright face.
        side_face(m, f, t0, t1, side * 0.28, ROAD_Y, ROAD_Y + 0.08, side, c);
        let steps = f.steps(t0, t1);
        for w in steps.windows(2) {
            let q = [
                lift(f.at(w[0], side * 0.28), ROAD_Y + 0.08),
                lift(f.at(w[1], side * 0.28), ROAD_Y + 0.08),
                lift(f.at(w[1], side * 0.12), ROAD_Y + 0.33),
                lift(f.at(w[0], side * 0.12), ROAD_Y + 0.33),
            ];
            let (_, d) = f.pose((w[0] + w[1]) * 0.5);
            let out = perp(d) * side;
            m.quad_facing(q, Vec3::new(out.x, 0.6, out.y), shade(c, 0.96));
        }
        side_face(m, f, t0, t1, side * 0.12, ROAD_Y + 0.33, ROAD_Y + 0.82, side, c);
    }
    strip(m, f, t0, t1, -0.12, 0.12, ROAD_Y + 0.82, top);
}

/// Stable hash of a segment's geometry (for its detail placement).
pub(super) fn seg_seed(s: &SegLayout) -> u32 {
    let (a, b) = (s.a(), s.b());
    crate::gfx::noise::hash2((a.x * 3.0 + b.y) as i32, (a.y * 3.0 + b.x) as i32, 0x5EED)
}

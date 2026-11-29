//! Street furniture and markings beyond the carriageway: medians, turn arrows and pocket marks, lamps and their
//! light pools, sign gantries, guardrails.

use super::*;

/// Wear and street furniture along a segment: asphalt patches, manhole
/// covers and drains (always), and on the sidewalks benches with bins,
/// hydrants, bollards and, along avenues, street trees (`furniture` 0..1
/// thins them out: graphics quality). Kept clear of the junction cuts and
/// of the lamps.
pub fn road_detail(m: &mut MeshBuilder, s: &SegLayout, furniture: f32) {
    let f = &s.frame;
    let (t0, t1) = (s.s_a + 1.5, s.len() - s.s_b - 1.5);
    if t1 - t0 < 4.0 {
        return;
    }
    let st = s.style;
    let h = st.h;
    let mut rng = crate::gfx::noise::Stream::new(seg_seed(s));
    if st.paved {
        return;
    }
    // Patches of newer and older asphalt are the shader's (`Glow::Asphalt`);
    // the draws stay so the furniture keeps its places.
    let mut t = t0;
    while t < t1 - 3.0 {
        if rng.chance(0.3) {
            let _ = (
                rng.range(2.0, 6.0),
                rng.range(1.0, 2.6),
                rng.range(-h + 0.3, h - 0.3 - 1.0),
            );
            let _ = rng.chance(0.5);
        }
        t += rng.range(8.0, 16.0);
    }
    // Manhole covers in the lanes, drains at the kerb.
    let lid = lin(Color::srgb_u32(0x55585C));
    let rim = lin(Color::srgb_u32(0x2E3033));
    let mut t = t0 + rng.range(4.0, 14.0);
    while t < t1 - 1.0 {
        let o = if rng.chance(0.5) { 1.4 } else { -1.4 } * if st.lanes > 1 { 2.4 } else { 1.0 };
        let c = f.at(t, o);
        let ring = |r: f32, y: f32| -> Vec<Vec3> {
            (0..8)
                .map(|k| lift(c + Vec2::from_angle(k as f32 / 8.0 * TAU) * r, y))
                .collect()
        };
        m.fan_up(lift(c, ROAD_Y + 0.008), &ring(0.42, ROAD_Y + 0.008), rim);
        m.fan_up(lift(c, ROAD_Y + 0.009), &ring(0.34, ROAD_Y + 0.009), lid);
        t += rng.range(22.0, 38.0);
    }
    if st.walk > 0.0 {
        // Gully gratings in the gutter: an iron frame, dark slots.
        let frame = lin(Color::srgb_u32(0x4A4D51));
        let grate = lin(Color::srgb_u32(0x1E2023));
        let mut t = t0 + 6.0;
        while t < t1 - 1.0 {
            for side in [1.0f32, -1.0] {
                let (a, b) = (side * (h - 0.36), side * (h - 0.04));
                strip(m, f, t, t + 0.55, a.min(b), a.max(b), ROAD_Y + 0.006, frame);
                let (a, b) = (side * (h - 0.31), side * (h - 0.09));
                for k in 0..3 {
                    let s = t + 0.06 + k as f32 * 0.15;
                    strip(m, f, s, s + 0.1, a.min(b), a.max(b), ROAD_Y + 0.007, grate);
                }
            }
            t += 24.0;
        }
    }
    if furniture <= 0.0 || st.walk <= 0.0 {
        return;
    }
    let lamps: Vec<Vec2> = lamp_spots(s).into_iter().map(|(b, _)| b).collect();
    let clear = |p: Vec2| lamps.iter().all(|l| l.distance(p) > 2.5) && clear_of(s, p, 2.6);
    let off = h + st.walk * 0.55;
    // Street trees along avenue sidewalks.
    if st.median > 0.0 && furniture > 0.6 {
        let mut t = t0 + 6.0;
        while t < t1 - 5.0 {
            for side in [1.0f32, -1.0] {
                let p = f.at(t, side * (h + st.walk * 0.5));
                if clear(p) {
                    let canopy = rng.pick(&palette::CANOPIES);
                    m.cuboid(
                        lift(p - Vec2::splat(0.5), WALK_Y + 0.005),
                        lift(p + Vec2::splat(0.5), WALK_Y + 0.02),
                        shade(palette::EARTH, 0.6),
                    );
                    crate::gfx::props::round_tree(
                        m,
                        lift(p, WALK_Y),
                        rng.range(0.55, 0.7),
                        canopy,
                        rng.range(0.0, 6.0),
                    );
                }
            }
            t += 14.0;
        }
    }
    let mut t = t0 + rng.range(6.0, 16.0);
    while t < t1 - 2.0 {
        let side = if rng.chance(0.5) { 1.0f32 } else { -1.0 };
        let (_, d) = f.pose(t);
        let n = perp(d);
        let p = f.at(t, side * off);
        let roll = rng.f();
        if rng.f() < furniture && clear(p) {
            // Facing the road: towards -side * n.
            let face = -n * side;
            let yaw = -face.y.atan2(face.x) + std::f32::consts::FRAC_PI_2;
            let y = WALK_Y;
            if roll < 0.4 {
                // Bench and a bin beside it.
                let wood = Color::srgb_u32(0x9C7650);
                let iron = Color::srgb_u32(0x33373B);
                let back = p - face * 0.25;
                m.box_yaw(lift(p, y + 0.42), Vec3::new(1.6, 0.06, 0.45), yaw, wood, wood);
                m.box_yaw(lift(back, y + 0.48), Vec3::new(1.6, 0.4, 0.06), yaw, wood, wood);
                for k in [-0.7f32, 0.7] {
                    let q = p + d * k;
                    m.box_yaw(lift(q, y), Vec3::new(0.06, 0.44, 0.45), yaw, iron, iron);
                }
                let b = p + d * 1.3;
                m.cylinder(lift(b, y), 0.22, 0.85, 6, iron, shade(iron, 1.3));
            } else if roll < 0.52 {
                // Cycle stands: three steel hoops along the kerb.
                let steel = Color::srgb_u32(0x6E7378);
                for k in [-0.8f32, 0.0, 0.8] {
                    let q = p + d * k;
                    m.box_yaw(lift(q, y), Vec3::new(0.04, 0.8, 0.65), yaw, steel, steel);
                }
            } else if roll < 0.62 {
                // Advertising column: posters under a little dome.
                let green = Color::srgb_u32(0x2F5D49);
                let paper = [
                    Color::srgb_u32(0xE9E1CC),
                    Color::srgb_u32(0xE0564A),
                    Color::srgb_u32(0x2F8FCB),
                    Color::srgb_u32(0xF2B33D),
                ];
                let c = p - face * 0.2;
                let k = (roll * 97.0) as usize;
                m.cylinder(lift(c, y), 0.55, 2.3, 6, paper[k % 4], green);
                m.cone(lift(c, y + 2.3), 0.62, 0.4, 6, green, 0.0);
            } else if roll < 0.8 {
                // Litter bin with a dark lid.
                let green = Color::srgb_u32(0x2F5D49);
                m.cylinder(lift(p, y), 0.24, 0.95, 6, green, shade(green, 0.7));
            } else {
                // Bollards along the kerb.
                let post = Color::srgb_u32(0x4A4E52);
                for k in [-1.2f32, 0.0, 1.2] {
                    let q = f.at(t + k, side * (h + 0.35));
                    m.cylinder(lift(q, y), 0.08, 0.85, 5, post, palette::GUARDRAIL);
                }
            }
        }
        t += rng.range(18.0, 34.0);
    }
}

/// Raised median between `t0` and `t1`: kerbs and a grass top with pointed
/// ends, following the frame.
pub(super) fn median_strip(m: &mut MeshBuilder, f: &Frame, hw: f32, t0: f32, t1: f32) {
    let y = ROAD_Y + 0.13;
    let nose = (hw * 2.5).min((t1 - t0) * 0.25);
    let grass = lin(palette::MEDIAN_GRASS);
    // Width along the strip: pointed at both ends.
    let width = |t: f32| hw * ((t - t0) / nose).min((t1 - t) / nose).clamp(0.0, 1.0);
    let mut steps = f.steps(t0, t1);
    for extra in [t0 + nose, t1 - nose] {
        if extra > t0 && extra < t1 {
            steps.push(extra);
        }
    }
    steps.sort_by(f32::total_cmp);
    steps.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let left: Vec<Vec2> = steps.iter().map(|&t| f.at(t, -width(t))).collect();
    let right: Vec<Vec2> = steps.iter().map(|&t| f.at(t, width(t))).collect();
    for k in 0..steps.len() - 1 {
        let q = [left[k], left[k + 1], right[k + 1], right[k]];
        m.quad_up(q.map(|p| lift(p, y)), grass);
        let (_, d) = f.pose((steps[k] + steps[k + 1]) * 0.5);
        vface(m, left[k], left[k + 1], ROAD_Y - 0.02, y, -perp(d), palette::KERB);
        vface(m, right[k], right[k + 1], ROAD_Y - 0.02, y, perp(d), palette::KERB);
    }
}

/// Painted turn arrow at `p` pointing along `travel`; `turn` +1 adds a
/// right-turn head, -1 a left-turn head, 0 none (always with straight on).
pub(super) fn turn_arrow(m: &mut MeshBuilder, p: Vec2, travel: Vec2, turn: f32, c: [f32; 4]) {
    let right = perp(travel);
    let y = MARK_Y;
    let q = |along: f32, side: f32| lift(p + travel * along + right * side, y);
    // Shaft.
    m.quad_up([q(-2.2, -0.09), q(1.0, -0.09), q(1.0, 0.09), q(-2.2, 0.09)], c);
    // Straight head.
    m.tri_up(q(1.0, -0.38), q(1.0, 0.38), q(2.0, 0.0), c);
    if turn != 0.0 {
        turn_branch(m, p, travel, turn, c);
    }
}

/// The bent branch and head of a turn arrow (from the shaft at `p`).
pub(super) fn turn_branch(m: &mut MeshBuilder, p: Vec2, travel: Vec2, s: f32, c: [f32; 4]) {
    let right = perp(travel);
    let q = |along: f32, side: f32| lift(p + travel * along + right * side, MARK_Y);
    m.quad_up([q(-0.7, 0.0), q(-0.35, 0.0), q(0.1, s * 0.62), q(-0.25, s * 0.62)], c);
    m.tri_up(q(-0.45, s * 0.52), q(0.35, s * 0.52), q(0.05, s * 1.05), c);
}

/// A left-turn-only arrow (a pocket): the shaft bends left, no straight
/// head.
pub(super) fn left_arrow(m: &mut MeshBuilder, p: Vec2, travel: Vec2, c: [f32; 4]) {
    let right = perp(travel);
    let q = |along: f32, side: f32| lift(p + travel * along + right * side, MARK_Y);
    m.quad_up([q(-2.2, -0.09), q(-0.5, -0.09), q(-0.5, 0.09), q(-2.2, 0.09)], c);
    turn_branch(m, p, travel, -1.0, c);
}

/// Markings of a turn pocket between `lo` and `hi` (metres from `a`;
/// `forward`: it serves travel `a -> b` and its stop line is at `hi`): its
/// edge to the through lane (dashed where cars move in, solid towards the
/// line), its edge to the oncoming lanes (solid), a left arrow and a stop
/// bar.
pub(super) fn turn_pocket_marks(m: &mut MeshBuilder, s: &SegLayout, forward: bool, lo: f32, hi: f32, c: [f32; 4]) {
    if hi - lo < 4.0 {
        return;
    }
    let f = &s.frame;
    let hw = s.style.median;
    // Offsets are to the right of `a -> b`; the pocket's own right (the
    // through lanes beside it) is `side`.
    let side = if forward { 1.0f32 } else { -1.0 };
    let (inner, outer) = (side * hw, -side * hw);
    let solid = |m: &mut MeshBuilder, t0: f32, t1: f32, o: f32| {
        strip(m, f, t0, t1, o - 0.07, o + 0.07, MARK_Y, c);
    };
    let len = hi - lo;
    // Where cars come in (the entry end) the line to the through lane is
    // dashed.
    let dashed = (len * 0.4).min(12.0);
    if forward {
        dashes(m, f, inner, lo, lo + dashed, 1.5, 1.5, 0.14, c);
        solid(m, lo + dashed, hi, inner);
    } else {
        solid(m, lo, hi - dashed, inner);
        dashes(m, f, inner, hi - dashed, hi, 1.5, 1.5, 0.14, c);
    }
    solid(m, lo, hi, outer);
    // Stop bar across the pocket and its arrow.
    let (stop, toward) = if forward { (hi, -1.0f32) } else { (lo, 1.0) };
    let bar = [stop, stop + toward * 0.4];
    strip(
        m,
        f,
        bar[0].min(bar[1]),
        bar[0].max(bar[1]),
        -hw + 0.12,
        hw - 0.12,
        MARK_Y + 0.002,
        c,
    );
    if len > 10.0 {
        let t = stop + toward * 6.0;
        let (p, d) = f.pose(t);
        let travel = if forward { d } else { -d };
        let o = s.kind.lane_offset_m(s.kind.pocket_lane().unwrap_or(0));
        left_arrow(m, p + perp(travel) * o, travel, c);
    }
}

/// Street lamp positions along a segment: (pole base, lamp head) on
/// alternating sides, clear of the junction cuts. Empty for roads without
/// sidewalks.
pub fn lamp_spots(s: &SegLayout) -> Vec<(Vec2, Vec2)> {
    if s.style.walk <= 0.0 {
        return Vec::new();
    }
    if s.style.median > 0.0 {
        // On the median, unless turn pockets leave too little of it: then
        // on the sidewalks like a street.
        let spots = median_lamp_spots(s);
        if !spots.is_empty() {
            return spots;
        }
    }
    let f = &s.frame;
    let off = s.style.h + s.style.walk * 0.62;
    let (t0, t1) = s.span();
    let (a, b) = (t0 + 5.0, t1 - 5.0);
    if b <= a {
        return Vec::new();
    }
    let count = ((b - a) / 26.0).floor() as usize + 1;
    (0..count)
        .map(|k| {
            let t = if count == 1 {
                (a + b) * 0.5
            } else {
                a + (b - a) * k as f32 / (count - 1) as f32
            };
            let (p, _) = f.pose(t);
            // Alternate sides, phase from the position so neighbours agree.
            let side = if (p.dot(Vec2::ONE) / 26.0).round() as i32 % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            // Step aside from a driveway.
            let t = [0.0f32, 3.0, -3.0, 5.5, -5.5]
                .into_iter()
                .map(|k| (t + k).clamp(a, b))
                .find(|&t| clear_of(s, f.at(t, side * off), 2.0))
                .unwrap_or(t);
            let (p, d) = f.pose(t);
            let n = perp(d);
            // (Round kerb bays: on the pavement beyond them.)
            let bays = &s.bays[usize::from(side > 0.0)];
            let base = p + n * side * (off + citysim_sim::parking::bay_out(bays, t));
            (base, base - n * side * 1.1)
        })
        .collect()
}

/// Avenue lamps: double-armed poles on the median, one head over each
/// carriageway.
pub(super) fn median_lamp_spots(s: &SegLayout) -> Vec<(Vec2, Vec2)> {
    let f = &s.frame;
    // On the planted median only (not in a turn pocket).
    let (m0, m1) = s.median_span();
    let (t0, t1) = (m0 + 6.0, m1 - 6.0);
    if t1 <= t0 {
        return Vec::new();
    }
    let count = ((t1 - t0) / 30.0).floor() as usize + 1;
    let mut out = Vec::new();
    for k in 0..count {
        let t = if count == 1 {
            (t0 + t1) * 0.5
        } else {
            t0 + (t1 - t0) * k as f32 / (count - 1) as f32
        };
        let (base, d) = f.pose(t);
        let n = perp(d);
        out.push((base, base + n * 2.6));
        out.push((base, base - n * 2.6));
    }
    out
}

/// Street lamps: pole, arm over the road and a glowing head.
pub(super) fn street_lamps(m: &mut MeshBuilder, s: &SegLayout) {
    let pole = palette::LAMP;
    let on_median = s.style.median > 0.0 && !median_lamp_spots(s).is_empty();
    let ground = if on_median { ROAD_Y + 0.13 } else { WALK_Y };
    let mut last: Option<Vec2> = None;
    for (base, tip) in lamp_spots(s) {
        if last != Some(base) {
            m.box_yaw(
                lift(base, ground),
                Vec3::new(0.14, WALK_Y + 4.6 - ground, 0.14),
                0.0,
                pole,
                pole,
            );
        }
        last = Some(base);
        let mid = (base + tip) * 0.5;
        let d = tip - base;
        let yaw = -d.y.atan2(d.x);
        m.box_yaw(
            lift(mid, WALK_Y + 4.5),
            Vec3::new(d.length() + 0.1, 0.1, 0.1),
            yaw,
            pole,
            pole,
        );
        m.box_yaw(lift(tip, WALK_Y + 4.38), Vec3::new(0.62, 0.14, 0.32), yaw, pole, pole);
        m.glow(Glow::Lamp, 0.0, |m| {
            m.box_yaw(
                lift(tip, WALK_Y + 4.26),
                Vec3::new(0.5, 0.12, 0.24),
                yaw,
                palette::LAMP_GLASS,
                palette::LAMP_GLASS,
            )
        });
    }
}

/// Soft pool of lamp light on the ground around `p` (for an additive
/// material): bright in the middle, fading to nothing at `r`.
pub fn light_pool(m: &mut MeshBuilder, p: Vec2, r: f32, y: f32, color: Color) {
    let c = lin(color);
    let with_a = |a: f32| [c[0] * a, c[1] * a, c[2] * a, a];
    let rings = [
        (0.0f32, 1.0f32),
        (0.18, 0.9),
        (0.36, 0.68),
        (0.54, 0.42),
        (0.72, 0.2),
        (0.86, 0.07),
        (1.0, 0.0),
    ];
    let seg = 16;
    let at = |k: usize, i: usize| {
        let ang = i as f32 / seg as f32 * TAU;
        lift(p + Vec2::new(ang.cos(), ang.sin()) * r * rings[k].0, y)
    };
    for k in 0..rings.len() - 1 {
        for i in 0..seg {
            let q = [at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i)];
            let (ci, co) = (with_a(rings[k].1), with_a(rings[k + 1].1));
            let cols = [ci, ci, co, co];
            // Upward facing whatever the winding.
            if (q[1] - q[0]).cross(q[2] - q[0]).y >= 0.0 {
                m.quad_c(q, cols);
            } else {
                m.quad_c([q[3], q[2], q[1], q[0]], [co, co, ci, ci]);
            }
        }
    }
}

/// Overhead sign gantry across a highway at `p` (direction of travel `dir`).
pub(super) fn sign_gantry(m: &mut MeshBuilder, p: Vec2, dir: Vec2, h: f32) {
    let n = perp(dir);
    let steel = palette::GUARDRAIL;
    let w = h + 1.6;
    let yaw = -n.y.atan2(n.x);
    for side in [1.0f32, -1.0] {
        let c = p + n * side * w;
        m.box_yaw(lift(c, 0.0), Vec3::new(0.35, 6.6, 0.35), 0.0, steel, steel);
    }
    m.box_yaw(lift(p, 6.0), Vec3::new(2.0 * w + 0.4, 0.45, 0.4), yaw, steel, steel);
    // A blue board over each carriageway, facing the traffic.
    for side in [1.0f32, -1.0] {
        let c = p + n * side * h * 0.5 + dir * side * 0.3;
        m.box_yaw(
            lift(c, 5.0),
            Vec3::new(h * 0.8, 1.8, 0.12),
            yaw,
            palette::SIGN_BLUE,
            palette::SIGN_BLUE,
        );
        // White text bars.
        let face = c + dir * side * 0.07 * -1.0;
        for (k, len) in [(0, 0.55f32), (1, 0.4)] {
            m.box_yaw(
                lift(face, 6.15 - k as f32 * 0.55),
                Vec3::new(h * 0.8 * len, 0.16, 0.02),
                yaw,
                palette::MARKING,
                palette::MARKING,
            );
        }
    }
}

/// Low guard rail with posts along one side (`side` +1 right, -1 left) of
/// a frame, `off` metres from the centre line.
pub(super) fn guardrail(m: &mut MeshBuilder, f: &Frame, side: f32, off: f32, t0: f32, t1: f32) {
    let rail = palette::GUARDRAIL;
    let post = shade(palette::GUARDRAIL, 0.7);
    for th in [0.06f32, -0.06] {
        let o = side * (off + th);
        side_face(
            m,
            f,
            t0,
            t1,
            o,
            0.45,
            0.78,
            side * th.signum(),
            if th > 0.0 { rail } else { shade(rail, 0.9) },
        );
    }
    let (a, b) = (side * (off - 0.06), side * (off + 0.06));
    strip(m, f, t0, t1, a.min(b), a.max(b), 0.78, lin(rail));
    // Posts only where they can be seen.
    let mut t = t0 + 1.0;
    while t < t1 {
        let c = f.at(t, side * (off + 0.12));
        if c.x > -1500.0 {
            m.box_yaw(lift(c, 0.0), Vec3::new(0.12, 0.7, 0.12), 0.0, post, post);
        }
        t += 4.0;
    }
}

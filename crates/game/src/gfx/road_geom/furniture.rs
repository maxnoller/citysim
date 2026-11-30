//! Street furniture and markings beyond the carriageway: medians, turn arrows and pocket marks, lamps by road kind
//! (masts, arm lamps, lanterns) and their light pools, sign gantries, guardrails, benches, bins, cycle stands,
//! bollards, trees in grates, parking signs by the kerb bays and bus stops.

use super::*;

/// Wear and street furniture along a segment: asphalt patches, manhole
/// covers and drains (always), parking signs and bus stops (always), and on
/// the sidewalks benches with bins, cycle stands, advertising columns,
/// bollards and, along avenues, street trees in grates (`furniture` 0..1
/// thins them out: graphics quality). Kept clear of the junction cuts and
/// of the lamps.
///
/// Small things (manholes, gratings, parking signs, benches, bins, cycle stands, bollards, advertising columns) go into
/// `small`, which is drawn near the camera only (`roads`); street trees and bus shelters into `m`.
pub fn road_detail(m: &mut MeshBuilder, small: &mut MeshBuilder, s: &SegLayout, furniture: f32) {
    let f = &s.frame;
    let (t0, t1) = (s.s_a + 1.5, s.len() - s.s_b - 1.5);
    if t1 - t0 < 4.0 {
        return;
    }
    let st = s.style;
    let h = st.h;
    let mut rng = crate::gfx::noise::Stream::new(seg_seed(s));
    if st.paved {
        paved_detail(m, small, s, furniture);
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
        small.fan_up(lift(c, ROAD_Y + 0.008), &ring(0.42, ROAD_Y + 0.008), rim);
        small.fan_up(lift(c, ROAD_Y + 0.009), &ring(0.34, ROAD_Y + 0.009), lid);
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
                strip(small, f, t, t + 0.55, a.min(b), a.max(b), ROAD_Y + 0.006, frame);
                let (a, b) = (side * (h - 0.31), side * (h - 0.09));
                for k in 0..3 {
                    let s = t + 0.06 + k as f32 * 0.15;
                    strip(small, f, s, s + 0.1, a.min(b), a.max(b), ROAD_Y + 0.007, grate);
                }
            }
            t += 24.0;
        }
    }
    if st.walk <= 0.0 {
        return;
    }
    // Signs are drawn at every quality: parking by each run of kerb bays.
    parking_signs(small, s);
    let stop = bus_stop(s);
    if let Some(b) = &stop {
        bus_shelter(m, s, b);
    }
    if furniture <= 0.0 {
        return;
    }
    let mut lamps: Vec<Vec2> = lamp_spots(s).into_iter().map(|(b, _)| b).collect();
    if let Some(b) = &stop {
        lamps.extend([
            f.at(b.t - 2.0, b.side * off_side(s)),
            f.at(b.t + 2.0, b.side * off_side(s)),
        ]);
    }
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
                    tree_grate(m, p, f.pose(t).1);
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
            let y = WALK_Y;
            let m = &mut *small;
            if roll < 0.4 {
                // Bench and a bin beside it.
                bench(m, lift(p, y), face);
                litter_bin(m, lift(p + d * 1.3, y));
            } else if roll < 0.52 {
                // Cycle stands: three steel hoops along the kerb.
                bike_stands(m, lift(p, y), d, 3);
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
                litter_bin(m, lift(p, y));
            } else {
                // Bollards along the kerb.
                for k in [-1.2f32, 0.0, 1.2] {
                    let q = f.at(t + k, side * (h + 0.35));
                    bollard(m, lift(q, y));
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
/// sidewalks. A lantern's head is over its base.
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
    let style = lamp_style(s.kind);
    let f = &s.frame;
    // Lanterns stand nearer the kerb; their light falls round them.
    let (off, reach, spacing) = match style {
        LampStyle::Lantern => (s.style.h + s.style.walk * 0.3, 0.0, 22.0),
        LampStyle::Tall => (s.style.h + s.style.walk * 0.62, 1.8, 30.0),
        LampStyle::Arm => (s.style.h + s.style.walk * 0.62, 1.1, 26.0),
    };
    let (t0, t1) = s.span();
    let (a, b) = (t0 + 5.0, t1 - 5.0);
    if b <= a {
        return Vec::new();
    }
    let count = ((b - a) / spacing).floor() as usize + 1;
    (0..count)
        .map(|k| {
            let t = if count == 1 {
                (a + b) * 0.5
            } else {
                a + (b - a) * k as f32 / (count - 1) as f32
            };
            let (p, _) = f.pose(t);
            // Alternate sides, phase from the position so neighbours agree.
            let side = if (p.dot(Vec2::ONE) / spacing).round() as i32 % 2 == 0 {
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
            (base, base - n * side * reach)
        })
        .collect()
}

/// Avenue lamps: tall double-armed masts on the median, one head over each
/// carriageway.
pub(super) fn median_lamp_spots(s: &SegLayout) -> Vec<(Vec2, Vec2)> {
    let f = &s.frame;
    // On the planted median only (not in a turn pocket).
    let (m0, m1) = s.median_span();
    let (t0, t1) = (m0 + 6.0, m1 - 6.0);
    if t1 <= t0 {
        return Vec::new();
    }
    let count = ((t1 - t0) / 32.0).floor() as usize + 1;
    let mut out = Vec::new();
    for k in 0..count {
        let t = if count == 1 {
            (t0 + t1) * 0.5
        } else {
            t0 + (t1 - t0) * k as f32 / (count - 1) as f32
        };
        let (base, d) = f.pose(t);
        let n = perp(d);
        out.push((base, base + n * 3.0));
        out.push((base, base - n * 3.0));
    }
    out
}

/// Street lamps by the road's kind (`lamp_style`): masts with arms over the
/// road and glowing heads, or post-top lanterns.
pub(super) fn street_lamps(m: &mut MeshBuilder, s: &SegLayout) {
    let style = lamp_style(s.kind);
    let spots = lamp_spots(s);
    if style == LampStyle::Lantern {
        for (base, _) in spots {
            lantern(m, lift(base, WALK_Y));
        }
        return;
    }
    let on_median = s.style.median > 0.0 && !median_lamp_spots(s).is_empty();
    let ground = if on_median { ROAD_Y + 0.13 } else { WALK_Y };
    let mut last: Option<Vec2> = None;
    for (base, tip) in spots {
        if last != Some(base) {
            lamp_mast(m, base, ground, style);
        }
        last = Some(base);
        lamp_arm(m, base, tip, style);
    }
}

/// The arm's height above the pavement: 8.5 m masts on avenues, 5.6 m on streets.
fn lamp_top(style: LampStyle) -> f32 {
    if style == LampStyle::Tall { 8.5 } else { 5.6 }
}

/// The mast of a `Tall` or `Arm` lamp standing at `base` on `ground`.
pub fn lamp_mast(m: &mut MeshBuilder, base: Vec2, ground: f32, style: LampStyle) {
    let pole = palette::LAMP;
    let r = if style == LampStyle::Tall { 0.2 } else { 0.14 };
    m.box_yaw(
        lift(base, ground),
        Vec3::new(r, WALK_Y + lamp_top(style) + 0.1 - ground, r),
        0.0,
        pole,
        pole,
    );
}

/// A lamp's arm from its mast at `base` to the head over `tip`, and the glowing head.
pub fn lamp_arm(m: &mut MeshBuilder, base: Vec2, tip: Vec2, style: LampStyle) {
    let pole = palette::LAMP;
    let top = lamp_top(style);
    let mid = (base + tip) * 0.5;
    let d = tip - base;
    let yaw = -d.y.atan2(d.x);
    m.box_yaw(
        lift(mid, WALK_Y + top),
        Vec3::new(d.length() + 0.1, 0.1, 0.1),
        yaw,
        pole,
        pole,
    );
    m.box_yaw(
        lift(tip, WALK_Y + top - 0.12),
        Vec3::new(0.7, 0.14, 0.32),
        yaw,
        pole,
        pole,
    );
    m.glow(Glow::Lamp, 0.0, |m| {
        m.box_yaw(
            lift(tip, WALK_Y + top - 0.24),
            Vec3::new(0.56, 0.12, 0.24),
            yaw,
            palette::LAMP_GLASS,
            palette::LAMP_GLASS,
        )
    });
}

/// Soft pool of lamp light on the ground around `p` (for an additive
/// material): bright in the middle, fading to nothing at `r`.
pub fn light_pool(m: &mut MeshBuilder, p: Vec2, r: f32, y: f32, color: Color) {
    let c = lin(color);
    let with_a = |a: f32| [c[0] * a, c[1] * a, c[2] * a, a];
    // (Four rings of twelve: the falloff of the six of sixteen it had
    // within a few per cent, at half the triangles; every lamp has one.)
    let rings = [(0.0f32, 1.0f32), (0.3, 0.78), (0.6, 0.4), (0.82, 0.12), (1.0, 0.0)];
    let seg = 12;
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

/// Yaw of a model whose front (`+z`) looks along `face` (xz).
fn yaw_facing(face: Vec2) -> f32 {
    -face.y.atan2(face.x) + std::f32::consts::FRAC_PI_2
}

/// A bench on iron legs at `p` (on the ground), its seat looking along `face`.
pub fn bench(m: &mut MeshBuilder, p: Vec3, face: Vec2) {
    let wood = Color::srgb_u32(0x9C7650);
    let iron = Color::srgb_u32(0x33373B);
    let yaw = yaw_facing(face);
    let along = perp(face);
    let back = p - lift(face * 0.25, 0.0);
    m.box_yaw(p + Vec3::Y * 0.42, Vec3::new(1.6, 0.06, 0.45), yaw, wood, wood);
    m.box_yaw(back + Vec3::Y * 0.48, Vec3::new(1.6, 0.4, 0.06), yaw, wood, wood);
    for k in [-0.7f32, 0.7] {
        m.box_yaw(p + lift(along * k, 0.0), Vec3::new(0.06, 0.44, 0.45), yaw, iron, iron);
    }
}

/// A litter bin with a dark lid at `p`.
pub fn litter_bin(m: &mut MeshBuilder, p: Vec3) {
    let green = Color::srgb_u32(0x2F5D49);
    m.cylinder(p, 0.24, 0.95, 6, green, shade(green, 0.7));
}

/// `n` steel hoops for bicycles in a row along `d`, centred at `p`.
pub fn bike_stands(m: &mut MeshBuilder, p: Vec3, d: Vec2, n: usize) {
    let steel = Color::srgb_u32(0x6E7378);
    // The model's x runs across the row.
    let yaw = yaw_facing(d);
    let across = perp(d);
    for k in 0..n {
        // A hoop across the row: two legs and a bar over them.
        let q = p + lift(d * (k as f32 - (n as f32 - 1.0) * 0.5) * 0.8, 0.0);
        for o in [-0.3f32, 0.3] {
            m.box_yaw(
                q + lift(across * o, 0.0),
                Vec3::new(0.05, 0.78, 0.05),
                yaw,
                steel,
                steel,
            );
        }
        m.box_yaw(q + Vec3::Y * 0.74, Vec3::new(0.65, 0.05, 0.05), yaw, steel, steel);
    }
}

/// A cast-iron bollard with a light cap at `p`.
pub fn bollard(m: &mut MeshBuilder, p: Vec3) {
    m.box_yaw(
        p,
        Vec3::new(0.15, 0.85, 0.15),
        0.0,
        palette::CAST_IRON,
        palette::GUARDRAIL,
    );
}

/// A tree's square cut-out in the pavement at `p` (the street running along `d`): dark soil under a cast-iron
/// grate, its frame and two bars.
pub fn tree_grate(m: &mut MeshBuilder, p: Vec2, d: Vec2) {
    let n = perp(d);
    let sq = |c: Vec2, a: f32, b: f32| {
        [
            c - d * a - n * b,
            c + d * a - n * b,
            c + d * a + n * b,
            c - d * a + n * b,
        ]
    };
    let y = WALK_Y + 0.006;
    m.quad_up(sq(p, 0.6, 0.6).map(|v| lift(v, y)), lin(shade(palette::EARTH, 0.45)));
    let iron = lin(palette::CAST_IRON);
    let y = y + 0.004;
    for k in [-1.0f32, 1.0] {
        m.quad_up(sq(p + d * k * 0.55, 0.05, 0.6).map(|v| lift(v, y)), iron);
        m.quad_up(sq(p + n * k * 0.55, 0.5, 0.05).map(|v| lift(v, y)), iron);
        m.quad_up(sq(p + d * k * 0.2, 0.03, 0.5).map(|v| lift(v, y)), iron);
    }
}

/// A low post-top lantern (old town streets, pedestrian streets, squares) standing at `p`: a plinth, a slim
/// cast-iron post and a glazed lantern under a pointed cap.
pub fn lantern(m: &mut MeshBuilder, p: Vec3) {
    let iron = palette::LANTERN;
    m.box_yaw(p, Vec3::new(0.22, 0.5, 0.22), 0.0, iron, iron);
    m.box_yaw(p + Vec3::Y * 0.5, Vec3::new(0.1, 2.8, 0.1), 0.0, iron, iron);
    let top = p + Vec3::Y * LANTERN_Y;
    m.glow(Glow::Lamp, 0.0, |m| {
        m.box_yaw(
            top,
            Vec3::new(0.26, 0.38, 0.26),
            0.0,
            palette::LAMP_GLASS,
            palette::LAMP_GLASS,
        )
    });
    m.cone(top + Vec3::Y * 0.38, 0.24, 0.26, 4, iron, 0.125);
}

/// Height of a lantern's glass above its foot.
const LANTERN_Y: f32 = 3.3;

/// Which lamps a road has: tall single- or double-armed masts along avenues, medium arm lamps along streets,
/// low post-top lanterns along narrow and pedestrian streets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LampStyle {
    Tall,
    Arm,
    Lantern,
}

pub fn lamp_style(kind: RoadKind) -> LampStyle {
    match kind {
        RoadKind::Avenue => LampStyle::Tall,
        RoadKind::Narrow | RoadKind::Pedestrian => LampStyle::Lantern,
        _ => LampStyle::Arm,
    }
}

/// Offset of a pavement's furniture line from the centre line (a bus stop's sign, parking signs stand nearer
/// the kerb).
fn off_side(s: &SegLayout) -> f32 {
    s.style.h + s.style.walk * 0.55
}

/// Furniture of a pedestrian street (`furniture` 0..1 thins it out): along both paved sides benches facing the
/// way, litter bins, cycle stands and small trees in grates, clear of the lanterns and the shops' doors.
fn paved_detail(m: &mut MeshBuilder, small: &mut MeshBuilder, s: &SegLayout, furniture: f32) {
    if furniture <= 0.0 {
        return;
    }
    let f = &s.frame;
    let st = s.style;
    let (t0, t1) = (s.s_a + 4.0, s.len() - s.s_b - 4.0);
    let lamps: Vec<Vec2> = lamp_spots(s).into_iter().map(|(b, _)| b).collect();
    let clear = |p: Vec2| lamps.iter().all(|l| l.distance(p) > 2.0) && clear_of(s, p, 2.2);
    let mut rng = crate::gfx::noise::Stream::new(seg_seed(s) ^ 0xBE7C);
    let off = st.h + st.walk * 0.5;
    let mut t = t0 + rng.range(2.0, 7.0);
    while t < t1 {
        let side = if rng.chance(0.5) { 1.0f32 } else { -1.0 };
        let roll = rng.f();
        let (_, d) = f.pose(t);
        let p = f.at(t, side * off);
        if rng.f() < furniture && clear(p) {
            let face = -perp(d) * side;
            let y = WALK_Y;
            if roll < 0.35 {
                bench(small, lift(p, y), face);
                litter_bin(small, lift(p + d * 1.2, y));
            } else if roll < 0.5 {
                bike_stands(small, lift(p, y), d, 4);
            } else if roll < 0.65 {
                litter_bin(small, lift(p, y));
            } else if furniture > 0.6 {
                tree_grate(m, p, d);
                let canopy = rng.pick(&palette::CANOPIES);
                crate::gfx::props::round_tree(m, lift(p, WALK_Y), rng.range(0.45, 0.55), canopy, rng.range(0.0, 6.0));
            }
        }
        t += rng.range(7.0, 13.0);
    }
}

/// A parking sign at the start of each run of kerb bays, for the traffic beside it (right of travel).
fn parking_signs(m: &mut MeshBuilder, s: &SegLayout) {
    let f = &s.frame;
    for (k, bays) in s.bays.iter().enumerate() {
        // Side 1 is right of `a -> b`: travel `a -> b`, the run starts at its low end.
        let side = if k == 1 { 1.0f32 } else { -1.0 };
        for &(a, b) in bays {
            let t = if side > 0.0 { a - 0.4 } else { b + 0.4 };
            let (_, d) = f.pose(t);
            let p = f.at(t, side * (s.style.h + 0.35));
            if clear_of(s, p, 1.0) {
                super::signs::on_pole(m, lift(p, WALK_Y), -d * side, super::signs::parking);
            }
        }
    }
}

/// A bus stop on a street or an avenue: metres along and the side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BusStop {
    pub t: f32,
    pub side: f32,
}

/// The bus stop of a segment, if it has one: about one street or avenue of 50 m or more in four (by the segment's own seed,
/// so it stays), half way along on a side picked by the seed, clear of driveways. Kept for public transport to
/// come; for now a shelter and the stop's sign.
pub fn bus_stop(s: &SegLayout) -> Option<BusStop> {
    if !matches!(s.kind, RoadKind::Street | RoadKind::Avenue) || s.id.is_none() {
        return None;
    }
    let (t0, t1) = s.span();
    if t1 - t0 < 50.0 {
        return None;
    }
    let h = crate::gfx::noise::hash2(seg_seed(s) as i32, 17, 0xB05);
    if !h.is_multiple_of(4) {
        return None;
    }
    let side = if h & 16 == 0 { 1.0 } else { -1.0 };
    let mid = (t0 + t1) * 0.5;
    [0.0f32, 6.0, -6.0, 12.0, -12.0]
        .into_iter()
        .map(|k| mid + k)
        .find(|&t| clear_of(s, s.frame.at(t, side * off_side(s)), 3.5))
        .map(|t| BusStop { t, side })
}

/// A glass bus shelter whose back wall stands at `back` along `d`, its open front looking along `face`: four
/// posts, a roof, the glass back, a side pane with a lit poster and a bench.
pub fn shelter(m: &mut MeshBuilder, back: Vec2, d: Vec2, face: Vec2) {
    let yaw = yaw_facing(face);
    let centre = back + face * 0.55;
    let y = WALK_Y;
    let frame = palette::SIGN_POLE;
    let glass = palette::SHELTER_GLASS;
    for k in [-1.45f32, 1.45] {
        for o in [0.0f32, 1.0] {
            let q = back + d * k + face * o;
            m.box_yaw(lift(q, y), Vec3::new(0.06, 2.3, 0.06), yaw, frame, frame);
        }
    }
    m.box_yaw(
        lift(centre, y + 2.3),
        Vec3::new(3.2, 0.1, 1.3),
        yaw,
        frame,
        shade(frame, 1.08),
    );
    m.box_yaw(lift(back, y + 0.15), Vec3::new(2.84, 2.0, 0.03), yaw, glass, glass);
    // A side pane with a lit poster.
    let side = back + d * 1.45 + face * 0.5;
    let side_yaw = yaw_facing(d);
    m.box_yaw(lift(side, y + 0.15), Vec3::new(0.94, 2.0, 0.03), side_yaw, glass, glass);
    m.glow(Glow::Sign, 0.0, |m| {
        m.box_yaw(
            lift(side - d * 0.025, y + 0.5),
            Vec3::new(0.7, 1.2, 0.02),
            side_yaw,
            Color::srgb_u32(0xE9E1CC),
            Color::srgb_u32(0xE9E1CC),
        )
    });
    let wood = Color::srgb_u32(0x9C7650);
    m.box_yaw(
        lift(back + face * 0.3, y + 0.44),
        Vec3::new(2.2, 0.05, 0.36),
        yaw,
        wood,
        wood,
    );
}

/// A glass bus shelter at the back of the pavement with a bench in it, and the stop's sign at the kerb.
fn bus_shelter(m: &mut MeshBuilder, s: &SegLayout, b: &BusStop) {
    let f = &s.frame;
    let st = s.style;
    let (_, d) = f.pose(b.t);
    let bays = &s.bays[usize::from(b.side > 0.0)];
    let out = citysim_sim::parking::bay_out(bays, b.t);
    // Its open front looks at the road.
    let face = -perp(d) * b.side;
    let back = f.at(b.t, b.side * (st.h + out + st.walk - 0.12));
    shelter(m, back, d, face);
    // The stop's sign at the kerb, beyond the shelter, read along the road.
    let sign = f.at(b.t + 2.4 * b.side, b.side * (st.h + out + 0.4));
    super::signs::on_pole(m, lift(sign, WALK_Y), -d * b.side, super::signs::bus_stop);
}

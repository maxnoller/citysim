//! Node meshes: junction boxes with their kerb corners and pavements, dead ends, straight-through nodes.

use super::*;

/// Is `p` clear of the points a segment must keep free?
pub(super) fn clear_of(s: &SegLayout, p: Vec2, r: f32) -> bool {
    s.avoid.iter().all(|a| a.distance_squared(p) > r * r)
}

/// Vertical face along `a -> b` (2D), from `y0` to `y1`, facing `toward`.
pub fn vface(m: &mut MeshBuilder, a: Vec2, b: Vec2, y0: f32, y1: f32, toward: Vec2, color: Color) {
    if (b - a).length_squared() < 1e-8 {
        return;
    }
    let q = [lift(a, y0), lift(b, y0), lift(b, y1), lift(a, y1)];
    let n = (q[1] - q[0]).cross(q[2] - q[0]);
    if n.x * toward.x + n.z * toward.y >= 0.0 {
        m.quad(q[0], q[1], q[2], q[3], color);
    } else {
        m.quad(q[1], q[0], q[3], q[2], color);
    }
}

/// Width of the zebra just inside a junction arm's cut.
pub fn junction_zebra_width() -> f32 {
    (citysim_sim::balance::JUNCTION_MARGIN_M - 0.75).min(2.4)
}

/// Where a junction arm's zebra lies: metres from the cut towards the node,
/// `(near, far)`.
pub fn junction_zebra_span() -> (f32, f32) {
    (0.4, 0.4 + junction_zebra_width())
}

/// Which arms of a junction get a zebra just inside their cut. Arms meeting
/// at a narrow angle can leave no room: a crossing that would overlap
/// another arm's is left out. None at a node of degree two.
pub fn zebra_arms(node: &NodeLayout) -> Vec<bool> {
    let arms = &node.arms;
    if node.degree < 3 || node.ring.is_some() {
        return vec![false; arms.len()];
    }
    let width = junction_zebra_width();
    let zone = |a: &Arm| {
        [
            a.at(-0.4, -a.style.h),
            a.at(-0.4 - width, -a.style.h),
            a.at(-0.4 - width, a.style.h),
            a.at(-0.4, a.style.h),
        ]
    };
    let fits = |a: &Arm| !a.style.highway && width >= 1.2 && a.setback >= width + 1.0;
    arms.iter()
        .enumerate()
        .map(|(i, a)| {
            fits(a)
                && !arms
                    .iter()
                    .enumerate()
                    .any(|(j, b)| j != i && fits(b) && quads_overlap(&zone(a), &zone(b)))
        })
        .collect()
}

/// The stretch of kerb dropped for a zebra `span` metres from a corner's
/// end, with a margin.
fn zebra_drop(span: (f32, f32)) -> (f32, f32) {
    (span.0 - 0.15, span.1 + 0.15)
}

/// A sidewalk following paired kerb / outer points, without crossings.
pub(super) fn walk_strip(m: &mut MeshBuilder, kerb: &[Vec2], outer: &[Vec2]) {
    surface::pavement_poly(m, kerb, outer, 0.0, &[]);
}

/// Vertical end face closing a sidewalk that stops.
pub(super) fn walk_end(m: &mut MeshBuilder, kerb: Vec2, outer: Vec2, toward: Vec2) {
    vface(m, kerb, outer, ROAD_Y - 0.02, WALK_Y, toward, palette::KERB);
}

pub(super) fn arc(center: Vec2, r: f32, a0: f32, sweep: f32) -> Vec<Vec2> {
    let steps = ((sweep.abs() / (PI / 16.0)).ceil() as usize).max(1);
    (0..=steps)
        .map(|k| {
            let a = a0 + sweep * k as f32 / steps as f32;
            center + Vec2::from_angle(a) * r
        })
        .collect()
}

/// Where the lines `p + s d` and `q + u e` meet: `(s, u)`.
pub(super) fn meet(p: Vec2, d: Vec2, q: Vec2, e: Vec2) -> Option<(f32, f32)> {
    let den = d.perp_dot(e);
    if den.abs() < 1e-5 {
        return None;
    }
    let w = q - p;
    Some((w.perp_dot(e) / den, w.perp_dot(d) / den))
}

/// The kerb corner from arm `a`'s counter-clockwise kerb to arm `b`'s
/// clockwise kerb, `extra` metres outside each carriageway (0 = the
/// asphalt edge): a quadratic towards where the two kerb lines meet (the
/// sim's outline uses the same construction), sampled finely; a straight
/// edge when they do not meet near the node.
pub(super) fn corner(node: Vec2, a: &Arm, b: &Arm, extra_a: f32, extra_b: f32) -> Vec<Vec2> {
    let (ha, hb) = (a.style.h + extra_a, b.style.h + extra_b);
    let start = a.center + perp(a.dir) * ha;
    let end = b.center - perp(b.dir) * hb;
    let near = 3.0 * (a.style.h + b.style.h) + a.setback + b.setback + extra_a + extra_b;
    let ctrl = meet(start, a.dir, end, b.dir)
        .map(|(s, _)| start + a.dir * s)
        .filter(|c| c.distance(node) < near);
    match ctrl {
        Some(c) => (0..=CORNER_STEPS)
            .map(|k| {
                let t = k as f32 / CORNER_STEPS as f32;
                let u = 1.0 - t;
                start * (u * u) + c * (2.0 * u * t) + end * (t * t)
            })
            .collect(),
        None => vec![start, end],
    }
}

/// Junction surface, kerb corners, sidewalks and crossings of one node.
pub fn mesh_node(m: &mut MeshBuilder, node: &NodeLayout) {
    match node.kind {
        NodeKind::Entry => {}
        NodeKind::End => mesh_end(m, node),
        NodeKind::Through => mesh_through(m, node),
        NodeKind::Junction => match &node.ring {
            Some(r) => {
                crate::gfx::ring_geom::mesh_ring(m, node, r);
                crate::gfx::ring_geom::mesh_lamps(m, node, r);
            }
            None => mesh_junction(m, node),
        },
    }
}

pub(super) fn asphalt_of(arms: &[Arm]) -> [f32; 4] {
    lin(if open_road(arms) {
        palette::ASPHALT_HIGHWAY
    } else if arms.iter().all(|a| a.style.paved) {
        palette::PAVING
    } else {
        palette::ASPHALT
    })
}

/// The surface of a box, cap or filler between these arms: setts where every arm is paved, else asphalt.
pub(super) fn box_surface(m: &mut MeshBuilder, center: Vec2, ring: &[Vec2], arms: &[Arm]) {
    if !arms.is_empty() && arms.iter().all(|a| a.style.paved) {
        surface::setts_fan(m, center, ring);
    } else {
        surface::box_fan(m, center, ring, asphalt_of(arms), open_road(arms));
    }
}

/// Any arm a highway: its box is open asphalt (no gutter).
pub(super) fn open_road(arms: &[Arm]) -> bool {
    arms.iter().any(|a| a.style.highway)
}

pub(super) fn mesh_junction(m: &mut MeshBuilder, node: &NodeLayout) {
    let arms = &node.arms;
    let k = arms.len();
    if k == 0 {
        return;
    }
    let mut ring: Vec<Vec2> = Vec::new();
    let zebras = zebra_arms(node);
    let span = junction_zebra_span();
    for i in 0..k {
        let (a, b) = (&arms[i], &arms[(i + 1) % k]);
        ring.push(a.center - perp(a.dir) * a.style.h);
        let kerb = corner(node.pos, a, b, 0.0, 0.0);
        ring.extend(&kerb);
        // The sidewalk round the corner, dropped where a zebra meets it.
        if a.style.walk > 0.0 && b.style.walk > 0.0 {
            let outer = corner(node.pos, a, b, a.style.side(), b.style.side());
            let len = surface::poly_len(&kerb);
            let mut drops = Vec::new();
            if zebras[i] {
                drops.push(zebra_drop(span));
            }
            if zebras[(i + 1) % k] {
                let (lo, hi) = zebra_drop(span);
                drops.push((len - hi, len - lo));
            }
            if outer.len() == kerb.len() {
                surface::pavement_poly(m, &kerb, &outer, 0.0, &drops);
            } else {
                // One side curved, the other straight: pair them by share.
                let n = kerb.len().max(outer.len());
                let pick = |v: &Vec<Vec2>, j: usize| {
                    let t = j as f32 / (n - 1) as f32 * (v.len() - 1) as f32;
                    let i0 = t.floor() as usize;
                    let i1 = (i0 + 1).min(v.len() - 1);
                    v[i0].lerp(v[i1], t - i0 as f32)
                };
                let k2: Vec<Vec2> = (0..n).map(|j| pick(&kerb, j)).collect();
                let o2: Vec<Vec2> = (0..n).map(|j| pick(&outer, j)).collect();
                surface::pavement_poly(m, &k2, &o2, 0.0, &drops);
            }
        } else {
            if a.style.walk > 0.0 {
                let p = a.center + perp(a.dir) * a.style.h;
                walk_end(m, p, p + perp(a.dir) * a.style.side(), -a.dir);
            }
            if b.style.walk > 0.0 {
                let p = b.center - perp(b.dir) * b.style.h;
                walk_end(m, p, p - perp(b.dir) * b.style.side(), -b.dir);
            }
            if !arms.iter().any(|x| x.style.walk > 0.0) {
                // Highway pieces: exposed slab edge.
                for w in kerb.windows(2) {
                    vface(
                        m,
                        w[0],
                        w[1],
                        0.0,
                        ROAD_Y,
                        (w[0] + w[1]) * 0.5 - node.pos,
                        palette::KERB,
                    );
                }
            }
        }
    }
    box_surface(m, node.pos, &ring, arms);
    // Zebra crossings just inside each arm's cut (the sim keeps its margin
    // between the stop line and the crossing carriageways free for them).
    let white = lin(palette::MARKING);
    let width = junction_zebra_width();
    surface::paint(m, |m| {
        for (i, a) in arms.iter().enumerate() {
            if !zebras[i] {
                continue;
            }
            let zebra_w = 0.5;
            let mut o = -a.style.h + 0.45;
            while o + zebra_w <= a.style.h - 0.45 + 1e-3 {
                let q = [
                    a.at(-0.4, o),
                    a.at(-0.4 - width, o),
                    a.at(-0.4 - width, o + zebra_w),
                    a.at(-0.4, o + zebra_w),
                ];
                m.quad_up(q.map(|p| lift(p, MARK_Y + 0.002)), white);
                o += zebra_w * 2.0;
            }
        }
    });
}

/// Two convex quads overlap (separating axis test).
pub(super) fn quads_overlap(a: &[Vec2; 4], b: &[Vec2; 4]) -> bool {
    for q in [a, b] {
        for k in 0..4 {
            let e = q[(k + 1) % 4] - q[k];
            let axis = Vec2::new(-e.y, e.x);
            let span = |p: &[Vec2; 4]| {
                p.iter()
                    .map(|v| v.dot(axis))
                    .fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)))
            };
            let (a0, a1) = span(a);
            let (b0, b1) = span(b);
            if a1 <= b0 + 1e-4 || b1 <= a0 + 1e-4 {
                return false;
            }
        }
    }
    true
}

/// Round cap at a dead end, with the sidewalk around it.
pub(super) fn mesh_end(m: &mut MeshBuilder, node: &NodeLayout) {
    let Some(a) = node.arms.first() else { return };
    let st = a.style;
    let n = perp(a.dir);
    // Half circle from the right kerb round the back to the left kerb.
    let a0 = angle(n);
    let pts = arc(node.pos, st.h, a0, PI);
    box_surface(m, node.pos, &pts, &node.arms);
    if st.walk > 0.0 {
        let outer = arc(node.pos, st.outer(), a0, PI);
        walk_strip(m, &pts, &outer);
    } else {
        for w in pts.windows(2) {
            vface(
                m,
                w[0],
                w[1],
                0.0,
                ROAD_Y,
                (w[0] + w[1]) * 0.5 - node.pos,
                palette::KERB,
            );
        }
    }
}

/// Two segments meeting without a box: fill the wedge on the outside of
/// the slight angle between their ends (asphalt and sidewalk).
pub(super) fn mesh_through(m: &mut MeshBuilder, node: &NodeLayout) {
    if node.arms.len() != 2 {
        return;
    }
    let (a, b) = (&node.arms[0], &node.arms[1]);
    // Travel through: in along -a.dir, out along b.dir.
    let (din, dout) = (-a.dir, b.dir);
    let turn = din.perp_dot(dout);
    if din.dot(dout) > 0.99995 {
        return;
    }
    let st = if a.style.h >= b.style.h { a.style } else { b.style };
    // The outside of the turn is to the left of travel for a right turn.
    let side = if turn > 0.0 { -1.0 } else { 1.0 };
    let (r_in, r_out) = (perp(din) * side, perp(dout) * side);
    let sweep_a = angle(r_in);
    let mut sweep = angle(r_out) - sweep_a;
    if sweep > PI {
        sweep -= TAU;
    }
    if sweep < -PI {
        sweep += TAU;
    }
    let road = arc(node.pos, st.h, sweep_a, sweep);
    box_surface(m, node.pos, &road, &node.arms);
    if st.walk > 0.0 {
        let outer = arc(node.pos, st.outer(), sweep_a, sweep);
        walk_strip(m, &road, &outer);
    }
}

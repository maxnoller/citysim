//! A junction's outline for renderers: where each arm's carriageway ends and the kerb curves between them.

use super::*;

/// Where an arm's road surface meets the junction surface: the line across
/// the road `setback` metres from the node.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArmCut {
    pub segment: SegmentId,
    /// Metres along the segment's centre line from the node.
    pub setback: f32,
    /// Centre-line point of the cut.
    pub center: [f32; 2],
    /// Unit direction along the road away from the node at the cut.
    pub dir: [f32; 2],
    /// Kerb ends of the cut: left and right seen looking away from the node
    /// (`right` = `center + right_of(dir) * half_width`).
    pub left: [f32; 2],
    pub right: [f32; 2],
    /// Half the width of the cut (carriageway plus the requested extra).
    pub half_width: f32,
}

/// A junction's surface for renderers: the outline polygon and the cut
/// line of every arm, built from the same geometry vehicles use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionShape {
    pub node: NodeId,
    pub pos: [f32; 2],
    /// Arms in counter-clockwise order (sim axes: from `+x` towards `+y`).
    pub arms: Vec<ArmCut>,
    /// Closed polygon, counter-clockwise, no repeated first point: for each
    /// arm its `left` then `right` cut point, then kerb-fillet points round
    /// to the next arm's `left`.
    pub outline: Vec<[f32; 2]>,
}

/// The surface of node `n` with its kerbs `extra` metres outside the
/// carriageway (0 for the asphalt, the sidewalk width for the pavement).
/// `None` for dead ends and for nodes without a box (straight or smooth
/// continuations).
pub fn junction_shape(world: &World, n: NodeId, extra: f32) -> Option<JunctionShape> {
    let roads = &world.roads;
    let node = roads.nodes.get(n)?;
    if node.segments.len() < 2 {
        return None;
    }
    let mut arms: Vec<(f32, ArmCut)> = Vec::new();
    for &s in &node.segments {
        let seg = roads.segments.get(s)?;
        let sb = setback(world, n, s).min(seg.length);
        let forward = seg.a == n;
        let pose = seg.pose_dir(forward, sb, 0.0);
        let hw = seg.kind.half_width_m() + extra;
        let r = right_of(pose.dir);
        let cut = ArmCut {
            segment: s,
            setback: sb,
            center: pose.pos,
            dir: pose.dir,
            left: [pose.pos[0] - r[0] * hw, pose.pos[1] - r[1] * hw],
            right: [pose.pos[0] + r[0] * hw, pose.pos[1] + r[1] * hw],
            half_width: hw,
        };
        arms.push((pseudo_angle(seg.dir_from(n)), cut));
    }
    if arms.iter().all(|(_, a)| a.setback <= 1e-3) {
        return None;
    }
    arms.sort_by(|x, y| x.0.total_cmp(&y.0));
    let arms: Vec<ArmCut> = arms.into_iter().map(|(_, a)| a).collect();
    if let Some(ring) = crate::roundabout::ring(world, n) {
        let outline = crate::roundabout::outline(ring, &arms, extra);
        return Some(JunctionShape {
            node: n,
            pos: node.pos,
            arms,
            outline,
        });
    }
    let mut outline = Vec::new();
    let k = arms.len();
    for i in 0..k {
        let (a, b) = (&arms[i], &arms[(i + 1) % k]);
        outline.push(a.left);
        outline.push(a.right);
        // Kerb fillet from this arm's right kerb to the next arm's left one:
        // a quadratic whose control point is where the two kerb lines meet
        // (towards the node), else a straight edge.
        let ctrl = intersect(a.right, a.dir, b.left, b.dir)
            .filter(|c| geom::dist(*c, node.pos) < 3.0 * (a.half_width + b.half_width) + a.setback + b.setback);
        if let Some(c) = ctrl {
            for t in [0.25f32, 0.5, 0.75] {
                let u = 1.0 - t;
                outline.push([
                    u * u * a.right[0] + 2.0 * u * t * c[0] + t * t * b.left[0],
                    u * u * a.right[1] + 2.0 * u * t * c[1] + t * t * b.left[1],
                ]);
            }
        }
    }
    Some(JunctionShape {
        node: n,
        pos: node.pos,
        arms,
        outline,
    })
}

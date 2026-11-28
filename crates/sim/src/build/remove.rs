//! Removing roads: parts of segments (whole or cut), the parts inside an area, and executing the removal.

use super::*;

/// A part of a segment: `from_a` metres `lo..hi`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part {
    pub segment: SegmentId,
    pub lo: f32,
    pub hi: f32,
}

/// Normalise a requested part: clamped, snapped to the ends when within
/// half a metre, widened to an end when the rest would be shorter than
/// `MIN_SEGMENT_M`.
pub(crate) fn part(roads: &RoadNetwork, s: SegmentId, a: f32, b: f32) -> Option<Part> {
    let seg = roads.segments.get(s)?;
    let l = seg.length;
    let (mut lo, mut hi) = (a.min(b).clamp(0.0, l), a.max(b).clamp(0.0, l));
    if lo < balance::MIN_SEGMENT_M.min(l * 0.5) {
        lo = 0.0;
    }
    if l - hi < balance::MIN_SEGMENT_M.min(l * 0.5) {
        hi = l;
    }
    (hi - lo > 0.01).then_some(Part { segment: s, lo, hi })
}

/// Clip the segment `a`-`b` to a convex quad: the parameter range inside.
pub(super) fn clip(a: [f32; 2], b: [f32; 2], quad: &[[f32; 2]; 4]) -> Option<(f32, f32)> {
    // Orientation of the quad.
    let area: f32 = (0..4).map(|k| geom::cross(quad[k], quad[(k + 1) % 4])).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let d = geom::sub(b, a);
    for k in 0..4 {
        let (p, q) = (quad[k], quad[(k + 1) % 4]);
        let e = geom::sub(q, p);
        // Inside: sign * cross(e, x - p) >= 0.
        let f0 = sign * geom::cross(e, geom::sub(a, p));
        let fd = sign * geom::cross(e, d);
        if fd.abs() < 1e-9 {
            if f0 < 0.0 {
                return None;
            }
            continue;
        }
        let t = -f0 / fd;
        if fd > 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, t1))
}

/// The parts of segment `s` whose centre line runs inside the convex quad.
/// `cells`: widen each part by half a cell along the road at both ends (the
/// cell shorthand removes whole cell-to-cell pieces with an end inside).
pub(crate) fn parts_in_quad(roads: &RoadNetwork, s: SegmentId, quad: &[[f32; 2]; 4], cells: bool) -> Vec<Part> {
    let seg = &roads.segments[s];
    let pts = seg.curve.flatten_offset(0.0, 0.05);
    let mut spans: Vec<(f32, f32)> = Vec::new();
    for w in pts.windows(2) {
        let ((d0, a), (d1, b)) = (w[0], w[1]);
        if let Some((t0, t1)) = clip(a, b, quad) {
            let (x0, x1) = (d0 + (d1 - d0) * t0, d0 + (d1 - d0) * t1);
            match spans.last_mut() {
                Some(last) if x0 <= last.1 + 1e-3 => last.1 = last.1.max(x1),
                _ => spans.push((x0, x1)),
            }
        }
    }
    let half = |d: f32| {
        let t = seg.pose(d, 0.0).dir;
        crate::CELL_SIZE * 0.5 / t[0].abs().max(t[1].abs()).max(0.5)
    };
    let mut out: Vec<Part> = spans
        .into_iter()
        // Touching a corner or an edge is not running inside.
        .filter(|&(lo, hi)| hi - lo > 0.05)
        .filter_map(|(lo, hi)| {
            if cells {
                part(roads, s, lo - half(lo), hi + half(hi))
            } else {
                part(roads, s, lo, hi)
            }
        })
        .collect();
    if cells {
        // A cell piece cut by a node that is not on a cell centre (two
        // diagonals crossing at a cell corner): the widening runs on into
        // the segment that continues straight through that node.
        let mut more = Vec::new();
        for p in &out {
            let l = seg.length;
            for (at_a, over) in [(true, half(p.lo) - p.lo), (false, p.hi + half(p.hi) - l)] {
                if over <= 0.05 || (at_a && p.lo > 0.01) || (!at_a && p.hi < l - 0.01) {
                    continue;
                }
                let node = if at_a { seg.a } else { seg.b };
                let pos = roads.nodes[node].pos;
                let c = crate::Cell::from_pos(pos).center();
                if (c[0] - pos[0]).abs() < 0.05 && (c[1] - pos[1]).abs() < 0.05 {
                    continue;
                }
                // Direction away from the node along `s`.
                let d0 = if at_a {
                    seg.pose(0.0, 0.0).dir
                } else {
                    let d = seg.pose(l, 0.0).dir;
                    [-d[0], -d[1]]
                };
                for &t in &roads.nodes[node].segments {
                    let ts = &roads.segments[t];
                    if t == s || ts.kind == RoadKind::Highway {
                        continue;
                    }
                    let (d, from_a) = if ts.a == node {
                        (ts.pose(0.0, 0.0).dir, true)
                    } else {
                        let d = ts.pose(ts.length, 0.0).dir;
                        ([-d[0], -d[1]], false)
                    };
                    if geom::dot(d, d0) > -0.999 {
                        continue;
                    }
                    let (a, b) = if from_a {
                        (0.0, over)
                    } else {
                        (ts.length - over, ts.length)
                    };
                    more.extend(part(roads, t, a, b));
                }
            }
        }
        out.extend(more);
    }
    out
}

/// Union overlapping parts of the same segment (normalised again).
pub(crate) fn merge_parts(roads: &RoadNetwork, mut parts: Vec<Part>) -> Vec<Part> {
    parts.sort_by(|a, b| a.segment.cmp(&b.segment).then(a.lo.total_cmp(&b.lo)));
    let mut out: Vec<Part> = Vec::with_capacity(parts.len());
    for p in parts {
        match out.last_mut() {
            Some(q) if q.segment == p.segment && p.lo <= q.hi + 0.01 => q.hi = q.hi.max(p.hi),
            _ => out.push(p),
        }
    }
    out.into_iter()
        .filter_map(|p| part(roads, p.segment, p.lo, p.hi))
        .collect()
}

/// Remove parts of segments (any number per segment, not overlapping):
/// split where needed, drop the parts, tidy the nodes. Returns the removed
/// curves.
pub(crate) fn execute_remove(world: &mut World, parts: &[Part]) -> Vec<Curve> {
    let roads = &mut world.roads;
    let mut removed = Vec::new();
    let mut by_seg: Vec<Part> = parts.to_vec();
    by_seg.sort_by(|a, b| a.segment.cmp(&b.segment).then(b.lo.total_cmp(&a.lo)));
    let mut touched: Vec<NodeId> = Vec::new();
    let mut k = 0;
    while k < by_seg.len() {
        let s = by_seg[k].segment;
        let mut e = k;
        while e < by_seg.len() && by_seg[e].segment == s {
            e += 1;
        }
        // From the far end backwards, so `s` keeps its `a` side.
        for p in &by_seg[k..e] {
            let Some(seg) = roads.segments.get(s) else { break };
            let l = seg.length;
            let mut target = s;
            if p.hi < l - 0.01 {
                let n = roads.split_at(s, p.hi, None);
                touched.push(n);
            }
            if p.lo > 0.01 {
                let n = roads.split_at(s, p.lo, None);
                touched.push(n);
                target = roads.nodes[n]
                    .segments
                    .iter()
                    .copied()
                    .find(|&x| x != s)
                    .expect("split adds the far half");
            }
            let seg = &roads.segments[target];
            touched.push(seg.a);
            touched.push(seg.b);
            removed.push(seg.curve);
            roads.remove_segment(target);
        }
        k = e;
    }
    touched.sort();
    touched.dedup();
    for n in touched {
        roads.simplify_node(n);
    }
    removed
}

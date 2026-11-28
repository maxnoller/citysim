//! Distances between points, segments and polygons used by road planning.

use super::*;

/// Segments whose bounds come within `margin` of the box `lo..hi`.
pub(super) fn near_box(roads: &RoadNetwork, lo: [f32; 2], hi: [f32; 2], margin: f32) -> Vec<SegmentId> {
    roads
        .segments
        .iter()
        .filter(|(_, s)| {
            let (a, b) = s.curve.bounds();
            a[0] <= hi[0] + margin && b[0] >= lo[0] - margin && a[1] <= hi[1] + margin && b[1] >= lo[1] - margin
        })
        .map(|(id, _)| id)
        .collect()
}

/// Smallest angle between two unit directions, degrees.
pub(super) fn angle_deg(a: [f32; 2], b: [f32; 2]) -> f32 {
    curve::angle_between(a, b).abs().to_degrees()
}

/// Distance from a point to a convex polygon (0 inside).
/// Distance from a point to a quad (0 inside).
pub(crate) fn point_polygon_distance(p: [f32; 2], poly: &[[f32; 2]; 4]) -> f32 {
    point_polygon_dist(p, poly)
}

pub(crate) fn point_polygon_dist(p: [f32; 2], poly: &[[f32; 2]; 4]) -> f32 {
    if crate::zoning::in_quad(poly, p) {
        return 0.0;
    }
    let mut best = f32::INFINITY;
    for k in 0..4 {
        best = best.min(point_seg_dist(p, poly[k], poly[(k + 1) % 4]));
    }
    best
}

pub(crate) fn point_seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = geom::sub(b, a);
    let l2 = geom::dot(ab, ab);
    let t = if l2 > 0.0 {
        (geom::dot(geom::sub(p, a), ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    geom::dist(p, [a[0] + ab[0] * t, a[1] + ab[1] * t])
}

/// Smallest distance between segment `a0-a1` and segment `b0-b1`.
pub(crate) fn seg_seg_dist(a0: [f32; 2], a1: [f32; 2], b0: [f32; 2], b1: [f32; 2]) -> f32 {
    if curve::segments_meet(a0, a1, b0, b1).is_some() {
        return 0.0;
    }
    point_seg_dist(a0, b0, b1)
        .min(point_seg_dist(a1, b0, b1))
        .min(point_seg_dist(b0, a0, a1))
        .min(point_seg_dist(b1, a0, a1))
}

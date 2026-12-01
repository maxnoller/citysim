//! Road geometry from the road graph alone: every segment is a curve
//! (`RoadSegment::curve`), every junction the surface the sim publishes
//! (`junction::junction_shape`: the cut line of each arm and the kerbs
//! between them).
//!
//! * A segment is meshed between the cuts at its two ends along a
//!   [`Frame`]: centre-line samples from the curve's flattening (two for a
//!   straight road, more where it bends), so the carriageway, kerbs,
//!   sidewalks, lane lines, medians, arrows, wear and furniture all follow
//!   the curve. Everything that runs along the road is a ribbon over the
//!   frame at some offset to the right of travel (`a -> b`).
//! * A junction is the polygon of its arm cuts joined by rounded kerb
//!   corners (quadratic fillets towards where the two kerb lines meet,
//!   finely sampled), with the sidewalk following the same corners; each
//!   arm gets a zebra crossing square to it just inside its cut.
//! * Dead ends get a round cap; the highway entry continues off the map.
//!
//! Everything here is pure (no ECS) so it is unit-tested.

use std::f32::consts::{PI, TAU};
use std::hash::{Hash, Hasher};

use bevy::prelude::*;
use citysim_sim::junction::{ArmCut, junction_shape};
use citysim_sim::{Curve, NodeId, RoadKind, SegmentId, World};

use super::mesh_util::{Glow, MeshBuilder};
use super::palette::{self, lin, shade};

mod furniture;
mod junction_mesh;
mod layout;
mod segment_mesh;
pub mod signs;
pub mod surface;
pub use furniture::*;
pub use junction_mesh::*;
pub use layout::*;
pub use segment_mesh::*;

/// Top of the asphalt.
pub const ROAD_Y: f32 = 0.06;
/// Top of the sidewalk.
pub const WALK_Y: f32 = 0.19;
/// Painted markings, just above the asphalt.
pub const MARK_Y: f32 = ROAD_Y + 0.016;
/// Width of the darker kerb stone along the sidewalk edge.
const KERB_W: f32 = 0.22;
/// Flattening tolerance of road centre lines, metres.
const FLAT_TOL: f32 = 0.04;
/// Samples of a kerb corner.
const CORNER_STEPS: usize = 10;

/// Cross-section of a road kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Half-width of the carriageway (kerb to centre).
    pub h: f32,
    /// Sidewalk width on each side (0 = none).
    pub walk: f32,
    pub highway: bool,
    /// Half-width of the raised central median (0 = painted centre line).
    pub median: f32,
    /// Lanes per direction.
    pub lanes: u8,
    /// Paved wall to wall (a pedestrian street): paving, no markings.
    pub paved: bool,
    /// A painted centre line (not on a narrow street's one carriageway).
    pub centre_line: bool,
    /// Width of a red cycle track beyond each footway (0 = none).
    pub cycle: f32,
}

impl Style {
    /// Kerb to the outer edge of footway and cycle track.
    pub fn side(&self) -> f32 {
        self.walk + self.cycle
    }

    pub fn outer(&self) -> f32 {
        self.h + self.side()
    }
}

pub fn style(kind: RoadKind) -> Style {
    match kind {
        // 8 m in total: 5.5 m carriageway, 1.25 m sidewalks.
        RoadKind::Street => Style {
            h: RoadKind::Street.half_width_m(),
            walk: 1.25,
            highway: false,
            median: 0.0,
            lanes: 1,
            paved: false,
            centre_line: true,
            cycle: 0.0,
        },
        // 8 m: one narrow 4.5 m carriageway shared by both directions (no
        // centre line), 1.75 m pavements.
        RoadKind::Narrow => Style {
            h: RoadKind::Narrow.half_width_m(),
            walk: citysim_sim::walk::pavement_m(RoadKind::Narrow),
            highway: false,
            median: 0.0,
            lanes: 1,
            paved: false,
            centre_line: false,
            cycle: 0.0,
        },
        // 8 m paved wall to wall: the 4 m way delivery vans use in the
        // middle, 2 m either side people walk on.
        RoadKind::Pedestrian => Style {
            h: RoadKind::Pedestrian.half_width_m(),
            walk: citysim_sim::walk::pavement_m(RoadKind::Pedestrian),
            highway: false,
            median: 0.0,
            lanes: 1,
            paved: true,
            centre_line: false,
            cycle: 0.0,
        },
        // 13 m carriageway (two 2.75 m lanes each way either side of a 2 m
        // planted median, cut into turn pockets before junctions), wider
        // sidewalks and a red cycle track beyond each: 18.2 m overall.
        RoadKind::Avenue => Style {
            h: RoadKind::Avenue.half_width_m(),
            walk: 1.5,
            highway: false,
            median: RoadKind::Avenue.median_half_width_m(),
            lanes: 2,
            paved: false,
            centre_line: true,
            cycle: citysim_sim::balance::AVENUE_CYCLE_M,
        },
        // A lane each way and a shoulder, the highway's markings (#115).
        RoadKind::Ramp => Style {
            h: RoadKind::Ramp.half_width_m(),
            walk: 0.0,
            highway: true,
            median: 0.0,
            lanes: 1,
            paved: false,
            centre_line: true,
            cycle: 0.0,
        },
        RoadKind::Highway => Style {
            h: RoadKind::Highway.half_width_m(),
            walk: 0.0,
            highway: true,
            median: 0.0,
            lanes: 2,
            paved: false,
            centre_line: true,
            cycle: 0.0,
        },
    }
}

/// Lateral offset of lane `lane` (0 = kerb side) to the right of travel,
/// as the sim defines it.
pub fn lane_offset(kind: RoadKind, lane: u8) -> f32 {
    kind.lane_offset_m(lane)
}

/// Right of a direction (the sim's `right_of`: traffic drives on the right).
pub fn perp(v: Vec2) -> Vec2 {
    Vec2::new(-v.y, v.x)
}

pub fn lift(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}

// ---------------------------------------------------------------- frames

/// Centre-line samples of a curve: `(distance along, point, unit
/// direction)`, dense where it bends, two points when it is straight.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub pts: Vec<(f32, Vec2, Vec2)>,
}

impl Frame {
    pub fn new(curve: &Curve) -> Frame {
        Self::with_tol(curve, FLAT_TOL)
    }

    pub fn with_tol(curve: &Curve, tol: f32) -> Frame {
        let pts = curve
            .flatten_offset(0.0, tol)
            .into_iter()
            .map(|(d, p)| (d, Vec2::from(p), Vec2::from(curve.pose_at(d, 0.0).dir)))
            .collect();
        Frame { pts }
    }

    /// Frame of a straight line.
    pub fn line(a: Vec2, b: Vec2) -> Frame {
        let d = (b - a).normalize_or(Vec2::X);
        Frame {
            pts: vec![(0.0, a, d), ((b - a).length(), b, d)],
        }
    }

    pub fn len(&self) -> f32 {
        self.pts.last().map_or(0.0, |p| p.0)
    }

    #[cfg(test)]
    pub fn is_straight(&self) -> bool {
        self.pts.len() <= 2
    }

    /// Point and unit direction `t` metres along (clamped to the ends,
    /// extrapolated straight beyond them).
    pub fn pose(&self, t: f32) -> (Vec2, Vec2) {
        let n = self.pts.len();
        if n == 0 {
            return (Vec2::ZERO, Vec2::X);
        }
        if t <= self.pts[0].0 {
            let (d, p, dir) = self.pts[0];
            return (p + dir * (t - d), dir);
        }
        if t >= self.pts[n - 1].0 {
            let (d, p, dir) = self.pts[n - 1];
            return (p + dir * (t - d), dir);
        }
        let k = self.pts.partition_point(|p| p.0 <= t).clamp(1, n - 1);
        let (d0, p0, r0) = self.pts[k - 1];
        let (d1, p1, r1) = self.pts[k];
        let u = ((t - d0) / (d1 - d0).max(1e-6)).clamp(0.0, 1.0);
        (p0.lerp(p1, u), r0.lerp(r1, u).normalize_or(r0))
    }

    /// The point `t` along and `o` to the right.
    pub fn at(&self, t: f32, o: f32) -> Vec2 {
        let (p, d) = self.pose(t);
        p + perp(d) * o
    }

    /// Distances of the samples strictly inside `t0..t1`, with both ends.
    pub fn steps(&self, t0: f32, t1: f32) -> Vec<f32> {
        let mut v = vec![t0];
        v.extend(self.pts.iter().map(|p| p.0).filter(|&d| d > t0 + 1e-3 && d < t1 - 1e-3));
        v.push(t1);
        v
    }

    /// The line `o` to the right between `t0` and `t1`.
    pub fn line_at(&self, t0: f32, t1: f32, o: f32) -> Vec<Vec2> {
        self.steps(t0, t1).into_iter().map(|t| self.at(t, o)).collect()
    }
}

/// Upward ribbon along `f` from `t0` to `t1`, between offsets `o0` and `o1`.
#[allow(clippy::too_many_arguments)]
pub fn strip(m: &mut MeshBuilder, f: &Frame, t0: f32, t1: f32, o0: f32, o1: f32, y: f32, c: [f32; 4]) {
    if t1 - t0 < 1e-4 {
        return;
    }
    let steps = f.steps(t0, t1);
    for w in steps.windows(2) {
        let q = [f.at(w[0], o0), f.at(w[1], o0), f.at(w[1], o1), f.at(w[0], o1)];
        m.quad_up(q.map(|p| lift(p, y)), c);
    }
}

/// Vertical face along `f` at offset `o` from `y0` to `y1`, facing towards
/// increasing offset when `out` is positive.
#[allow(clippy::too_many_arguments)]
fn side_face(m: &mut MeshBuilder, f: &Frame, t0: f32, t1: f32, o: f32, y0: f32, y1: f32, out: f32, color: Color) {
    let line = f.line_at(t0, t1, o);
    for (k, w) in line.windows(2).enumerate() {
        let (_, d) = f.pose(t0 + (t1 - t0) * (k as f32 + 0.5) / (line.len() - 1) as f32);
        vface(m, w[0], w[1], y0, y1, perp(d) * out, color);
    }
}

// ---------------------------------------------------------------- layout

// ---------------------------------------------------------------- hashing

// ---------------------------------------------------------------- meshing

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::{Cell, Command};

    fn world_with(cmds: &[Command]) -> World {
        let mut w = World::new(1);
        w.economy.money = 1_000_000;
        for c in cmds {
            w.apply(c.clone()).expect("command");
        }
        w
    }

    fn road(a: (i32, i32), b: (i32, i32)) -> Command {
        Command::BuildRoad {
            from: Cell::new(a.0, a.1),
            to: Cell::new(b.0, b.1),
            kind: RoadKind::Street,
        }
    }

    fn curve(p: [[f32; 2]; 4], kind: RoadKind) -> Command {
        Command::BuildCurve {
            curve: Curve::new(p[0], p[1], p[2], p[3]),
            kind,
        }
    }

    fn mesh_all(l: &RoadLayout) -> MeshBuilder {
        let mut m = MeshBuilder::new();
        for n in &l.nodes {
            mesh_node(&mut m, n);
        }
        for s in &l.segs {
            mesh_segment(&mut m, s);
            let mut small = MeshBuilder::new();
            road_detail(&mut m, &mut small, s, 1.0);
            m.append(&small, Vec3::ZERO, 0.0, Vec3::ONE, [1.0; 4]);
        }
        m
    }

    #[test]
    fn frames_follow_the_curve_and_stay_cheap_when_straight() {
        let straight = Frame::new(&Curve::straight([0.0, 0.0], [100.0, 0.0]));
        assert_eq!(straight.pts.len(), 2);
        let c = Curve::new([0.0, 0.0], [60.0, 0.0], [100.0, 40.0], [100.0, 100.0]);
        let f = Frame::new(&c);
        assert!(f.pts.len() > 8, "{}", f.pts.len());
        for k in 0..=20 {
            let t = f.len() * k as f32 / 20.0;
            let want = Vec2::from(c.point_at(t, 0.0));
            assert!(f.at(t, 0.0).distance(want) < 0.1, "{t}");
            let want = Vec2::from(c.point_at(t, 3.0));
            assert!(f.at(t, 3.0).distance(want) < 0.15, "{t} offset");
        }
    }

    #[test]
    fn segments_end_at_the_sims_cuts() {
        let w = world_with(&[road((30, 120), (30, 140)), road((20, 130), (40, 130))]);
        let l = layout(&w);
        let node = l
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Junction)
            .expect("junction node");
        assert_eq!(node.arms.len(), 4);
        for a in &node.arms {
            let s = l.segs.iter().find(|s| s.id == Some(a.seg)).expect("arm segment");
            let cut_end = if s.a().distance(node.pos) < 0.01 { s.s_a } else { s.s_b };
            assert!((cut_end - a.setback).abs() < 1e-4);
            assert!(a.setback > 3.0, "{}", a.setback);
        }
    }

    #[test]
    fn curved_roads_and_odd_angle_junctions_mesh_without_nan() {
        let w = world_with(&[
            road((11, 128), (40, 128)),
            road((30, 120), (30, 140)),
            curve(
                [[324.0, 1028.0], [400.0, 1028.0], [430.0, 980.0], [470.0, 900.0]],
                RoadKind::Avenue,
            ),
            curve(
                [[330.0, 1000.0], [360.0, 1060.0], [380.0, 1080.0], [420.0, 1100.0]],
                RoadKind::Street,
            ),
        ]);
        let l = layout(&w);
        assert!(
            l.nodes.iter().any(|n| n.kind == NodeKind::Entry),
            "highway entry is marked"
        );
        assert!(l.segs.iter().any(|s| !s.frame.is_straight()));
        let m = mesh_all(&l);
        assert!(m.triangle_count() > 100);
        assert!(m.pos.iter().flatten().all(|v| v.is_finite()));
        // Every upward face of the road surface lies on a known level.
        for (p, nrm) in m.pos.iter().zip(&m.nrm) {
            if nrm[1] > 0.99 && p[1] < 0.5 {
                let y = p[1];
                assert!(
                    [
                        ROAD_Y,
                        WALK_Y,
                        MARK_Y,
                        MARK_Y + 0.002,
                        MARK_Y + 0.004,
                        ROAD_Y + 0.13,
                        0.025,
                        // Kerb parking bays.
                        ROAD_Y + 0.002,
                        ROAD_Y + 0.004,
                        ROAD_Y + 0.006,
                        ROAD_Y + 0.007,
                        ROAD_Y + 0.008,
                        surface::VERGE_Y,
                        ROAD_Y + 0.009,
                        WALK_Y + 0.005,
                        WALK_Y + 0.02,
                        // Tree grates: the soil and the iron over it.
                        WALK_Y + 0.006,
                        WALK_Y + 0.01,
                    ]
                    .iter()
                    .any(|l| (y - l).abs() < 1e-4)
                        // Dropped kerbs ramp between the two.
                        || (surface::DROP_Y - 1e-4..=WALK_Y + 1e-4).contains(&y),
                    "unexpected level {y}"
                );
            }
        }
    }
}

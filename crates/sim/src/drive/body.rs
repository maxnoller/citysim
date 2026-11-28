//! A vehicle's body for the rules and for drawing: its size, and its pose as the chord between its front and its
//! rear, both on the vehicle's way (its lane, its path through a box, straight on beyond either end). On a straight
//! lane the body is centred on the vehicle's point; on a curve it cuts a little inside, as a real vehicle's body
//! does; during a lane change its front is already further over than its rear.

use super::*;
use crate::geom;

/// Half the length and half the width of a vehicle's body, metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub half_len: f32,
    pub half_w: f32,
}

impl Body {
    /// The body of `[length, width]`.
    pub const fn of(dims: [f32; 2]) -> Body {
        Body {
            half_len: dims[0] * 0.5,
            half_w: dims[1] * 0.5,
        }
    }

    /// The body junction tables are laid out for between cars (every
    /// vehicle not long).
    pub const CAR_TABLE: Body = Body::of(balance::CAR_BODY_M);
    /// ... and wherever a long vehicle is one of the two.
    pub const LONG_TABLE: Body = Body::of(balance::TRUCK_BODY_M);

    /// Longer than a car: junction tables for long vehicles apply.
    pub fn long(self) -> bool {
        self.half_len > Body::CAR_TABLE.half_len + 1e-3
    }

    /// The same body with `m` metres more all round (a safety margin).
    pub fn grown(self, len: f32, w: f32) -> Body {
        Body {
            half_len: self.half_len + len,
            half_w: self.half_w + w,
        }
    }
}

/// The body of the vehicle on trip `trip` (no trip: a car).
pub fn body_of(trip: Option<&traffic::Trip>) -> Body {
    if is_truck(trip) {
        Body::of(balance::TRUCK_BODY_M)
    } else {
        Body::of(balance::CAR_BODY_M)
    }
}

/// The body of vehicle `id`.
pub fn vehicle_body(world: &World, id: VehicleId) -> Body {
    body_of(world.traffic.trips.get(id))
}

/// Pose of vehicle `id`'s body: its centre and unit direction (the chord
/// from its rear to its front, both on its way; see the module docs).
pub fn body_pose(world: &World, id: VehicleId, v: &traffic::Vehicle) -> ([f32; 2], [f32; 2]) {
    let half = vehicle_body(world, id).half_len;
    if let Some(jm) = &v.junction
        && let Some(m) = world
            .traffic
            .junction_states
            .get(jm.node)
            .and_then(|j| j.movements.get(jm.movement as usize))
    {
        return m.chord_at(jm.distance, half);
    }
    let Some(seg) = v.segment.and_then(|s| world.roads.segments.get(s)) else {
        return (v.pos, [libm::cosf(v.heading), libm::sinf(v.heading)]);
    };
    // A lane change: the front is where the car will be a moment later,
    // the rear where it was (a fraction of a lane at most).
    let spread = if v.lane_shift != 0.0 {
        (half / v.speed.max(LANE_YAW_MIN_SPEED) / balance::LANE_CHANGE_S).min(LANE_YAW_MAX_SPREAD)
    } else {
        0.0
    };
    let towards = |shift: f32, by: f32| -> f32 {
        if shift > 0.0 {
            (shift - by).clamp(0.0, 1.0)
        } else {
            (shift + by).clamp(-1.0, 0.0)
        }
    };
    let point = |ds: f32, shift: f32| -> [f32; 2] {
        let off = lane_offset(seg.kind, v.lane, shift);
        let x = v.progress + ds;
        let inside = x.clamp(0.0, seg.length);
        let p = seg.pose_dir(v.forward, inside, off);
        geom::add2(p.pos, geom::scale2(p.dir, x - inside))
    };
    let f = point(half, towards(v.lane_shift, spread));
    let r = point(-half, towards(v.lane_shift, -spread));
    let fallback = seg.pose_dir(v.forward, v.progress.clamp(0.0, seg.length), 0.0).dir;
    (
        [(f[0] + r[0]) * 0.5, (f[1] + r[1]) * 0.5],
        geom::unit_or(geom::sub(f, r), fallback),
    )
}

/// Below this speed a lane change's yaw stops growing, m/s.
const LANE_YAW_MIN_SPEED: f32 = 4.0;
/// The most a body's front and rear differ in lane-change progress (lanes).
const LANE_YAW_MAX_SPREAD: f32 = 0.2;

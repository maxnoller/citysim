//! Phase 5 of a driving tick: cars inside junction boxes follow their movement (and the car ahead on it) and join
//! their out-lane at its start; at a roundabout every car of the ring moves at once, following whatever its path
//! runs into.

use super::*;
use crate::traffic::VehicleClass;

/// Move every car inside a box (`queues.boxed`), handing those that reach
/// the end of their movement to their out-lane (`queues.rear` follows).
#[inline(never)]
pub(super) fn move_boxed(
    net: &Net<'_>,
    traffic: &TrafficState,
    cache: &mut crate::derived::Derived,
    vehicles: &mut IdMap<VehicleId, traffic::Vehicle>,
    queues: &mut Queues,
) {
    let boxed = &queues.boxed;
    let rear = &mut queues.rear;
    let rear_half = &mut queues.rear_half;
    let rear_id = &queues.rear_id;
    let mut i = 0;
    while i < boxed.len() {
        let slot = boxed[i].0;
        let node = vehicles[boxed[i].3].junction.expect("boxed").node;
        if let Some(ring) = traffic.junction_states.get(node).and_then(|j| j.ring_geom.0.clone()) {
            // Roundabouts: every car of the ring at once.
            let mut e = i;
            while e < boxed.len() && boxed[e].0 == slot {
                e += 1;
            }
            let ids: Vec<VehicleId> = boxed[i..e].iter().map(|b| b.3).collect();
            move_ring(
                net,
                traffic,
                vehicles,
                &mut cache.left_box,
                node,
                &ring,
                &ids,
                &queues.cars,
                rear_id,
                rear,
                rear_half,
            );
            i = e;
            continue;
        }
        // Every car in this box by the lane it came from (cars from one lane
        // on different movements follow each other until they part).
        let mut end = i;
        while end < boxed.len() && boxed[end].0 == slot {
            end += 1;
        }
        let in_box: Vec<(usize, usize, f32, VehicleClass)> = boxed[i..end]
            .iter()
            .map(|b| {
                let v = &vehicles[b.3];
                let jm = v.junction.expect("boxed");
                (lane_key(jm.from, v.forward, jm.from_lane), b.1 as usize, b.2, v.class)
            })
            .collect();
        while i < end {
            let mv = boxed[i].1;
            let mut e = i;
            while e < end && boxed[e].1 == mv {
                e += 1;
            }
            move_movement(net, traffic, cache, vehicles, &boxed[i..e], &in_box, rear, rear_half);
            i = e;
        }
    }
}

/// A car reaching the end of its movement joins its out-lane at the box
/// exit (`exit_start`), behind the lane's last car, and takes the out-lane
/// off its route.
fn leave_box(
    roads: &RoadNetwork,
    v: &mut traffic::Vehicle,
    jm: &JunctionMove,
    m_length: f32,
    exit_start: f32,
    rear: &mut LaneTable<f32>,
    rear_half: &mut LaneTable<f32>,
) {
    let ek = lane_key(jm.to, jm.to_forward, jm.to_lane);
    let half = v.class.dims()[0] * 0.5;
    let exit_len = roads.segments[jm.to].length;
    let over = jm.distance - m_length;
    v.junction = None;
    v.segment = Some(jm.to);
    v.forward = jm.to_forward;
    v.lane = jm.to_lane;
    v.lane_shift = 0.0;
    let mut p = exit_start + over;
    if rear[ek].is_finite() {
        p = p.min((rear[ek] - rear_half[ek] - balance::BUMPER_GAP_M - half).max(exit_start));
    }
    v.progress = p.min(exit_len);
    if v.route.first() == Some(&jm.to) {
        v.route.remove(0);
    }
    traffic::set_pose(roads, v);
    if v.progress <= rear[ek] {
        rear[ek] = v.progress;
        rear_half[ek] = half;
    }
}

/// Note the movement vehicle `id` just left a box by (`drive::body_pose`).
fn remember_box(left: &mut Vec<Option<(VehicleId, NodeId, u16)>>, id: VehicleId, jm: &JunctionMove) {
    let k = key_index(id);
    if left.len() <= k {
        left.resize(k + 1, None);
    }
    left[k] = Some((id, jm.node, jm.movement));
}

/// The cars of one ring, all at once.
#[allow(clippy::too_many_arguments)]
fn move_ring(
    net: &Net<'_>,
    traffic: &TrafficState,
    vehicles: &mut IdMap<VehicleId, traffic::Vehicle>,
    left: &mut Vec<Option<(VehicleId, NodeId, u16)>>,
    node: NodeId,
    ring: &crate::roundabout::Ring,
    ids: &[VehicleId],
    cars: &[(u32, f32, VehicleId)],
    queues_rear_id: &LaneTable<VehicleId>,
    rear: &mut LaneTable<f32>,
    rear_half: &mut LaneTable<f32>,
) {
    let (roads, walking, setbacks) = (net.roads, net.walking, net.setbacks);
    let j = traffic.junction_states.get(node).expect("ring junction");
    let mut ring_cars: Vec<crate::roundabout::RingCar> = ids
        .iter()
        .map(|&id| {
            let v = &vehicles[id];
            let jm = v.junction.expect("boxed");
            crate::roundabout::RingCar::new(j, jm.movement as usize, jm.distance, v.speed, v.class)
        })
        .collect();
    // Cars at a give-way line with their nose already past it are in the
    // way of the ring (it brakes for them).
    for arm in &j.arms {
        let Some(seg) = roads.segments.get(arm.segment) else {
            continue;
        };
        let fwd = seg.b == node;
        let (_, stop) = lane_range(setbacks, arm.segment, fwd, seg.length);
        for lane in 0..arm.lanes_in {
            let key = lane_key(arm.segment, fwd, lane) as u32;
            let at = cars.partition_point(|c| c.0 < key);
            let Some(&(k, p, id)) = cars.get(at) else { continue };
            let v = &vehicles[id];
            let [len, width] = v.class.dims();
            let half = len * 0.5;
            if k != key || p + half < stop + 0.2 {
                continue;
            }
            let pose = seg.pose_dir(fwd, p.min(seg.length), lane_offset(seg.kind, v.lane, 0.0));
            ring_cars.push(crate::roundabout::RingCar::obstacle(
                pose.pos,
                pose.dir,
                half,
                width * 0.5 + 0.1,
            ));
        }
    }
    // Vehicles just out of the ring with their tail still in it.
    for arm in &j.arms {
        let Some(seg) = roads.segments.get(arm.segment) else {
            continue;
        };
        let fwd = seg.a == node;
        let (exit_start, _) = lane_range(setbacks, arm.segment, fwd, seg.length);
        for lane in 0..arm.lanes_out {
            let k = lane_key(arm.segment, fwd, lane);
            let (r, h) = (rear[k], rear_half[k]);
            if !r.is_finite() || r - h > exit_start + 0.5 {
                continue;
            }
            let width = vehicles
                .get(queues_rear_id[k])
                .map_or(balance::CAR_BODY_M[1], |v| v.class.dims()[1]);
            let pose = seg.pose_dir(fwd, r.min(seg.length), lane_offset(seg.kind, lane, 0.0));
            ring_cars.push(crate::roundabout::RingCar::obstacle(
                pose.pos,
                pose.dir,
                h,
                width * 0.5 + 0.1,
            ));
        }
    }
    let free = crate::roundabout::free_ahead(ring, j, &ring_cars);
    for (x, &id) in ids.iter().enumerate() {
        let hold = crate::roundabout::crossing_hold(ring, j, &ring_cars[x], &ring_cars);
        let v = &mut vehicles[id];
        let class = v.class;
        let half = class.dims()[0] * 0.5;
        let mut jm = v.junction.expect("boxed");
        let Some(m) = j.movements.get(jm.movement as usize) else {
            continue;
        };
        let Some(path) = m.ring_path() else { continue };
        let exit_seg = &roads.segments[jm.to];
        let (exit_start, _) = lane_range(setbacks, jm.to, jm.to_forward, exit_seg.length);
        let ek = lane_key(jm.to, jm.to_forward, jm.to_lane);
        let lane_v = ring.size.lane_speed(path.ring_lane) * class.turn_factor();
        let mut target = if jm.distance < path.entry_len + path.arc_len {
            lane_v
        } else {
            // Leaving: speeding up to the road's limit.
            let out = jm.distance - path.entry_len - path.arc_len;
            (lane_v + out * 0.8).min(exit_seg.speed_limit)
        } * driver(v.seed);
        let f = free[x];
        if f.is_finite() {
            target = target.min(f / balance::RING_HEADWAY_S).min(stop_speed(f - 0.2));
        }
        if let Some(h) = hold {
            target = target.min(stop_speed(h));
        }
        // People on the zebra of its exit: stop between the ring and the
        // zebra, a car length out (walk.rs).
        if crate::walk::ring_exit_held(walking, roads, jm.node, jm.to) {
            let stop = m.length + balance::RING_ZEBRA_M - balance::ZEBRA_WIDTH_M * 0.5 - balance::STOP_LINE_M - half;
            if jm.distance <= stop + 0.05 {
                target = target.min(stop_speed(stop - jm.distance));
            }
        }
        if rear[ek].is_finite() {
            let hw = headway_of(exit_seg.kind);
            let bumpers = m.length - jm.distance + rear[ek] - exit_start - rear_half[ek] - half;
            target = target.min(follow_speed(bumpers, hw));
        }
        let speed = (v.speed + class.acceleration() * DT).min(target).max(0.0);
        v.braking = speed + 0.01 < v.speed;
        v.speed = speed;
        jm.distance += speed * DT;
        if jm.distance >= m.length {
            leave_box(roads, v, &jm, m.length, exit_start, rear, rear_half);
            remember_box(left, id, &jm);
        } else {
            let (p, d) = m.pose_at(jm.distance);
            v.pos = p;
            v.heading = libm::atan2f(d[1], d[0]);
            v.junction = Some(jm);
        }
    }
}

/// How much further than its front on the path a turning body's corner
/// reaches, at most (metres): cars waiting short of a zebra inside a box
/// keep this much more room.
const TURNING_CORNER_M: f32 = 1.2;

/// The cars on one movement of an ordinary junction, furthest in first:
/// each follows the one ahead on it, the first the rear of its out-lane.
#[allow(clippy::too_many_arguments)]
fn move_movement(
    net: &Net<'_>,
    traffic: &TrafficState,
    cache: &mut crate::derived::Derived,
    vehicles: &mut IdMap<VehicleId, traffic::Vehicle>,
    on_movement: &[(u32, u16, f32, VehicleId)],
    in_box: &[(usize, usize, f32, VehicleClass)],
    rear: &mut LaneTable<f32>,
    rear_half: &mut LaneTable<f32>,
) {
    let (roads, walking, setbacks) = (net.roads, net.walking, net.setbacks);
    // The car ahead on this movement: distance in, half its body.
    let mut lead: Option<(f32, f32)> = None;
    for &(_, _, _, id) in on_movement {
        let v = &mut vehicles[id];
        let class = v.class;
        let half = class.dims()[0] * 0.5;
        let mut jm = v.junction.expect("boxed");
        let Some(j) = traffic.junction_states.get(jm.node) else {
            continue;
        };
        let Some(m) = j.movements.get(jm.movement as usize) else {
            continue;
        };
        let exit_seg = &roads.segments[jm.to];
        let (exit_start, _) = lane_range(setbacks, jm.to, jm.to_forward, exit_seg.length);
        let mut target = turn_speed(m.turn, exit_seg.speed_limit, class) * driver(v.seed);
        let ek = lane_key(jm.to, jm.to_forward, jm.to_lane);
        let hw = headway_of(exit_seg.kind);
        // A car ahead from the same lane on another movement, until their
        // ways part.
        let my_lane = lane_key(jm.from, v.forward, jm.from_lane);
        let tier = body_of(class).tier();
        for &(lk, om, od, oclass) in in_box {
            if lk == my_lane
                && om != jm.movement as usize
                && od > jm.distance
                && j.conflict_for(om, jm.movement as usize, body_of(oclass).tier(), tier)
            {
                let bumpers = od - jm.distance - half - oclass.dims()[0] * 0.5;
                target = target.min(follow_speed(bumpers, hw));
            }
        }
        match lead {
            Some((d, lh)) => target = target.min(follow_speed(d - jm.distance - lh - half, hw)),
            None => {
                if rear[ek].is_finite() {
                    let bumpers = m.length - jm.distance + rear[ek] - exit_start - rear_half[ek] - half;
                    target = target.min(follow_speed(bumpers, hw));
                }
            }
        }
        // People on the zebra it turns onto: wait short of it (walk.rs).
        if let Some(b) = j.arm_of(jm.to)
            && crate::walk::held_at(walking, roads, jm.node, b as u8, false)
        {
            let near = m.length - balance::ZEBRA_INSET_M - balance::ZEBRA_WIDTH_M;
            // (Its body turning: a corner reaches a little further than its
            // front on the path.)
            let stop = near - balance::STOP_LINE_M - TURNING_CORNER_M - half;
            if jm.distance + half <= near {
                target = target.min(stop_speed(stop - jm.distance));
                cache.walk_holds[2] += 1;
            }
        }
        let speed = (v.speed + class.acceleration() * DT).min(target).max(0.0);
        v.braking = speed + 0.01 < v.speed;
        v.speed = speed;
        jm.distance += speed * DT;
        if jm.distance >= m.length {
            leave_box(roads, v, &jm, m.length, exit_start, rear, rear_half);
            remember_box(&mut cache.left_box, id, &jm);
            lead = None;
        } else {
            let (p, d) = m.pose_at(jm.distance);
            v.pos = p;
            v.heading = libm::atan2f(d[1], d[0]);
            v.junction = Some(jm);
            lead = Some((jm.distance, half));
        }
    }
}

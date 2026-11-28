//! Phase 1 of a driving tick: where every car is, as lists and per-lane tables the later phases read (and the
//! entry and box phases update as cars are let in and leave boxes).

use super::*;

/// Who is where at the start of the tick.
pub(super) struct Queues {
    /// Cars on lanes: (lane key, progress, id), by lane, front first.
    pub(super) cars: Vec<(u32, f32, VehicleId)>,
    /// Cars inside boxes: (node slot, movement, distance in, id), by node,
    /// movement, then furthest in first.
    pub(super) boxed: Vec<(u32, u16, f32, VehicleId)>,
    /// Progress of the last car of each lane (infinite: empty), and its
    /// speed. Cars leaving a box this tick join the rear.
    pub(super) rear: Vec<f32>,
    pub(super) rear_speed: Vec<f32>,
    /// The last car of each lane (with an infinite `rear`: none).
    pub(super) rear_id: Vec<VehicleId>,
    /// Cars on each lane.
    pub(super) on_lane: Vec<u16>,
    /// Progress of the front car of each lane.
    pub(super) lane_front: Vec<f32>,
    /// Cars inside boxes by the lane they came from: (lane key, distance
    /// in), nearest first.
    pub(super) box_from: Vec<(usize, f32)>,
    /// Cars inside boxes (and let in this tick) heading for each out-lane.
    pub(super) inbox: Vec<u8>,
}

impl Queues {
    pub(super) fn of(roads: &RoadNetwork, vehicles: &IdMap<VehicleId, traffic::Vehicle>) -> Queues {
        let nkeys = roads.segments.slot_count() * 2 * LANE_SLOTS;
        // Lane lists (front first) and box lists.
        let mut cars: Vec<(u32, f32, VehicleId)> = Vec::with_capacity(vehicles.len());
        let mut boxed: Vec<(u32, u16, f32, VehicleId)> = Vec::new();
        for (id, v) in vehicles.iter() {
            let s = v.segment.expect("checked");
            match &v.junction {
                Some(jm) => boxed.push((key_index(jm.node) as u32, jm.movement, jm.distance, id)),
                None => cars.push((lane_key(s, v.forward, v.lane) as u32, v.progress, id)),
            }
        }
        // By lane, front first (descending progress), then id: one integer key.
        cars.sort_unstable_by_key(|c| (((c.0 as u64) << 32) | !ordered_bits(c.1) as u64, c.2));
        boxed.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(b.2.total_cmp(&a.2))
                .then(a.3.cmp(&b.3))
        });
        let mut rear = vec![f32::INFINITY; nkeys];
        let mut rear_speed = vec![0.0f32; nkeys];
        let mut rear_id = vec![VehicleId::default(); nkeys];
        let mut on_lane = vec![0u16; nkeys];
        let mut lane_front = vec![f32::NEG_INFINITY; nkeys];
        for &(k, p, id) in &cars {
            on_lane[k as usize] = on_lane[k as usize].saturating_add(1);
            lane_front[k as usize] = lane_front[k as usize].max(p);
            let r = &mut rear[k as usize];
            if p < *r {
                *r = p;
                rear_speed[k as usize] = vehicles[id].speed;
                rear_id[k as usize] = id;
            }
        }
        let mut box_from: Vec<(usize, f32)> = boxed
            .iter()
            .map(|b| {
                let v = &vehicles[b.3];
                let jm = v.junction.expect("boxed");
                (lane_key(jm.from, v.forward, jm.from_lane), jm.distance)
            })
            .collect();
        box_from.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut inbox = vec![0u8; nkeys];
        for &(_, _, _, id) in &boxed {
            let jm = vehicles[id].junction.expect("boxed");
            let k = lane_key(jm.to, jm.to_forward, jm.to_lane);
            inbox[k] = inbox[k].saturating_add(1);
        }
        Queues {
            cars,
            boxed,
            rear,
            rear_speed,
            rear_id,
            on_lane,
            lane_front,
            box_from,
            inbox,
        }
    }

    /// The nearest car inside a box that came from lane `key`: its distance
    /// in.
    pub(super) fn nearest_in_box_from(&self, key: usize) -> Option<f32> {
        let at = self.box_from.partition_point(|b| b.0 < key);
        // Sorted by distance: the first is the nearest.
        self.box_from.get(at).filter(|b| b.0 == key).map(|b| b.1)
    }

    /// The cars on lane `key` (front first).
    pub(super) fn lane(&self, key: u32) -> &[(u32, f32, VehicleId)] {
        let lo = self.cars.partition_point(|c| c.0 < key);
        let hi = self.cars.partition_point(|c| c.0 <= key);
        &self.cars[lo..hi]
    }
}

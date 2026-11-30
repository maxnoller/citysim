//! Phase 1 of a driving tick: where every car is, as lists and per-lane tables the later phases read (and the
//! entry and box phases update as cars are let in and leave boxes).

use super::*;

/// Who is where at the start of the tick.
pub(super) struct Queues {
    /// Cars on lanes: (lane key, progress, id), by lane, front first.
    pub(super) cars: Vec<(u32, f32, VehicleId)>,
    /// Half the body of each of `cars`.
    pub(super) half: Vec<f32>,
    /// Cars inside boxes: (node slot, movement, distance in, id), by node,
    /// movement, then furthest in first.
    pub(super) boxed: Vec<(u32, u16, f32, VehicleId)>,
    /// Progress of the last car of each lane (infinite: empty), and its
    /// speed. Cars leaving a box this tick join the rear.
    pub(super) rear: Vec<f32>,
    pub(super) rear_speed: Vec<f32>,
    /// Half the body of the last car of each lane.
    pub(super) rear_half: Vec<f32>,
    /// The last car of each lane (with an infinite `rear`: none).
    pub(super) rear_id: Vec<VehicleId>,
    /// Cars on each lane.
    pub(super) on_lane: Vec<u16>,
    /// Progress of the front car of each lane.
    pub(super) lane_front: Vec<f32>,
    /// Cars inside boxes by the lane they came from: (lane key, distance
    /// in, half their body), nearest first.
    pub(super) box_from: Vec<(usize, f32, f32)>,
    /// Room the cars inside boxes (and let in this tick) heading for each
    /// out-lane will take there: bodies and bumper gaps, metres.
    pub(super) inbox: Vec<f32>,
    /// Half the width of the widest vehicle on each segment direction
    /// (`key_index(s) * 2 + RoadSegment::dir(forward)`), those in boxes
    /// heading onto it and those let on this tick included (`passes_oncoming`).
    pub(super) wide: Vec<f32>,
}

impl Queues {
    /// `order`: last tick's lane order of the cars (updated); `marks`: a
    /// scratch mark per vehicle slot (left all false).
    #[inline(never)]
    pub(super) fn of(
        roads: &RoadNetwork,
        vehicles: &IdMap<VehicleId, traffic::Vehicle>,
        order: &mut Vec<VehicleId>,
        marks: &mut Vec<bool>,
    ) -> Queues {
        let nkeys = roads.segments.slot_count() * 2 * LANE_SLOTS;
        // Lane lists (front first) and box lists.
        let mut cars: Vec<(u32, f32, VehicleId)> = Vec::with_capacity(vehicles.len());
        let mut boxed: Vec<(u32, u16, f32, VehicleId)> = Vec::new();
        let car = |id: VehicleId, v: &traffic::Vehicle| {
            let s = v.segment.expect("checked");
            (lane_key(s, v.forward, v.lane) as u32, v.progress, id)
        };
        // The cars still on lanes in last tick's order first, then the rest
        // (new ones, and those just out of a box): the sort below finds
        // long runs already in order.
        marks.resize(vehicles.slot_count(), false);
        for &id in order.iter() {
            if let Some(v) = vehicles.get(id)
                && v.junction.is_none()
            {
                marks[key_index(id)] = true;
                cars.push(car(id, v));
            }
        }
        for (id, v) in vehicles.iter() {
            match &v.junction {
                Some(jm) => boxed.push((key_index(jm.node) as u32, jm.movement, jm.distance, id)),
                None if !marks[key_index(id)] => cars.push(car(id, v)),
                None => {}
            }
        }
        for c in &cars {
            marks[key_index(c.2)] = false;
        }
        // By lane, front first (descending progress), then id (by its
        // index, then version, as `VehicleId` orders): one integer key, all
        // keys distinct (so a stable sort gives the one order there is).
        cars.sort_by_key(|c| {
            let lane = (((c.0 as u64) << 32) | !ordered_bits(c.1) as u64) as u128;
            (lane << 64) | id_order(c.2) as u128
        });
        order.clear();
        order.extend(cars.iter().map(|c| c.2));
        boxed.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(b.2.total_cmp(&a.2))
                .then(a.3.cmp(&b.3))
        });
        let half: Vec<f32> = cars.iter().map(|c| vehicles[c.2].class.dims()[0] * 0.5).collect();
        let mut rear = vec![f32::INFINITY; nkeys];
        let mut rear_speed = vec![0.0f32; nkeys];
        let mut rear_half = vec![0.0f32; nkeys];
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
                rear_half[k as usize] = vehicles[id].class.dims()[0] * 0.5;
                rear_id[k as usize] = id;
            }
        }
        let mut box_from: Vec<(usize, f32, f32)> = boxed
            .iter()
            .map(|b| {
                let v = &vehicles[b.3];
                let jm = v.junction.expect("boxed");
                (
                    lane_key(jm.from, v.forward, jm.from_lane),
                    jm.distance,
                    v.class.dims()[0] * 0.5,
                )
            })
            .collect();
        box_from.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut inbox = vec![0.0f32; nkeys];
        for &(_, _, _, id) in &boxed {
            let v = &vehicles[id];
            let jm = v.junction.expect("boxed");
            let k = lane_key(jm.to, jm.to_forward, jm.to_lane);
            inbox[k] += v.class.dims()[0] + balance::BUMPER_GAP_M;
        }
        let mut wide = vec![0.0f32; roads.segments.slot_count() * 2];
        for v in vehicles.values() {
            let (s, fwd) = match &v.junction {
                Some(jm) => (jm.to, jm.to_forward),
                None => match v.segment {
                    Some(s) => (s, v.forward),
                    None => continue,
                },
            };
            let k = key_index(s) * 2 + RoadSegment::dir(fwd);
            if let Some(x) = wide.get_mut(k) {
                *x = x.max(v.class.dims()[1] * 0.5);
            }
        }
        Queues {
            cars,
            half,
            boxed,
            rear,
            rear_speed,
            rear_half,
            rear_id,
            on_lane,
            lane_front,
            box_from,
            inbox,
            wide,
        }
    }

    /// The nearest car inside a box that came from lane `key`: its distance
    /// in and half its body.
    pub(super) fn nearest_in_box_from(&self, key: usize) -> Option<(f32, f32)> {
        let at = self.box_from.partition_point(|b| b.0 < key);
        // Sorted by distance: the first is the nearest.
        self.box_from.get(at).filter(|b| b.0 == key).map(|b| (b.1, b.2))
    }

    /// Where the cars on lane `key` are in `cars` (front first).
    pub(super) fn lane(&self, key: u32) -> std::ops::Range<usize> {
        let lo = self.cars.partition_point(|c| c.0 < key);
        let hi = self.cars.partition_point(|c| c.0 <= key);
        lo..hi
    }
}

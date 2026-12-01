//! Phase 1 of a driving tick: where every car is, as lists and per-lane tables the later phases read (and the
//! entry and box phases update as cars are let in and leave boxes).

use super::*;

/// A value per lane key (or segment direction) for one tick, back to its
/// default at the start of every tick without writing the whole table: an
/// entry not written this tick (`stamp` behind `tick`) reads as the default.
/// (Tables the size of every lane of the map, filled afresh each tick, cost
/// more than the cars on them in a spread-out city.)
#[derive(Debug, Clone)]
pub(crate) struct LaneTable<T: Copy> {
    data: Vec<T>,
    stamp: Vec<u32>,
    tick: u32,
    default: T,
}

impl<T: Copy> LaneTable<T> {
    pub(crate) fn new(default: T) -> Self {
        LaneTable {
            data: Vec::new(),
            stamp: Vec::new(),
            tick: 0,
            default,
        }
    }

    /// Every entry back to the default, `n` of them.
    fn reset(&mut self, n: usize) {
        self.tick = self.tick.wrapping_add(1);
        if self.tick == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.tick = 1;
        }
        self.data.resize(n, self.default);
        self.stamp.resize(n, 0);
    }

    pub(crate) fn get(&self, k: usize) -> Option<&T> {
        (k < self.data.len()).then(|| &self[k])
    }

    pub(crate) fn get_mut(&mut self, k: usize) -> Option<&mut T> {
        (k < self.data.len()).then(|| &mut self[k])
    }
}

impl<T: Copy> std::ops::Index<usize> for LaneTable<T> {
    type Output = T;
    #[inline]
    fn index(&self, k: usize) -> &T {
        if self.stamp[k] == self.tick {
            &self.data[k]
        } else {
            &self.default
        }
    }
}

impl<T: Copy> std::ops::IndexMut<usize> for LaneTable<T> {
    #[inline]
    fn index_mut(&mut self, k: usize) -> &mut T {
        if self.stamp[k] != self.tick {
            self.stamp[k] = self.tick;
            self.data[k] = self.default;
        }
        &mut self.data[k]
    }
}

/// The per-lane tables of [`Queues`], kept from tick to tick
/// (`Derived::lane_tables`).
#[derive(Debug, Clone)]
pub(crate) struct LaneTables {
    rear: LaneTable<f32>,
    rear_speed: LaneTable<f32>,
    rear_half: LaneTable<f32>,
    rear_id: LaneTable<VehicleId>,
    on_lane: LaneTable<u16>,
    lane_front: LaneTable<f32>,
    inbox: LaneTable<f32>,
    wide: LaneTable<f32>,
    pub(super) held_by_red: LaneTable<bool>,
}

impl Default for LaneTables {
    fn default() -> Self {
        LaneTables {
            rear: LaneTable::new(f32::INFINITY),
            rear_speed: LaneTable::new(0.0),
            rear_half: LaneTable::new(0.0),
            rear_id: LaneTable::new(VehicleId::default()),
            on_lane: LaneTable::new(0),
            lane_front: LaneTable::new(f32::NEG_INFINITY),
            inbox: LaneTable::new(0.0),
            wide: LaneTable::new(0.0),
            held_by_red: LaneTable::new(false),
        }
    }
}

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
    pub(super) rear: LaneTable<f32>,
    pub(super) rear_speed: LaneTable<f32>,
    /// Half the body of the last car of each lane.
    pub(super) rear_half: LaneTable<f32>,
    /// The last car of each lane (with an infinite `rear`: none).
    pub(super) rear_id: LaneTable<VehicleId>,
    /// Cars on each lane.
    pub(super) on_lane: LaneTable<u16>,
    /// Progress of the front car of each lane.
    pub(super) lane_front: LaneTable<f32>,
    /// Cars inside boxes by the lane they came from: (lane key, distance
    /// in, half their body), nearest first.
    pub(super) box_from: Vec<(usize, f32, f32)>,
    /// Room the cars inside boxes (and let in this tick) heading for each
    /// out-lane will take there: bodies and bumper gaps, metres.
    pub(super) inbox: LaneTable<f32>,
    /// Half the width of the widest vehicle on each segment direction
    /// (`key_index(s) * 2 + RoadSegment::dir(forward)`), those in boxes
    /// heading onto it and those let on this tick included (`passes_oncoming`).
    pub(super) wide: LaneTable<f32>,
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
        tables: LaneTables,
    ) -> (Queues, LaneTable<bool>) {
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
        let LaneTables {
            mut rear,
            mut rear_speed,
            mut rear_half,
            mut rear_id,
            mut on_lane,
            mut lane_front,
            mut inbox,
            mut wide,
            mut held_by_red,
        } = tables;
        for t in [&mut rear, &mut rear_speed, &mut rear_half, &mut lane_front, &mut inbox] {
            t.reset(nkeys);
        }
        rear_id.reset(nkeys);
        on_lane.reset(nkeys);
        held_by_red.reset(nkeys);
        wide.reset(roads.segments.slot_count() * 2);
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
        for &(_, _, _, id) in &boxed {
            let v = &vehicles[id];
            let jm = v.junction.expect("boxed");
            let k = lane_key(jm.to, jm.to_forward, jm.to_lane);
            inbox[k] += v.class.dims()[0] + balance::BUMPER_GAP_M;
        }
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
        (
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
            },
            held_by_red,
        )
    }

    /// The per-lane tables, to keep for the next tick.
    pub(super) fn into_tables(self, held_by_red: LaneTable<bool>) -> LaneTables {
        LaneTables {
            rear: self.rear,
            rear_speed: self.rear_speed,
            rear_half: self.rear_half,
            rear_id: self.rear_id,
            on_lane: self.on_lane,
            lane_front: self.lane_front,
            inbox: self.inbox,
            wide: self.wide,
            held_by_red,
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

//! The rules of the ring for drivers: give way to the circulating cars, room ahead on the ring, waiting for people
//! on the arm's zebra.

use super::*;

/// A car in a roundabout (or let in at its give-way line) for the ring's
/// rules: its movement, the distance of its centre along the path
/// (negative before the line), speed, half its length and its pose.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RingCar {
    pub movement: usize,
    pub d: f32,
    pub speed: f32,
    pub half: f32,
    pub pos: [f32; 2],
    pub dir: [f32; 2],
    /// Its acceleration and its speed round the ring as a share of a car's.
    pub accel: f32,
    pub pace: f32,
    /// Half its width, with a few centimetres for mirrors.
    pub half_w: f32,
}

impl RingCar {
    pub(crate) fn new(
        j: &crate::junction::JunctionState,
        movement: usize,
        d: f32,
        speed: f32,
        class: crate::VehicleClass,
    ) -> RingCar {
        let half = class.dims()[0] * 0.5;
        let (pos, dir) = j
            .movements
            .get(movement)
            .map_or(([0.0; 2], [1.0, 0.0]), |m| m.chord_at(d, half));
        RingCar {
            movement,
            d,
            speed,
            half,
            pos,
            dir,
            accel: class.acceleration(),
            pace: class.turn_factor(),
            half_w: class.dims()[1] * 0.5 + 0.1,
        }
    }

    /// A standing obstacle (a car whose nose is past its give-way line).
    pub(crate) fn obstacle(pos: [f32; 2], dir: [f32; 2], half: f32, half_w: f32) -> RingCar {
        RingCar {
            movement: usize::MAX,
            d: 0.0,
            speed: 0.0,
            half,
            pos,
            dir,
            accel: balance::ACCELERATION,
            pace: 1.0,
            half_w,
        }
    }
}

/// Speed on the ring for movement `m` of junction `j` (its ring lane's).
pub(crate) fn path_speed(ring: &Ring, j: &crate::junction::JunctionState, m: usize) -> f32 {
    let lane = j
        .movements
        .get(m)
        .and_then(|m| m.ring_path())
        .map_or(0, |p| p.ring_lane);
    ring.size.lane_speed(lane)
}

/// Seconds until a car `dist` metres from a point gets there, starting at
/// `v` and accelerating up to `vmax`.
pub(super) fn arrival(dist: f32, v: f32, vmax: f32, a: f32) -> f32 {
    crate::drive::arrival_time(dist, v, vmax, a)
}

/// May the front car on movement `m`, `d_line` metres before its give-way
/// line at `speed`, enter now? It gives way to every car whose path passes
/// its merge point(s) and would get there less than `RING_SAFETY_S` after
/// its rear has cleared them, and does not enter onto a ring standing just
/// beyond its merge.
pub(crate) fn may_enter(
    ring: &Ring,
    j: &crate::junction::JunctionState,
    m: usize,
    d_line: f32,
    speed: f32,
    class: crate::VehicleClass,
    cars: &[RingCar],
) -> bool {
    let half = class.dims()[0] * 0.5;
    let accel = class.acceleration();
    let Some(points) = ring.points.get(m) else {
        return true;
    };
    if !way_in_free(ring, m, d_line, half, cars) {
        return false;
    }
    let vmax = path_speed(ring, j, m) * class.turn_factor();
    let mut last_entry = 0.0f32;
    for (ci, cp) in points.iter().enumerate() {
        if !cp.entry {
            continue;
        }
        last_entry = last_entry.max(cp.s);
        let t_me = arrival(d_line + cp.s + half + balance::RING_CLEAR_M, speed, vmax, accel);
        for y in cars.iter().filter(|y| y.movement != usize::MAX) {
            let s_y = ring.passes(m, ci, y.movement);
            if !s_y.is_finite() {
                continue;
            }
            let ahead = s_y - y.d;
            if ahead < -(y.half + balance::RING_CLEAR_M) {
                // Past it already.
                continue;
            }
            if ahead <= y.half + balance::RING_CLEAR_M {
                return false;
            }
            let t_y = arrival(
                ahead - y.half,
                y.speed,
                path_speed(ring, j, y.movement) * y.pace,
                y.accel,
            );
            if t_y < t_me + balance::RING_SAFETY_S {
                return false;
            }
        }
    }
    // Body against body: no car on the ring will be where this car's body is
    // at the moment it passes each point of its way in (give or take
    // `RING_SAFETY_S`; ring cars at their speed).
    // (Entries onto an inner ring lane, across the outer one.)
    if let Some(mv) = j
        .movements
        .get(m)
        .filter(|mv| mv.ring_path().is_some_and(|p| p.ring_lane > 0))
    {
        let reach = last_entry + 2.0 * half + balance::RING_CLEAR_M;
        let mut s = -d_line.min(2.0);
        while s <= reach {
            let (c, dir) = mv.chord_at(s, half);
            let t = arrival(d_line + s, speed, vmax, accel);
            for y in cars
                .iter()
                .filter(|y| y.movement != usize::MAX && y.movement != m && y.d >= 0.0)
            {
                let Some(my) = j.movements.get(y.movement) else {
                    continue;
                };
                let lo = y.d + y.speed * (t - balance::RING_SAFETY_S).max(0.0) - 1.0;
                let hi = y.d + y.speed * (t + balance::RING_SAFETY_S) + 1.0;
                // Its body moves no further than its way along the path
                // (with a margin for the path's curvature): points too near
                // where it is now to come within 8 m of this one's body are
                // skipped (on the same half-metre steps).
                let far = geom::dist(y.pos, c);
                if far > 10.0 + 1.5 * (hi - y.d).max(0.0) {
                    continue;
                }
                let mut u = lo.max(y.d);
                let from = y.d + (far - 10.0) / 1.5;
                if from > u {
                    u += 0.5 * ((from - u) / 0.5).floor();
                }
                while u <= hi {
                    let (q, e) = my.chord_at(u, y.half);
                    let d = geom::sub(q, c);
                    if geom::dot(d, d) < 64.0
                        && geom::boxes_overlap(
                            (c, dir, half + 0.3, class.dims()[1] * 0.5 + 0.25),
                            (q, e, y.half, y.half_w),
                        )
                    {
                        return false;
                    }
                    u += 0.5;
                }
            }
            s += 1.0;
        }
    }
    // Room on the ring beyond the merge: nobody standing there.
    let Some(path) = j.movements.get(m).and_then(|x| x.ring_path()) else {
        return true;
    };
    let lo = path.sample_at(last_entry);
    let hi = path.sample_at(last_entry + 2.0 * half + balance::BUMPER_GAP_M + balance::CAR_BODY_M[0]);
    let w2 = balance::RING_CONFLICT_M * balance::RING_CONFLICT_M;
    for y in cars {
        if y.speed >= balance::WAIT_SPEED * 2.0 || y.d < 0.0 {
            continue;
        }
        if path.samples[lo..=hi].iter().any(|p| {
            let d = geom::sub(*p, y.pos);
            geom::dot(d, d) < w2
        }) {
            return false;
        }
    }
    true
}

/// Is the way in of a car on movement `m`, `d_line` before its give-way
/// line, physically free: no car ahead on the same path too close, no car
/// from a neighbouring lane of the arm whose way in crosses or squeezes
/// this one's still in the way? (Even a car that can no longer stop at its
/// line waits for these.)
pub(crate) fn way_in_free(ring: &Ring, m: usize, d_line: f32, half: f32, cars: &[RingCar]) -> bool {
    !cars.iter().any(|y| {
        y.movement != usize::MAX
            && ((y.movement == m && y.d + d_line < half + y.half + balance::RING_FRONT_GAP_M + 0.5)
                || (y.movement != m && {
                    let c = ring.arm_clear(y.movement, m);
                    c > 0.0 && y.d < c
                }))
    })
}

/// Is the way in of a car on movement `m` (its nose already past the line,
/// `d_line` before it) clear of the ring cars' bodies where they are now?
/// (They brake for it; it goes once nobody is alongside.)
pub(crate) fn way_in_clear_now(
    j: &crate::junction::JunctionState,
    m: usize,
    d_line: f32,
    class: crate::VehicleClass,
    cars: &[RingCar],
) -> bool {
    let Some(mv) = j.movements.get(m) else { return true };
    let Some(path) = mv.ring_path() else { return true };
    let [len, width] = class.dims();
    let half = len * 0.5;
    let reach = path.entry_len + 2.0 * half;
    let mut s = -d_line.min(2.0);
    while s <= reach {
        let (c, dir) = mv.chord_at(s, half);
        for y in cars
            .iter()
            .filter(|y| y.movement != usize::MAX && y.movement != m && y.d >= 0.0 && y.speed >= balance::WAIT_SPEED)
        {
            let d = geom::sub(y.pos, c);
            if geom::dot(d, d) < 100.0
                && geom::boxes_overlap(
                    (c, dir, half + 0.3, width * 0.5 + 0.25),
                    (y.pos, y.dir, y.half, y.half_w),
                )
            {
                return false;
            }
        }
        s += 1.0;
    }
    true
}

/// Free distance ahead of each car in the ring (how far its centre may
/// travel along its path before its body, with a margin, would touch
/// another car), infinite when nothing is within `RING_LOOKAHEAD_M`. When
/// two cars are each in the other's way (side by side where paths cross or
/// merge), the one with more room to move goes on as far as it can without
/// touching the other at all; the other waits.
pub(crate) fn free_ahead(ring: &Ring, j: &crate::junction::JunctionState, cars: &[RingCar]) -> Vec<f32> {
    let n = cars.len();
    let look = balance::RING_LOOKAHEAD_M
        .min(0.45 * std::f32::consts::TAU * ring.dims.lane_radius(ring.dims.lanes.saturating_sub(1)));
    // Each car's body ahead of it, from just ahead of the car to `look`
    // beyond, straight on past the end of its path (onto its exit lane):
    // its first sample and the chords (worked out once, for every other car).
    type Chord = ([f32; 2], [f32; 2]);
    let bodies: Vec<(usize, Vec<Chord>)> = cars
        .iter()
        .map(|x| {
            let start = (x.d.max(0.0) / SAMPLE_M).round() as usize + 1;
            let Some(mx) = j.movements.get(x.movement).filter(|m| m.ring_path().is_some()) else {
                return (start, Vec::new());
            };
            let near = cars
                .iter()
                .any(|y| !std::ptr::eq(x, y) && geom::dist(x.pos, y.pos) <= look + 8.0);
            if !near {
                return (start, Vec::new());
            }
            let steps = (look / SAMPLE_M) as usize;
            (
                start,
                (start..start + steps)
                    .map(|k| mx.chord_at(k as f32 * SAMPLE_M, x.half))
                    .collect(),
            )
        })
        .collect();
    // How far car `xi` may go before touching car `yi` with margins
    // `ahead` / `side`.
    let hit = |xi: usize, yi: usize, ahead: f32, side: f32| -> f32 {
        let (x, y) = (&cars[xi], &cars[yi]);
        let (start, chords) = &bodies[xi];
        chords
            .iter()
            .position(|&(c, d)| {
                // A car behind this one (its centre behind this one's rear
                // at that point) is not in the way.
                if geom::dot(geom::sub(y.pos, c), d) < -x.half && geom::dot(y.dir, d) > 0.0 {
                    return false;
                }
                // Oncoming: a car leaving by the arm this one enters by (or
                // the other way round) keeps to its own lane.
                if geom::dot(y.dir, d) < -0.5 {
                    return false;
                }
                let c = [c[0] + d[0] * ahead * 0.5, c[1] + d[1] * ahead * 0.5];
                boxes_overlap(
                    (c, d, x.half + ahead * 0.5, x.half_w + side),
                    (y.pos, y.dir, y.half, y.half_w),
                )
            })
            .map_or(f32::INFINITY, |i| ((start + i - 1) as f32 * SAMPLE_M - x.d).max(0.0))
    };
    // Every car in the way of every car: (free distance, which).
    let mut ways: Vec<Vec<(f32, usize)>> = vec![Vec::new(); n];
    for xi in 0..n {
        for yi in 0..n {
            if yi == xi || geom::dist(cars[xi].pos, cars[yi].pos) > look + 8.0 {
                continue;
            }
            let f = hit(xi, yi, balance::RING_FRONT_GAP_M, balance::RING_SIDE_GAP_M);
            if f.is_finite() {
                ways[xi].push((f, yi));
            }
        }
    }
    let mut free: Vec<f32> = ways
        .iter()
        .map(|w| w.iter().map(|x| x.0).fold(f32::INFINITY, f32::min))
        .collect();
    for xi in 0..n {
        for &(_, yi) in &ways[xi] {
            if yi < xi || !ways[yi].iter().any(|w| w.1 == xi) {
                continue;
            }
            // Each in the other's way: the one whose front is further
            // ahead goes, as far as it can without touching the other
            // (real widths, no margin); if it cannot move at all, the other.
            let (x, y) = (&cars[xi], &cars[yi]);
            let along = geom::add2(x.dir, y.dir);
            let front = |c: &RingCar| geom::dot(geom::add2(c.pos, geom::scale2(c.dir, c.half)), along);
            let (tx, ty) = (hit(xi, yi, 0.1, -0.1), hit(yi, xi, 0.1, -0.1));
            let x_first = match front(x).total_cmp(&front(y)) {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Less => false,
                std::cmp::Ordering::Equal => xi < yi,
            };
            let x_first = if x_first {
                tx > 0.05 || ty <= 0.05
            } else {
                ty <= 0.05 && tx > 0.05
            };
            let (goes, other, room) = if x_first { (xi, yi, tx) } else { (yi, xi, ty) };
            let rest = ways[goes]
                .iter()
                .filter(|w| w.1 != other)
                .map(|w| w.0)
                .fold(f32::INFINITY, f32::min);
            free[goes] = rest.min(room);
        }
    }
    free
}

pub(super) use crate::geom::boxes_overlap;

/// A car on the ring about to leave across the outer lane (or merge into
/// it): the distance it must stop within, if a car in that lane would
/// reach the crossing too soon after it (it never cuts across a car beside
/// it). `None`: free to go (or committed: too close to stop).
pub(crate) fn crossing_hold(
    ring: &Ring,
    j: &crate::junction::JunctionState,
    x: &RingCar,
    cars: &[RingCar],
) -> Option<f32> {
    let points = ring.points.get(x.movement)?;
    let vmax = path_speed(ring, j, x.movement) * x.pace;
    for (ci, cp) in points.iter().enumerate() {
        if cp.entry || cp.s <= x.d {
            continue;
        }
        let to_point = cp.s - x.d - x.half - 0.5;
        if to_point < 0.0 {
            // Its front is in the lane already: it goes on.
            continue;
        }
        if x.speed > 1.0 && to_point < x.speed * x.speed / (2.0 * balance::BRAKING) {
            // Moving and too close to stop: committed.
            continue;
        }
        let t_me = arrival(cp.s - x.d + x.half + balance::RING_CLEAR_M, x.speed, vmax, x.accel);
        for y in cars {
            let s_y = ring.passes(x.movement, ci, y.movement);
            if !s_y.is_finite() {
                continue;
            }
            let ahead = s_y - y.d;
            // Standing short of the crossing: it waits (it sees this car in
            // its way); crossing in front of it is safe.
            if y.speed < balance::WAIT_SPEED && ahead > y.half + balance::RING_CLEAR_M {
                continue;
            }
            if ahead < -(y.half + balance::RING_CLEAR_M) {
                continue;
            }
            let t_y = if ahead <= y.half {
                0.0
            } else {
                arrival(
                    ahead - y.half,
                    y.speed,
                    path_speed(ring, j, y.movement) * y.pace,
                    y.accel,
                )
            };
            if t_y < t_me + balance::RING_CROSS_SAFETY_S {
                return Some(to_point.max(0.0));
            }
        }
    }
    None
}

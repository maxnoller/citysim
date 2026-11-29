//! Segment loads and capacities each tick, the busy flag of junctions, jammed shares for the statistics.

use super::*;

pub(super) fn update_loads(world: &mut World) {
    // Loads are cars counted this tick: only the segments that had cars
    // last tick need clearing, unless the roads changed since (a split
    // shares its load between the halves).
    let cache = &mut world.cache;
    if cache.loaded_for == Some(world.versions.roads) {
        for &s in &cache.loaded {
            if let Some(seg) = world.roads.segments.get_mut(s) {
                seg.load = [0.0; 2];
            }
        }
    } else {
        for seg in world.roads.segments.values_mut() {
            seg.load = [0.0; 2];
        }
    }
    for &s in &cache.loaded {
        if let Some(m) = cache.loaded_mark.get_mut(key_index(s)) {
            *m = false;
        }
    }
    cache.loaded.clear();
    cache.loaded_mark.resize(world.roads.segments.slot_count(), false);
    let mut speed_sum = 0.0;
    let mut moving = 0u32;
    for v in world.vehicles.values() {
        if !v.stopped() {
            speed_sum += v.speed;
            moving += 1;
        }
        if let Some(s) = v.segment
            && let Some(seg) = world.roads.segments.get_mut(s)
        {
            seg.load[RoadSegment::dir(v.forward)] += 1.0;
            let m = &mut cache.loaded_mark[key_index(s)];
            if !*m {
                *m = true;
                cache.loaded.push(s);
            }
        }
    }
    cache.loaded_for = Some(world.versions.roads);
    debug_assert!(
        world
            .roads
            .segments
            .iter()
            .all(|(s, seg)| seg.load == [0.0; 2] || cache.loaded_mark[key_index(s)])
    );
    // Queues per approach, per-minute entry counts (auto control): only
    // the junctions that had queues last tick need clearing while the
    // junctions stay as they are.
    if cache.queued_for == Some(world.traffic.junctions_version) {
        for &n in &cache.queued {
            if let Some(j) = world.traffic.junction_states.get_mut(n) {
                j.queue.iter_mut().for_each(|q| *q = 0);
            }
        }
    } else {
        for j in world.traffic.junction_states.values_mut() {
            j.queue.iter_mut().for_each(|q| *q = 0);
        }
    }
    cache.queued.clear();
    cache.queued_for = Some(world.traffic.junctions_version);
    for v in world.vehicles.values() {
        // Cars on their last segment (parking, or about to) are not waiting
        // for the junction ahead.
        if !v.stopped() || v.junction.is_some() || v.route.is_empty() {
            continue;
        }
        let Some(seg) = v.segment.and_then(|s| world.roads.segments.get(s)) else {
            continue;
        };
        let end = if v.forward { seg.b } else { seg.a };
        if let Some(j) = world.traffic.junction_states.get_mut(end)
            && let Some(arm) = j.arm_of(v.segment.expect("checked"))
        {
            // Listed once, when its first car queues.
            if j.queue.iter().all(|&q| q == 0) {
                world.cache.queued.push(end);
            }
            j.queue[arm] = j.queue[arm].saturating_add(1);
        }
    }
    let minute = 60 * TICKS_PER_SECOND as u64;
    if world.time.tick.is_multiple_of(minute) {
        for j in world.traffic.junction_states.values_mut() {
            // Demand, not just what got through: those let in plus those
            // still queued (a jammed all-way stop lets in fewer cars than
            // the signal threshold however long its queues).
            let waiting: u16 = j.queue.iter().fold(0u16, |a, &q| a.saturating_add(q));
            j.peak_minute_today = j.peak_minute_today.max(j.entered_minute.saturating_add(waiting));
            j.entered_minute = 0;
            let minor_waiting: u16 = j
                .queue
                .iter()
                .zip(&j.arms)
                .filter(|(_, a)| !a.major)
                .fold(0u16, |acc, (&q, _)| acc.saturating_add(q));
            j.minor_peak_today = j.minor_peak_today.max(j.minor_minute.saturating_add(minor_waiting));
            j.minor_minute = 0;
        }
    }
    if world.time.tick_of_day == 0 {
        for j in world.traffic.junction_states.values_mut() {
            j.peak_minute_yesterday = j.peak_minute_today.max(j.entered_minute);
            j.peak_minute_today = 0;
            j.minor_peak_yesterday = j.minor_peak_today.max(j.minor_minute);
            j.minor_peak_today = 0;
            let busy = junction::judge_busy(j, j.busy);
            if busy != j.busy {
                j.busy = busy;
                let setting = j.setting;
                junction::set_setting(j, setting);
                world.traffic.control_version += 1;
            }
        }
    }
    debug_assert!(
        world
            .traffic
            .junction_states
            .iter()
            .all(|(n, j)| j.queue.iter().all(|&q| q == 0) || world.cache.queued.contains(&n))
    );
    let n = world.vehicles.len();
    let nseg = world.roads.segments.len();
    // Only a segment with cars on it can be jammed.
    let jammed = world
        .cache
        .loaded
        .iter()
        .filter(|&&s| world.roads.segments[s].congestion() > balance::JAMMED_CONGESTION)
        .count();
    debug_assert_eq!(
        jammed,
        world
            .roads
            .segments
            .values()
            .filter(|s| s.congestion() > balance::JAMMED_CONGESTION)
            .count()
    );
    world.cache.jammed = Some((world.versions.roads, jammed as u32));
    let t = &mut world.traffic;
    t.avg_speed = if moving > 0 { speed_sum / moving as f32 } else { 0.0 };
    t.stopped_share = if n > 0 { 1.0 - moving as f32 / n as f32 } else { 0.0 };
    t.peak_today = t.peak_today.max(n as u32);
    t.congestion_share = if nseg > 0 { jammed as f32 / nseg as f32 } else { 0.0 };
    t.peak_congestion_today = t.peak_congestion_today.max(t.congestion_share);
}

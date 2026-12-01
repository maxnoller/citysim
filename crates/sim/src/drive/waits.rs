//! Phase 8 of a driving tick, the last resorts: a car waiting long looks for a new route, then gives up; a car
//! stuck inside a box (only possible after a road edit) is taken off the road.

use super::*;

/// Count every car's wait and decide who re-plans, gives up or is taken out
/// of a box (added to `done`). `entered`: cars that entered a box this tick
/// (time stuck inside one counts from entering it).
#[inline(never)]
pub(super) fn count_waits(
    net: &Net<'_>,
    traffic: &mut TrafficState,
    cache: &mut crate::derived::Derived,
    vehicles: &IdMap<VehicleId, traffic::Vehicle>,
    held_by_red: &LaneTable<bool>,
    entered: &[VehicleId],
    done: &mut Vec<(VehicleId, TripEnd)>,
) {
    let (roads, setbacks, now) = (net.roads, net.setbacks, net.now);
    for &id in entered {
        if let Some(t) = traffic.trips.get_mut(id) {
            t.wait_ticks = 0;
        }
    }
    let replan_ticks = secs_to_ticks(balance::REPLAN_AFTER_WAIT_S) as u32;
    let stuck_ticks = secs_to_ticks(balance::STUCK_REMOVE_AFTER_S) as u32;
    let box_stuck_ticks = secs_to_ticks(balance::BOX_DEADLOCK_S) as u32;
    let mut unbox: Vec<VehicleId> = Vec::new();
    for (id, v) in vehicles.iter() {
        if done.iter().any(|d| d.0 == id) {
            continue;
        }
        let Some(t) = traffic.trips.get_mut(id) else { continue };
        // A line's vehicle at a stop is not stuck.
        if net
            .transit
            .buses
            .get(id)
            .is_some_and(|b| b.state == crate::transit::BusState::AtStop)
        {
            t.wait_ticks = 0;
            continue;
        }
        let at_red = v.junction.is_none()
            && v.segment.is_some_and(|s| {
                held_by_red
                    .get(lane_key(s, v.forward, v.lane))
                    .copied()
                    .unwrap_or(false)
            });
        if v.speed >= balance::WAIT_SPEED {
            t.wait_ticks = 0;
        } else if !at_red || now.is_multiple_of(2) {
            // At a red light the timer runs at half speed: giving up takes
            // twice `STUCK_REMOVE_AFTER_S`, longer than any signal cycle.
            t.wait_ticks += 1;
        }
        if v.junction.is_some() && t.wait_ticks >= box_stuck_ticks {
            unbox.push(id);
        } else if t.wait_ticks >= stuck_ticks {
            let secs = (now - t.requested_tick.min(now)) as f32 * DT;
            done.push((id, TripEnd::GaveUp(secs)));
            traffic.stuck_removed += 1;
            if let Some(s) = v.segment
                && let Some(seg) = roads.segments.get(s)
            {
                let (_, stop) = lane_range(setbacks, s, v.forward, seg.length);
                if cache.gave_up.len() < 100_000 {
                    cache.gave_up.push((now, s, v.forward, stop - v.progress, v.lane));
                }
                let r = cache.last_denial.get(key_index(id)).copied().unwrap_or(255);
                cache.gave_up_reasons[(r as usize).min(4)] += 1;
            }
        } else if t.wait_ticks > 0 && t.wait_ticks.is_multiple_of(replan_ticks) && !t.queued && v.junction.is_none() {
            t.queued = true;
            traffic.replan.push_back(id);
        }
    }
    for id in unbox {
        traffic.deadlocks_resolved += 1;
        let secs = traffic
            .trips
            .get(id)
            .map_or(0.0, |t| (now - t.requested_tick.min(now)) as f32 * DT);
        done.push((id, TripEnd::GaveUp(secs)));
    }
}

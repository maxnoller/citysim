//! Lane changes on a segment: cars move towards the lanes their next turn needs, when the gap allows.

use super::*;

/// Lane changes for every car on a multi-lane road (see the module docs).
#[inline(never)]
pub(super) fn lane_changes(world: &mut World) {
    let World {
        roads,
        vehicles,
        traffic,
        cache,
        transit,
        ..
    } = world;
    // Tram track (`transit::track`): a reserved strip's lane is the trams'.
    let tracks = &transit.tracks;
    let strip = |s: SegmentId| {
        !tracks.is_empty()
            && tracks
                .get(&s)
                .is_some_and(|t| t.kind == crate::transit::TrackKind::Reserved)
    };
    let setbacks: &[[f32; 2]] = &cache.setbacks;
    let pockets: &[[f32; 2]] = &cache.pockets;
    // Cars on multi-lane roads, by lane, sorted by progress (rear first).
    // Cars that just entered a box still count in the lane they left (at
    // the stop line plus their distance in): nobody changes lanes into the
    // tail of a car that is pulling away.
    let entry = |id: VehicleId, v: &traffic::Vehicle| -> Option<(u32, f32, f32, VehicleId)> {
        if let Some(jm) = &v.junction {
            let seg = roads.segments.get(jm.from)?;
            if seg.lane_count() < 2 {
                return None;
            }
            let (_, stop) = lane_range(setbacks, jm.from, v.forward, seg.length);
            return Some((
                lane_key(jm.from, v.forward, jm.from_lane) as u32,
                stop + jm.distance,
                v.speed,
                id,
            ));
        }
        let s = v.segment?;
        let seg = roads.segments.get(s)?;
        (seg.lane_count() >= 2).then(|| (lane_key(s, v.forward, v.lane) as u32, v.progress, v.speed, id))
    };
    // Built from last tick's lane order (`Queues::of`: front first, so each
    // lane's run is turned round), then the cars not in it (in boxes, new):
    // the sort below finds it nearly in order.
    let mut lanes: Vec<(u32, f32, f32, VehicleId)> = Vec::with_capacity(vehicles.len());
    cache.car_marks.resize(vehicles.slot_count(), false);
    for &id in &cache.car_order {
        if let Some(v) = vehicles.get(id)
            && v.junction.is_none()
            && let Some(e) = entry(id, v)
        {
            cache.car_marks[key_index(id)] = true;
            lanes.push(e);
        }
    }
    let mut a = 0;
    while a < lanes.len() {
        let mut b = a + 1;
        while b < lanes.len() && lanes[b].0 == lanes[a].0 {
            b += 1;
        }
        lanes[a..b].reverse();
        a = b;
    }
    for (id, v) in vehicles.iter() {
        if !cache.car_marks[key_index(id)]
            && let Some(e) = entry(id, v)
        {
            lanes.push(e);
        }
    }
    for e in &lanes {
        cache.car_marks[key_index(e.3)] = false;
    }
    // A car still easing out of a lane is in it too: nobody moves into the
    // room it is leaving before it has left.
    let easing: Vec<(u32, f32, f32, VehicleId)> = lanes
        .iter()
        .filter_map(|&(_, p, speed, id)| {
            let v = &vehicles[id];
            if v.junction.is_some() || v.lane_shift.abs() <= 0.05 {
                return None;
            }
            let old = if v.lane_shift > 0.0 {
                v.lane.saturating_add(1)
            } else {
                v.lane.saturating_sub(1)
            };
            Some((lane_key(v.segment?, v.forward, old) as u32, p, speed, id))
        })
        .collect();
    lanes.extend(easing);
    if lanes.is_empty() {
        return;
    }
    // By lane, progress (`total_cmp`'s order), then id: one integer key,
    // distinct for every entry.
    lanes.sort_by_key(|a| ((a.0 as u128) << 96) | ((total_order_bits(a.1) as u128) << 64) | id_order(a.3) as u128);
    let half_of = |id: VehicleId| vehicles[id].class.dims()[0] * 0.5;
    // (leader gap, leader speed) and follower gap/speed in lane `key` around
    // `p` for car `me`: the room between bumpers.
    let around = |key: u32, p: f32, me: VehicleId| -> (f32, f32, f32, f32) {
        let start = lanes.partition_point(|x| x.0 < key);
        let end = lanes.partition_point(|x| x.0 <= key);
        let run = &lanes[start..end];
        let pos = run.partition_point(|x| x.1 < p || (x.1 == p && x.3 < me));
        let mut ahead = (f32::INFINITY, f32::INFINITY);
        let mut behind = (f32::INFINITY, 0.0);
        let mine = half_of(me);
        for x in &run[pos..] {
            if x.3 != me {
                ahead = (x.1 - p - half_of(x.3) - mine, x.2);
                break;
            }
        }
        for x in run[..pos].iter().rev() {
            if x.3 != me {
                behind = (p - x.1 - half_of(x.3) - mine, x.2);
                break;
            }
        }
        (ahead.0, ahead.1, behind.0, behind.1)
    };
    let mut changes: Vec<(VehicleId, u8)> = Vec::new();
    for (i, &(key, p, speed, id)) in lanes.iter().enumerate() {
        let v = &vehicles[id];
        if v.lane_shift.abs() > 0.05 || v.junction.is_some() {
            continue;
        }
        let s = v.segment.expect("listed");
        let seg = &roads.segments[s];
        let n = seg.lane_count();
        let (start, stop) = lane_range(setbacks, s, v.forward, seg.length);
        let d_line = stop - p;
        // Not right behind a junction: cars leaving its box need the room.
        if p < start + balance::NO_LANE_CHANGE_AFTER_BOX_M {
            continue;
        }
        // The turn pocket of this approach: open from `p0` on.
        // (Lorries do not use turn pockets: beside a lorry in the inner
        // lane there is no room.)
        let pocket_from = pocket_start(pockets, s, v.forward, stop).filter(|_| !v.class.is_lorry());
        let lanes_here = if pocket_from.is_some_and(|p0| p >= p0) {
            n + 1
        } else {
            n
        };
        // Lanes the next movement can be made from (all lanes when the
        // junction is still far), as a bit set.
        let all: u8 = if n >= 8 { u8::MAX } else { (1u8 << n) - 1 };
        let mut allowed = all;
        let mut need: Option<u8> = None;
        // (A car bound for a turn pocket moves over from twice as far: it
        // may need two lane changes.)
        if d_line < 2.0 * balance::LANE_PREPARE_M
            && let Some(st) = next_step(roads, s, v.forward, &v.route)
            && let Some(j) = traffic.junction_states.get(st.node)
            && let (Some(_), Some(b)) = (j.arm_of(s), j.arm_of(st.to))
            && let Some((_, ok)) = if v.class.is_lorry() {
                next_turn(roads, traffic, pockets, v)
            } else {
                turn_lanes(j, j.arm_of(s).unwrap_or(0), b, pocket_from.is_some())
            }
            && ok != u8::MAX
            && (d_line < balance::LANE_PREPARE_M || ok & !all != 0)
        {
            if ok & (1 << v.lane.min(7)) == 0 {
                need = (0..8u8)
                    .filter(|l| ok & (1 << l) != 0)
                    .min_by_key(|l| l.abs_diff(v.lane));
            }
            allowed = ok;
        } else if v.route.is_empty() && v.lane > 0 {
            need = Some(0);
        }
        // In a pocket it no longer needs (a new route): back out.
        if v.lane >= n && need.is_none() && allowed & (1 << v.lane.min(7)) == 0 {
            need = Some(n - 1);
        }
        // A tram keeps to its lane (`tram_lane`) but for a turn that needs another; anyone else keeps out of a
        // reserved strip's lane (and out of the one ahead, close to it) but to turn across it, and never moves
        // into it of their own accord.
        if n >= 2 && !tracks.is_empty() {
            let tl = tram_lane(seg.kind);
            if v.class.is_tram() {
                // (Its stops are on its lane too: no pulling over to arrive.)
                if allowed & (1 << tl) != 0 && v.lane < n {
                    need = (v.lane != tl).then_some(tl);
                }
                if need.is_none() {
                    continue;
                }
            } else {
                let here = strip(s);
                let ahead = d_line < 2.0 * balance::LANE_PREPARE_M && v.route.first().is_some_and(|&x| strip(x));
                if need.is_none() && v.lane == tl && allowed & 1 != 0 && (here || ahead) {
                    need = Some(0);
                } else if need.is_none() && here {
                    continue;
                }
            }
        }
        if v.lane >= n && need.is_none() {
            continue;
        }
        // One lane at a time (from the kerb lane to the pocket takes two).
        let need = need.map(|l| match l.cmp(&v.lane) {
            std::cmp::Ordering::Greater => v.lane + 1,
            std::cmp::Ordering::Less => v.lane - 1,
            std::cmp::Ordering::Equal => l,
        });
        // A vehicle with its lights on close behind in this lane: make way
        // where the lane beside has room.
        let siren_behind = !v.siren
            && i > 0
            && lanes[i - 1].0 == key
            && vehicles[lanes[i - 1].3].siren
            && p - lanes[i - 1].1 < balance::SIREN_YIELD_M;
        let want = match need {
            Some(l) => l,
            None => {
                if d_line < 12.0 {
                    continue;
                }
                let other = if v.lane == 0 { 1 } else { 0 };
                if allowed & (1 << other) == 0 {
                    continue;
                }
                if siren_behind {
                    let okey = lane_key(s, v.forward, other) as u32;
                    let (ga, _, gb, sb) = around(okey, p, id);
                    if ga >= balance::BUMPER_GAP_M + 1.0 + 0.3 * speed && gb >= balance::BUMPER_GAP_M + 1.0 + 0.6 * sb {
                        changes.push((id, other));
                    }
                    continue;
                }
                // The car ahead in this lane is the next entry of the list.
                let (g_me, s_me) = match lanes.get(i + 1) {
                    Some(x) if x.0 == key => (x.1 - p - half_of(x.3) - half_of(id), x.2),
                    _ => (f32::INFINITY, f32::INFINITY),
                };
                let okey = lane_key(s, v.forward, other) as u32;
                let (g_o, _, _, _) = around(okey, p, id);
                let near = d_line < balance::LANE_PREPARE_M;
                if near {
                    // Queue up in the emptier usable lane, and not behind
                    // a car that will wait to turn left across traffic.
                    let ahead_turns_left = g_me < 40.0
                        && lanes.get(i + 1).is_some_and(|x| {
                            x.0 == key
                                && vehicles[x.3].junction.is_none()
                                && next_turn(roads, traffic, pockets, &vehicles[x.3]).is_some_and(|t| {
                                    // (with a pocket only while it waits
                                    // at the pocket's entry)
                                    t.0 == Turn::Left && (t.1 & (1 << (n - 1).min(7)) != 0 || vehicles[x.3].speed < 2.0)
                                })
                        });
                    // Nor behind a lorry: it is slow away from the line
                    // (`VEHICLE_ACCELERATION`, `VEHICLE_TURN_SPEED`). A lorry
                    // itself keeps its lane (to the kerb, as lorries do).
                    let ahead_lorry = !v.class.is_lorry()
                        && g_me < 40.0
                        && lanes
                            .get(i + 1)
                            .is_some_and(|x| x.0 == key && vehicles[x.3].class.is_lorry());
                    let emptier = g_o > g_me + 12.0 && g_me < 60.0 && !v.class.is_lorry();
                    if emptier || ((ahead_turns_left || ahead_lorry) && g_o >= g_me - 6.0) {
                        other
                    } else {
                        continue;
                    }
                } else {
                    // Further back: overtaking and keeping right, but not
                    // out of the lanes the next turn needs when it is
                    // within twice the preparing distance (a queue there
                    // leaves no gap to get back).
                    let turn_ok = |l: u8| {
                        d_line > 2.0 * balance::LANE_PREPARE_M
                            || next_turn(roads, traffic, pockets, v).is_none_or(|(_, m)| {
                                let through = m & ((1u8 << n) - 1);
                                through == 0 || through & (1 << l) != 0
                            })
                    };
                    if v.lane == 0 {
                        // Overtake a slow car or queue ahead.
                        if g_me < 40.0
                            && s_me + 2.0 < speed.max(seg.speed_limit * 0.6)
                            && g_o > g_me + 15.0
                            && turn_ok(1)
                        {
                            1
                        } else {
                            continue;
                        }
                    } else if (g_o > 50.0 || g_o >= g_me) && turn_ok(0) {
                        // Keep right.
                        0
                    } else {
                        continue;
                    }
                }
            }
        };
        if want == v.lane || want >= lanes_here {
            continue;
        }
        let tkey = lane_key(s, v.forward, want) as u32;
        let (ga, _, gb, sb) = around(tkey, p, id);
        let safe_ahead = ga >= balance::BUMPER_GAP_M + 1.0 + 0.3 * speed;
        let safe_behind = gb >= balance::BUMPER_GAP_M + 1.0 + 0.6 * sb;
        if safe_ahead && safe_behind {
            changes.push((id, want));
        }
    }
    // Two cars may not take the same gap: keep the first per target lane
    // within a car spacing of each other.
    let mut taken: Vec<(u32, f32, f32)> = Vec::new();
    for (id, want) in changes {
        let v = &vehicles[id];
        let s = v.segment.expect("listed");
        let tkey = lane_key(s, v.forward, want) as u32;
        let half = v.class.dims()[0] * 0.5;
        if taken
            .iter()
            .any(|&(k, p, h)| k == tkey && (p - v.progress).abs() < h + half + balance::BUMPER_GAP_M + 1.0)
        {
            continue;
        }
        taken.push((tkey, v.progress, half));
        let v = &mut vehicles[id];
        v.lane_shift = v.lane as f32 - want as f32;
        v.lane = want;
    }
}

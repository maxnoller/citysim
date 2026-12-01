//! People on foot: the walking network, walkers and the crossing rules.
//!
//! * **The network** ([`WalkNet`], derived from the roads, rebuilt when
//!   `versions.roads` changes, not saved): a pavement along both sides of
//!   every street and avenue (none along the highway), kerb corners round
//!   every junction, a zebra crossing across each arm of a junction where
//!   it fits (the zebras renderers draw, inside the junction margin), and
//!   mid-block crossings on long stretches ([`balance::MIDBLOCK_MIN_M`]).
//!   Doors join it where people step out ([`door`], the nearest pavement).
//! * **Walkers** ([`Walker`], `world.walking.walkers`, keyed by the citizen
//!   leading them; saved): a walked trip is a polyline found once when it
//!   starts (A* over the network) and walked at the party's pace. They
//!   wait at the kerb when they may not cross, and step onto the zebra
//!   when they may.
//! * **Crossing rules**: at signals people cross with the parallel green
//!   (their arm has no green movement in the phase, and it is not a
//!   protected-left phase) and call it when they wait; everywhere cars give
//!   way to anyone on the zebra or stepping onto it (cars about to enter a
//!   junction, turning in it, approaching a mid-block crossing), and nobody
//!   steps in front of a car that cannot stop (`PED_SAFETY_M`). Without
//!   signals people cross in groups and give the cars a turn once a car
//!   has waited (`CAR_PATIENCE_S`, `CAR_TURN_S`).
//!
//! Per tick: [`prepare`] (who holds which half of which zebra, from the
//! walkers' places) runs before the cars move; [`tick`] (which zebras a
//! car is over or cannot stop for, then the walkers move) after.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::citizens::{CitizenId, Location, TravelMode};
use crate::idmap::key_index;
use crate::junction::{JunctionControl, SignalStage};
use crate::roads::{NodeId, RoadKind, SegmentId};
use crate::{BuildingId, TICKS_PER_SECOND, World, balance, geom};

mod crossings;
mod doors;
mod net;
mod poly;
mod squares;
mod walkers;
pub use crossings::*;
pub use doors::*;
pub use net::*;
pub use poly::*;
pub use squares::*;
pub use walkers::*;

const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// Spatial buckets of pavement edges (door snapping), metres.
const BUCKET_M: f32 = 32.0;

// ------------------------------------------------------------ walkers ----

/// Everything about people on foot (`world.walking`): walkers and crossing
/// timers are saved (extension block 6); the network and the per-tick
/// crossing states are derived.
#[derive(Debug, Clone, Default)]
pub struct Walking {
    pub walkers: Walkers,
    pub net: WalkNet,
    /// By crossing index.
    pub timers: Vec<CrossTimers>,
    pub now: Vec<CrossNow>,
    /// Crossings whose `now` was set this tick (reset next tick).
    touched: Vec<u32>,
    /// Signal calls of people waiting: (node slot, arm), sorted.
    calls: Vec<(usize, u8)>,
    /// `versions.roads` the walkers' routes were found on (they find their
    /// way again when the roads change; saved).
    pub routes_for: u64,
    /// Where the roads changed since the walkers' routes were found (boxes
    /// of old and new centre lines and rings): only walkers whose way or
    /// door comes near one find their way again. `None`: not known (all
    /// do). Saved (extension block 8).
    pub redo: Option<Vec<([f32; 2], [f32; 2])>>,
    /// Walks made today / yesterday on the map, timed off screen, and car
    /// trips started (for the share of trips on foot), and by hour today.
    pub stats: WalkStats,
}

/// Walkers and statistics compare; the network and per-tick states are
/// derived.
impl PartialEq for Walking {
    fn eq(&self, o: &Self) -> bool {
        self.walkers == o.walkers && self.stats == o.stats && self.redo == o.redo
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WalkStats {
    /// Trips started on foot today (drawn or timed) and by car / otherwise.
    pub walked_today: u32,
    pub other_today: u32,
    pub walked_yesterday: u32,
    pub other_yesterday: u32,
    pub walked_by_hour: [u32; 24],
    pub other_by_hour: [u32; 24],
    pub walked_by_hour_yesterday: [u32; 24],
    pub other_by_hour_yesterday: [u32; 24],
}

impl WalkStats {
    /// Share of today's trips (yesterday's while today has few) made on
    /// foot.
    pub fn share(&self) -> f32 {
        let (w, o) = if self.walked_today + self.other_today >= 50 {
            (self.walked_today, self.other_today)
        } else {
            (self.walked_yesterday, self.other_yesterday)
        };
        if w + o == 0 { 0.0 } else { w as f32 / (w + o) as f32 }
    }
}

/// The walking network for the current roads and squares: made again
/// where road edits touched it (everything, when the record of what they
/// touched cannot say, or when there are squares, before or now: their
/// paths split pavements across many roads). (When only the squares
/// changed, the walkers under way keep their ways; walks set out from now
/// on cross the squares as they are.)
pub(crate) fn ensure_net(world: &mut World) {
    let squares = squares::squares_now(world);
    if world.walking.net.roads_version == world.versions.roads
        && world.walking.net.is_built()
        && *world.walking.net.squares == *squares
    {
        if world.walking.routes_for != world.versions.roads {
            world.walking.routes_for = world.versions.roads;
            let _p = crate::prof::span("roads.walk_reroute");
            reroute(world);
        }
        return;
    }
    crate::traffic::sync_junctions(world);
    let _p = crate::prof::span("roads.walk_net");
    let mut cursor = world.walking.net.touch;
    let touched = crate::changes::touched_since(world, &mut cursor);
    let old_timers = std::mem::take(&mut world.walking.timers);
    let local =
        touched.filter(|_| world.walking.net.is_built() && world.walking.net.squares.is_empty() && squares.is_empty());
    match local {
        Some((segs, nodes)) => {
            let mut net = std::mem::take(&mut world.walking.net);
            let gone = net.update(world, &segs, &nodes);
            net.touch = cursor;
            // Timers stay with their crossings (by key), as a network made
            // afresh would have them.
            let mut timers = old_timers;
            let mut kept: BTreeMap<CrossingKey, CrossTimers> = BTreeMap::new();
            for (k, ci) in gone {
                if let Some(t) = timers.get_mut(ci as usize) {
                    kept.insert(k, std::mem::take(t));
                }
            }
            timers.resize(net.crossing_slots(), CrossTimers::default());
            for (k, t) in kept {
                if let Some((i, _)) = net.crossing(k) {
                    timers[i as usize] = t;
                }
            }
            world.walking.net = net;
            world.walking.timers = timers;
        }
        None => {
            let old_keys: Vec<(CrossingKey, u32)> = world.walking.net.crossings().map(|(i, c)| (c.key, i)).collect();
            let mut net = build(world, &squares);
            net.touch = cursor;
            let mut timers = vec![CrossTimers::default(); net.crossing_slots()];
            for (k, i) in old_keys {
                if let Some((j, _)) = net.crossing(k)
                    && let Some(t) = old_timers.get(i as usize)
                {
                    timers[j as usize] = *t;
                }
            }
            world.walking.net = net;
            world.walking.timers = timers;
            // A network made afresh numbers its crossings anew, also when
            // only the squares changed (the roads' version the walkers
            // keep their crossing by is the same): they look it up again.
            for (_, w) in world.walking.walkers.iter_mut() {
                w.ci = Default::default();
            }
        }
    }
    // (What people at the crossings do now is gathered again.)
    world.walking.now = vec![CrossNow::default(); world.walking.net.crossing_slots()];
    world.walking.touched.clear();
    drop(_p);
    if world.walking.routes_for != world.versions.roads {
        world.walking.routes_for = world.versions.roads;
        let _p = crate::prof::span("roads.walk_reroute");
        reroute(world);
    }
}

/// Loading a save: walkers, crossing timers and counts back in place.
pub(crate) fn restore(
    world: &mut World,
    walkers: Vec<(CitizenId, Walker)>,
    timers: Vec<(CrossingKey, CrossTimers)>,
    stats: WalkStats,
    routes_for: u64,
) {
    // The network now; the walkers find their way again where they would
    // have (the first time the network is looked at after a road edit).
    world.walking.routes_for = world.versions.roads;
    ensure_net(world);
    world.walking.routes_for = routes_for;
    world.walking.walkers = walkers.into_iter().collect();
    for (k, t) in timers {
        if let Some((i, _)) = world.walking.net.crossing(k) {
            world.walking.timers[i as usize] = t;
        }
    }
    world.walking.stats = stats;
}

/// Before the cars move: which zebras people hold, who calls a signal.
/// Gathered every tick from the walkers as they are now: a command between
/// ticks (or households starting walks) may have changed them since the
/// last walkers' tick, and a loaded world has only the walkers to go by,
/// so this is the one way both see the same zebras.
pub(crate) fn prepare(world: &mut World) {
    ensure_net(world);
    gather(world);
}

/// After the cars moved: walkers move (see the module docs).
pub(crate) fn tick(world: &mut World) {
    let tick = world.time.tick;
    if world.time.tick_of_day == 0 {
        let s = &mut world.walking.stats;
        s.walked_yesterday = std::mem::take(&mut s.walked_today);
        s.other_yesterday = std::mem::take(&mut s.other_today);
        s.walked_by_hour_yesterday = std::mem::take(&mut s.walked_by_hour);
        s.other_by_hour_yesterday = std::mem::take(&mut s.other_by_hour);
    }
    if world.walking.walkers.is_empty() {
        return;
    }
    // Crossings people wait at while others are on them (and may cross:
    // not red, not the cars' turn): do cars stand waiting for them? Looked
    // at every `WAIT_CHECK` ticks.
    if tick.is_multiple_of(WAIT_CHECK) {
        for k in 0..world.walking.touched.len() {
            let ci = world.walking.touched[k];
            let st = world.walking.now[ci as usize];
            if st.calling && st.people > 0 && could_cross(world, ci) {
                evaluate(world, ci);
            }
        }
    }
    for ci in std::mem::take(&mut world.cache.walk_waits) {
        if let Some(st) = world.walking.now.get_mut(ci as usize) {
            st.car_waiting = true;
            world.walking.touched.push(ci);
        }
    }
    // People give the cars a turn once one has waited long enough.
    let patience = secs(balance::CAR_PATIENCE_S) as u32;
    if tick.is_multiple_of(WAIT_CHECK) {
        let Walking {
            timers, now, touched, ..
        } = &mut world.walking;
        for &ci in touched.iter() {
            let (t, st) = (&mut timers[ci as usize], &now[ci as usize]);
            if st.car_waiting && st.people > 0 {
                t.car_wait += WAIT_CHECK as u32;
                if t.car_wait >= patience {
                    t.turn_until = tick + secs(balance::CAR_TURN_S);
                    t.car_wait = 0;
                }
            } else if st.evaluated && !st.car_waiting {
                t.car_wait = 0;
            }
        }
    }
    let mut walkers = std::mem::take(&mut world.walking.walkers);
    let mut arrived: Vec<(CitizenId, Vec<CitizenId>)> = Vec::new();
    let mut lost: Vec<CitizenId> = Vec::new();
    for (&id, w) in walkers.iter_mut() {
        // Still on this walk? (Looked at now and then, and on arrival: the
        // citizens are big and far apart in memory.)
        let to = w.to;
        let bench = w.bench;
        let still = |world: &World| {
            bench
                || world.citizens.get(id).is_some_and(|c| {
                    matches!(c.location, Location::Travelling(j) if j.to == to && j.arrive_tick.is_none()
                    && (j.mode == TravelMode::Walking || crate::parking::on_foot(world, id)
                        || crate::transit::on_foot(world, id)))
                })
        };
        if (tick + key_index(id) as u64).is_multiple_of(16) && !still(world) {
            lost.push(id);
            continue;
        }
        let mut step = w.speed * DT;
        // Plain walking along a leg: nothing else to read (back to their
        // own place on the pavement after a kerb, gently).
        if w.state == WalkState::Walking && w.along + step < w.leg_len {
            w.along += step;
            w.walked_m += step;
            // (Only just past a kerb is the offset off their own.)
            if w.along < 3.0 {
                w.ease_offset(base_offset(w.seed), step * 0.5);
            }
            w.update_pose();
            continue;
        }
        loop {
            let leg = w.leg as usize;
            if leg + 1 >= w.route.pts.len() {
                if still(world) && !bench {
                    arrived.push((id, w.party.clone()));
                } else {
                    lost.push(id);
                }
                break;
            }
            if w.state == WalkState::Waiting && !(tick + w.seed as u64).is_multiple_of(WAIT_CHECK) && w.kerb_ticks > 0 {
                w.waited_ticks += 1;
                w.kerb_ticks += 1;
                break;
            }
            if w.state == WalkState::Waiting {
                let go = match w.crossing_index(&world.walking.net) {
                    Some(ci) => {
                        let c = &world.walking.net.crossings[ci as usize];
                        let cross_s = (2.0 * (c.half_width + pavement_m(c.kind))) / w.speed.max(0.3);
                        let go = could_cross(world, ci) && {
                            evaluate(world, ci);
                            may_cross(world, ci, cross_s, w.kerb_ticks)
                        };
                        world.walking.touched.push(ci);
                        let st = &mut world.walking.now[ci as usize];
                        if go {
                            if st.people == 0 {
                                world.walking.timers[ci as usize].group_start = tick;
                            }
                            st.people += 1 + w.party.len() as u16;
                            st.held = [true, true];
                        } else {
                            st.calling = true;
                        }
                        go
                    }
                    // The crossing is gone (a road edit): walk on.
                    None => true,
                };
                if !go {
                    w.waited_ticks += 1;
                    w.kerb_ticks += 1;
                    break;
                }
                w.kerb_ticks = 0;
                w.state = WalkState::Crossing;
            }
            let rem = w.leg_len - w.along;
            if step < rem {
                w.along += step;
                w.walked_m += step;
                break;
            }
            step -= rem.max(0.0);
            w.walked_m += rem.max(0.0);
            w.leg_start_m += w.leg_len;
            w.leg += 1;
            w.along = 0.0;
            w.enter_leg();
            w.state = if w.next_mark == w.leg && (w.leg as usize) + 1 < w.route.pts.len() {
                WalkState::Waiting
            } else {
                WalkState::Walking
            };
        }
        // On a zebra: onto its width (from a place further along the kerb
        // they walk in at an angle).
        if w.state == WalkState::Crossing {
            // (With children beside them, nearer its middle.)
            let edge = if w.party.is_empty() {
                balance::ZEBRA_EDGE_M
            } else {
                balance::ZEBRA_EDGE_M + 0.2
            };
            let room = balance::ZEBRA_WIDTH_M * 0.5 - edge;
            w.ease_offset(w.offset.clamp(-room, room), w.speed * DT * 1.5);
        }
        w.update_pose();
    }
    if tick.is_multiple_of(KERB_SLOT_TICKS) {
        kerb_slots(&mut walkers, &world.walking.net);
    }
    for id in &lost {
        walkers.remove(id);
    }
    for (id, _) in &arrived {
        walkers.remove(id);
    }
    world.walking.walkers = walkers;
    for (id, party) in arrived {
        crate::day::walk_arrived(world, id, &party);
    }
    // (The zebra states are gathered by `prepare` before the cars move,
    // from the walkers as they are then.)
}

/// The places at kerbs are worked out every this many ticks (people walk to
/// theirs at that many ticks' pace).
const KERB_SLOT_TICKS: u64 = 4;

/// People waiting at the same kerb of a crossing stand side by side across
/// its width and in rows behind (those waiting longest at the front), each
/// moving to their place at walking pace; they step onto the zebra from
/// there (`along` below zero: behind the kerb, `offset`: across it).
fn kerb_slots(walkers: &mut Walkers, net: &WalkNet) {
    let mut waiting: Vec<(u32, bool, std::cmp::Reverse<u32>, u32, usize)> = Vec::new();
    for (i, (_, w)) in walkers.list.iter_mut().enumerate() {
        if w.state != WalkState::Waiting {
            continue;
        }
        let Some(ci) = w.crossing_index(net) else { continue };
        let c = &net.crossings[ci as usize];
        let side = geom::dot(w.leg_d, crate::junction::right_of(c.dir)) >= 0.0;
        waiting.push((ci, side, std::cmp::Reverse(w.kerb_ticks), w.seed, i));
    }
    if waiting.is_empty() {
        return;
    }
    waiting.sort_unstable();
    let across = balance::KERB_SLOT_ACROSS;
    let mut k = 0usize;
    for n in 0..waiting.len() {
        if n > 0 && (waiting[n].0, waiting[n].1) != (waiting[n - 1].0, waiting[n - 1].1) {
            k = 0;
        }
        let w = &mut walkers.list[waiting[n].4].1;
        // Left to right across the crossing (so when someone steps off,
        // those behind all move up the same way and never cross paths); up
        // to `KERB_ROWS` rows deep (the pavement), then further along the
        // kerb, alternately either side.
        let row = (k / across) % balance::KERB_ROWS;
        let c = if row % 2 == 1 {
            across - 1 - k % across
        } else {
            k % across
        };
        let col = c as f32 - (across as f32 - 1.0) * 0.5;
        let band = k / (across * balance::KERB_ROWS);
        let side = match band {
            0 => 0.0,
            b if b % 2 == 1 => b.div_ceil(2) as f32,
            b => -((b / 2) as f32),
        };
        let lat = balance::KERB_SLOT_GAP_M * (col + side * across as f32);
        let back = balance::KERB_ROW_M * ((k / across) % balance::KERB_ROWS) as f32;
        let step = w.speed * DT * KERB_SLOT_TICKS as f32;
        w.ease_offset(lat, step);
        w.along = if w.along > -back {
            (w.along - step).max(-back)
        } else {
            (w.along + step).min(-back)
        };
        w.update_pose();
        // A parent's children stand beside them: they take a place too.
        k += 1 + usize::from(!w.party.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_floats_round_trip() {
        for x in [0.0f32, 1.5, 1e6, 3.25] {
            assert_eq!(from_ord(ord(x)), x);
        }
        assert!(ord(1.0) < ord(2.0));
    }

    #[test]
    fn polyline_slices_go_both_ways() {
        let p = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        assert_eq!(poly_slice(&p, 5.0, 15.0), vec![[5.0, 0.0], [10.0, 0.0], [10.0, 5.0]]);
        assert_eq!(poly_slice(&p, 15.0, 5.0), vec![[10.0, 5.0], [10.0, 0.0], [5.0, 0.0]]);
        assert!((poly_len(&p) - 20.0).abs() < 1e-5);
    }
}

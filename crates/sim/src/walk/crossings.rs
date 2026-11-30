//! Crossing rules: when people may step onto a zebra or a signalled crossing, and what cars must do about people on
//! crossings (the answers `drive` asks for).

use super::*;

/// Saved timers of a crossing (people taking turns with the cars).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CrossTimers {
    /// Tick the people now on the zebra started stepping onto it.
    pub group_start: u64,
    /// People let the cars go until this tick.
    pub turn_until: u64,
    /// Ticks a car has stood waiting for the people on it.
    pub car_wait: u32,
}

/// Per crossing, this tick (derived from walkers and cars).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossNow {
    /// People on it or stepping onto it hold each half of the road
    /// (`[side 0, side 1]`: cars driving `b -> a` use side 0).
    pub held: [bool; 2],
    pub people: u16,
    /// A car is over it or cannot stop short of it.
    pub hazard: bool,
    /// Seconds until the next moving car reaches it (infinite: none near;
    /// people without signals wait for a gap, see `may_cross`).
    pub coming: f32,
    /// A car stands waiting for it.
    pub car_waiting: bool,
    /// Someone waits at its kerb.
    pub calling: bool,
    /// Someone is on it, waits at it or reaches its kerb now.
    pub active: bool,
    /// `hazard`, `coming`, `car_waiting` were worked out from the cars.
    pub evaluated: bool,
}

impl Default for CrossNow {
    fn default() -> Self {
        CrossNow {
            held: [false; 2],
            people: 0,
            hazard: false,
            coming: f32::INFINITY,
            car_waiting: false,
            calling: false,
            active: false,
            evaluated: false,
        }
    }
}

/// Who holds which half of which zebra, who calls a signal, from the
/// walkers' places.
pub(super) fn gather(world: &mut World) {
    let Walking {
        walkers,
        net,
        now,
        touched,
        calls,
        ..
    } = &mut world.walking;
    for &ci in touched.iter() {
        if let Some(c) = now.get_mut(ci as usize) {
            *c = CrossNow::default();
        }
    }
    touched.clear();
    calls.clear();
    for (_, w) in walkers.iter_mut() {
        if w.state == WalkState::Walking {
            // About to reach a kerb: that crossing looks at the cars.
            if w.next_mark == w.leg + 1
                && w.leg_len - w.along < 1.0
                && let Some(k) = w.mark_at(w.leg + 1)
                && let Some((ci, _)) = net.crossing(k)
            {
                now[ci as usize].active = true;
                touched.push(ci);
            }
            continue;
        }
        let Some(ci) = w.crossing_index(net) else { continue };
        let c = &net.crossings[ci as usize];
        let st = &mut now[ci as usize];
        st.active = true;
        touched.push(ci);
        match w.state {
            WalkState::Waiting => {
                st.calling = true;
                if let (Some(n), Some(a)) = (c.node, c.arm) {
                    calls.push((key_index(n), a));
                }
            }
            WalkState::Crossing => {
                st.people += 1 + w.party.len() as u16;
                let x = c.lateral(w.pos);
                let plus = geom::dot(w.leg_d, crate::junction::right_of(c.dir)) >= 0.0;
                let slack = if w.party.is_empty() { 0.8 } else { 1.6 };
                let h = c.half_width;
                let (s1, s0) = if plus {
                    (x < h + slack, x < slack)
                } else {
                    (x > -slack, x > -h - slack)
                };
                st.held[1] |= s1;
                st.held[0] |= s0;
            }
            WalkState::Walking => {}
        }
    }
}

/// Signal calls from people waiting: (node slot, arm), sorted.
pub(crate) fn calls(world: &World) -> Vec<(usize, u8)> {
    let mut out = world.walking.calls.clone();
    out.sort_unstable();
    out.dedup();
    out
}

/// Does someone on the zebra across arm `arm` of junction `n` hold the half
/// a car uses that drives on `segment` towards the node (`toward`) or
/// away from it?
pub(crate) fn held_at(walking: &Walking, roads: &crate::RoadNetwork, n: NodeId, arm: u8, toward: bool) -> bool {
    let Some(ci) = walking.net.at_arm(n, arm) else {
        return false;
    };
    let c = &walking.net.crossings[ci as usize];
    let Some(seg) = roads.segments.get(c.key.segment) else {
        return false;
    };
    // Travel `a -> b` uses side 1.
    let forward = if toward { seg.b == n } else { seg.a == n };
    walking
        .now
        .get(ci as usize)
        .is_some_and(|s| s.held[usize::from(forward)])
}

/// Is the zebra across roundabout `n`'s arm `s` held for cars leaving the
/// ring by it (someone on the half they drive on)?
pub(crate) fn ring_exit_held(walking: &Walking, roads: &crate::RoadNetwork, n: NodeId, s: SegmentId) -> bool {
    let Some(seg) = roads.segments.get(s) else {
        return false;
    };
    let at_a = seg.a == n;
    let key = CrossingKey {
        segment: s,
        at: if at_a { 0 } else { 1 },
    };
    let Some((ci, c)) = walking.net.crossing(key) else {
        return false;
    };
    c.ring == Some(n)
        && walking
            .now
            .get(ci as usize)
            .is_some_and(|st| st.held[usize::from(at_a)])
}

/// Must a car about to enter junction `n` from arm `from` wait at its line
/// for people on the zebras it would cross? The crossing it waits for. The
/// zebra of its own arm (just past its stop line) always keeps it there.
/// Without signals the zebra it turns onto (arm `to`) does not: like a
/// driver turning into a side street it pulls into the junction and waits
/// there, short of that zebra, so the cars behind it are not held by people
/// it alone has to let across. At signals (`signal`) it waits at the line:
/// people cross at the start of the green, and a car left in the box when
/// the green ends would hold the next phase. So does a car turning right
/// (the callers pass `signal` for it too): on that tight corner its body
/// sweeps over the end of the zebra by the kerb before its front reaches it.
pub(crate) fn blocks_entry(
    walking: &Walking,
    roads: &crate::RoadNetwork,
    n: NodeId,
    from: u8,
    to: Option<u8>,
    signal: bool,
) -> Option<u32> {
    if held_at(walking, roads, n, from, true) {
        return walking.net.at_arm(n, from);
    }
    if !signal {
        return None;
    }
    to.filter(|&b| held_at(walking, roads, n, b, false))
        .and_then(|b| walking.net.at_arm(n, b))
}

/// The nearest mid-block zebra ahead of `progress` on segment `s` driven
/// `forward`: (near edge in travel metres, far edge, held for this
/// direction).
pub(crate) fn zebra_ahead(
    walking: &Walking,
    s: SegmentId,
    forward: bool,
    len: f32,
    progress: f32,
) -> Option<(f32, f32, bool)> {
    let mids = walking.net.seg_mid.get(key_index(s))?;
    if mids.is_empty() {
        return None;
    }
    let mut best: Option<(f32, f32, bool)> = None;
    for &(from_a, ci) in mids {
        let at = if forward { from_a } else { len - from_a };
        let (near, far) = (at - balance::ZEBRA_WIDTH_M * 0.5, at + balance::ZEBRA_WIDTH_M * 0.5);
        if far < progress - 6.0 || best.is_some_and(|b| near >= b.0) {
            continue;
        }
        let held = walking
            .now
            .get(ci as usize)
            .is_some_and(|st| st.held[usize::from(forward)]);
        if far >= progress - 6.0 {
            best = Some((near, far, held));
        }
    }
    best
}

/// May someone step onto crossing `ci` now? (No car that cannot stop, the
/// signal shows the parallel green, the cars have had their turn.)
/// Neither a red signal for people nor the cars' turn at crossing `ci`.
pub(super) fn could_cross(world: &World, ci: u32) -> bool {
    let c = &world.walking.net.crossings[ci as usize];
    if world.time.tick < world.walking.timers[ci as usize].turn_until {
        return false;
    }
    if let (Some(n), Some(arm)) = (c.node, c.arm)
        && let Some(j) = world.traffic.junction_states.get(n)
        && j.control == JunctionControl::Signal
    {
        return signal_walk(j, arm, 0.0);
    }
    true
}

pub(super) fn may_cross(world: &World, ci: u32, cross_s: f32, waited: u32) -> bool {
    let tick = world.time.tick;
    let st = world.walking.now[ci as usize];
    if st.hazard {
        return false;
    }
    let c = &world.walking.net.crossings[ci as usize];
    let t = world.walking.timers[ci as usize];
    if tick < t.turn_until {
        return false;
    }
    if let (Some(n), Some(arm)) = (c.node, c.arm)
        && let Some(j) = world.traffic.junction_states.get(n)
        && j.control == JunctionControl::Signal
    {
        return signal_walk(j, arm, cross_s);
    }
    // Without signals: wait for a gap in the traffic (for a while), join a
    // group still stepping on, else start a new one.
    // A gap long enough to cross before the next car comes (cars give way
    // to people on the zebra, people do not make them stop if they can
    // help it), for up to `PED_MAIN_PATIENCE_S` on a main road (the major
    // road of a give-way junction, a mid-block crossing), `PED_PATIENCE_S`
    // elsewhere.
    let main = match (c.node, c.arm) {
        (Some(n), Some(arm)) => world
            .traffic
            .junction_states
            .get(n)
            .is_some_and(|j| j.arms.get(arm as usize).is_some_and(|a| a.major) && j.arms.iter().any(|a| !a.major)),
        _ => true,
    };
    let gap = cross_s + 1.0;
    let patience = if main {
        balance::PED_MAIN_PATIENCE_S
    } else {
        balance::PED_PATIENCE_S
    };
    if st.coming < gap && waited < secs(patience) as u32 {
        return false;
    }
    st.people == 0 || tick < t.group_start + secs(balance::PED_GROUP_S) || !st.car_waiting
}

/// At a signal: does the current phase let people cross arm `arm` (it
/// sends no traffic from that arm, is not a protected-left phase, and has
/// green left for the crossing)?
pub fn signal_walk(j: &crate::junction::JunctionState, arm: u8, cross_s: f32) -> bool {
    let Some(plan) = j.plan.as_ref() else {
        return true;
    };
    let Some(phase) = plan.phases.get(j.signal.phase as usize) else {
        return false;
    };
    let el = j.signal.ticks as f32 / TICKS_PER_SECOND as f32;
    // People start in the walk interval at the start of the green (the
    // turning cars have the rest of it).
    j.signal.stage == SignalStage::Green
        && !phase.left_only
        && !phase.arms.contains(&arm)
        && el <= balance::WALK_INTERVAL_S
        && el + cross_s <= phase.max_green_s.max(phase.min_green_s + cross_s)
}

/// Does junction `n`'s signal show people the green across arm `arm` now
/// (renderers: the walk light)? `None` without signals there.
pub fn walk_signal(world: &World, n: NodeId, arm: u8) -> Option<bool> {
    let j = world.traffic.junction_states.get(n)?;
    if j.control != JunctionControl::Signal {
        return None;
    }
    Some(signal_walk(j, arm, 0.0))
}

/// People waiting at a kerb look at the traffic every this many ticks.
pub(super) const WAIT_CHECK: u64 = 4;

pub(super) fn secs(s: f32) -> u64 {
    (s * TICKS_PER_SECOND as f32).round() as u64
}

/// What the cars are doing at crossing `ci` (after they moved this tick):
/// (a car is over it or cannot stop short of it, seconds until the next
/// moving car reaches it, a car stands waiting for the people on it). Looks
/// only at the cars on its road and, at a junction, on the junction's
/// arms and in its box (`Derived::walk_lanes` / `walk_boxed`, filled by
/// the driving step).
pub(super) fn eval_crossing(world: &World, ci: u32) -> (bool, f32, bool) {
    let net = &world.walking.net;
    let roads = &world.roads;
    let states = &world.traffic.junction_states;
    let c = &net.crossings[ci as usize];
    let st = world.walking.now[ci as usize];
    let zw = balance::ZEBRA_WIDTH_M;
    let (mut hazard, mut coming, mut waiting) = (false, f32::INFINITY, false);
    let lanes = &world.cache.walk_lanes;
    let mut check = |v: &crate::Vehicle, l: f32, near: f32, front: f32, rear: f32, half: usize| {
        // A standing car can stop (it sees the people before it moves).
        let sd = if v.speed > balance::WAIT_SPEED {
            v.speed * v.speed / (2.0 * balance::BRAKING) + 2.0 * v.speed * DT + balance::PED_SAFETY_M
        } else {
            0.0
        };
        let over = rear < near + zw && front > near;
        let ahead = near - front;
        let _ = l;
        hazard |= over || (0.0..sd).contains(&ahead);
        waiting |= v.speed < balance::WAIT_SPEED && (-0.5..12.0).contains(&ahead) && st.held[half];
        // Moving cars, a crawling queue right before it, and a car at its
        // line that has just been let into the junction are coming.
        if ahead >= 0.0 && (v.speed > 2.0 || (v.speed > balance::WAIT_SPEED && ahead < 8.0)) {
            coming = coming.min(ahead / v.speed.max(1.0));
        }
        if v.go && v.junction.is_none() && (-0.5..15.0).contains(&ahead) {
            coming = 0.0;
        }
    };
    // Cars on lanes of segment slot `slot`.
    let on = |slot: usize| {
        let lo = lanes.partition_point(|x| (x.0 as usize) < slot);
        lanes[lo..]
            .iter()
            .take_while(move |x| x.0 as usize == slot)
            .map(|x| x.1)
    };
    let empty: &[SegmentId] = &[];
    let arms = c
        .node
        .and_then(|n| roads.nodes.get(n))
        .map_or(empty, |node| node.segments.as_slice());
    let boxed = c.node.map_or(&[][..], |n| {
        let bx = &world.cache.walk_boxed;
        let slot = key_index(n) as u32;
        let lo = bx.partition_point(|x| x.0 < slot);
        let hi = lo + bx[lo..].iter().take_while(|x| x.0 == slot).count();
        &bx[lo..hi]
    });
    // A roundabout's arm zebra: the cars in the ring leaving by its arm.
    if let Some(n) = c.ring {
        let bx = &world.cache.walk_boxed;
        let slot = key_index(n) as u32;
        let lo = bx.partition_point(|x| x.0 < slot);
        let away = usize::from(roads.segments.get(c.key.segment).is_some_and(|x| x.a == n));
        for &(_, id) in bx[lo..].iter().take_while(|x| x.0 == slot) {
            let Some(v) = world.vehicles.get(id) else { continue };
            let Some(jm) = v.junction.filter(|jm| jm.to == c.key.segment) else {
                continue;
            };
            let l = v.class.dims()[0];
            let near = jm.length + balance::RING_ZEBRA_M - zw * 0.5;
            check(v, l, near, jm.distance + l * 0.5, jm.distance - l, away);
        }
    }
    // Every car once: those on its road, on the junction's other arms, in
    // the box.
    let cars = on(key_index(c.key.segment))
        .chain(
            arms.iter()
                .filter(|&&x| x != c.key.segment)
                .flat_map(|&x| on(key_index(x))),
        )
        .chain(boxed.iter().map(|x| x.1));
    for id in cars {
        let Some(v) = world.vehicles.get(id) else { continue };
        let Some(s) = v.segment else { continue };
        let Some(seg) = roads.segments.get(s) else { continue };
        // Its own body length.
        let l = v.class.dims()[0];
        match &v.junction {
            Some(jm) => {
                if c.node != Some(jm.node) {
                    continue;
                }
                let (front, rear) = (jm.distance + l * 0.5, jm.distance - l);
                if jm.from == c.key.segment {
                    let toward = roads.segments.get(jm.from).is_some_and(|x| x.b == jm.node);
                    check(v, l, balance::ZEBRA_INSET_M, front, rear, usize::from(toward));
                }
                if jm.to == c.key.segment {
                    let away = roads.segments.get(jm.to).is_some_and(|x| x.a == jm.node);
                    check(
                        v,
                        l,
                        jm.length - balance::ZEBRA_INSET_M - zw,
                        front,
                        rear,
                        usize::from(away),
                    );
                }
            }
            None => {
                let len = seg.length;
                let (front, rear) = (v.progress + l * 0.5, v.progress - l);
                if s == c.key.segment {
                    let at = if v.forward { c.from_a } else { len - c.from_a };
                    check(v, l, at - zw * 0.5, front, rear, usize::from(v.forward));
                    continue;
                }
                // Approaching the junction: the zebra it turns onto.
                let Some(n) = c.node else { continue };
                let node = if v.forward { seg.b } else { seg.a };
                if node != n || v.route.first() != Some(&c.key.segment) {
                    continue;
                }
                let Some(j) = states.get(node) else { continue };
                let (Some(a), Some(b)) = (j.arm_of(s), j.arm_of(c.key.segment)) else {
                    continue;
                };
                let stop = len - j.arms[a].setback;
                let Some(m) = j.movement(a, v.lane, b) else { continue };
                let lm = j.movements[m].length;
                let away = roads.segments.get(c.key.segment).is_some_and(|x| x.a == node);
                check(
                    v,
                    l,
                    stop + lm - balance::ZEBRA_INSET_M - zw,
                    front,
                    rear,
                    usize::from(away),
                );
            }
        }
    }
    (hazard, coming, waiting)
}

/// [`eval_crossing`] once per crossing and tick.
pub(super) fn evaluate(world: &mut World, ci: u32) {
    if world.walking.now[ci as usize].evaluated {
        return;
    }
    world.walking.touched.push(ci);
    let (h, c, w) = eval_crossing(world, ci);
    let st = &mut world.walking.now[ci as usize];
    st.evaluated = true;
    st.hazard |= h;
    st.coming = st.coming.min(c);
    st.car_waiting |= w;
}

/// Car ticks held by people on zebras so far (see `Derived::walk_holds`):
/// entering at signals, entering elsewhere, in a box, mid-block (people),
/// mid-block (no room beyond), at signals / elsewhere for the zebra turned
/// onto, turning right elsewhere for the zebra turned onto.
pub fn debug_holds(world: &World) -> [u64; 8] {
    world.cache.walk_holds
}

//! How a junction is controlled: major and minor arms, the automatic choice between give-way and signals, the
//! player's setting, and building a junction's state from the road graph (only when its inputs changed).

use super::*;

/// Major arms of a priority junction: the highest-class opposite pair (the
/// straight-through road), or the two highest-class arms. When two pairs
/// are equally good (a crossing of two equal streets) no arm is major and
/// the junction works first come, first served (all-way give-way).
pub(super) fn mark_major(arms: &mut [Arm]) {
    let deg = arms.len();
    if deg < 3 {
        return;
    }
    let mut best: Option<((u8, u8), usize, usize)> = None;
    let mut tie = false;
    for i in 0..deg {
        for j in i + 1..deg {
            let straight = arms[i].opposite == Some(j as u8);
            let key = (arms[i].kind.rank() + arms[j].kind.rank(), u8::from(straight));
            match &best {
                Some(b) if key == b.0 => tie = true,
                Some(b) if key < b.0 => {}
                _ => {
                    best = Some((key, i, j));
                    tie = false;
                }
            }
        }
    }
    for a in arms.iter_mut() {
        a.major = false;
    }
    // Two equally good through roads (a crossing of equal streets): no
    // major road, everyone gives way first come, first served.
    if let Some((_, i, j)) = best.filter(|_| !tie) {
        arms[i].major = true;
        arms[j].major = true;
    }
}

/// Was a junction busy yesterday (auto control signalises it)? Junctions
/// with a major road judge by their minor approaches' busiest minute (the
/// major road flows regardless); all-way junctions by all of them.
/// `was`: busy the day before (a lower bar to stay busy).
pub(crate) fn judge_busy(j: &JunctionState, was: bool) -> bool {
    if j.arms.iter().any(|a| a.major) {
        let bar = if was {
            balance::AUTO_PRIORITY_MINOR_PER_MINUTE
        } else {
            balance::AUTO_SIGNAL_MINOR_PER_MINUTE
        };
        j.minor_peak_yesterday >= bar
    } else {
        let bar = if was {
            balance::AUTO_PRIORITY_PER_MINUTE
        } else {
            balance::AUTO_SIGNAL_PER_MINUTE
        };
        j.peak_minute_yesterday >= bar
    }
}

/// Control `Auto` resolves to.
pub(crate) fn auto_control(arms: &[Arm], busy: bool) -> JunctionControl {
    // Arterials meeting (avenues, the highway): signals. Streets joining
    // or crossing an avenue give way to it until the junction gets busy.
    let arterial = arms.iter().filter(|a| a.kind.rank() >= RoadKind::Avenue.rank()).count();
    let through_pair = arterial == 2
        && arms.iter().enumerate().any(|(i, a)| {
            a.kind.rank() >= RoadKind::Avenue.rank()
                && a.opposite
                    .is_some_and(|o| arms[o as usize].kind.rank() >= RoadKind::Avenue.rank() && o as usize != i)
        });
    // An avenue ending at a crossing of streets has no through road: lights.
    let crossing = arterial == 1 && arms.len() >= 4;
    if busy || arterial >= 3 || (arterial == 2 && !through_pair) || crossing {
        JunctionControl::Signal
    } else {
        JunctionControl::Priority
    }
}

pub(super) fn resolve(setting: JunctionSetting, arms: &[Arm], busy: bool) -> JunctionControl {
    // Nodes with fewer than three arms (bends, curve joins, lane changes)
    // have no signal plan: they are never signalled, however busy.
    if arms.len() < 3 {
        return JunctionControl::Priority;
    }
    match setting {
        JunctionSetting::Auto => auto_control(arms, busy),
        JunctionSetting::Signal => JunctionControl::Signal,
        JunctionSetting::Priority => JunctionControl::Priority,
    }
}

/// What [`build_state`] reads of the roads for node `n`: its position and
/// each of its segments (id, ends, kind, centre line, length) in order. Two
/// equal inputs build the same geometry, conflicts and signal plan.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct JunctionInputs {
    pub(super) pos: [f32; 2],
    pub(super) arms: Vec<(SegmentId, NodeId, NodeId, RoadKind, Curve, f32)>,
}

impl JunctionInputs {
    pub(crate) fn of(roads: &RoadNetwork, n: NodeId) -> JunctionInputs {
        let node = &roads.nodes[n];
        JunctionInputs {
            pos: node.pos,
            arms: node
                .segments
                .iter()
                .map(|&s| {
                    let seg = &roads.segments[s];
                    (s, seg.a, seg.b, seg.kind, seg.curve, seg.length)
                })
                .collect(),
        }
    }

    /// Same as `self` for the roads as they are now (no allocation).
    pub(crate) fn matches(&self, roads: &RoadNetwork, n: NodeId) -> bool {
        let node = &roads.nodes[n];
        node.pos == self.pos
            && node.segments.len() == self.arms.len()
            && node.segments.iter().zip(&self.arms).all(|(&s, a)| {
                let seg = &roads.segments[s];
                *a == (s, seg.a, seg.b, seg.kind, seg.curve, seg.length)
            })
    }
}

/// [`build_state`] for a junction whose inputs ([`JunctionInputs`]) are
/// what `j` was built from: the geometry, conflicts and plan come out the
/// same, so only what a rebuild resets is reset (queues, the control
/// re-resolved). Leaves `j` equal to `build_state(roads, n, Some(&j))`.
/// (Not for a roundabout: its geometry also depends on its neighbours, it
/// is always built again.)
pub(crate) fn rebuild_unchanged(j: &mut JunctionState) {
    let deg = j.arms.len();
    j.control = if deg >= 3 {
        control_under(j, j.setting)
    } else {
        JunctionControl::Priority
    };
    j.queue.clear();
    j.queue.resize(deg, 0);
}

/// Fresh state for node `n`, keeping the setting, busy flag, roundabout
/// and (when the geometry did not change) the signal state of `old`.
/// `states`: the other junctions (a roundabout checks it still fits
/// between its neighbours; one that no longer does becomes an ordinary
/// junction again).
pub(crate) fn build_state(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
    n: NodeId,
    old: Option<&JunctionState>,
) -> JunctionState {
    build_state_with(roads, states, n, old, false)
}

/// [`build_state`] for a junction a save holds: its ring is kept unless its
/// own arms refuse it (`roundabout::fit_saved`).
pub(crate) fn build_saved_state(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
    n: NodeId,
    old: Option<&JunctionState>,
) -> JunctionState {
    build_state_with(roads, states, n, old, true)
}

fn build_state_with(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
    n: NodeId,
    old: Option<&JunctionState>,
    saved: bool,
) -> JunctionState {
    let (mut arms, mut movements) = build_geometry(roads, n);
    mark_major(&mut arms);
    let mut ring = None;
    let mut ring_geom = RingCache::default();
    let fit = if saved {
        crate::roundabout::fit_saved
    } else {
        crate::roundabout::fit
    };
    if let Some(size) = old.and_then(|o| o.ring)
        && let Ok(ring_arms) = fit(roads, states, n, size)
    {
        let prev = old.and_then(|o| o.ring_geom.0.as_ref());
        let (g, ms) = crate::roundabout::build(roads, n, size, ring_arms, &mut arms, prev, true);
        movements = ms;
        ring = Some(size);
        ring_geom = RingCache(Some(g));
    }
    let (conflicts, clear_after) = if ring.is_some() {
        (vec![0; movements.len().min(128)], ClearTable::default())
    } else {
        // The tables (and with the car table the conflicts) are worked out
        // from the movements when first asked for (with the arms that are a
        // pedestrian street's way, #114).
        let ways: Vec<bool> = arms.iter().map(|a| a.kind.pedestrian()).collect();
        let pairs = super::Pairs::due(ways);
        let conflicts = Vec::new();
        let (wait_lanes, wait_limits, makes) = build_wait_limits(&movements, &arms);
        let lane_holds = lane_holds(&wait_lanes, &wait_limits, &makes);
        let sweep_holds = super::sweeps_beyond(&wait_lanes, &wait_limits, &lane_holds, &makes);
        (
            conflicts,
            ClearTable {
                pairs,
                wait_lanes,
                wait_limits,
                lane_holds,
                long_makes: makes,
                sweep_holds,
                ..ClearTable::default()
            },
        )
    };

    let deg = arms.len();
    let setting = old.map_or(JunctionSetting::Auto, |o| o.setting);
    let busy = old.is_some_and(|o| o.busy);
    let control = if ring.is_some() {
        JunctionControl::Roundabout
    } else if deg >= 3 {
        resolve(setting, &arms, busy)
    } else {
        JunctionControl::Priority
    };
    let plan = (deg >= 3 && ring.is_none()).then(|| build_plan(roads, n, &arms, &movements));
    let same_shape = old
        .is_some_and(|o| o.arms.len() == arms.len() && o.arms.iter().zip(&arms).all(|(a, b)| a.segment == b.segment));
    let signal = match old {
        Some(o) if same_shape && o.plan == plan => o.signal,
        _ => fresh_signal(plan.as_ref()),
    };
    let mut state = JunctionState {
        setting,
        control,
        queue: vec![0; deg],
        arms,
        clear_after,
        movements,
        conflicts,
        plan,
        signal,
        entered_minute: old.map_or(0, |o| o.entered_minute),
        peak_minute_today: old.map_or(0, |o| o.peak_minute_today),
        peak_minute_yesterday: old.map_or(0, |o| o.peak_minute_yesterday),
        busy,
        minor_minute: old.map_or(0, |o| o.minor_minute),
        minor_peak_today: old.map_or(0, |o| o.minor_peak_today),
        minor_peak_yesterday: old.map_or(0, |o| o.minor_peak_yesterday),
        clear_at: old.map_or(0, |o| o.clear_at),
        last_served: old.filter(|_| same_shape).map_or(0, |o| o.last_served),
        phase_count: old.filter(|_| same_shape).map_or(0, |o| o.phase_count),
        ring,
        ring_geom,
    };
    state.ensure_index();
    state
}

/// A signal starting on its main through phase.
pub(super) fn fresh_signal(plan: Option<&SignalPlan>) -> SignalState {
    let main = plan.map_or(0, |p| p.main);
    SignalState {
        phase: main,
        next: main,
        ..SignalState::default()
    }
}

/// Change the setting of a junction state and re-resolve its control (a
/// roundabout keeps its control: the setting is what it goes back to).
pub(crate) fn set_setting(j: &mut JunctionState, setting: JunctionSetting) {
    j.setting = setting;
    let c = control_under(j, setting);
    if c != j.control {
        j.control = c;
        j.signal = fresh_signal(j.plan.as_ref());
    }
}

/// Control the junction would have under `setting`.
pub(crate) fn control_under(j: &JunctionState, setting: JunctionSetting) -> JunctionControl {
    if j.ring.is_some() {
        return JunctionControl::Roundabout;
    }
    resolve(setting, &j.arms, j.busy)
}

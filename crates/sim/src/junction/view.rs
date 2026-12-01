//! Read-only answers about junctions for the interface and renderers: control, aspects per arm and movement, stop-
//! line setbacks.

use super::*;

/// Aspect and timing of one approach, for renderers and the interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApproachView {
    pub segment: SegmentId,
    /// Signal head for straight-on and right turns (`None` without
    /// signals).
    pub aspect: Option<Aspect>,
    /// Left-turn arrow (`None` without signals). Green also when the left
    /// turn is permissive (allowed, yielding to oncoming traffic).
    pub left_aspect: Option<Aspect>,
    /// True while the left turn is protected (green arrow, no need to yield).
    pub left_protected: bool,
    /// Estimated seconds until the main aspect changes (`None` while it
    /// rests with nobody else waiting, or without signals).
    pub time_to_change_s: Option<f32>,
    /// Vehicles queued on the approach.
    pub queue: u16,
    /// On the major road (priority junctions; always true for signals).
    pub major: bool,
    /// Stop line distance from the node, metres.
    pub setback: f32,
}

/// One junction as seen by renderers and the interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionView {
    pub node: NodeId,
    pub control: JunctionControl,
    pub setting: JunctionSetting,
    pub approaches: Vec<ApproachView>,
    /// Current phase index and its stage (signals).
    pub phase: Option<(u8, SignalStage)>,
    /// Phases in the plan (signals).
    pub phase_count: u8,
    /// Busiest minute of vehicle time yesterday (vehicles entering).
    pub peak_per_minute: u16,
}

/// State of the junction at node `n`, if it has one (three or more arms,
/// or a roundabout where two roads join).
pub fn junction(world: &World, n: NodeId) -> Option<&JunctionState> {
    world
        .traffic
        .junction_states
        .get(n)
        .filter(|j| j.arms.len() >= 3 || j.ring.is_some())
}

/// Control of the junction at `n` (`None` for nodes with fewer than three
/// arms).
pub fn junction_control(world: &World, n: NodeId) -> Option<JunctionControl> {
    junction(world, n).map(|j| j.control)
}

/// The node at a cell centre, if it is a junction (three or more arms).
pub fn junction_at(world: &World, cell: Cell) -> Option<NodeId> {
    let n = world.roads.node_at(cell.center())?;
    (world.roads.nodes[n].segments.len() >= 3).then_some(n)
}

/// Aspect shown to the straight-on / right-turn traffic arriving at node
/// `n` along segment `approach` (`None` without signals there).
pub fn signal_aspect(world: &World, n: NodeId, approach: SegmentId) -> Option<Aspect> {
    let j = junction(world, n)?;
    let arm = j.arm_of(approach)?;
    approach_aspects(j, arm).0
}

/// Aspect shown to the movement from `from` into `to` at node `n`.
pub fn movement_aspect(world: &World, n: NodeId, from: SegmentId, to: SegmentId) -> Option<Aspect> {
    let j = junction(world, n)?;
    let (a, b) = (j.arm_of(from)?, j.arm_of(to)?);
    let m = j.movement(a, 0, b)?;
    j.movement_aspect(m)
}

/// (main aspect, left aspect, left protected) of an arm.
pub(super) fn arm_has_straight(j: &JunctionState, arm: usize) -> bool {
    j.movements
        .iter()
        .any(|m| m.from_arm as usize == arm && m.turn == Turn::Straight)
}

pub(super) fn approach_aspects(j: &JunctionState, arm: usize) -> (Option<Aspect>, Option<Aspect>, bool) {
    if j.control != JunctionControl::Signal {
        return (None, None, false);
    }
    let mut main: Option<Aspect> = None;
    let mut left: Option<Aspect> = None;
    let mut prot = false;
    let rank = |a: Aspect| match a {
        Aspect::Green => 2,
        Aspect::Yellow => 1,
        Aspect::Red => 0,
    };
    for (i, m) in j.movements.iter().enumerate() {
        if m.from_arm as usize != arm {
            continue;
        }
        let Some(a) = j.movement_aspect(i) else { continue };
        let slot = if matches!(m.turn, Turn::Left | Turn::UTurn) {
            if a != Aspect::Red && j.protected(i) {
                prot = true;
            }
            &mut left
        } else if m.turn == Turn::Right && balance::RIGHT_TURN_OVERLAP && arm_has_straight(j, arm) {
            // The main head follows straight on (a right turn may run
            // beside the other road's left arrow).
            continue;
        } else {
            &mut main
        };
        if slot.is_none_or(|s| rank(a) > rank(s)) {
            *slot = Some(a);
        }
    }
    if main.is_none() {
        main = left;
    }
    if left.is_none() {
        left = main;
    }
    (main, left, prot)
}

/// Everything about one junction for renderers and the interface.
pub fn junction_view(world: &World, n: NodeId) -> Option<JunctionView> {
    let j = junction(world, n)?;
    let signal = j.control == JunctionControl::Signal;
    let approaches = j
        .arms
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let (aspect, left_aspect, left_protected) = approach_aspects(j, i);
            let elsewhere = j.queue.iter().enumerate().any(|(k, &q)| k != i && q > 0);
            ApproachView {
                segment: a.segment,
                aspect,
                left_aspect,
                left_protected,
                time_to_change_s: if signal { time_to_change(j, i, elsewhere) } else { None },
                queue: j.queue.get(i).copied().unwrap_or(0),
                major: signal || a.major,
                setback: a.setback,
            }
        })
        .collect();
    Some(JunctionView {
        node: n,
        control: j.control,
        setting: j.setting,
        approaches,
        phase: signal.then_some((j.signal.phase, j.signal.stage)),
        phase_count: j.plan.as_ref().map_or(0, |p| p.phases.len() as u8),
        peak_per_minute: j.peak_minute_yesterday,
    })
}

/// All junction nodes (three or more arms), in slot order.
pub fn junction_nodes(world: &World) -> impl Iterator<Item = NodeId> + '_ {
    world
        .roads
        .nodes
        .iter()
        .filter(|(_, n)| n.segments.len() >= 3)
        .map(|(id, _)| id)
}

/// Stop line distance from node `n` on segment `s`, metres (0 when the
/// node has no box).
pub fn setback(world: &World, n: NodeId, s: SegmentId) -> f32 {
    world
        .traffic
        .junction_states
        .get(n)
        .and_then(|j| j.arm_of(s).map(|a| j.arms[a].setback))
        .unwrap_or(0.0)
}

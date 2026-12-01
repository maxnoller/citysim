//! Left-turn pockets: where an arm widens for cars waiting to turn, and how long the pocket is.

use super::*;

/// A left-turn pocket: a short lane cut into an avenue's median before a
/// junction, for the cars turning left (or U-turning) there. Cars move
/// into it from the inner lane once past `start_m` and wait at its own
/// stop line, out of the way of the through traffic; a full pocket makes
/// the next left turner wait at its entry in the inner lane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnPocket {
    /// The junction it leads to.
    pub node: NodeId,
    pub segment: SegmentId,
    /// Travel direction it serves (`a -> b` when true).
    pub forward: bool,
    /// Its lane index (`RoadKind::pocket_lane`).
    pub lane: u8,
    /// Where it opens and where its stop line is, metres along the
    /// direction of travel (0 = the node the car came from); its length is
    /// `stop_m - start_m`.
    pub start_m: f32,
    pub stop_m: f32,
    /// Lateral offset of its centre from the centre line, metres to the
    /// right of travel (`RoadKind::lane_offset_m(lane)`), and its half-width.
    pub offset_m: f32,
    pub half_width_m: f32,
}

impl TurnPocket {
    /// `(start, stop)` in metres from the segment's `a` end (for meshing
    /// along the curve `a -> b`).
    pub fn from_a(&self, length: f32) -> (f32, f32) {
        if self.forward {
            (self.start_m, self.stop_m)
        } else {
            (length - self.stop_m, length - self.start_m)
        }
    }
}

/// Does the approach on arm `arm` have a pocket lane (movements from it)?
pub(super) fn has_pocket(j: &JunctionState, arm: usize) -> bool {
    let lanes = j.arms.get(arm).map_or(u8::MAX, |a| a.lanes_in);
    j.movements
        .iter()
        .any(|m| m.from_arm as usize == arm && m.from_lane >= lanes)
}

/// Pocket lengths of segment `s`, `[travel a -> b, travel b -> a]`, metres
/// (0: none): an avenue approach into a junction where it can turn left
/// gets one if the block leaves at least `POCKET_MIN_M` for it.
pub(crate) fn pocket_lengths(
    roads: &RoadNetwork,
    states: &crate::side::SideTable<NodeId, JunctionState>,
    s: SegmentId,
) -> [f32; 2] {
    let Some(seg) = roads.segments.get(s) else {
        return [0.0; 2];
    };
    if seg.kind.pocket_lane().is_none() {
        return [0.0; 2];
    }
    // (wants a pocket, stop line setback, arterial arms) at node `n`.
    let end = |n: NodeId| -> (bool, f32, usize) {
        match states.get(n).and_then(|j| j.arm_of(s).map(|a| (j, a))) {
            Some((j, a)) => (
                j.arms.len() >= 3 && has_pocket(j, a),
                j.arms[a].setback,
                j.arms
                    .iter()
                    .filter(|x| x.kind.rank() >= RoadKind::Avenue.rank())
                    .count(),
            ),
            None => (false, 0.0, 0),
        }
    };
    let (mut want_b, sb_b, rank_b) = end(seg.b);
    let (mut want_a, sb_a, rank_a) = end(seg.a);
    let drivable = seg.length - sb_a - sb_b;
    // Up to `POCKET_LONG_M`; longer, up to `POCKET_MAX_M`, only on a long
    // block (half its drivable length at most).
    let cap = balance::POCKET_MAX_M.min(balance::POCKET_LONG_M.max(drivable * 0.5));
    let fit = |len: f32| -> f32 {
        let len = len.min(cap);
        if len >= balance::POCKET_MIN_M { len } else { 0.0 }
    };
    // Room for one alone: all but the stretch behind the box where
    // nobody changes lanes.
    let alone = fit(drivable - balance::NO_LANE_CHANGE_AFTER_BOX_M - 2.0);
    if want_a && want_b {
        let shared = fit((drivable - balance::POCKET_GAP_M) * 0.5);
        if shared > 0.0 {
            return [shared, shared];
        }
        // No room for both: the busier junction (more arterial arms) gets
        // it, neither when they are alike.
        want_a = rank_a > rank_b;
        want_b = rank_b > rank_a;
    }
    [if want_b { alone } else { 0.0 }, if want_a { alone } else { 0.0 }]
}

/// The turn pocket at the end of segment `s` in direction `forward`, if it
/// has one (renderers: cut the median over `start_m..stop_m`, draw the
/// lane, its arrow and its stop line).
pub fn turn_pocket(world: &World, s: SegmentId, forward: bool) -> Option<TurnPocket> {
    let seg = world.roads.segments.get(s)?;
    let lane = seg.kind.pocket_lane()?;
    let lens = pocket_lengths(&world.roads, &world.traffic.junction_states, s);
    let len = crate::transit::island_pockets(world, s, lens)[usize::from(!forward)];
    if len <= 0.0 {
        return None;
    }
    let node = if forward { seg.b } else { seg.a };
    let stop_m = seg.length - setback(world, node, s);
    Some(TurnPocket {
        node,
        segment: s,
        forward,
        lane,
        start_m: stop_m - len,
        stop_m,
        offset_m: seg.kind.lane_offset_m(lane),
        half_width_m: seg.kind.median_half_width_m(),
    })
}

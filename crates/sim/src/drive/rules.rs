//! The driving rules one car applies: following speed and headway, stopping and turning speeds, the next step of
//! its route and the lanes for it, its place in the queue at a junction (who is in front, their class and gap) and
//! whether there is room beyond.

use super::*;

/// How far before a stop line a waiting vehicle's centre stands: half its
/// body plus `STOP_LINE_M` (the front bumper stays behind the line).
pub fn stop_back_m(class: traffic::VehicleClass) -> f32 {
    class.dims()[0] * 0.5 + balance::STOP_LINE_M
}

/// Bits of a float that sort like the float (`total_cmp` order).
/// A number that orders floats as `f32::total_cmp` does.
pub(super) fn total_order_bits(x: f32) -> u32 {
    let b = x.to_bits() as i32;
    // (`total_cmp`: flip the magnitude of negatives, compare as signed.)
    ((b ^ (((b >> 31) as u32) >> 1) as i32) as u32) ^ 0x8000_0000
}

/// A number that orders vehicle ids as `VehicleId`'s own order does (slot
/// index, then version).
pub(super) fn id_order(id: VehicleId) -> u64 {
    slotmap::Key::data(&id).as_ffi().rotate_left(32)
}

pub(super) fn ordered_bits(x: f32) -> u32 {
    let b = x.to_bits();
    if b >> 31 == 1 { !b } else { b | 0x8000_0000 }
}

/// Speed allowed behind a vehicle whose rear bumper is `bumpers` metres
/// ahead of this one's front: closing to `BUMPER_GAP_M` at the time
/// headway.
pub(super) fn follow_speed(bumpers: f32, headway: f32) -> f32 {
    ((bumpers - balance::BUMPER_GAP_M) / headway).max(0.0)
}

/// Time headway drivers keep on a road of this kind
/// (`balance::FOLLOW_HEADWAY_S`): narrow streets lined with driveways are
/// driven with more distance than avenues.
pub(super) fn headway_of(kind: crate::RoadKind) -> f32 {
    match kind {
        crate::RoadKind::Street | crate::RoadKind::Narrow | crate::RoadKind::Pedestrian => {
            balance::STREET_FOLLOW_HEADWAY_S
        }
        _ => balance::FOLLOW_HEADWAY_S,
    }
}

pub(super) fn stop_speed(d: f32) -> f32 {
    let d = d.max(0.0);
    (2.0 * balance::BRAKING * d).sqrt().min(d / DT)
}

pub(super) fn turn_speed(turn: Turn, exit_limit: f32, class: traffic::VehicleClass) -> f32 {
    match turn {
        Turn::Straight => exit_limit,
        Turn::Right | Turn::Left => balance::JUNCTION_SPEED * class.turn_factor(),
        Turn::UTurn => balance::UTURN_SPEED * class.turn_factor(),
    }
}

/// [`arrival_s`] for the ring's rules.
pub(crate) fn arrival_time(d: f32, v: f32, vmax: f32, a: f32) -> f32 {
    arrival_s(d, v, vmax, a)
}

/// Seconds to cover `d` metres starting at `v` m/s, accelerating at `a` up
/// to `vmax` (a car pulling away in a queue gets there sooner than its
/// speed says).
pub(super) fn arrival_s(d: f32, v: f32, vmax: f32, a: f32) -> f32 {
    let d = d.max(0.0);
    let vmax = vmax.max(v).max(0.1);
    let ta = (vmax - v) / a;
    let da = (v + vmax) * 0.5 * ta;
    if d <= da {
        ((v * v + 2.0 * a * d).sqrt() - v) / a
    } else {
        ta + (d - da) / vmax
    }
}

/// Speed factor of this driver (`1 ± DRIVER_SPEED_VARIATION`).
pub(super) fn driver(seed: u32) -> f32 {
    1.0 + balance::DRIVER_SPEED_VARIATION * ((seed % 1001) as f32 / 500.0 - 1.0)
}

/// The next step of a vehicle's route at the end of its segment.
#[derive(Clone, Copy)]
pub(super) struct Step {
    pub(super) node: NodeId,
    pub(super) to: SegmentId,
    pub(super) to_forward: bool,
}

pub(super) fn next_step(roads: &RoadNetwork, seg_id: SegmentId, forward: bool, route: &[SegmentId]) -> Option<Step> {
    let seg = roads.segments.get(seg_id)?;
    let node = if forward { seg.b } else { seg.a };
    let to = *route.first()?;
    let ns = roads.segments.get(to)?;
    let to_forward = if ns.a == node {
        true
    } else if ns.b == node {
        false
    } else {
        return None;
    };
    Some(Step { node, to, to_forward })
}

/// The turn from arm `a` to arm `b` and the lanes (bit set) drivers make
/// it from (`Movement::preferred`): the turn pocket alone when the
/// approach has one (`pocket`), else the through lanes' preferred ones.
pub(super) fn turn_lanes(j: &JunctionState, a: usize, b: usize, pocket: bool) -> Option<(Turn, u8)> {
    let lanes = j.arms.get(a)?.lanes_in;
    let (mut mask, mut pocket_mask) = (0u8, 0u8);
    let mut turn = None;
    for (_, m) in j.movements_between(a, b) {
        turn = Some(m.turn);
        if !m.preferred || m.from_lane >= 8 {
            continue;
        }
        if m.from_lane >= lanes {
            if pocket {
                pocket_mask |= 1 << m.from_lane;
            }
        } else {
            mask |= 1 << m.from_lane;
        }
    }
    let turn = turn?;
    let mask = if pocket_mask != 0 { pocket_mask } else { mask };
    Some((turn, if mask == 0 { u8::MAX } else { mask }))
}

/// The turn a vehicle makes at the end of its segment and the lanes (bit
/// set) drivers make it from (see [`turn_lanes`]).
pub(super) fn next_turn(
    roads: &RoadNetwork,
    traffic: &TrafficState,
    pockets: &[[f32; 2]],
    v: &traffic::Vehicle,
) -> Option<(Turn, u8)> {
    let s = v.segment?;
    let st = next_step(roads, s, v.forward, &v.route)?;
    let j = traffic.junction_states.get(st.node)?;
    let (a, b) = (j.arm_of(s)?, j.arm_of(st.to)?);
    let pocket = pockets
        .get(key_index(s))
        .is_some_and(|p| p[usize::from(!v.forward)] > 0.0);
    if pocket && v.class.is_lorry() {
        // Lorries turn left from the inner lane (not the pocket).
        let (turn, mask) = turn_lanes(j, a, b, true)?;
        let inner = j.arms[a].lanes_in.saturating_sub(1).min(7);
        return Some((
            turn,
            if mask & !((1u8 << (inner + 1)) - 1) != 0 {
                1 << inner
            } else {
                mask
            },
        ));
    }
    turn_lanes(j, a, b, pocket)
}

/// The front car of a lane, about to reach a junction.
#[derive(Clone, Copy)]
pub(super) struct Front {
    /// Index into the sorted lane list.
    pub(super) idx: usize,
    pub(super) node: NodeId,
    pub(super) arm: u8,
    pub(super) movement: usize,
    pub(super) turn: Turn,
    pub(super) d_line: f32,
    /// Where this vehicle's centre stops before the line (`stop_back_m`,
    /// further where the line is set back: `JunctionState::lane_hold`).
    pub(super) back: f32,
    /// Half its body.
    pub(super) half: f32,
    /// Its class; half its body plus a bumper gap (what it needs behind
    /// the car ahead up to its centre); its body plus a bumper gap (the room
    /// it takes in a queue).
    pub(super) class: traffic::VehicleClass,
    pub(super) room_m: f32,
    pub(super) len_m: f32,
    /// Its junction table tier (`Body::tier`).
    pub(super) tier: u8,
    pub(super) speed: f32,
    pub(super) eta: f32,
    pub(super) wait: u32,
    /// Asked to go last tick (others yield to it).
    pub(super) go_before: bool,
    pub(super) to: SegmentId,
    pub(super) to_forward: bool,
    pub(super) to_lane: u8,
    pub(super) exit_key: usize,
    pub(super) exit_start: f32,
    pub(super) exit_stop: f32,
    /// Allowed to enter (decided this tick).
    pub(super) permit: bool,
    /// Refused only because a conflicting car is still in the box (it goes
    /// as soon as that one is past): cars of lower precedence wait for it.
    pub(super) held_by_box: bool,
    /// Reaches the stop line this tick.
    pub(super) reaches: bool,
    /// Cars in this lane when it is a turn pocket (0 otherwise).
    pub(super) pocket_cars: u16,
    /// A minor-road car let in by courtesy: it has waited
    /// `COURTESY_WAIT_S` at its line and every conflicting car with
    /// priority is creeping (a slow queue lets one in).
    pub(super) courtesy: bool,
    /// Cars the pocket of this approach holds (0 without one).
    pub(super) pocket_room: u16,
}

/// Has the front car come to a stop at its line (all-way stops: it stood
/// there for `STOP_DWELL_S`)?
pub(super) fn at_stop(f: &Front) -> bool {
    f.speed < balance::STOP_SIGN_SPEED
        && f.d_line < f.back + balance::STOP_SIGN_DISTANCE_M
        && f.wait >= (balance::STOP_DWELL_S * crate::TICKS_PER_SECOND as f32) as u32
}

/// Precedence class of a front (higher goes first, lower yields).
pub(super) fn class(j: &JunctionState, f: &Front) -> u8 {
    let left = matches!(f.turn, Turn::Left | Turn::UTurn);
    match j.control {
        JunctionControl::Roundabout => 1,
        JunctionControl::Signal => {
            if j.protected(f.movement) {
                3
            } else {
                1
            }
        }
        JunctionControl::Priority => {
            let major = j.arms.get(f.arm as usize).is_some_and(|a| a.major);
            if !j.arms.iter().any(|a| a.major) {
                // All-way stop: everyone alike.
                return 1;
            }
            if f.courtesy {
                return 3;
            }
            match (major, left) {
                (true, false) => 3,
                (true, true) => 2,
                (false, false) => 1,
                (false, true) => 0,
            }
        }
    }
}

/// Critical gap a car of class `mine` leaves to a conflicting car of
/// class `theirs`, seconds.
pub(super) fn gap_s(j: &JunctionState, mine: u8, theirs: u8) -> f32 {
    if theirs < mine {
        return 0.0;
    }
    match j.control {
        JunctionControl::Signal => balance::PERMISSIVE_GAP_S,
        JunctionControl::Roundabout => balance::GIVE_WAY_GAP_S,
        JunctionControl::Priority if theirs > mine => {
            if mine <= 1 {
                balance::GIVE_WAY_GAP_S
            } else {
                balance::PERMISSIVE_GAP_S
            }
        }
        // Same class: first come, first served.
        JunctionControl::Priority => balance::PERMISSIVE_GAP_S,
    }
}

/// Is there room for the front car `f` beyond the box: behind the last
/// car on its out-lane (and those still in the box heading there)? A
/// moving out-lane counts the room its last car frees by the time this car
/// gets there (a discharging platoon keeps flowing; car following keeps
/// the spacing), as long as the out-lane is long enough for everyone on it
/// (a short block filling up needs the room now).
#[allow(clippy::too_many_arguments)]
pub(super) fn exit_room(
    roads: &RoadNetwork,
    f: &Front,
    movement_len: f32,
    rear: &LaneTable<f32>,
    rear_half: &LaneTable<f32>,
    rear_speed: &LaneTable<f32>,
    on_lane: &LaneTable<u16>,
    inbox: &LaneTable<f32>,
) -> bool {
    let room = rear[f.exit_key] - f.exit_start;
    // Room the cars in the box heading there take (body and bumper gap
    // each), and this one up to its centre at the box edge.
    let ahead = inbox[f.exit_key];
    let need = rear_half[f.exit_key] + ahead + f.room_m;
    let empty = rear[f.exit_key].is_infinite();
    if empty {
        return ahead == 0.0 || roads.segments[f.to].length > need;
    }
    if room >= need {
        return true;
    }
    let v = rear_speed[f.exit_key];
    // Storage left on the out-lane once everyone on it and in the box
    // heading there stands in a queue, and this one too, with a margin: a
    // short block that could fill up needs the room now (a car stuck in the
    // box blocks every crossing movement).
    let long = f.exit_stop - f.exit_start
        > (on_lane[f.exit_key] as f32 + balance::EXIT_STORAGE_MARGIN_CARS) * balance::VEHICLE_SPACING_M + need;
    if v <= balance::WAIT_SPEED || !long {
        return false;
    }
    // Seconds until this car reaches the box exit.
    let t = ((f.d_line + movement_len) / f.speed.max(2.0)).clamp(0.5, balance::EXIT_LOOKAHEAD_S);
    room + v * t >= need
}

/// On a carriageway too narrow for two vehicles side by side (a narrow or
/// pedestrian street: its lane centres closer than two of the widest
/// bodies): may a vehicle `half_w` wide drive onto `to` (`to_forward`), or is
/// an oncoming vehicle on it (or heading onto it) too wide to pass? It waits
/// before the street, as drivers do at a narrowing.
pub(super) fn passes_oncoming(
    roads: &RoadNetwork,
    wide: &LaneTable<f32>,
    to: SegmentId,
    to_forward: bool,
    half_w: f32,
) -> bool {
    let Some(seg) = roads.segments.get(to) else {
        return true;
    };
    let room = 2.0 * seg.kind.lane_offset_m(0);
    let widest = balance::VEHICLE_BODY_M.iter().fold(0.0f32, |a, b| a.max(b[1]));
    if room >= widest {
        return true;
    }
    let other = wide
        .get(key_index(to) * 2 + RoadSegment::dir(!to_forward))
        .copied()
        .unwrap_or(0.0);
    other == 0.0 || other + half_w <= room
}

/// A vehicle let onto `to` (`to_forward`): oncoming ones see it there
/// (`passes_oncoming`).
pub(super) fn claim_way(wide: &mut LaneTable<f32>, to: SegmentId, to_forward: bool, half_w: f32) {
    if let Some(x) = wide.get_mut(key_index(to) * 2 + RoadSegment::dir(to_forward)) {
        *x = x.max(half_w);
    }
}

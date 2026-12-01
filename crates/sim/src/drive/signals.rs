//! Signal controllers: each signalled junction's phase advanced by its arms' demand.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn tick_signals(
    traffic: &mut TrafficState,
    roads: &RoadNetwork,
    fronts: &[Front],
    can_go: &[bool],
    near_cars: &[u16],
    sirens: &[bool],
    boxed: &[(u32, u16, f32, VehicleId)],
    walk_calls: &[(usize, u8)],
    now: u64,
) {
    use crate::junction::ArmDemand;
    let mut per_arm: Vec<ArmDemand> = Vec::new();
    let mut k = 0;
    let mut b = 0;
    for n in roads.nodes.keys() {
        let slot = key_index(n);
        while k < fronts.len() && key_index(fronts[k].node) < slot {
            k += 1;
        }
        while b < boxed.len() && (boxed[b].0 as usize) < slot {
            b += 1;
        }
        let Some(j) = traffic.junction_states.get_mut(n) else {
            continue;
        };
        if j.control != JunctionControl::Signal {
            continue;
        }
        per_arm.clear();
        per_arm.resize(j.arms.len(), ArmDemand::default());
        let mut kk = k;
        while kk < fronts.len() && fronts[kk].node == n {
            let f = &fronts[kk];
            if sirens[kk]
                && let Some(d) = per_arm.get_mut(f.arm as usize)
            {
                d.siren = true;
            }
            if f.d_line <= balance::SIGNAL_DETECT_M
                && can_go[kk]
                && let Some(d) = per_arm.get_mut(f.arm as usize)
            {
                // Within the passage time of the line (or standing at it):
                // holds a green that serves it.
                let near = f.eta <= balance::SIGNAL_PASSAGE_S || f.d_line < f.back + balance::STOP_SIGN_DISTANCE_M;
                if matches!(f.turn, Turn::Left | Turn::UTurn) {
                    // The protected left phase is called by a left turner
                    // stuck at the line (it found no gap) and, from a turn
                    // pocket, only once the pocket fills up (the others go
                    // permissively through the green and clear out at its
                    // end).
                    if f.speed < balance::STOP_SIGN_SPEED
                        && f.d_line < f.back + balance::STOP_SIGN_DISTANCE_M
                        && (f.pocket_cars == 0 || f.pocket_cars >= balance::POCKET_CALL_CARS)
                    {
                        d.left = true;
                    }
                    d.through_left = true;
                    d.hold_left |= near;
                    d.pocket = d.pocket.max(f.pocket_cars);
                    d.pocket_full |= f.pocket_cars > 0 && f.pocket_cars + 1 >= f.pocket_room;
                } else {
                    d.through = true;
                    d.hold_through |= near;
                    d.near = d.near.saturating_add(near_cars[kk]);
                    d.tram |= f.class.is_tram();
                }
                d.discharging |= near && f.speed < balance::SIGNAL_DISCHARGE_SPEED;
                d.wait_s = d.wait_s.max(f.wait as f32 / crate::TICKS_PER_SECOND as f32);
            }
            kk += 1;
        }
        let w0 = walk_calls.partition_point(|c| c.0 < slot);
        for &(_, arm) in walk_calls[w0..].iter().take_while(|c| c.0 == slot) {
            if let Some(d) = per_arm.get_mut(arm as usize) {
                d.walk_call = true;
            }
        }
        let box_clear = !(b < boxed.len() && boxed[b].0 as usize == slot);
        crate::junction::tick_signal(j, &per_arm, now, box_clear);
    }
}

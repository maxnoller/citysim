//! The junction tool: control settings and roundabouts, previewed on the frame and sent with undo.

use super::*;

/// What a roundabout preview was made for: the junction, the size, and the world (its generation, versions and
/// money, `world_key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingKey {
    pub node: NodeId,
    pub size: citysim_sim::RoundaboutSize,
    pub world: WorldKey,
}

/// A click of the junction tool on `node`: a roundabout of the brush's
/// size, or a control setting (taking a roundabout away). The commands go
/// out as one plan; returns the message and the undo record.
pub(super) fn junction_click(
    world: &World,
    node: NodeId,
    opts: &ToolOptions,
    out: &mut MessageWriter<SimCommand>,
) -> (Toast, Option<UndoRecord>) {
    let Some(j) = citysim_sim::junction::junction(world, node) else {
        return (Toast::new(ToastKind::Error, "Not a junction"), None);
    };
    let (ring_before, setting_before) = (j.ring, j.setting);
    let mut cmds: Vec<Command> = Vec::new();
    let text: String = match opts.ring_brush {
        Some(size) => {
            cmds.push(Command::SetRoundabout { node, size: Some(size) });
            format!("{} built", crate::ui::context::ring_name(size))
        }
        None => {
            let next = opts.junction_brush.unwrap_or_else(|| {
                if ring_before.is_some() {
                    setting_before
                } else {
                    crate::ui::context::next_setting(setting_before)
                }
            });
            if ring_before.is_some() {
                cmds.push(Command::SetRoundabout { node, size: None });
            }
            if next != setting_before || ring_before.is_none() {
                cmds.push(Command::SetNodeControl { node, control: next });
            }
            match (ring_before.is_some(), next) {
                (true, JunctionSetting::Auto) => "Roundabout taken away: an ordinary junction again".into(),
                (true, s) => format!(
                    "Roundabout taken away: {}",
                    crate::ui::context::setting_name(s).to_lowercase()
                ),
                (false, JunctionSetting::Auto) => "Junction back to automatic".into(),
                (false, s) => format!("Junction set to {}", crate::ui::context::setting_name(s).to_lowercase()),
            }
        }
    };
    // Check the plan and record what undo needs. Each command is checked on
    // the world as it is: a setting after taking a ring away is checked the
    // same either way (the node stays a junction), so no copy is needed.
    let mut buildings = Vec::new();
    let mut zones: Vec<([f32; 2], Zone)> = Vec::new();
    let mut paid: Vec<(u64, i64)> = Vec::new();
    for cmd in &cmds {
        match world.preview(cmd) {
            Ok(p) => {
                buildings.extend(p.buildings.iter().filter_map(|&b| world.building_record(b)));
                zones.extend(
                    p.zone_cells
                        .iter()
                        .filter_map(|&c| Some((world.zoning.cell_center(c)?, world.zoning.cell(c)?.zone?))),
                );
                if p.road_cost > 0 {
                    paid.push((world.time.tick, p.road_cost));
                }
            }
            Err(e) => return (Toast::new(ToastKind::Error, crate::ui::context::error_text(&e)), None),
        }
    }
    for cmd in cmds {
        out.write(SimCommand(cmd));
    }
    let label = match (opts.ring_brush, ring_before) {
        (Some(_), _) => "roundabout".to_string(),
        (None, Some(_)) => "roundabout's removal".to_string(),
        (None, None) => "junction change".to_string(),
    };
    // The roads' toast for what was taken down (a warning for a large loss).
    let toast = road_toast(&buildings, &text).unwrap_or_else(|| Toast::new(ToastKind::Info, text));
    (
        toast,
        Some(UndoRecord::Junction {
            label,
            node,
            ring: ring_before,
            setting: setting_before,
            buildings,
            zones,
            paid,
        }),
    )
}

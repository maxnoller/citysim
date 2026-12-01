//! Keys and the pointer: tool and mode keys, where the pointer is on the ground and what it snaps to.

use super::*;

/// Ctrl held, or pressed / released this frame (a fast Ctrl+Z can press
/// and release both keys within one slow frame).
pub fn ctrl(keys: &ButtonInput<KeyCode>) -> bool {
    let k = [KeyCode::ControlLeft, KeyCode::ControlRight];
    keys.any_pressed(k) || keys.any_just_pressed(k) || keys.any_just_released(k)
}

pub(super) fn alt(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
}

/// Next mode of the current tool (Tab).
pub fn next_mode(tool: ActiveTool, modes: ToolModes) -> ToolModes {
    let mut m = modes;
    match tool {
        ActiveTool::Road => {
            m.road = match modes.road {
                RoadMode::Straight => RoadMode::Curve,
                RoadMode::Curve => RoadMode::Continuous,
                RoadMode::Continuous => RoadMode::Grid,
                RoadMode::Grid => RoadMode::Upgrade,
                RoadMode::Upgrade => RoadMode::Junction,
                RoadMode::Junction => RoadMode::Straight,
            }
        }
        ActiveTool::Zone(_) => {
            m.zone = match modes.zone {
                ZoneMode::Paint => ZoneMode::Frontage,
                ZoneMode::Frontage => ZoneMode::Fill,
                ZoneMode::Fill => ZoneMode::Marquee,
                ZoneMode::Marquee => ZoneMode::Paint,
            }
        }
        ActiveTool::Bulldoze => {
            m.bulldoze = match modes.bulldoze {
                BulldozeMode::Road => BulldozeMode::Area,
                BulldozeMode::Area => BulldozeMode::Road,
            }
        }
        ActiveTool::Inspect | ActiveTool::Place(_) | ActiveTool::Line | ActiveTool::Track => {}
    }
    m
}

pub fn shape_of(mode: RoadMode) -> Option<Shape> {
    match mode {
        RoadMode::Straight => Some(Shape::Straight),
        RoadMode::Curve => Some(Shape::Curve),
        RoadMode::Continuous => Some(Shape::Continuous),
        RoadMode::Grid => Some(Shape::Grid),
        _ => None,
    }
}

pub fn road_kind(kind: RoadChoice) -> RoadKind {
    match kind {
        RoadChoice::Street => RoadKind::Street,
        RoadChoice::Avenue => RoadKind::Avenue,
        RoadChoice::Narrow => RoadKind::Narrow,
        RoadChoice::Pedestrian => RoadKind::Pedestrian,
        RoadChoice::Highway => RoadKind::Highway,
        RoadChoice::Ramp => RoadKind::Ramp,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tool_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut tool: ResMut<ActiveTool>,
    mut modes: ResMut<ToolModes>,
    mut kind: ResMut<RoadChoice>,
    mut state: ResMut<ToolState>,
    mut opts: ResMut<ToolOptions>,
    mut ui: ResMut<UiState>,
) {
    if !ui.menu_open && !ctrl(&keys) {
        let drawing = *tool == ActiveTool::Road && modes.road != RoadMode::Junction;
        let placing = matches!(*tool, ActiveTool::Place(_));
        let new = if keys.just_pressed(KeyCode::KeyI) {
            Some(ActiveTool::Inspect)
        } else if keys.just_pressed(KeyCode::KeyR) && placing {
            // Turn the building to the next road side.
            opts.place_turn = opts.place_turn.wrapping_add(1);
            None
        } else if keys.just_pressed(KeyCode::KeyV) {
            Some(if placing {
                ActiveTool::Inspect
            } else {
                ActiveTool::Place(ui.last_facility)
            })
        } else if keys.just_pressed(KeyCode::KeyR) {
            if drawing {
                kind.set_if_neq(match *kind {
                    RoadChoice::Narrow => RoadChoice::Street,
                    RoadChoice::Street => RoadChoice::Avenue,
                    RoadChoice::Avenue => RoadChoice::Pedestrian,
                    RoadChoice::Pedestrian | RoadChoice::Highway | RoadChoice::Ramp => RoadChoice::Narrow,
                });
            } else if *tool == ActiveTool::Road {
                modes.road = RoadMode::Straight;
            }
            Some(ActiveTool::Road)
        } else if keys.just_pressed(KeyCode::KeyJ) {
            modes.road = RoadMode::Junction;
            Some(ActiveTool::Road)
        } else if keys.just_pressed(KeyCode::KeyB) {
            // A switch: on from any tool, off back to it.
            let mut t = *tool;
            crate::ui::controls::toggle_demolish(&mut t, &mut ui);
            Some(t)
        } else if keys.just_pressed(KeyCode::KeyZ) {
            Some(ActiveTool::Zone(match *tool {
                ActiveTool::Zone(Some(Zone::Houses)) => Some(Zone::Residential),
                ActiveTool::Zone(Some(Zone::Residential)) => Some(Zone::Mixed),
                ActiveTool::Zone(Some(Zone::Mixed)) => Some(Zone::Commercial),
                ActiveTool::Zone(Some(Zone::Commercial)) => Some(Zone::Industrial),
                ActiveTool::Zone(Some(Zone::Industrial)) => Some(Zone::Square),
                ActiveTool::Zone(Some(Zone::Square)) => None,
                ActiveTool::Zone(None) => Some(Zone::Houses),
                _ => ui.last_zone,
            }))
        } else {
            None
        };
        if let Some(t) = new {
            tool.set_if_neq(t);
        }
        if keys.just_pressed(KeyCode::Tab) {
            let m = next_mode(*tool, *modes);
            modes.set_if_neq(m);
        }
        if *tool == ActiveTool::Road && modes.road == RoadMode::Grid {
            if keys.just_pressed(KeyCode::BracketRight) {
                opts.step_block(1);
            }
            if keys.just_pressed(KeyCode::BracketLeft) {
                opts.step_block(-1);
            }
        }
    }
    // Any tool or mode change (keys, buttons, scripts) drops the action.
    if tool.is_changed() || modes.is_changed() {
        state.reset();
        if let ActiveTool::Zone(z) = *tool {
            ui.last_zone = z;
        }
        if let ActiveTool::Place(f) = *tool {
            ui.last_facility = f;
            opts.service_group = f.spec().group;
        }
    }
    let block_m = opts.block_m();
    if let Some(shape) = shape_of(modes.road).filter(|_| *tool == ActiveTool::Road)
        && (state.draft.shape != shape && state.draft.is_empty() || state.draft.block_m != block_m)
    {
        state.draft.shape = shape;
        state.draft.block_m = block_m;
    }
}

/// Ground point (sim metres) under a window position.
pub(super) fn ground_at(camera: &Camera, cam_tf: &GlobalTransform, pos: Vec2) -> Option<[f32; 2]> {
    let ray = camera.viewport_to_world(cam_tf, pos).ok()?;
    let hit = ray.plane_intersection_point(Vec3::ZERO, InfinitePlane3d::new(Vec3::Y))?;
    Some(crate::shared::world_to_sim(hit))
}

/// The anchor snapping measures from: the draft's last point, and for the
/// first piece started on a road, that road's direction.
pub(super) fn anchor_of(world: &World, state: &ToolState) -> Option<Anchor> {
    let a = state.draft.anchor()?;
    if a.dir.is_some() {
        return Some(a);
    }
    let towards = state.cursor.map(|c| [c[0] - a.pos[0], c[1] - a.pos[1]]);
    let dir = fsnap::on_net(world, a.pos, 0.5, 0.3).and_then(|on| fsnap::direction_at(world, on, towards));
    Some(Anchor { pos: a.pos, dir })
}

/// The snapping rules for the next point of the road being drawn.
pub(super) fn snap_options(state: &ToolState, opts: &ToolOptions) -> fsnap::SnapOptions {
    let mut o = opts.snapping(state.snap_off);
    // A curve's end is where it is clicked: whole cells along the leg from the corner would move it up to half a
    // cell past the click, and the road it was meant to meet would not be met (#84).
    if state.draft.shape == Shape::Curve && state.draft.points.len() == 2 {
        o.lengths = false;
    }
    o
}

#[allow(clippy::too_many_arguments)]
pub(super) fn track_pointer(
    hovered: Res<HoveredCell>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Query<&Window, With<PrimaryWindow>>,
    script: Res<ScriptPointer>,
    cameras: Query<(&Camera, &GlobalTransform), With<WorldCamera>>,
    tool: Res<ActiveTool>,
    modes: Res<ToolModes>,
    opts: Res<ToolOptions>,
    sim: Res<SimWorld>,
    mut state: ResMut<ToolState>,
) {
    state.on_map = hovered.0.is_some();
    if hovered.0.is_some() {
        if let Some(pos) = script.position(window.single().ok())
            && let Ok((cam, tf)) = cameras.single()
            && let Some(p) = ground_at(cam, tf, pos)
        {
            state.cursor = Some(p);
            if let Some(q) = ground_at(cam, tf, pos + Vec2::new(SNAP_PX, 0.0)) {
                state.radius = dist(p, q).clamp(3.0, 60.0);
            }
        } else if let Some(c) = hovered.0 {
            // No camera (ui-only build): the cell centre.
            state.cursor = Some(c.center());
            state.radius = 10.0;
        }
    }
    state.snap_off = alt(&keys);
    let snapping = *tool == ActiveTool::Road && modes.road.draws();
    let (Some(cursor), true) = (state.cursor, snapping && (state.on_map || state.busy())) else {
        state.live = None;
        return;
    };
    let w = &sim.world;
    let o = snap_options(&state, &opts);
    let grid_depth = modes.road == RoadMode::Grid && state.draft.points.len() == 2;
    let live = if grid_depth {
        // The grid's depth: across its first side, in whole blocks.
        Snapped::free(cursor)
    } else {
        fsnap::snap(w, anchor_of(w, &state), cursor, state.radius, &o)
    };
    state.live = Some(live);
}

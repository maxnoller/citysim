//! Publishing what the tools show to the shared contract: the curve tool view, the tool preview, snapping feedback,
//! highlights.

use super::*;

/// The curve tool view of the current plan.
pub(super) fn curve_view(state: &ToolState, now: f32) -> CurveToolView {
    let plan = &state.plan;
    let live = state
        .live
        .as_ref()
        .map(|s| s.point)
        .filter(|_| state.on_map || state.busy());
    match &plan.pending {
        Pending::Road { curves, kind, .. } => {
            let mut refused = Vec::new();
            let mut error_at = None;
            for s in &plan.eval.steps {
                if let Err(e) = &s.result {
                    let curve = plan.pending.ops().get(s.op).and_then(plan::road_curve);
                    refused.extend(curve);
                    if error_at.is_none() {
                        error_at = e.at().or(curve.map(|c| c.end()));
                    }
                }
            }
            let tightest = crate::ui::shapes::tightest(curves).map(|(p, c, r, _)| (p, c, r, r < kind.min_radius_m()));
            CurveToolView {
                active: true,
                kind: Some(*kind),
                pieces: plan.pieces.clone(),
                refused,
                error_at,
                points: state.draft.control_points(live),
                handles: state.draft.handles(live),
                tightest,
                snap: None,
                guides: Vec::new(),
                nodes: plan.nodes.clone(),
                stale: state.dimmed(now),
            }
        }
        Pending::Upgrade { kind, ops, .. } => {
            let mut pieces = plan.pieces.clone();
            if pieces.is_empty() {
                pieces = ops
                    .iter()
                    .filter_map(|op| match op {
                        Op::Kind(c, _) => Some((*c, PieceChange::Upgrade)),
                        _ => None,
                    })
                    .collect();
            }
            let refused = plan
                .eval
                .steps
                .iter()
                .filter(|s| s.result.is_err())
                .filter_map(|s| match plan.pending.ops().get(s.op) {
                    Some(Op::Kind(c, _)) => Some(*c),
                    _ => None,
                })
                .collect();
            CurveToolView {
                active: !pieces.is_empty(),
                kind: Some(*kind),
                pieces,
                refused,
                error_at: plan.error().and_then(|e| e.at()),
                stale: state.dimmed(now),
                ..default()
            }
        }
        _ => CurveToolView::default(),
    }
}

pub(super) type HoverKey = (Option<(i32, i32)>, (u64, u64, u64), u64);

/// Inspect selection (pinned by a click) lives in `WorldHighlight::selected`.
#[allow(clippy::too_many_arguments)]
pub(super) fn publish(
    time: Res<Time<Real>>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    over_ui: Res<PointerOverUi>,
    (tool, modes, kind): (Res<ActiveTool>, Res<ToolModes>, Res<RoadChoice>),
    opts: Res<ToolOptions>,
    sim: Res<SimWorld>,
    ui: Res<UiState>,
    mut state: ResMut<ToolState>,
    (mut preview, mut curve, mut snapfb, mut highlight): (
        ResMut<ToolPreview>,
        ResMut<CurveToolView>,
        ResMut<SnapFeedback>,
        ResMut<WorldHighlight>,
    ),
    mut last_view: Local<CurveToolView>,
    mut hover: Local<(Option<HoverKey>, Option<WorldTarget>)>,
) {
    let state = state.as_mut();
    let w = &sim.world;
    if ui.menu_open {
        preview.set_if_neq(ToolPreview::default());
        snapfb.set_if_neq(SnapFeedback::default());
        if *last_view != CurveToolView::default() {
            *last_view = CurveToolView::default();
            curve.set_if_neq(CurveToolView::default());
        }
        return;
    }
    // The action waiting to be sent shows its own plan.
    let p = match state.job_pending() {
        Some(p) => p.clone(),
        None => pending(*tool, *modes, *kind, &opts, state, w),
    };
    let now = time.elapsed_secs();
    refresh_plan(state, &sim, p, now);
    // The free-form road (written only when it changes, so gfx's own
    // sample states survive while no road is drawn).
    let view = curve_view(state, now);
    if *last_view != view {
        *last_view = view.clone();
        curve.set_if_neq(view);
    }
    let plan = &state.plan;
    let mut tp = ToolPreview::default();
    let error = plan.error().cloned();
    let mut doomed_roads = Vec::new();
    let mut doomed_buildings = Vec::new();
    let mut shortened_lots = Vec::new();
    let mut stretch_hl: Option<Vec<[f32; 2]>> = None;
    match &plan.pending {
        Pending::None => {}
        Pending::Line { .. } => {
            tp.cost = plan.eval.cost;
            tp.error = error;
        }
        Pending::Road { .. } | Pending::Upgrade { .. } => {
            tp.kind = PreviewKind::Road;
            tp.error = error;
            tp.cost = plan.eval.cost;
            // The grown buildings the road takes down, marked as the
            // bulldozer marks them (none while any piece is refused).
            doomed_buildings = plan.eval.doomed();
            shortened_lots = plan
                .eval
                .doomed_lots()
                .into_iter()
                .map(|(b, fp)| (b, fp.corners()))
                .collect();
            if let Pending::Upgrade { stretch, .. } = &plan.pending {
                stretch_hl = Some(stretch.clone());
            }
        }
        Pending::Zone {
            zone, area, stretch, ..
        } => {
            tp.kind = PreviewKind::Zone(*zone);
            tp.zone_cells = plan.eval.zone_cells();
            tp.area = *area;
            if !stretch.is_empty() {
                stretch_hl = Some(stretch.clone());
            }
        }
        Pending::Place {
            facility,
            ghost,
            blocking,
            ..
        } => {
            tp.kind = PreviewKind::Place(*facility);
            tp.cost = plan.eval.cost;
            tp.error = error.clone();
            tp.placing = ghost.map(|footprint| crate::shared::PlaceGhost {
                facility: *facility,
                footprint,
                ok: error.is_none(),
            });
            doomed_buildings = blocking.clone();
        }
        Pending::Bulldoze { area, stretch, .. } => {
            tp.kind = PreviewKind::Bulldoze;
            tp.area = *area;
            tp.cost = plan.eval.cost;
            tp.error = error;
            doomed_roads = plan.eval.removed();
            doomed_buildings = plan.eval.doomed();
            if !stretch.is_empty() && doomed_roads.is_empty() {
                stretch_hl = Some(stretch.clone());
            }
        }
    }
    let fb = match &state.live {
        Some(s) if state.on_map || state.busy() => SnapFeedback {
            point: Some(s.point),
            target: s.target,
            matched: s.matched.clone(),
            guides: s.guides.clone(),
            suspended: state.snap_off,
        },
        _ => SnapFeedback::default(),
    };
    snapfb.set_if_neq(fb);

    // Hover / selection highlight.
    let wants_hover = match *tool {
        ActiveTool::Inspect => true,
        ActiveTool::Road => modes.road == RoadMode::Junction,
        _ => false,
    };
    let cursor = state.cursor.filter(|_| wants_hover && state.on_map && !over_ui.0);
    // Cars move: with Inspect, pick again every tick.
    let key = (
        cursor.map(|c| ((c[0] * 2.0) as i32, (c[1] * 2.0) as i32)),
        (sim.generation, w.versions.roads, w.versions.buildings),
        if *tool == ActiveTool::Inspect { w.time.tick } else { 0 },
    );
    if hover.0 != Some(key) {
        hover.0 = Some(key);
        hover.1 = cursor.and_then(|c| match *tool {
            ActiveTool::Inspect => target_at(w, c, state.radius),
            _ => node_near(w, c, state.radius.max(8.0), true).map(|(node, pos)| WorldTarget::Junction { node, pos }),
        });
    }
    // The junction tool with a roundabout size: the ring it would build.
    state.ring_preview = None;
    if *tool == ActiveTool::Road
        && modes.road == RoadMode::Junction
        && let Some(size) = opts.ring_brush
        && let Some(WorldTarget::Junction { node, .. }) = &hover.1
    {
        let key = RingKey {
            node: *node,
            size,
            world: world_key(&sim),
        };
        if state.ring_cache.as_ref().is_none_or(|c| c.0 != key) {
            state.ring_cache = Some((
                key,
                w.preview(&Command::SetRoundabout {
                    node: *node,
                    size: Some(size),
                }),
            ));
        }
        if let Some((_, res)) = state.ring_cache.as_ref() {
            tp.roundabout = Some((*node, size));
            match res {
                Ok(p) => {
                    tp.cost = p.cost;
                    doomed_buildings = p.buildings.clone();
                }
                Err(e) => tp.error = Some(e.clone()),
            }
        }
        state.ring_preview = state.ring_cache.clone();
    }
    preview.set_if_neq(tp);
    let mut hl = WorldHighlight {
        hovered: hover.1.clone(),
        selected: highlight.selected.clone(),
        doomed_buildings,
        doomed_roads,
        shortened_lots,
    };
    if let Some(points) = stretch_hl.filter(|p| p.len() >= 2) {
        hl.hovered = Some(WorldTarget::Road(RoadStretch {
            segments: Vec::new(),
            points,
        }));
    }
    if let Pending::Bulldoze { building: Some(b), .. } = &plan.pending {
        hl.hovered = Some(WorldTarget::Building(*b));
    }
    // Inspect: a click pins what is under the cursor (or clears it).
    if *tool == ActiveTool::Inspect {
        if mouse.just_pressed(MouseButton::Left) && !over_ui.0 && state.on_map {
            hl.selected = hover.1.clone();
        }
        if keys.just_pressed(KeyCode::Escape) {
            hl.selected = None;
        }
    }
    // A pinned thing that no longer exists is dropped.
    hl.selected = hl.selected.filter(|t| target_exists(w, t));
    highlight.set_if_neq(hl);
}

/// The line tool's view for gfx (only when it changes).
pub(super) fn publish_line(
    tool: Res<ActiveTool>,
    state: Res<ToolState>,
    ui: Res<UiState>,
    mut view: ResMut<crate::shared::LineToolView>,
) {
    let on = matches!(*tool, ActiveTool::Line | ActiveTool::Track) && !ui.menu_open;
    let v = line_view(&state, on, *tool == ActiveTool::Track);
    view.set_if_neq(v);
}

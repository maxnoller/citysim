//! The line tool (`ActiveTool::Line`): click stops along the roads (Shift: a point the line passes without
//! stopping); the line as it would run is checked on the planner thread and drawn (`LineToolView`) with what it
//! costs or why a road cannot be used. Click a point again to take it out, drag one to move it, click on the way
//! between two points to put one in there; Enter or a double-click builds the line (or the edited one's new route),
//! Backspace drops the last point, Esc drops them all. The drawer's switches choose a loop or there and back, bays
//! at new stops, and buses or trams for a new line.
//!
//! The track tool (`ActiveTool::Track`) is the same drawing: the points are places on the roads, the track follows
//! the roads between them (`TransitCommand::LayTrack`), as the drawer's switch says (in the street, a reserved
//! strip on avenues, or lifted).

use citysim_sim::transit::{Fleet, PointRef, StopRef, TransitCommand};
use citysim_sim::{LineId, StopId};

use super::*;

/// How close a click is to a point (or a stop) to mean it, metres (at least: the snap radius counts too).
const NEAR_M: f32 = 12.0;

/// A point of the line being drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawPoint {
    pub pos: [f32; 2],
    /// A point passed without stopping.
    pub via: bool,
    /// An existing stop.
    pub stop: Option<StopId>,
}

/// The line being drawn or changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineDraw {
    /// The line being changed (`None`: a new one).
    pub line: Option<LineId>,
    pub points: Vec<DrawPoint>,
    /// The point being dragged.
    pub drag: Option<usize>,
}

impl LineDraw {
    /// Start changing `line`'s route from its points.
    pub fn of(world: &World, line: LineId) -> LineDraw {
        let Some(l) = world.transit.lines.get(line) else {
            return LineDraw::default();
        };
        let points = l
            .points
            .iter()
            .filter_map(|p| match *p {
                citysim_sim::transit::LinePoint::Stop(s) => world.transit.stops.get(s).map(|st| DrawPoint {
                    pos: st.pos,
                    via: false,
                    stop: Some(s),
                }),
                citysim_sim::transit::LinePoint::Via(v) => Some(DrawPoint {
                    pos: v,
                    via: true,
                    stop: None,
                }),
            })
            .collect();
        LineDraw {
            line: Some(line),
            points,
            drag: None,
        }
    }

    fn near(&self, p: [f32; 2], r: f32) -> Option<usize> {
        self.points
            .iter()
            .enumerate()
            .filter(|(_, q)| dist(q.pos, p) <= r)
            .min_by(|a, b| dist(a.1.pos, p).total_cmp(&dist(b.1.pos, p)))
            .map(|(i, _)| i)
    }

    /// Where a point at `p` goes in: after the point whose way to the next passes nearest (within `r`), else at
    /// the end.
    fn insert_at(&self, p: [f32; 2], r: f32) -> usize {
        let mut best: Option<(f32, usize)> = None;
        for i in 0..self.points.len().saturating_sub(1) {
            let (a, b) = (self.points[i].pos, self.points[i + 1].pos);
            let ab = sub(b, a);
            let len2 = dot(ab, ab).max(1e-6);
            let t = (dot(sub(p, a), ab) / len2).clamp(0.0, 1.0);
            let d = dist(add(a, mul(ab, t)), p);
            if d <= r && best.is_none_or(|x| d < x.0) {
                best = Some((d, i + 1));
            }
        }
        best.map_or(self.points.len(), |b| b.1)
    }
}

/// The point the pointer means: an existing stop near it, else a new stop (or a via point) there.
fn point_at(world: &World, p: [f32; 2], via: bool, r: f32) -> DrawPoint {
    if !via {
        let near = world
            .transit
            .stops
            .iter()
            .map(|(id, s)| (dist(s.pos, p), id, s.pos))
            .filter(|x| x.0 <= r)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, id, pos)) = near {
            return DrawPoint {
                pos,
                via: false,
                stop: Some(id),
            };
        }
    }
    DrawPoint {
        pos: p,
        via,
        stop: None,
    }
}

fn refs(points: &[DrawPoint], bays: bool) -> Vec<PointRef> {
    points
        .iter()
        .map(|p| match (p.via, p.stop) {
            (true, _) => PointRef::Via(p.pos),
            (false, Some(s)) => PointRef::Stop(StopRef::At(s)),
            (false, None) => PointRef::Stop(StopRef::New { pos: p.pos, bay: bays }),
        })
        .collect()
}

/// The command for these points (the line's own loop setting when changing one), or the track along them.
fn command(world: &World, draw: &LineDraw, points: &[DrawPoint], opts: &ToolOptions, track: bool) -> Command {
    if track {
        return Command::Transit(TransitCommand::LayTrack {
            points: points.iter().map(|p| p.pos).collect(),
            kind: opts.track_kind,
        });
    }
    let looped = draw
        .line
        .and_then(|l| world.transit.lines.get(l))
        .map_or(opts.line_looped, |_| opts.line_looped);
    Command::Transit(TransitCommand::SetLine {
        line: draw.line,
        points: refs(points, opts.line_bays),
        looped,
        fleet: if opts.line_tram { Fleet::Tram } else { Fleet::Bus },
    })
}

/// The points with the live one under the pointer (the next stop while hovering, the dragged point moved).
fn with_live(state: &ToolState, world: &World, shift: bool, track: bool) -> Vec<DrawPoint> {
    // (Track points are places, never stops.)
    let shift = shift || track;
    let draw = &state.line;
    let mut pts = draw.points.clone();
    let Some(c) = state.cursor.filter(|_| state.on_map) else {
        return pts;
    };
    let r = state.radius.max(NEAR_M);
    if let Some(i) = draw.drag {
        if let Some(p) = pts.get_mut(i) {
            *p = point_at(world, c, p.via, r);
        }
        return pts;
    }
    if draw.near(c, r).is_some() || pts.is_empty() {
        return pts;
    }
    let at = draw.insert_at(c, r);
    pts.insert(at, point_at(world, c, shift, r));
    pts
}

/// What the line tool would do now.
pub(super) fn line_pending(state: &ToolState, opts: &ToolOptions, world: &World, shift: bool, track: bool) -> Pending {
    if state.line.points.is_empty() {
        return Pending::None;
    }
    let pts = with_live(state, world, shift, track);
    Pending::Line {
        ops: vec![Op::Cmd(command(world, &state.line, &pts, opts, track))],
        label: label(world, &state.line, opts, track),
        points: pts.iter().map(|p| (p.pos, p.via)).collect(),
    }
}

fn label(world: &World, draw: &LineDraw, opts: &ToolOptions, track: bool) -> String {
    if track {
        return match opts.track_kind {
            Some(_) => "track".into(),
            None => "lifting track".into(),
        };
    }
    match draw.line.and_then(|l| world.transit.lines.get(l)) {
        Some(l) => format!("line {}'s route", l.number),
        None => "new line".into(),
    }
}

/// Input for the line tool (clicks, drags, keys).
#[allow(clippy::too_many_arguments)]
pub(super) fn use_line_tool(
    state: &mut ToolState,
    sim: &SimWorld,
    opts: &ToolOptions,
    keys: &ButtonInput<KeyCode>,
    pressed: bool,
    released: bool,
    now: f32,
    ui: &UiState,
    track: bool,
) {
    let world = &sim.world;
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) || track;
    let r = state.radius.max(NEAR_M);
    if keys.just_pressed(KeyCode::Backspace) && !ui.tray_focus {
        state.line.points.pop();
    }
    let enter = (keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)) && !ui.tray_focus;
    if pressed && let Some(c) = state.cursor {
        let double = state
            .last_click
            .is_some_and(|(t, at)| now - t < DOUBLE_CLICK_S && dist(at, c) < r);
        state.last_click = Some((now, c));
        if double && state.line.points.len() >= 2 {
            commit_draw(state, sim, opts, track);
            state.last_click = None;
            return;
        }
        state.press = Some(Press {
            at: c,
            time: now,
            moved: false,
            lattice: LatticeId::WORLD,
        });
        state.line.drag = state.line.near(c, r);
    }
    if released && let Some(p) = state.press.take() {
        let c = state.cursor.unwrap_or(p.at);
        match state.line.drag.take() {
            Some(i) if p.moved => {
                // Moved.
                let via = state.line.points.get(i).is_some_and(|q| q.via);
                if let Some(q) = state.line.points.get_mut(i) {
                    *q = point_at(world, c, via, r);
                }
            }
            Some(i) => {
                // A click on a point: out it goes.
                if i < state.line.points.len() {
                    state.line.points.remove(i);
                }
            }
            None => {
                let at = state.line.insert_at(c, r);
                let pt = point_at(world, c, shift, r);
                state.line.points.insert(at, pt);
            }
        }
    }
    if enter && state.line.points.len() >= 2 {
        commit_draw(state, sim, opts, track);
    }
}

/// Build the line as drawn (without a live point): sent once checked; the tool starts afresh when it is.
fn commit_draw(state: &mut ToolState, sim: &SimWorld, opts: &ToolOptions, track: bool) {
    let world = &sim.world;
    let pts = state.line.points.clone();
    let p = Pending::Line {
        ops: vec![Op::Cmd(command(world, &state.line, &pts, opts, track))],
        label: label(world, &state.line, opts, track),
        points: pts.iter().map(|p| (p.pos, p.via)).collect(),
    };
    state.job = Some(Job::Commit {
        cands: vec![p],
        idx: 0,
        then: Then::Line,
    });
}

impl ToolState {
    /// Send a line command from the interface (the side panel: vehicles, fare, fleet, colour, a bay, removing a
    /// line): checked like a drawn line, one undo step named `label`.
    pub fn send_line(&mut self, label: String, cmd: Command) {
        let p = Pending::Line {
            ops: vec![Op::Cmd(cmd)],
            label,
            points: Vec::new(),
        };
        self.job = Some(Job::Commit {
            cands: vec![p],
            idx: 0,
            then: Then::Nothing,
        });
    }

    /// Start changing a line's route.
    pub fn edit_line(&mut self, world: &World, line: LineId) {
        self.line = LineDraw::of(world, line);
    }
}

/// The line tool's view for gfx: the way of the plan shown, its stops, the points.
pub(super) fn line_view(state: &ToolState, active: bool, track: bool) -> crate::shared::LineToolView {
    if !active {
        return crate::shared::LineToolView::default();
    }
    let plan = &state.plan;
    let points: Vec<([f32; 2], bool)> = match &plan.pending {
        Pending::Line { points, .. } => points.clone(),
        _ => state.line.points.iter().map(|p| (p.pos, p.via)).collect(),
    };
    let preview = plan
        .eval
        .steps
        .first()
        .and_then(|s| s.result.as_ref().ok())
        .and_then(|p| p.line.clone());
    let err = plan.error();
    crate::shared::LineToolView {
        active: true,
        legs: preview.as_ref().map(|p| p.legs.clone()).unwrap_or_default(),
        stops: preview.as_ref().map(|p| p.stops.clone()).unwrap_or_default(),
        points,
        live: state.cursor.filter(|_| state.on_map),
        error_at: err.and_then(|e| e.at()),
        ok: err.is_none(),
        colour: 0,
        track,
    }
}

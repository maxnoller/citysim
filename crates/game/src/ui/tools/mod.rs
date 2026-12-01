//! The tool state machine. Reads the mouse, keys and the ground point
//! under the cursor; writes `ActiveTool`, `ToolModes`, `RoadChoice`, the
//! previews gfx draws (`CurveToolView`, `ToolPreview`, `SnapFeedback`,
//! `WorldHighlight`) and `SimCommand`s. The maths lives in plain modules:
//! snapping in `fsnap`, shapes and stretches in `shapes`, plans and undo in
//! `plan`, the words on the cursor card in `readout`.
//!
//! * Road (straight, curve, continuous, grid): click points, or press and
//!   drag (the release is the next point). Pieces chain into one road;
//!   Enter or a double-click builds it all as one action (a grid builds on
//!   its third point; a first straight piece dragged out builds at once).
//!   Backspace drops the last point; Esc or right-click steps back (the
//!   piece in progress, then the whole road); Alt holds snapping off.
//! * Road, upgrade: click a road for the stretch between junctions, or
//!   drag along it for a part; it becomes the chosen kind.
//! * Road, junctions: click a junction to switch its control, or with a
//!   size picked in the drawer's Ring row, to build a roundabout of it.
//! * Zone: paint (drag over cells of any lattice), frontage (click a road
//!   side for the stretch between junctions; drag along the roads to follow
//!   them through bends, pieces and junctions, keeping to that side; depth
//!   1, 2, 4 rows or the full block), fill (click land enclosed by roads,
//!   even its bare middle), marquee (drag a rectangle turned to the cell it
//!   starts on; it takes the cells of every lattice inside). De-zoning is
//!   the same with no zone.
//! * Bulldoze: road (click a stretch or a building; drag along a road for a
//!   part), area (marquee).
//! * Tab cycles the current tool's modes, Ctrl+Z undoes (`plan::UndoRecord`).
//!
//! Keys: I inspect, R road (again: street / avenue), Z zone (cycles
//! R/C/I/de-zone), B bulldozer on / off (back to the tool before), J
//! junctions.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use citysim_sim::command::PieceChange;
use citysim_sim::curve::right_of;
use citysim_sim::{
    BuildingId, CellRef, Command, CommandError, Curve, JunctionSetting, LatticeId, NodeId, RoadKind, World, Zone,
    balance, zoning,
};

use super::UiState;
use super::fsnap::{self, Anchor, OnNet, SnapOptions, Snapped, add, dist, dot, mul, sub};
use super::plan::{self, Evaluated, Op, UndoRecord};
use super::planner::{self, Done, Planner};
use super::shapes::{Draft, GridFrame, Placed, Shape, Stretch};
use super::toasts::{Toast, ToastKind};
use super::widgets::UiAction;
use crate::shared::{
    ActiveTool, BulldozeMode, CommandTime, CurveToolView, GameSet, HoveredCell, PointerOverUi, PreviewKind, RoadChoice,
    RoadMode, RoadStretch, ScriptPointer, SimClock, SimCommand, SimWorld, SnapFeedback, ToolModes, ToolPreview,
    WorldCamera, WorldHighlight, WorldTarget, ZoneMode,
};

mod input;
mod junction;
mod line;
mod options;
mod pending;
mod pick;
mod publish;
mod send;
pub use input::*;
pub use junction::*;
pub use line::*;
use line::{line_pending, line_view, use_line_tool};
pub use options::*;
pub use pending::*;
pub use pick::*;
use publish::*;
use send::*;

// ---------------------------------------------------------------- options

// ---------------------------------------------------------------- state

/// Max cells the fill tool zones at once.
const FILL_LIMIT: usize = 6000;
/// Double-click window, seconds.
const DOUBLE_CLICK_S: f32 = 0.4;
/// Undo steps kept.
const UNDO_DEPTH: usize = 16;
/// Screen pixels the snap radius spans.
const SNAP_PX: f32 = 18.0;

/// The left button went down on the map here and is still held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    /// Ground point of the press (snapped for the road tools).
    pub at: [f32; 2],
    /// Real time of the press.
    pub time: f32,
    /// The pointer has moved away since (a drag).
    pub moved: bool,
    /// Lattice under the press (marquees follow it).
    pub lattice: LatticeId,
}

/// What the current tool would do right now.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Pending {
    #[default]
    None,
    /// New road (draft pieces and the live piece).
    Road {
        ops: Vec<Op>,
        curves: Vec<Curve>,
        kind: RoadKind,
        grid: Option<GridFrame>,
    },
    /// A change of kind along a stretch.
    Upgrade {
        ops: Vec<Op>,
        kind: RoadKind,
        /// The stretch pointed at, as a polyline.
        stretch: Vec<[f32; 2]>,
        hint: Option<&'static str>,
    },
    Zone {
        ops: Vec<Op>,
        zone: Option<Zone>,
        area: Option<[[f32; 2]; 4]>,
        stretch: Vec<[f32; 2]>,
        hint: Option<&'static str>,
    },
    Bulldoze {
        ops: Vec<Op>,
        area: Option<[[f32; 2]; 4]>,
        stretch: Vec<[f32; 2]>,
        building: Option<BuildingId>,
        hint: Option<&'static str>,
    },
    /// A line drawn or changed, or a line command from the panel (`label`:
    /// the undo step's name; `points`: the points drawn, `true` for a via).
    Line {
        ops: Vec<Op>,
        label: String,
        points: Vec<([f32; 2], bool)>,
    },
    /// A building of the catalogue where the pointer is (`ghost`: its lot
    /// laid out there, `blocking`: what stands on it).
    Place {
        ops: Vec<Op>,
        facility: citysim_sim::Facility,
        ghost: Option<citysim_sim::Footprint>,
        blocking: Vec<BuildingId>,
        hint: Option<&'static str>,
    },
}

impl Pending {
    pub fn ops(&self) -> &[Op] {
        match self {
            Pending::None => &[],
            Pending::Road { ops, .. }
            | Pending::Upgrade { ops, .. }
            | Pending::Zone { ops, .. }
            | Pending::Bulldoze { ops, .. }
            | Pending::Place { ops, .. }
            | Pending::Line { ops, .. } => ops,
        }
    }

    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Pending::Upgrade { hint, .. }
            | Pending::Zone { hint, .. }
            | Pending::Bulldoze { hint, .. }
            | Pending::Place { hint, .. } => *hint,
            _ => None,
        }
    }
}

/// The evaluated pending action (the last one checked: while a newer one
/// is being checked, `stale`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolPlan {
    pub pending: Pending,
    pub eval: Evaluated,
    /// A newer pending action is being checked; this is the one before.
    pub stale: bool,
    /// The road pieces and junctions of `eval` (`Evaluated::pieces` /
    /// `nodes`, worked out once per plan).
    pub pieces: Vec<(Curve, PieceChange)>,
    pub nodes: Vec<([f32; 2], citysim_sim::command::NodeChange)>,
}

impl ToolPlan {
    fn new(pending: Pending, eval: Evaluated) -> ToolPlan {
        ToolPlan {
            pieces: eval.pieces(),
            nodes: eval.nodes(),
            pending,
            eval,
            stale: false,
        }
    }

    pub fn error(&self) -> Option<&CommandError> {
        self.eval.first_error()
    }
}

/// The world a cached tool result belongs to: `SimWorld::generation` (a new game or a load), the version counters
/// (the lines' too) and the money.
pub type WorldKey = (u64, u64, u64, u64, i64, u64);

fn world_key(sim: &SimWorld) -> WorldKey {
    let w = &sim.world;
    (
        sim.generation,
        w.versions.roads,
        w.versions.grid,
        w.versions.buildings,
        w.economy.money,
        w.transit.version,
    )
}

#[derive(Resource, Default)]
pub struct ToolState {
    /// The road being drawn.
    pub draft: Draft,
    /// The snapped live point of the road tools.
    pub live: Option<Snapped>,
    /// Ground point under the cursor, sim metres (last one on the map).
    pub cursor: Option<[f32; 2]>,
    /// The cursor is over the map this frame.
    pub on_map: bool,
    /// Snap radius in metres (about 18 screen pixels).
    pub radius: f32,
    /// Snapping held off (Alt).
    pub snap_off: bool,
    pub press: Option<Press>,
    /// Paint tool: cells under the stroke so far.
    pub stroke: Vec<CellRef>,
    stroke_last: Option<[f32; 2]>,
    last_click: Option<(f32, [f32; 2])>,
    pub undo: Vec<UndoRecord>,
    /// The world the undo records and every cache here belong to (`SimWorld::generation`): a new game or a load
    /// drops them all (`on_world`).
    generation: u64,
    /// The plan shown and the inputs it came from.
    pub plan: ToolPlan,
    plan_key: Option<(Pending, WorldKey)>,
    /// Real time the shown plan became stale.
    stale_since: Option<f32>,
    /// The request the frame has already waited for (it waits once).
    waited: Option<(Pending, WorldKey)>,
    /// Copy of the world the plans are checked on (`plan::scratch`), its
    /// id for the planner.
    scratch: Option<(WorldKey, u64, std::sync::Arc<World>)>,
    scratch_made: u64,
    /// Checks plans on a worker thread.
    planner: Planner,
    /// A click (or Enter, a release, Ctrl+Z) waiting for its plan to be
    /// checked before it is sent.
    job: Option<Job>,
    /// The line tool's line.
    pub line: LineDraw,
    /// Commands of a plan being sent in parts, with the time each took to
    /// check (an estimate of what it costs to apply).
    outbox: std::collections::VecDeque<(Command, f32)>,
    /// Zone fill results by start cell.
    fill: FillCache,
    /// Checked time (ms) of the commands sent last frame, and the ratio of
    /// real applying time to it (`pump_outbox`).
    sent_estimate: f32,
    cost_ratio: f32,
    /// A plan was sent this frame (its parts' results are summarised by
    /// the tool, not toasted one by one).
    pub batch_frame: bool,
    /// The junction tool's roundabout preview under the cursor (`None` when the tool shows none this frame).
    pub ring_preview: Option<(RingKey, Result<citysim_sim::Preview, CommandError>)>,
    /// The last roundabout preview made, kept while the pointer stays on its junction and nothing changes.
    ring_cache: Option<(RingKey, Result<citysim_sim::Preview, CommandError>)>,
    /// A junction tool click made while a plan was still going out in
    /// parts: done once the last part has gone, on the world it leaves (it
    /// must not land between the parts, which were checked without it).
    junction_wait: Option<NodeId>,
}

/// The zone fill's last result: the pointer moving over the same land asks
/// for it every frame (twice), and a large area takes milliseconds.
#[derive(Default)]
struct FillCache(std::sync::Mutex<Option<(FillKey, CellRef, Vec<CellRef>)>>);

/// The world a fill was worked out on: generation, versions (zoning bumps the grid's), day, buildings.
type FillKey = (u64, u64, u64, u64, u64, usize);

impl FillCache {
    /// The cells a fill from `at` takes on `world`, whose `SimWorld::generation` is `generation`.
    fn cells(&self, world: &World, generation: u64, at: [f32; 2]) -> Vec<CellRef> {
        let z = &world.zoning;
        // Started on usable land: the fill depends only on that cell.
        let Some(start) = z.cell_at(at).filter(|&c| z.cell(c).is_some_and(|x| x.usable())) else {
            return zoning::fill_area(world, at, FILL_LIMIT);
        };
        let v = &world.versions;
        let key = (
            generation,
            v.roads,
            v.grid,
            v.buildings,
            world.time.day as u64,
            world.buildings.len(),
        );
        let Ok(mut cache) = self.0.lock() else {
            return zoning::fill_area(world, at, FILL_LIMIT);
        };
        if let Some((k, c, cells)) = cache.as_ref()
            && *k == key
            && *c == start
        {
            return cells.clone();
        }
        let cells = zoning::fill_area(world, at, FILL_LIMIT);
        *cache = Some((key, start, cells.clone()));
        cells
    }
}

/// An action waiting for its plan.
enum Job {
    /// Send the first of `cands` that is accepted (from `idx`), else
    /// report why the last one is not; then `then`.
    Commit {
        cands: Vec<Pending>,
        idx: usize,
        then: Then,
    },
    /// Take `rec` back with `ops` (one `Command::Undo`).
    Undo { rec: UndoRecord, ops: Vec<Op> },
}

/// What happens to the tool once a plan has been sent (or refused).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    /// The road is built: a new road; refused: a grid keeps its corner and
    /// width.
    Road,
    /// The line is built: a new line.
    Line,
}

/// Real time (ms) the commands of a plan sent in parts may take to apply
/// in one frame (at least one command goes each frame). Each command's cost
/// is estimated by the time it took to check, scaled by how the last frames'
/// estimates compared with `CommandTime`.
const SEND_BUDGET_MS: f32 = 3.0;
/// Seconds a plan may be stale before the preview shows it dimmed.
const STALE_DIM_S: f32 = 0.15;

impl ToolState {
    /// The world was replaced (a load or a new game, a new `SimWorld::generation`): drop the undo records, every
    /// cached result and whatever was still to be sent, all of which belong to the world before.
    pub fn on_world(&mut self, generation: u64) {
        if self.generation == generation {
            return;
        }
        self.generation = generation;
        self.undo.clear();
        self.fill = FillCache::default();
        self.ring_preview = None;
        self.ring_cache = None;
        self.plan = ToolPlan::default();
        self.plan_key = None;
        self.waited = None;
        self.stale_since = None;
        self.scratch = None;
        self.job = None;
        self.outbox.clear();
        self.junction_wait = None;
        self.reset();
    }

    /// Something can be taken back with Ctrl+Z.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn busy(&self) -> bool {
        !self.draft.is_empty() || self.press.is_some() || !self.line.points.is_empty()
    }

    /// The scratch copy of the world now, and its id. `clock`: its clock
    /// must be the real world's (a plan about to be sent: the commands are
    /// applied at the real world's tick, and road payments are refunded by
    /// it); else a copy made a few ticks ago will do (previews).
    fn scratch_for(&mut self, sim: &SimWorld, clock: bool) -> (u64, std::sync::Arc<World>) {
        let key = world_key(sim);
        let stale = self
            .scratch
            .as_ref()
            .is_none_or(|(k, _, w)| *k != key || clock && w.time != sim.world.time);
        if stale {
            self.scratch_made += 1;
            let new = (key, self.scratch_made, std::sync::Arc::new(plan::scratch(&sim.world)));
            if let Some(old) = self.scratch.replace(new) {
                planner::drop_later(old);
            }
        }
        let (_, id, w) = self.scratch.as_ref().expect("just set");
        (*id, w.clone())
    }

    /// The pending action of the job waiting for its plan.
    fn job_pending(&self) -> Option<&Pending> {
        match &self.job {
            Some(Job::Commit { cands, idx, .. }) => cands.get(*idx),
            _ => None,
        }
    }

    /// The plan shown has been stale long enough to be shown so (a plan
    /// checked within a few frames is never dimmed).
    pub fn dimmed(&self, now: f32) -> bool {
        self.plan.stale && self.stale_since.is_some_and(|t| now - t >= STALE_DIM_S)
    }

    pub fn reset(&mut self) {
        let (shape, block_m) = (self.draft.shape, self.draft.block_m);
        self.draft = Draft::new(shape, block_m);
        self.press = None;
        self.stroke.clear();
        self.stroke_last = None;
        self.live = None;
        self.line = LineDraw::default();
    }
}

pub struct ToolsPlugin;

impl Plugin for ToolsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ToolState>()
            .init_resource::<ToolOptions>()
            .add_systems(
                Update,
                (tool_keys, track_pointer, use_tool, publish, publish_line, hold_sim)
                    .chain()
                    .in_set(GameSet::Tools),
            );
    }
}

/// Build the draft (with the live piece when `with_live`).
/// It is sent once its plan is checked ([`drive_job`]).
fn finish(state: &mut ToolState, sim: &SimWorld, with_live: bool) {
    let mut live = if with_live && state.on_map {
        state.live.as_ref().map(|s| s.point)
    } else {
        None
    };
    // Enter right where the last piece ended: the cursor (snapped a cell
    // on, or a few metres off) must not add a stub to the road.
    let placed = !state.draft.pieces.is_empty();
    if placed
        && let (Some(l), Some(end)) = (live, state.draft.last())
        && dist(l, end) < citysim_sim::CELL_SIZE
    {
        live = None;
    }
    let kind = match &state.plan.pending {
        Pending::Road { kind, .. } => *kind,
        _ => RoadKind::Street,
    };
    let draft = state.draft.clone();
    let draft_plan = |live: Option<[f32; 2]>| -> Option<Pending> {
        let (curves, grid) = draft_roads(&draft, live, &sim.world);
        if curves.is_empty() {
            return None;
        }
        let ops: Vec<Op> = curves.iter().map(|&curve| plan::road_op(curve, kind)).collect();
        Some(Pending::Road {
            ops,
            curves,
            kind,
            grid,
        })
    };
    let Some(p) = draft_plan(live) else {
        state.reset();
        return;
    };
    // The piece under the cursor is refused but the pieces already placed
    // are fine: build those (the cursor piece was never clicked).
    let mut cands = vec![p];
    if placed
        && live.is_some()
        && state.draft.shape != Shape::Grid
        && let Some(q) = draft_plan(None)
    {
        cands.push(q);
    }
    state.job = Some(Job::Commit {
        cands,
        idx: 0,
        then: Then::Road,
    });
}

/// Esc / right-click: drop the piece in progress, then the whole road.
fn step_back(state: &mut ToolState) {
    if !state.line.points.is_empty() {
        state.line = LineDraw::default();
        state.press = None;
        return;
    }
    if state.draft.points.len() > 1 {
        state.draft.points.truncate(1);
        state.press = None;
    } else {
        state.reset();
    }
}

/// Paint mode, button held: add the cells along the pointer's path since
/// the last frame to the stroke.
fn extend_stroke(state: &mut ToolState, tool: ActiveTool, mode: ZoneMode, world: &World) {
    if !(matches!(tool, ActiveTool::Zone(_)) && mode == ZoneMode::Paint && state.press.is_some()) {
        return;
    }
    let Some(c) = state.cursor else { return };
    let from = state.stroke_last.unwrap_or(c);
    for cell in brush_cells(world, from, c) {
        if !state.stroke.contains(&cell) {
            state.stroke.push(cell);
        }
    }
    state.stroke_last = Some(c);
}

#[allow(clippy::too_many_arguments)]
fn use_tool(
    time: Res<Time<Real>>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    over_ui: Res<PointerOverUi>,
    (tool, modes, kind): (Res<ActiveTool>, Res<ToolModes>, Res<RoadChoice>),
    opts: Res<ToolOptions>,
    ui: Res<UiState>,
    sim: Res<SimWorld>,
    mut actions: MessageReader<UiAction>,
    mut state: ResMut<ToolState>,
    mut out: MessageWriter<SimCommand>,
    mut toasts: MessageWriter<Toast>,
    applied: Res<CommandTime>,
) {
    state.batch_frame = false;
    let state = state.as_mut();
    state.on_world(sim.generation);
    let now = time.elapsed_secs();
    // An action waiting for its plan, then whatever is queued to send.
    drive_job(state, &sim, &mut toasts);
    // Nothing left to send of a plan since last frame: its last parts have
    // been applied (in `GameSet::Sim`, the simulation held).
    let all_applied = state.outbox.is_empty();
    pump_outbox(state, &mut out, applied.0);
    if all_applied && let Some(node) = state.junction_wait.take() {
        // Checked on the world the plan before it left, sent in one frame.
        let (toast, rec) = junction_click(&sim.world, node, &opts, &mut out);
        push_undo(state, rec);
        toasts.write(toast);
    }
    let undo_asked = actions.read().any(|a| *a == UiAction::Undo);
    if state.job.is_some() {
        // Input waits until the action is on its way (a few frames at
        // most).
        return;
    }
    if ui.menu_open {
        state.reset();
        return;
    }
    if undo_asked || ctrl(&keys) && keys.just_pressed(KeyCode::KeyZ) {
        state.reset();
        if let Some(t) = undo(state) {
            toasts.write(t);
        }
        // Checked and sent from the next frame.
        return;
    }
    let pressed = mouse.just_pressed(MouseButton::Left) && state.on_map && !over_ui.0;
    // A release outside the window may never arrive: the button simply is
    // no longer held.
    let released = mouse.just_released(MouseButton::Left) || state.press.is_some() && !mouse.pressed(MouseButton::Left);
    let right = mouse.just_pressed(MouseButton::Right) && !over_ui.0;
    // The stroke so far, before the preview of this frame.
    extend_stroke(state, *tool, modes.zone, &sim.world);
    let p = pending(*tool, *modes, *kind, &opts, state, &sim.world);
    refresh_plan(state, &sim, p, now);
    if (keys.just_pressed(KeyCode::Escape) && !ui.tray_focus || right) && state.busy() {
        step_back(state);
        return;
    }
    // A drag: the pointer left the press point.
    let slop = state.radius.max(3.0) * 0.6;
    if let (Some(p), Some(c)) = (state.press.as_mut(), state.cursor)
        && dist(p.at, c) > slop
    {
        p.moved = true;
    }
    match *tool {
        ActiveTool::Inspect => {}
        ActiveTool::Line => use_line_tool(state, &sim, &opts, &keys, pressed, released, now, &ui, false),
        ActiveTool::Track => use_line_tool(state, &sim, &opts, &keys, pressed, released, now, &ui, true),
        ActiveTool::Road if modes.road.draws() => {
            if keys.just_pressed(KeyCode::Backspace) {
                state.draft.pop();
            }
            let enter =
                (keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)) && !ui.tray_focus;
            if pressed && let Some(live) = state.live.clone() {
                let double = state
                    .last_click
                    .is_some_and(|(t, at)| now - t < DOUBLE_CLICK_S && dist(at, live.point) < state.radius.max(2.0));
                state.last_click = Some((now, live.point));
                if double && !state.draft.is_empty() {
                    finish(state, &sim, false);
                    state.last_click = None;
                } else {
                    let lattice = sim
                        .world
                        .zoning
                        .cell_at(live.point)
                        .map_or(LatticeId::WORLD, |c| c.lattice);
                    // Drags are measured from where the pointer went down,
                    // not from the snapped point (a snap of a few metres is
                    // not a drag, and must not add a piece on release).
                    let at = state.cursor.unwrap_or(live.point);
                    place_point(state, &sim, live);
                    state.press = Some(Press {
                        at,
                        time: now,
                        moved: false,
                        lattice,
                    });
                }
            }
            if released
                && let Some(p) = state.press.take()
                && p.moved
                && state.on_map
                && let Some(live) = state.live.clone()
            {
                // The release of a drag is the next point.
                let fresh = state.draft.pieces.is_empty() && state.draft.points.len() == 1;
                let placed = place_point(state, &sim, live);
                if fresh && placed == Placed::Piece && state.draft.shape != Shape::Curve {
                    finish(state, &sim, false);
                }
                state.last_click = None;
            }
            if enter && !state.draft.is_empty() {
                finish(state, &sim, true);
            }
        }
        ActiveTool::Road if modes.road == RoadMode::Junction => {
            if pressed
                && let Some(c) = state.cursor
                && let Some((node, _)) = node_near(&sim.world, c, state.radius.max(8.0), true)
            {
                if !all_applied || state.junction_wait.is_some() {
                    state.junction_wait = Some(node);
                    return;
                }
                let (toast, rec) = junction_click(&sim.world, node, &opts, &mut out);
                push_undo(state, rec);
                toasts.write(toast);
            }
        }
        _ => {
            // Press-and-release tools: upgrade, zoning, bulldozer.
            if pressed && let Some(c) = state.cursor {
                let lattice = sim.world.zoning.cell_at(c).map_or(LatticeId::WORLD, |r| r.lattice);
                state.press = Some(Press {
                    at: c,
                    time: now,
                    moved: false,
                    lattice,
                });
                state.stroke.clear();
                state.stroke_last = None;
            }
            // Paint: add the cells under the pointer's path.
            extend_stroke(state, *tool, modes.zone, &sim.world);
            if released && state.press.is_some() {
                // The plan for the release position, sent once checked.
                let p = pending(*tool, *modes, *kind, &opts, state, &sim.world);
                state.job = Some(Job::Commit {
                    cands: vec![p],
                    idx: 0,
                    then: Then::Nothing,
                });
                state.reset();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn town() -> World {
        let mut w = World::new(1);
        w.economy.money = 10_000_000;
        w.apply(Command::BuildCurve {
            curve: Curve::straight([92.0, 1028.0], [300.0, 1028.0]),
            kind: RoadKind::Street,
        })
        .unwrap();
        w
    }

    fn state_at(c: [f32; 2]) -> ToolState {
        ToolState {
            cursor: Some(c),
            on_map: true,
            radius: 8.0,
            ..default()
        }
    }

    /// A closed square of streets, `side` metres, its north-west corner where `town`'s street starts.
    fn square(side: f32) -> World {
        let mut w = World::new(1);
        w.economy.money = 10_000_000;
        let (x0, y0) = (92.0, 1028.0);
        let (x1, y1) = (x0 + side, y0 + side);
        for (a, b) in [
            ([x0, y0], [x1, y0]),
            ([x1, y0], [x1, y1]),
            ([x1, y1], [x0, y1]),
            ([x0, y1], [x0, y0]),
        ] {
            w.apply(Command::BuildCurve {
                curve: Curve::straight(a, b),
                kind: RoadKind::Street,
            })
            .unwrap();
        }
        w
    }

    #[test]
    fn a_fill_is_not_carried_from_one_world_to_the_next() {
        // Two worlds of the same seed and the same version counters, as after a load: only the generation tells
        // them apart.
        let (a, b) = (square(160.0), square(200.0));
        let (va, vb) = (&a.versions, &b.versions);
        assert_eq!((va.roads, va.grid, va.buildings), (vb.roads, vb.grid, vb.buildings));
        let at = [150.0, 1040.0];
        let mut s = state_at(at);
        let on_a = s.fill.cells(&a, 0, at);
        assert!(!on_a.is_empty());
        let on_b = s.fill.cells(&b, 1, at);
        assert_eq!(on_b, zoning::fill_area(&b, at, FILL_LIMIT));
        assert!(
            on_b.len() > on_a.len(),
            "{} cells on the larger square, {}",
            on_b.len(),
            on_a.len()
        );
        // Replacing the world drops every cache and whatever was still to go out.
        s.outbox.push_back((Command::SetTaxRate(0.1), 1.0));
        s.ring_cache = Some((
            RingKey {
                node: a.roads.nodes.iter().next().expect("a corner").0,
                size: citysim_sim::RoundaboutSize::Mini,
                world: world_key(&SimWorld {
                    world: a.clone(),
                    generation: 0,
                }),
            },
            Err(CommandError::ZeroLength),
        ));
        s.on_world(1);
        assert!(s.outbox.is_empty() && s.ring_cache.is_none() && s.undo.is_empty());
        assert!(s.fill.0.lock().unwrap().is_none());
    }

    /// The cursor card's lines for a straight piece drawn from `a` to `b` on `w`.
    fn straight_card(w: &World, a: [f32; 2], b: [f32; 2]) -> Vec<crate::ui::readout::Line> {
        let mut s = state_at(b);
        s.draft = Draft::new(Shape::Straight, 40.0);
        s.draft.place(a);
        s.live = Some(Snapped::free(b));
        let p = pending(
            ActiveTool::Road,
            ToolModes::default(),
            RoadChoice::Street,
            &ToolOptions::default(),
            &s,
            w,
        );
        let (e, _) = plan::evaluate(&plan::scratch(w), p.ops());
        assert!(e.ok(), "{:?}", e.first_error());
        let plan = ToolPlan::new(p, e);
        let start_dir = fsnap::on_net(w, a, 0.5, 0.3).and_then(|on| fsnap::direction_at(w, on, None));
        crate::ui::readout::road(w, RoadMode::Straight, &plan, None, start_dir, false)
            .expect("a road card")
            .lines
    }

    #[test]
    fn the_angle_is_that_of_what_gets_built() {
        let w = town();
        let angle =
            |lines: &[crate::ui::readout::Line]| lines.iter().find(|l| l.label == "Angle").map(|l| l.value.clone());
        // A T off the street's middle.
        assert_eq!(
            angle(&straight_card(&w, [200.0, 1028.0], [200.0, 1100.0])).as_deref(),
            Some("90° to the road it leaves")
        );
        // Straight on from the dead end: no angle.
        assert_eq!(angle(&straight_card(&w, [300.0, 1028.0], [380.0, 1028.0])), None);
    }

    #[test]
    fn a_curve_end_is_not_rounded_and_a_road_end_always_snaps() {
        let mut s = state_at([0.0, 0.0]);
        s.draft = Draft::new(Shape::Curve, 40.0);
        s.draft.place([100.0, 1100.0]);
        assert!(
            input::snap_options(&s, &ToolOptions::default()).lengths,
            "the corner: whole cells"
        );
        s.draft.place([160.0, 1100.0]);
        assert!(
            !input::snap_options(&s, &ToolOptions::default()).lengths,
            "the end: where it is clicked"
        );
        // A road end 4.5 m from the click, the camera close (3 m of snap radius): it is the end.
        let w = town();
        let snapped = fsnap::snap(&w, None, [304.0, 1030.0], 3.0, &fsnap::SnapOptions::default());
        assert_eq!(snapped.target, crate::shared::SnapTarget::Node);
        assert!(fsnap::dist(snapped.point, [300.0, 1028.0]) < 0.01);
    }

    #[test]
    fn tab_cycles_every_mode_and_returns() {
        let mut m = ToolModes::default();
        for _ in 0..6 {
            m = next_mode(ActiveTool::Road, m);
        }
        assert_eq!(m, ToolModes::default());
        m = next_mode(ActiveTool::Zone(None), m);
        assert_eq!(m.zone, ZoneMode::Frontage);
        m = next_mode(ActiveTool::Bulldoze, m);
        assert_eq!(m.bulldoze, BulldozeMode::Area);
    }

    #[test]
    fn a_drawn_road_previews_with_its_live_piece() {
        let w = town();
        let mut s = state_at([200.0, 1100.0]);
        s.draft = Draft::new(Shape::Straight, 40.0);
        s.draft.place([200.0, 1028.0]);
        s.live = Some(Snapped::free([200.0, 1100.0]));
        let p = pending(
            ActiveTool::Road,
            ToolModes::default(),
            RoadChoice::Street,
            &ToolOptions::default(),
            &s,
            &w,
        );
        let Pending::Road { ops, .. } = &p else { panic!("{p:?}") };
        assert_eq!(ops.len(), 1);
        let (e, _) = plan::evaluate(&plan::scratch(&w), p.ops());
        assert!(e.ok(), "{:?}", e.first_error());
        // A T onto the street.
        assert!(e.nodes().iter().any(|n| n.1 == citysim_sim::command::NodeChange::Split));
    }

    #[test]
    fn frontage_zones_one_side_to_the_chosen_depth() {
        let w = town();
        // Just north of the street (smaller y).
        let s = state_at([200.0, 1022.0]);
        let modes = ToolModes {
            zone: ZoneMode::Frontage,
            ..default()
        };
        let opts = ToolOptions::default();
        let zone = ActiveTool::Zone(Some(Zone::Residential));
        let p = pending(zone, modes, RoadChoice::Street, &opts, &s, &w);
        let (e, _) = plan::evaluate(&plan::scratch(&w), p.ops());
        let cells = e.zone_cells();
        assert!(cells.len() > 20, "{}", cells.len());
        assert!(
            cells
                .iter()
                .all(|&c| w.zoning.cell_center(c).is_some_and(|q| q[1] < 1028.0)),
            "all on the north side"
        );
        // One row is half of two rows; the full block is deeper still.
        let count = |d: u8| {
            let o = ToolOptions { zone_depth: d, ..opts };
            let p = pending(zone, modes, RoadChoice::Street, &o, &s, &w);
            plan::evaluate(&plan::scratch(&w), p.ops()).0.zone_cells().len()
        };
        assert_eq!(count(1) * 2, count(2));
        assert!(cells.len() > count(2), "{} full vs {} two rows", cells.len(), count(2));
    }

    #[test]
    fn marquee_follows_the_lattice_and_counts_its_cells() {
        let w = town();
        let mut s = state_at([150.0, 1043.0]);
        s.press = Some(Press {
            at: [122.0, 1034.0],
            time: 0.0,
            moved: true,
            lattice: LatticeId::WORLD,
        });
        let modes = ToolModes {
            zone: ZoneMode::Marquee,
            ..default()
        };
        let p = pending(
            ActiveTool::Zone(Some(Zone::Commercial)),
            modes,
            RoadChoice::Street,
            &ToolOptions::default(),
            &s,
            &w,
        );
        let Pending::Zone { area: Some(q), .. } = &p else {
            panic!("{p:?}")
        };
        // Whole cells: corners on multiples of 8 m.
        assert!(q.iter().flatten().all(|v| (v / 8.0).fract().abs() < 1e-3), "{q:?}");
        let (e, _) = plan::evaluate(&plan::scratch(&w), p.ops());
        // x 120..152 (4 cells), rows 129 and 130 south of the road.
        assert_eq!(e.zone_cells().len(), 8, "{:?}", e.zone_cells());
    }

    #[test]
    fn upgrade_a_part_by_dragging_along_it() {
        let w = town();
        let mut s = state_at([250.0, 1028.0]);
        s.press = Some(Press {
            at: [150.0, 1029.0],
            time: 0.0,
            moved: true,
            lattice: LatticeId::WORLD,
        });
        let modes = ToolModes {
            road: RoadMode::Upgrade,
            ..default()
        };
        let p = pending(
            ActiveTool::Road,
            modes,
            RoadChoice::Avenue,
            &ToolOptions::default(),
            &s,
            &w,
        );
        let (e, after) = plan::evaluate(&plan::scratch(&w), p.ops());
        assert!(e.ok(), "{:?}", e.first_error());
        let avenue: f32 = after
            .roads
            .segments
            .values()
            .filter(|s| s.kind == RoadKind::Avenue)
            .map(|s| s.length)
            .sum();
        assert!((avenue - 100.0).abs() < 1.0, "{avenue}");
    }

    #[test]
    fn bulldoze_a_part_of_a_road() {
        let w = town();
        let mut s = state_at([280.0, 1028.0]);
        s.press = Some(Press {
            at: [200.0, 1028.0],
            time: 0.0,
            moved: true,
            lattice: LatticeId::WORLD,
        });
        let p = pending(
            ActiveTool::Bulldoze,
            ToolModes::default(),
            RoadChoice::Street,
            &ToolOptions::default(),
            &s,
            &w,
        );
        let (e, _) = plan::evaluate(&plan::scratch(&w), p.ops());
        assert!(e.ok(), "{:?}", e.first_error());
        let removed: f32 = e.removed().iter().map(|(c, _)| c.length()).sum();
        assert!((removed - 80.0).abs() < 1.0, "{removed}");
    }

    /// A grown city (hierarchy roads, about 5,000 residents) and an 8 x 13
    /// street grid of 40 m blocks next to it that can all be built.
    fn grown_city_and_grid() -> (SimWorld, GridFrame) {
        let mut w = World::new(3);
        let mut player = citysim_sim::scenarios::GridPlayer::hierarchy();
        while w.stats.population < 5_000 && w.time.day < 40 {
            player.act(&mut w);
            w.step();
        }
        w.economy.money = 50_000_000;
        let hi = w
            .roads
            .nodes
            .values()
            .fold([f32::MIN; 2], |m, n| [m[0].max(n.pos[0]), m[1].max(n.pos[1])]);
        let lo = w
            .roads
            .nodes
            .values()
            .fold([f32::MAX; 2], |m, n| [m[0].min(n.pos[0]), m[1].min(n.pos[1])]);
        let mid = (lo[1] + hi[1]) * 0.5;
        for step in [1.0f32, 2.0, 4.0, 8.0] {
            let g = GridFrame {
                a: [
                    (hi[0] / 8.0).round() * 8.0 + step * 8.0,
                    (mid / 8.0).round() * 8.0 - 160.0,
                ],
                u: [0.0, 1.0],
                v: [1.0, 0.0],
                nu: 8,
                nv: 13,
                block_m: 40.0,
            };
            let (e, _) = plan::evaluate(&plan::scratch(&w), &grid_ops(&g));
            if e.first_error().is_none() {
                return (
                    SimWorld {
                        world: w,
                        generation: 0,
                    },
                    g,
                );
            }
        }
        panic!("no room for the grid");
    }

    fn grid_ops(g: &GridFrame) -> Vec<Op> {
        g.streets()
            .into_iter()
            .map(|curve| {
                Op::Cmd(Command::BuildCurve {
                    curve,
                    kind: RoadKind::Street,
                })
            })
            .collect()
    }

    fn grid_pending(g: GridFrame) -> Pending {
        Pending::Road {
            ops: grid_ops(&g),
            curves: g.streets(),
            kind: RoadKind::Street,
            grid: Some(g),
        }
    }

    /// A junction tool click while a plan is still going out in parts waits
    /// for its last part and is checked on the world it leaves: it never
    /// lands between the parts.
    #[test]
    fn a_ring_click_waits_for_a_plan_sent_in_parts() {
        use bevy::ecs::message::Messages;
        use bevy::ecs::system::RunSystemOnce;
        let mut w = town();
        w.apply(Command::BuildCurve {
            curve: Curve::straight([200.0, 900.0], [200.0, 1160.0]),
            kind: RoadKind::Street,
        })
        .unwrap();
        let (node, _) = junction_near(&w, [200.0, 1028.0], 8.0).expect("the crossing");
        let mut app = bevy::ecs::world::World::new();
        app.insert_resource(Time::<Real>::default());
        let mut mouse = ButtonInput::<MouseButton>::default();
        mouse.press(MouseButton::Left);
        app.insert_resource(mouse);
        app.insert_resource(ButtonInput::<KeyCode>::default());
        app.insert_resource(PointerOverUi(false));
        app.insert_resource(ActiveTool::Road);
        app.insert_resource(ToolModes {
            road: RoadMode::Junction,
            ..default()
        });
        app.insert_resource(RoadChoice::default());
        app.insert_resource(ToolOptions {
            ring_brush: Some(citysim_sim::RoundaboutSize::Small),
            ..default()
        });
        app.insert_resource(UiState::default());
        app.insert_resource(CommandTime(0.0));
        app.init_resource::<Messages<UiAction>>();
        app.init_resource::<Messages<SimCommand>>();
        app.init_resource::<Messages<Toast>>();
        let mut state = state_at([200.0, 1028.0]);
        // The last part of a plan still to go out.
        let part = Command::SetNodeControl {
            node,
            control: JunctionSetting::Signal,
        };
        state.outbox.push_back((part.clone(), 0.1));
        app.insert_resource(state);
        app.insert_resource(SimWorld {
            world: w,
            generation: 0,
        });
        let frame = |app: &mut bevy::ecs::world::World| -> Vec<Command> {
            app.run_system_once(use_tool).unwrap();
            let sent: Vec<Command> = app
                .resource_mut::<Messages<SimCommand>>()
                .drain()
                .map(|c| c.0)
                .collect();
            // `GameSet::Sim`: what was sent is applied.
            let mut sim = app.resource_mut::<SimWorld>();
            for c in &sent {
                sim.world.apply(c.clone()).unwrap();
            }
            app.resource_mut::<ButtonInput<MouseButton>>().clear();
            sent
        };
        // The click's frame sends the plan's last part only.
        assert_eq!(frame(&mut app), vec![part]);
        assert_eq!(app.resource::<ToolState>().junction_wait, Some(node));
        // The next frame the ring, checked on the world the plan left.
        let sent = frame(&mut app);
        assert_eq!(
            sent,
            vec![Command::SetRoundabout {
                node,
                size: Some(citysim_sim::RoundaboutSize::Small)
            }]
        );
        let state = app.resource::<ToolState>();
        assert!(state.junction_wait.is_none());
        let rec = state.undo.last().expect("an undo record");
        assert_eq!(rec.label(), "roundabout");
        assert!(rec.edit.changes_roads());
        assert!(citysim_sim::roundabout::roundabout(&app.resource::<SimWorld>().world, node).is_some());
        // Nothing more goes out.
        assert!(frame(&mut app).is_empty());
    }

    #[test]
    fn a_large_grid_pending_never_holds_up_a_frame() {
        // The owner's case: a grid of a hundred blocks hanging on the
        // cursor while the camera moves, so its depth changes from frame to
        // frame. Checking it takes many frames; the frame must not wait for
        // it (only the first frame of a plan waits, at most
        // `planner::WAIT`).
        let (sim, g) = grown_city_and_grid();
        let started = std::time::Instant::now();
        let (want, _) = plan::evaluate(&plan::scratch(&sim.world), &grid_ops(&g));
        let plain_ms = started.elapsed().as_secs_f32() * 1e3;
        assert!(want.first_error().is_none());
        // Generous for CI's two-core runner; about 30 ms on a desktop.
        assert!(plain_ms < 1_500.0, "checking the grid took {plain_ms:.0} ms");
        let mut state = ToolState::default();
        let mut worst = 0.0f32;
        for frame in 0..40 {
            let nv = 11 + (frame / 3) % 4;
            let t = std::time::Instant::now();
            refresh_plan(
                &mut state,
                &sim,
                grid_pending(GridFrame { nv, ..g }),
                frame as f32 / 60.0,
            );
            worst = worst.max(t.elapsed().as_secs_f32() * 1e3);
        }
        assert!(worst < 25.0, "a frame spent {worst:.1} ms on the plan");
        // Held still, the plan arrives and is exactly the plain one.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            refresh_plan(&mut state, &sim, grid_pending(g), 1.0);
            if !state.plan.stale && state.plan.pending == grid_pending(g) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "the plan never arrived");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(state.plan.eval, want);
        assert_eq!(state.plan.pieces, want.pieces());
    }
}

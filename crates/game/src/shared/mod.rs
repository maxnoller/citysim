//! Everything the `gfx` and `ui` halves of the game share, and nothing
//! else. `gfx` and `ui` never import from each other; they talk only through
//! the resources, messages and types here. `dev` tooling may use them too.
//!
//! By concern (submodules, all re-exported here):
//! * [`sim`]: the simulation driver;
//! * [`hover`]: the pointer;
//! * [`tools`]: tool feedback;
//! * [`selection`]: what is picked, and where it is drawn;
//! * [`camera`]: the world camera and requests to it;
//! * [`display`]: overlay and the maps' scales, quality, display settings, performance probe;
//! * [`coords`]: sim <-> Bevy coordinates.
//!
//! Who writes and who reads each item (dev = `crate::dev` and the dev
//! tooling inside gfx and ui: bench, recorder, UI shots, tool demos):
//!
//! | item | written by | read by |
//! |---|---|---|
//! | `SimWorld` | shared (`apply_commands`, `step_sim`); `replace`: ui save/load, dev | everyone |
//! | `SimClock` | ui (`paused`, `speed`; `hold` while a plan goes out in parts), dev | shared (`fixed_rate`, `step_sim`), ui, gfx recorder |
//! | `SimCommand` (message) | ui tools, panel, budget, controls; dev | shared (`apply_commands`) |
//! | `LastCommand`, `CommandTime` | shared | ui (top, menu; tools sends plans in parts by `CommandTime`), bench |
//! | `SceneReady` | gfx (`loading`) | ui (loading card), dev (stills, autoshot, control) |
//! | `HoveredCell`, `HoveredPoint` | shared (`compute_hover`) | gfx (cursor), ui (tools), dev |
//! | `PointerOverUi` | ui (`pointer`) | shared, gfx (camera), ui |
//! | `CameraInputBlocked` | ui (`controls`) | gfx (camera) |
//! | `ScriptPointer` | dev (bench scripts) | shared, ui (tools) |
//! | `ActiveTool`, `ToolModes`, `RoadChoice` | ui | gfx (cursor, guides, zones, lots), ui |
//! | `ToolPreview` | ui (tools) | gfx (cursor), ui (context) |
//! | `SnapFeedback` | ui (tools) | gfx (guides) |
//! | `CurveToolView` | ui (tools) | gfx (road_tool, trees) |
//! | `LineToolView` | ui (tools) | gfx (transit) |
//! | `WorldHighlight` | ui (tools, panel) | gfx (guides, vehicles, people), ui |
//! | `RouteView` | ui (`route`) | gfx (route, vehicles, people), dev |
//! | `DrawnPoses` | gfx (`vehicles::DrawnSet`) | gfx (camera, route, guides), ui (panel's leader line) |
//! | `WorldCamera` (component) | gfx (spawns it) | ui, dev |
//! | `CameraOverride` | dev (autoshot, stills, control, UI shots) | gfx (camera) |
//! | `CameraFollow` | ui (panel, each frame while following) | gfx (camera, vehicles, people), dev |
//! | `CameraGoTo` (message) | ui (route, civic, shots) | gfx (camera) |
//! | `OverlayMode` (incl. the service maps), `GraphicsQuality`, `DisplaySettings` | ui (controls, tray, settings) | gfx |
//! | `FieldScale`, `CoverBand`, `WasteBand`, `SchoolBand` and the traffic bands (constants and functions) | shared | gfx (overlays), ui (legends, cards) |
//! | `PerfProbe` | ui (`detail`), gfx (`render`) | ui (perf panel) |
//! | `SettingsFile` | dev (at start-up: `None` for windowless and scripted runs) | ui (settings) |

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use citysim_sim::command::{NodeChange, PieceChange};
use citysim_sim::services::Facility;
use citysim_sim::{
    BuildingId, Cell, CellRef, CitizenId, Command, CommandError, Curve, NodeId, Outcome, RoadKind, SegmentId,
    TICKS_PER_SECOND, VehicleId, World, Zone,
};

mod camera;
mod coords;
mod display;
mod hover;
mod selection;
mod sim;
mod tools;
pub use camera::*;
pub use coords::*;
pub use display::*;
pub use hover::*;
pub use selection::*;
pub use sim::*;
pub use tools::*;

// ---------------------------------------------------------------- ordering

/// Frame phases, run in this order every `Update`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameSet {
    /// Read devices: ui sets `PointerOverUi`; dev scripts inject input here.
    Input,
    /// Shared computes `HoveredCell`.
    Hover,
    /// Tools (ui) and camera control (gfx). Tools emit `SimCommand`s.
    Tools,
    /// Shared applies queued `SimCommand`s to the World.
    Sim,
    /// Draw: gfx rebuilds meshes, ui updates the HUD.
    Render,
}

/// `FixedUpdate` set containing `World::step` calls (order after it to
/// observe the stepped world).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SimStep;

// ---------------------------------------------------------------- plugin

pub struct SharedPlugin;

impl Plugin for SharedPlugin {
    fn build(&self, app: &mut App) {
        let seed = std::env::var("CITYSIM_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        app.insert_resource(SimWorld {
            world: World::new(seed),
            generation: 0,
        })
        .insert_resource(Time::<Fixed>::from_hz(TICKS_PER_SECOND as f64))
        .init_resource::<SimClock>()
        .init_resource::<LastCommand>()
        .init_resource::<ActiveTool>()
        .init_resource::<HoveredCell>()
        .init_resource::<HoveredPoint>()
        .init_resource::<PointerOverUi>()
        .init_resource::<ScriptPointer>()
        .init_resource::<CommandTime>()
        .init_resource::<CameraInputBlocked>()
        .init_resource::<ToolPreview>()
        .init_resource::<OverlayMode>()
        .init_resource::<GraphicsQuality>()
        .init_resource::<CameraOverride>()
        .init_resource::<RoadChoice>()
        .init_resource::<ToolModes>()
        .init_resource::<SnapFeedback>()
        .init_resource::<WorldHighlight>()
        .init_resource::<DisplaySettings>()
        .init_resource::<CurveToolView>()
        .init_resource::<LineToolView>()
        .init_resource::<CameraFollow>()
        .init_resource::<DrawnPoses>()
        .init_resource::<RouteView>()
        .init_resource::<PerfProbe>()
        .init_resource::<SettingsFile>()
        .add_message::<CameraGoTo>()
        // Without gfx there is nothing to wait for.
        .insert_resource(SceneReady(!cfg!(feature = "gfx")))
        .add_message::<SimCommand>()
        .configure_sets(
            Update,
            (
                GameSet::Input,
                GameSet::Hover,
                GameSet::Tools,
                GameSet::Sim,
                GameSet::Render,
            )
                .chain(),
        )
        .add_systems(FixedUpdate, step_sim.in_set(SimStep))
        .add_systems(First, fixed_rate)
        .add_systems(Update, compute_hover.in_set(GameSet::Hover))
        .add_systems(Update, apply_commands.in_set(GameSet::Sim));
    }
}

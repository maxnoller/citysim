//! The performance panel: F3 (or Settings) switches it off, small or full;
//! the choice is remembered in the settings file.
//!
//! * Small: a plate under the city plate with frames per second, frame
//!   time and a three-second graph.
//! * Full: a docked two-column panel at the left edge: frames (now, ten
//!   second average, slowest 1 %, frame time and a five-second graph in
//!   which a stutter shows as a spike), where the frame goes (CPU of the
//!   game update and of the render thread against GPU time, the slowest GPU
//!   passes), the simulation (time per step, steps a second against the
//!   target, keeping up or not), resources (the game's CPU and memory,
//!   system memory, the game's GPU memory), the scene (entities, draw calls,
//!   triangles, cars against the vehicle budget, citizens, buildings) and
//!   the setup (graphics card, API and driver, resolution, quality, vsync).
//!
//! Costs: closed, none of its systems runs and gfx measures nothing
//! (`shared::PerfProbe::detail`). Small records one frame time a frame.
//! Full also times the game update and every simulation step, samples the
//! process off the main thread once a second (`sysinfo`), and has gfx fill
//! `PerfProbe::render`. Texts change four times a second, the graphs ten
//! times; nothing is rebuilt.
//!
//! `CITYSIM_PERF=off|small|full` sets the starting size (development).

use std::collections::VecDeque;
use std::time::Instant;

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};
use bevy::ui::ComputedNode;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial, UiMaterialPlugin};
use bevy::window::{PresentMode, PrimaryWindow};
use citysim_sim::TICKS_PER_SECOND;

use super::UiState;
use super::plate::{PlateCache, PlateMaterial, PlateStyle};
use super::theme::{self as t, UiFonts, icon};
use super::widgets::{
    ButtonFg, ButtonKind, Ellipsis, Tooltip, UiAction, UiButton, approach, caps, info_tip, label, layout, plate_node,
    plate_shadow, slant_rule, spawn_button,
};
use crate::shared::{GameSet, GraphicsQuality, PerfDetail, PerfProbe, SimClock, SimStep, SimWorld};

mod graph;
mod layout;
mod measure;
mod update;
pub use graph::*;
pub(super) use layout::FullRoot;
use layout::*;
pub use measure::*;
use update::*;

/// Frames kept for the averages (seconds).
const KEEP_S: f64 = 10.0;
/// "Now": the frames of the last half second.
const NOW_S: f64 = 0.5;
/// Seconds between text updates and between graph updates.
const TEXT_S: f32 = 0.25;
const GRAPH_S: f32 = 0.1;
/// The full graph: five seconds in 100 columns; the small one three in 36.
const GRAPH_SPAN_S: f64 = 5.0;
const GRAPH_COLS: usize = 100;
const SPARK_SPAN_S: f64 = 3.0;
const SPARK_COLS: usize = 36;
/// A frame over this is over budget (60 frames a second).
pub const BUDGET_MS: f32 = 1000.0 / 60.0;
/// Graph scales (ms at the top).
const SCALES: [f32; 4] = [25.0, 50.0, 100.0, 200.0];
/// Seconds between process samples.
const PROC_S: f32 = 1.0;
/// Simulation rate window (seconds).
const RATE_S: f64 = 2.0;

/// Where the panels hang (logical px): under the city plate.
pub(super) const TOP: f32 = 68.0;
pub(super) const SMALL_H: f32 = 40.0;
const COL_A: f32 = 292.0;
const COL_B: f32 = 262.0;
const PAD: f32 = 20.0;
const GAP: f32 = 16.0;
/// Columns, the rule between them, padding and the edge line.
pub(super) const FULL_W: f32 = PAD + COL_A + GAP + 1.0 + GAP + COL_B + PAD + t::LW;
const GRAPH_H: f32 = 76.0;
const PASSES: usize = 4;

pub struct PerfPlugin;

impl Plugin for PerfPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiMaterialPlugin::<GraphMaterial>::default())
            .init_resource::<Frames>()
            .init_resource::<Proc>()
            .add_systems(Startup, spawn_panels)
            .add_systems(PostStartup, detail_from_env)
            .add_systems(First, main_begin.before(bevy::time::TimeSystems).run_if(full))
            .add_systems(Last, main_end.run_if(full))
            .add_systems(
                FixedUpdate,
                (sim_begin.before(SimStep), sim_end.after(SimStep)).run_if(full),
            )
            .add_systems(Update, show_panels.in_set(GameSet::Render))
            .add_systems(
                Update,
                (
                    record_frame,
                    sample_process.run_if(full),
                    update_texts,
                    update_graphs,
                    fit_full,
                    place_toasts,
                )
                    .chain()
                    .after(show_panels)
                    .in_set(GameSet::Render)
                    .run_if(shown),
            );
    }
}

/// `CITYSIM_PERF=off|small|full` (development, benchmarks): the starting
/// size, over the saved one.
fn detail_from_env(mut ui: ResMut<UiState>) {
    let d = match std::env::var("CITYSIM_PERF").as_deref() {
        Ok("off") => PerfDetail::Off,
        Ok("small") => PerfDetail::Small,
        Ok("full") => PerfDetail::Full,
        _ => return,
    };
    ui.perf = d;
}

fn shown(ui: Res<UiState>) -> bool {
    ui.perf != PerfDetail::Off
}

fn full(ui: Res<UiState>) -> bool {
    ui.perf == PerfDetail::Full
}

/// F3: off, small, full, off.
pub fn next_detail(d: PerfDetail) -> PerfDetail {
    match d {
        PerfDetail::Off => PerfDetail::Small,
        PerfDetail::Small => PerfDetail::Full,
        PerfDetail::Full => PerfDetail::Off,
    }
}

// ---------------------------------------------------------------- measuring

// ---------------------------------------------------------------- the graph material

// ---------------------------------------------------------------- layout

// ---------------------------------------------------------------- updating

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysinfo_is_built_once() {
        // The panel's sysinfo is the one Bevy's diagnostics bring (#31): two versions would compile and link both.
        let lock = include_str!("../../../../../Cargo.lock");
        let n = lock.lines().filter(|l| *l == "name = \"sysinfo\"").count();
        assert_eq!(
            n, 1,
            "sysinfo appears {n} times in Cargo.lock: match the game's to Bevy's"
        );
    }

    fn steady(ms: f32, secs: f64) -> VecDeque<(f64, f32)> {
        let mut v = VecDeque::new();
        let mut t = 0.0;
        while t < secs {
            t += ms as f64 / 1000.0;
            v.push_back((t, ms));
        }
        v
    }

    #[test]
    fn steady_frames_read_as_their_rate() {
        let v = steady(10.0, 5.0);
        let now = v.back().unwrap().0;
        let s = frame_stats(&v, now).unwrap();
        assert!((s.fps - 100.0).abs() < 0.5, "{s:?}");
        assert!((s.fps_avg - 100.0).abs() < 0.5, "{s:?}");
        assert!((s.low_1 - 100.0).abs() < 0.5, "{s:?}");
        assert_eq!(s.max_ms, 10.0);
    }

    #[test]
    fn a_stall_shows_in_the_slowest_frames_and_as_a_wide_spike() {
        let mut v = steady(10.0, 3.0);
        let mut t = v.back().unwrap().0 + 0.25;
        v.push_back((t, 250.0));
        for _ in 0..100 {
            t += 0.01;
            v.push_back((t, 10.0));
        }
        let s = frame_stats(&v, t).unwrap();
        assert_eq!(s.max_ms, 250.0);
        // 401 frames: the slowest 4 include the stall.
        assert!(s.low_1 < 20.0, "{s:?}");
        let cols = columns(&v, t, 5.0, 100);
        // 50 ms columns: the stall covers five of them.
        let hot = cols.iter().filter(|&&c| c == 250.0).count();
        assert!((5..=6).contains(&hot), "{hot} {cols:?}");
        // The oldest columns (before the first frame) are unknown.
        assert_eq!(cols[0], -1.0);
        assert_eq!(*cols.last().unwrap(), 10.0);
        assert_eq!(graph_scale(250.0), 200.0);
        assert_eq!(graph_scale(10.0), 25.0);
        assert_eq!(graph_scale(30.0), 50.0);
    }

    #[test]
    fn f3_cycles() {
        let mut d = PerfDetail::Off;
        let mut seen = vec![];
        for _ in 0..3 {
            d = next_detail(d);
            seen.push(d);
        }
        assert_eq!(seen, [PerfDetail::Small, PerfDetail::Full, PerfDetail::Off]);
    }

    #[test]
    fn pass_names_read_as_words() {
        assert_eq!(pass_name("main_opaque_pass_3d"), "Opaque");
        assert_eq!(pass_name("per_view_shadow_pass"), "Shadows");
        assert_eq!(pass_name("some_new_pass"), "Some new pass");
        assert_eq!(cpu_name("AMD Ryzen 5 2600X Six-Core Processor"), "AMD Ryzen 5 2600X");
        assert_eq!(
            cpu_name("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"),
            "Intel Core i7-8700K"
        );
    }
}

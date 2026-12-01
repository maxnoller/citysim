//! Development-only tooling, owned by neither gfx nor ui. Uses only
//! `crate::shared`, Bevy input and the sim.
//!
//! Environment variables:
//! * `CITYSIM_DEMO=town|city|hierarchy|organic|shapes|rings|jam` — a real town built by the sim's scripted
//!   players and fast-forwarded before the first frame (see `scenario`); `models` = the model sheet
//!   (`sheet`: every generated model lined up, named views for `CITYSIM_STILLS_LIST`).
//! * `CITYSIM_AUTOSHOT=out.png` (or `--autoshot out.png`) — screenshot and
//!   exit; `CITYSIM_SHOT_VIEW=wide|street|close`, `CITYSIM_SHOT_DELAY=secs`,
//!   `CITYSIM_SHOT_OVERLAY=none|zones|traffic`, `CITYSIM_SHOT_SIZE=1920x1080`.
//! * `CITYSIM_STILLS=dir` — windowless screenshots, several from one start
//!   (`CITYSIM_STILLS_LIST`, see `stills`).
//! * `CITYSIM_LOG_FPS=1` — log frame time / FPS every second.
//! * `CITYSIM_CONTROL=dir` — file control channel for scripted play-throughs
//!   (`scripts/play.py`, see `control`).
//!
//! Every windowless or scripted run (`SCRIPTED_FLAGS`) starts from default settings and never writes the player's
//! settings file; with `CITYSIM_CONFIG_DIR` it uses that folder instead.

mod autoshot;
mod control;
mod scenario;
mod shapes;
pub mod sheet;
mod stills;

use bevy::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoKind {
    /// Real town of ~1,500 residents (scripted grid player).
    Town,
    /// Real city of ~5,000 residents (scripted grid player).
    City,
    /// Bad layout with one overloaded junction, morning rush.
    Jam,
    /// Round-2 hierarchy city: avenues as arterials, streets inside the
    /// blocks (`GridPlayer::hierarchy`), ~10,000 residents.
    Hierarchy,
    /// The sim's free-form town (`scenarios::organic`: curved avenue, a
    /// grid turned 17 degrees, a ring, a cul-de-sac estate), ~4,000
    /// residents.
    Organic,
    /// gfx's road-shape test town (`shapes`): odd-angle junctions, a
    /// rotated grid, a ring, cul-de-sacs.
    Shapes,
    /// A town with roundabouts of every size (`rings`).
    Rings,
    /// The model sheet (`sheet`): every generated model lined up.
    Models,
    /// A German-style town (`scenarios::european`): an old core of shops
    /// below flats in a ring road, a market square and a pedestrian street,
    /// 19th-century blocks and houses round it, workshops by the highway.
    European,
    /// The same town with its works upwind or downwind of the homes
    /// (`scenarios::works_and_homes`), on its fourth day.
    WorksUpwind,
    WorksDownwind,
    /// The highway built on past its stub with a ramp off it into a grid of
    /// streets that a diagonal street cuts into wedge blocks (`gateway`).
    Gateway,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotView {
    Wide,
    Street,
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShotConfig {
    pub path: String,
    pub view: ShotView,
    /// Real seconds to wait before capturing.
    pub delay: f32,
    /// Overlay to show (`CITYSIM_SHOT_OVERLAY=none|zones|traffic`).
    pub overlay: crate::shared::OverlayMode,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DevConfig {
    pub demo: Option<DemoKind>,
    pub shot: Option<ShotConfig>,
    /// Control channel directory (`CITYSIM_CONTROL`).
    pub control: Option<std::path::PathBuf>,
    /// A windowless or scripted run (`SCRIPTED_FLAGS`, or `--autoshot`): it starts from default settings and never
    /// writes the player's settings file.
    pub scripted: bool,
}

/// The flags that make a run windowless or scripted. Such a run must neither depend on the player's settings nor
/// change them, so it reads and writes settings only in an explicit `CITYSIM_CONFIG_DIR`.
pub const SCRIPTED_FLAGS: [&str; 11] = [
    "CITYSIM_STILLS",
    "CITYSIM_BENCH",
    "CITYSIM_RECORD",
    "CITYSIM_AUTOSHOT",
    "CITYSIM_CONTROL",
    "CITYSIM_UI_SHOTS",
    "CITYSIM_UI_TOUR",
    "CITYSIM_FOLLOW",
    "CITYSIM_GFX_TOUR",
    "CITYSIM_GFX_TOOLDEMO",
    "CITYSIM_FRAME_STEP",
];

/// Whether any of `SCRIPTED_FLAGS` is on (set, not empty, not `0`), reading variables through `var`.
pub fn scripted_by(var: impl Fn(&str) -> Option<String>) -> bool {
    SCRIPTED_FLAGS
        .iter()
        .any(|k| var(k).is_some_and(|v| !v.is_empty() && v != "0"))
}

/// The settings folder of a run: the player's for play, only an explicit one (`explicit`) for a scripted run.
pub fn settings_dir(
    scripted: bool,
    explicit: Option<std::path::PathBuf>,
    player: impl FnOnce() -> std::path::PathBuf,
) -> Option<std::path::PathBuf> {
    if scripted {
        explicit
    } else {
        Some(explicit.unwrap_or_else(player))
    }
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok().and_then(|s| s.parse().ok())
}

impl DevConfig {
    pub fn from_env() -> DevConfig {
        let args: Vec<String> = std::env::args().collect();
        let arg_after = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let demo = match arg_after("--demo")
            .or_else(|| std::env::var("CITYSIM_DEMO").ok())
            .as_deref()
        {
            Some("town") => Some(DemoKind::Town),
            Some("city") => Some(DemoKind::City),
            Some("jam") => Some(DemoKind::Jam),
            Some("hierarchy") => Some(DemoKind::Hierarchy),
            Some("organic") => Some(DemoKind::Organic),
            Some("shapes") => Some(DemoKind::Shapes),
            Some("rings") => Some(DemoKind::Rings),
            Some("european") => Some(DemoKind::European),
            Some("works_upwind") => Some(DemoKind::WorksUpwind),
            Some("works_downwind") => Some(DemoKind::WorksDownwind),
            Some("models") => Some(DemoKind::Models),
            Some("gateway") => Some(DemoKind::Gateway),
            Some("" | "0") | None => None,
            Some(other) => {
                eprintln!(
                    "unknown CITYSIM_DEMO={other:?} (use town, city, hierarchy, organic, shapes, rings, european, works_upwind, works_downwind, gateway, models or jam)"
                );
                None
            }
        };
        let shot = arg_after("--autoshot")
            .or_else(|| std::env::var("CITYSIM_AUTOSHOT").ok())
            .filter(|p| !p.is_empty())
            .map(|path| ShotConfig {
                path,
                view: match std::env::var("CITYSIM_SHOT_VIEW").as_deref() {
                    Ok("street") => ShotView::Street,
                    Ok("close") => ShotView::Close,
                    _ => ShotView::Wide,
                },
                delay: env_f32("CITYSIM_SHOT_DELAY")
                    .or_else(|| env_f32("CITYSIM_AUTOSHOT_DELAY"))
                    .unwrap_or(3.0),
                overlay: match std::env::var("CITYSIM_SHOT_OVERLAY").as_deref() {
                    Ok("zones") => crate::shared::OverlayMode::Zones,
                    Ok("traffic") => crate::shared::OverlayMode::Traffic,
                    Ok("parking") => crate::shared::OverlayMode::Parking,
                    Ok("air") => crate::shared::OverlayMode::Air,
                    Ok("noise") => crate::shared::OverlayMode::Noise,
                    Ok("value") => crate::shared::OverlayMode::LandValue,
                    _ => crate::shared::OverlayMode::None,
                },
            });
        let scripted = shot.is_some() || scripted_by(|k| std::env::var(k).ok());
        DevConfig {
            demo,
            shot,
            control: std::env::var_os("CITYSIM_CONTROL")
                .filter(|d| !d.is_empty())
                .map(Into::into),
            scripted,
        }
    }
}

pub struct DevPlugin {
    pub config: DevConfig,
}

impl Plugin for DevPlugin {
    fn build(&self, app: &mut App) {
        let c = &self.config;
        // Decided once, here, for every part that reads or writes settings.
        app.insert_resource(crate::shared::SettingsFile {
            dir: settings_dir(
                c.scripted,
                crate::shared::explicit_config_dir(),
                crate::shared::player_config_dir,
            ),
        });
        if let Some(kind) = c.demo {
            app.add_plugins(scenario::ScenarioPlugin { kind });
        }
        // `CITYSIM_FRAME_STEP=fps`: every frame advances exactly 1 / fps of
        // game time, however long it took (real play recorded on a slow
        // renderer: drop the repeated frames of a screen capture and play
        // the rest at `fps` for smooth motion).
        if let Some(fps) = std::env::var("CITYSIM_FRAME_STEP")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|f| *f > 0.0)
        {
            app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_secs_f64(1.0 / fps),
            ));
        }
        if std::env::var("CITYSIM_LOG_FPS").is_ok_and(|v| !v.is_empty() && v != "0") {
            app.add_plugins((
                bevy::diagnostic::FrameTimeDiagnosticsPlugin::default(),
                bevy::diagnostic::LogDiagnosticsPlugin::default(),
            ));
        }
        if let Some(dir) = &c.control {
            app.add_plugins(control::ControlPlugin { dir: dir.clone() });
        }
        if stills::enabled() {
            app.add_plugins(stills::StillsPlugin { demo: c.demo });
        }
        if let Some(shot) = &c.shot {
            app.add_plugins(autoshot::AutoshotPlugin {
                shot: shot.clone(),
                demo: c.demo,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn every_scripted_mode_keeps_off_the_player_settings() {
        for flag in SCRIPTED_FLAGS {
            let on = |k: &str| (k == flag).then(|| "x".to_string());
            assert!(scripted_by(on), "{flag} is a scripted run");
            assert_eq!(settings_dir(true, None, || PathBuf::from("/player")), None);
        }
        let off = |k: &str| (k == "CITYSIM_STILLS").then(|| "0".to_string());
        assert!(!scripted_by(off), "a flag set to 0 is off");
        assert!(!scripted_by(|_| Some(String::new())), "an empty flag is off");
    }

    #[test]
    fn an_explicit_folder_is_used_by_scripted_runs_and_play() {
        let explicit = || Some(PathBuf::from("/tmp/cfg"));
        assert_eq!(settings_dir(true, explicit(), || PathBuf::from("/player")), explicit());
        assert_eq!(settings_dir(false, explicit(), || PathBuf::from("/player")), explicit());
        assert_eq!(
            settings_dir(false, None, || PathBuf::from("/player")),
            Some(PathBuf::from("/player"))
        );
    }
}

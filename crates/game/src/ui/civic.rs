//! Fire, police and health in the interface: the town's figures (`services::civic_view`, which samples the
//! buildings, so it is kept here and refreshed twice a second while something shows it), the calls as toasts with a
//! way to the place, and the words for stations, vehicles, calls and response times.

use bevy::prelude::*;
use citysim_sim::services::{self, CivicView, IncidentKind, Notice, NoticeKind, Service};
use citysim_sim::{BuildingId, VehicleClass, World};

use super::people::building_name;
use super::toasts::{Toast, ToastKind};
use super::tools::ToolOptions;
use super::widgets::UiAction;
use super::{CityPage, InfoTray, UiState};
use crate::shared::{ActiveTool, CameraGoTo, GameSet, OverlayMode, SimWorld};

pub struct CivicPlugin;

impl Plugin for CivicPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CivicFigures>().add_systems(
            Update,
            (refresh_figures, notice_toasts, show_place).in_set(GameSet::Render),
        );
    }
}

/// Seconds between refreshes of the town's figures.
const REFRESH_S: f32 = 0.5;

/// Real seconds untreated patients are gathered into one toast.
const UNTREATED_GROUP_S: f32 = 20.0;

/// The town's fire, police and health figures, as last sampled (`None` until something has shown them).
#[derive(Resource, Debug, Default)]
pub struct CivicFigures {
    pub view: Option<CivicView>,
    /// Bumped at every refresh (texts keyed on it redraw).
    pub version: u64,
    age: f32,
    generation: u64,
}

/// Is anything on screen that reads the town's figures?
fn figures_wanted(ui: &UiState, overlay: OverlayMode, tool: ActiveTool, opts: &ToolOptions) -> bool {
    use citysim_sim::services::Group;
    let map = matches!(overlay, OverlayMode::Service(s) if s.is_emergency()) && ui.tray == Some(InfoTray::Maps);
    let drawer = matches!(tool, ActiveTool::Place(_)) && matches!(opts.service_group, Group::Safety | Group::Health);
    ui.window == Some(CityPage::Safety) || map || drawer
}

fn refresh_figures(
    time: Res<Time<Real>>,
    sim: Res<SimWorld>,
    ui: Res<UiState>,
    overlay: Res<OverlayMode>,
    tool: Res<ActiveTool>,
    opts: Res<ToolOptions>,
    mut figs: ResMut<CivicFigures>,
) {
    if !figures_wanted(&ui, *overlay, *tool, &opts) {
        // Fresh the moment something shows them again.
        figs.age = f32::INFINITY;
        return;
    }
    figs.age += time.delta_secs();
    if figs.age < REFRESH_S && figs.generation == sim.generation {
        return;
    }
    figs.age = 0.0;
    figs.generation = sim.generation;
    figs.view = Some(services::civic_view(&sim.world));
    figs.version += 1;
}

/// "Show" on a toast: the camera goes to the building (its panel opens in `panel/`).
fn show_place(
    mut actions: MessageReader<UiAction>,
    sim: Res<SimWorld>,
    mut ui: ResMut<UiState>,
    mut go: MessageWriter<CameraGoTo>,
) {
    for a in actions.read() {
        if let UiAction::ShowPlace(b) = *a {
            let at = sim
                .world
                .buildings
                .get(b)
                .map(|x| x.center())
                .or_else(|| last_place(&sim.world, b));
            if let Some(at) = at {
                ui.following = false;
                go.write(CameraGoTo {
                    focus: at,
                    distance: Some(220.0),
                });
            }
        }
    }
}

/// Where a building that is gone (burnt out) stood: its last notice.
fn last_place(w: &World, b: BuildingId) -> Option<[f32; 2]> {
    w.services
        .civic
        .notices
        .iter()
        .rev()
        .find(|n| n.building == b)
        .map(|n| n.at)
}

/// What the toasts have told, and the untreated patients waiting to be told together.
#[derive(Default)]
struct Told {
    generation: Option<u64>,
    /// The newest notice told: its tick and how many of that tick.
    tick: u64,
    at_tick: usize,
    untreated: u32,
    untreated_at: Option<BuildingId>,
    since: f32,
    /// The names of the buildings on fire lately: a burnt-out building is gone by the time it is told.
    names: std::collections::VecDeque<(BuildingId, String)>,
}

/// Names of burning buildings kept.
const NAMES_KEPT: usize = 64;

/// The calls as toasts: every fire (the alarm, put out in time, damage, burnt out, no station), and the patients
/// not reached in time gathered over `UNTREATED_GROUP_S`.
fn notice_toasts(time: Res<Time<Real>>, sim: Res<SimWorld>, mut told: Local<Told>, mut out: MessageWriter<Toast>) {
    let w = &sim.world;
    let notices = &w.services.civic.notices;
    let newest = notices.back().map_or(0, |n| n.tick);
    let at_newest = notices.iter().filter(|n| n.tick == newest).count();
    // A new world (a load, the start): what it brought along is not news, unless it came in this last second.
    if told.generation != Some(sim.generation) {
        let fresh = w.time.tick.saturating_sub(citysim_sim::TICKS_PER_SECOND as u64);
        let old = notices.iter().rev().find(|n| n.tick < fresh).map_or(0, |n| n.tick);
        *told = Told {
            generation: Some(sim.generation),
            tick: old,
            at_tick: notices.iter().filter(|n| n.tick == old).count(),
            ..default()
        };
    }
    let mut seen_at_tick = 0;
    for n in notices.iter() {
        if n.tick < told.tick {
            continue;
        }
        if n.tick == told.tick {
            seen_at_tick += 1;
            if seen_at_tick <= told.at_tick {
                continue;
            }
        }
        if n.kind == NoticeKind::Untreated {
            told.untreated += 1;
            told.untreated_at = Some(n.building);
            continue;
        }
        if w.buildings.contains_key(n.building) && !told.names.iter().any(|x| x.0 == n.building) {
            told.names.push_back((n.building, building_name(w, n.building)));
            if told.names.len() > NAMES_KEPT {
                told.names.pop_front();
            }
        }
        let known = told.names.iter().find(|x| x.0 == n.building).map(|x| x.1.clone());
        if let Some(t) = notice_toast(w, n, known) {
            out.write(t);
        }
    }
    if newest > told.tick || (newest == told.tick && at_newest > told.at_tick) {
        told.tick = newest;
        told.at_tick = at_newest;
    }
    if told.untreated > 0 {
        told.since += time.delta_secs();
        if told.since >= UNTREATED_GROUP_S || told.untreated >= 5 {
            let toast = if told.untreated == 1 {
                let t = Toast::new(ToastKind::Warning, "A patient was not reached in time");
                match told.untreated_at.filter(|b| w.buildings.contains_key(*b)) {
                    Some(b) => t.show(b),
                    None => t,
                }
            } else {
                Toast::new(
                    ToastKind::Warning,
                    format!("{} patients were not reached in time", told.untreated),
                )
            };
            out.write(toast);
            told.untreated = 0;
            told.untreated_at = None;
            told.since = 0.0;
        }
    }
}

/// The toast of one notice (`None`: not worth one); `known`: the building's name as told before.
fn notice_toast(w: &World, n: &Notice, known: Option<String>) -> Option<Toast> {
    let here = w.buildings.contains_key(n.building);
    let name = || {
        known.clone().unwrap_or_else(|| {
            if here {
                building_name(w, n.building)
            } else {
                "A building".to_string()
            }
        })
    };
    let what = capital(n.incident.name());
    let toast = match n.kind {
        NoticeKind::Alarm => Toast::new(ToastKind::Warning, format!("{what} at {}", name())),
        NoticeKind::InTime if n.incident == IncidentKind::Fire => {
            Toast::new(ToastKind::Success, format!("Fire at {} put out in time", name()))
        }
        NoticeKind::InTime => return None,
        NoticeKind::Damaged => Toast::new(ToastKind::Warning, format!("{} damaged by fire", name())),
        // (By the time it is told the building is gone: its name is the one its fire was told with.)
        NoticeKind::BurntOut => Toast::new(ToastKind::Error, format!("{} burnt out", name())),
        NoticeKind::NoStation => Toast::new(
            ToastKind::Error,
            format!("No {} reaches {}", station_word(n.incident.service()), name()),
        ),
        NoticeKind::Untreated => return None,
    };
    Some(if here { toast.show(n.building) } else { toast })
}

// ---------------------------------------------------------------- words

/// First letter upper case.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The vehicle a service sends.
pub fn class_of(s: Service) -> VehicleClass {
    services::fleet::class_of(s)
}

/// "2 fire engines", "1 ambulance", "4 refuse lorries".
pub fn vehicles_word(c: VehicleClass, n: u32) -> String {
    let name = c.name();
    if n == 1 {
        format!("1 {name}")
    } else if let Some(stem) = name.strip_suffix("ry") {
        format!("{n} {stem}ries")
    } else {
        format!("{n} {name}s")
    }
}

/// What answers a service's calls, for "No fire station reaches it".
pub fn station_word(s: Service) -> &'static str {
    match s {
        Service::Fire => "fire station",
        Service::Police => "police station",
        _ => "ambulance",
    }
}

/// The calls of a service in words ("fires", "break-ins", "medical calls").
pub fn calls_word(s: Service) -> &'static str {
    match s {
        Service::Fire => "fires",
        Service::Police => "break-ins",
        _ => "medical calls",
    }
}

/// A response time as travel time ("1 min 20 s"; "—" for none).
pub fn response_text(secs: f32) -> String {
    super::bar::commute_text(secs)
}

/// The share of calls answered in time ("83%", "—" with no calls).
pub fn in_time_text(in_time: u32, calls: u32) -> String {
    if calls == 0 {
        "\u{2014}".into()
    } else {
        super::format::percent((in_time as f32 / calls as f32 * 100.0).round() / 100.0)
    }
}

/// The tone of a share answered in time.
pub fn in_time_tone(in_time: u32, calls: u32) -> super::readout::Tone {
    use super::readout::Tone;
    if calls == 0 {
        return Tone::Muted;
    }
    let share = in_time as f32 / calls as f32;
    if share >= 0.85 {
        Tone::Good
    } else if share >= 0.6 {
        Tone::Warn
    } else {
        Tone::Bad
    }
}

/// The tone of a share of buildings within cover.
pub fn cover_tone(share: f32) -> super::readout::Tone {
    use super::readout::Tone;
    if share >= 0.9 {
        Tone::Good
    } else if share >= 0.6 {
        Tone::Warn
    } else {
        Tone::Bad
    }
}

/// The grace note while it lasts ("Neighbouring towns answer the calls your stations can't for 2.3 more days").
pub fn grace_text(days: f32) -> Option<String> {
    (days > 0.0).then(|| {
        let left = if days >= 1.0 {
            format!("{days:.1} more days")
        } else {
            let hours = (days * 24.0).ceil().max(1.0) as u32;
            if hours == 1 {
                "one more hour".to_string()
            } else {
                format!("{hours} more hours")
            }
        };
        format!("Neighbouring towns answer the calls your stations can't reach for {left}: nothing burns down yet")
    })
}

/// A station's figures in one line for its tooltip ("2 fire engines · 14 staff · in time within 2 min").
pub fn facility_detail(spec: &citysim_sim::services::Spec) -> Option<String> {
    let s = spec.provides.map(|p| p.0).filter(|s| s.is_emergency())?;
    let mut parts = vec![vehicles_word(class_of(s), spec.vehicles as u32)];
    if spec.beds > 0 {
        parts.push(format!("{} beds", spec.beds));
    }
    if spec.care_m > 0.0 {
        parts.push(format!("care within {} m", spec.care_m.round() as i64));
    }
    parts.push(format!("{} staff", spec.staff));
    parts.push(format!("in time within {}", response_text(services::cover_s(s))));
    Some(parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_read_well() {
        assert_eq!(vehicles_word(VehicleClass::FireEngine, 2), "2 fire engines");
        assert_eq!(vehicles_word(VehicleClass::Ambulance, 1), "1 ambulance");
        assert_eq!(vehicles_word(VehicleClass::RefuseLorry, 4), "4 refuse lorries");
        assert_eq!(capital("break-in"), "Break-in");
        assert_eq!(in_time_text(0, 0), "\u{2014}");
        assert!(grace_text(0.0).is_none());
        assert!(grace_text(2.34).is_some_and(|t| t.contains("2.3 more days")));
        assert!(grace_text(0.01).is_some_and(|t| t.contains("one more hour")));
        let fire = citysim_sim::Facility::FireStation.spec();
        assert_eq!(
            facility_detail(fire).as_deref(),
            Some("2 fire engines · 14 staff · in time within 2 min")
        );
        assert!(facility_detail(citysim_sim::Facility::GasPlant.spec()).is_none());
    }

    #[test]
    fn a_new_world_has_no_toasts_to_tell() {
        let w = World::new(1);
        assert!(w.services.civic.notices.is_empty());
        let n = Notice {
            tick: 1,
            kind: NoticeKind::InTime,
            incident: IncidentKind::Crime,
            building: BuildingId::default(),
            at: [0.0, 0.0],
        };
        assert!(notice_toast(&w, &n, None).is_none());
        let burnt = Notice {
            kind: NoticeKind::BurntOut,
            incident: IncidentKind::Fire,
            ..n
        };
        let t = notice_toast(&w, &burnt, Some("Holm Works".into())).expect("a burn-out is always told");
        assert_eq!(t.text, "Holm Works burnt out");
        assert!(t.place.is_none(), "nothing left to show");
    }
}

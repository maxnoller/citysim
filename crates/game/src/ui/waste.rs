//! Refuse in the interface: the town's figures (`services::waste::waste_view`, which samples the buildings, so it is
//! kept here and refreshed twice a second while something shows it), the notices as toasts (a landfill nearly full
//! or full, refuse taken out of town for want of a tip, at most once a day), and the words for tonnes, waits, rounds
//! and tips.

use std::collections::BTreeMap;

use bevy::prelude::*;
use citysim_sim::services::waste::{self, AwayThen, RoundStage, RoundView, WasteView};
use citysim_sim::services::{Facility, Group, Service, Spec};
use citysim_sim::{BuildingId, World, balance};

use super::toasts::{Toast, ToastKind};
use super::tools::ToolOptions;
use super::{CityPage, InfoTray, UiState};
use crate::shared::{ActiveTool, GameSet, OverlayMode, SimWorld};

pub struct WastePlugin;

impl Plugin for WastePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WasteFigures>()
            .add_systems(Update, (refresh_figures, notice_toasts).in_set(GameSet::Render));
    }
}

/// Seconds between refreshes of the town's figures.
const REFRESH_S: f32 = 0.5;

/// Seconds between looks at the landfills and the refuse taken out of town.
const CHECK_S: f32 = 1.0;

/// A landfill this full is told once ("about 4 days left").
pub const FILL_WARN: f32 = 0.9;

/// The town's refuse figures, as last sampled (`None` until something has shown them).
#[derive(Resource, Debug, Default)]
pub struct WasteFigures {
    pub view: Option<WasteView>,
    /// Bumped at every refresh (texts keyed on it redraw).
    pub version: u64,
    age: f32,
    generation: u64,
}

/// Is anything on screen that reads the town's figures: the refuse page, the waste map, the waste drawer?
fn figures_wanted(ui: &UiState, overlay: OverlayMode, tool: ActiveTool, opts: &ToolOptions) -> bool {
    let map = overlay == OverlayMode::Service(Service::Waste) && ui.tray == Some(InfoTray::Maps);
    let drawer = matches!(tool, ActiveTool::Place(_)) && opts.service_group == Group::Waste;
    ui.window == Some(CityPage::Waste) || map || drawer
}

fn refresh_figures(
    time: Res<Time<Real>>,
    sim: Res<SimWorld>,
    ui: Res<UiState>,
    overlay: Res<OverlayMode>,
    tool: Res<ActiveTool>,
    opts: Res<ToolOptions>,
    mut figs: ResMut<WasteFigures>,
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
    figs.view = Some(waste::waste_view(&sim.world));
    figs.version += 1;
}

/// What the toasts have told.
#[derive(Default)]
struct Told {
    generation: Option<u64>,
    /// Each landfill's fill at the last look.
    fills: BTreeMap<BuildingId, f32>,
    /// Tonnes taken out of town today at the last look, and the day that was last told.
    exported: f32,
    exported_day: Option<u32>,
    age: f32,
}

/// The notices: a landfill passing `FILL_WARN` and filling up, refuse taken out of town (once a day at most). A new
/// world (a load, the start) is not news: what it brought along is taken as told.
fn notice_toasts(time: Res<Time<Real>>, sim: Res<SimWorld>, mut told: Local<Told>, mut out: MessageWriter<Toast>) {
    let fresh = told.generation != Some(sim.generation);
    told.age += time.delta_secs();
    if told.age < CHECK_S && !fresh {
        return;
    }
    told.age = 0.0;
    let w = &sim.world;
    let exported = w.services.waste.today.exported;
    if fresh {
        *told = Told {
            generation: Some(sim.generation),
            exported_day: (exported > 0.0).then_some(w.time.day),
            ..default()
        };
    }
    let fills: BTreeMap<BuildingId, f32> = w
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|p| p.facility == Facility::Landfill))
        .map(|(id, _)| (id, waste::fill_share(w, id)))
        .collect();
    if !fresh {
        for (&id, &now) in &fills {
            // (A landfill placed since the last look starts empty.)
            let before = told.fills.get(&id).copied().unwrap_or(0.0);
            if let Some(t) = fill_toast(w, id, before, now) {
                out.write(t);
            }
        }
        if exported > told.exported + 1e-3 && told.exported_day != Some(w.time.day) {
            out.write(export_toast(w));
            told.exported_day = Some(w.time.day);
        }
    }
    told.exported = exported;
    told.fills = fills;
}

/// The toast of a landfill whose fill went from `before` to `now` (`None`: nothing to tell).
fn fill_toast(w: &World, b: BuildingId, before: f32, now: f32) -> Option<Toast> {
    if before < 0.999 && now >= 0.999 {
        let elsewhere = if tips_with_room(w, Some(b)) {
            "the lorries take refuse to another tip"
        } else {
            "with no other tip, refuse goes out of town at a price"
        };
        return Some(Toast::new(ToastKind::Error, format!("The landfill is full: {elsewhere}")).show(b));
    }
    if before < FILL_WARN && now >= FILL_WARN {
        let left = full_in_days(w, b).map_or(String::new(), |d| format!(": {}", full_in_text(d)));
        return Some(
            Toast::new(
                ToastKind::Warning,
                format!("The landfill is {} full{left}", super::format::percent(FILL_WARN)),
            )
            .show(b),
        );
    }
    None
}

/// The toast of refuse taken out of town: no tip at all, or none with room.
fn export_toast(w: &World) -> Toast {
    let price = super::format::money(balance::WASTE_EXPORT_PRICE.round() as i64);
    let text = if has_tips(w) {
        format!("No tip has room: refuse is taken out of town at {price} a tonne")
    } else {
        format!("No landfill or incinerator: refuse is taken out of town at {price} a tonne")
    };
    Toast::new(ToastKind::Warning, text)
}

/// Does the town have a landfill or an incinerator?
fn has_tips(w: &World) -> bool {
    w.buildings.values().any(|b| {
        b.placed
            .is_some_and(|p| matches!(p.facility, Facility::Landfill | Facility::Incinerator))
    })
}

/// Is there a landfill (other than `but`) not yet full, or an incinerator?
fn tips_with_room(w: &World, but: Option<BuildingId>) -> bool {
    w.buildings.iter().any(|(id, b)| {
        Some(id) != but
            && b.placed.is_some_and(|p| match p.facility {
                Facility::Incinerator => true,
                Facility::Landfill => waste::fill_share(w, id) < 0.999,
                _ => false,
            })
    })
}

// ---------------------------------------------------------------- words

/// Tonnes: "40 kg", "0.4 t", "12 t", "1,240 t".
pub fn tonnes(t: f32) -> String {
    let t = t.max(0.0);
    if t < 0.0005 {
        "0 t".into()
    } else if t < 0.0995 {
        format!("{} kg", (t * 1000.0).round() as u32)
    } else if t < 9.95 {
        format!("{t:.1} t").replace(".0 t", " t")
    } else {
        format!("{} t", super::format::group(t.round() as u64))
    }
}

/// Tonnes a day: "12 t/day".
pub fn per_day(t: f32) -> String {
    format!("{}/day", tonnes(t))
}

/// How long refuse has waited: "under an hour", "5 hours", "1 day", "over 2 days" (overdue), "3 days", "6 days or
/// more" (the pile's cap).
pub fn days_text(days: f32) -> String {
    if days >= balance::WASTE_PILE_CAP_DAYS - 0.01 {
        return format!("{} days or more", balance::WASTE_PILE_CAP_DAYS.round() as u32);
    }
    if days < 1.0 {
        return match (days * 24.0).round() as u32 {
            0 => "under an hour".into(),
            1 => "an hour".into(),
            h if h >= 24 => "1 day".into(),
            h => format!("{h} hours"),
        };
    }
    let overdue = balance::WASTE_OVERDUE_DAYS;
    if days > overdue && days.floor() <= overdue {
        // (Overdue, though its whole days say no more than the limit.)
        return format!("over {} days", overdue.round() as u32);
    }
    match days.floor() as u32 {
        1 => "1 day".into(),
        d => format!("{d} days"),
    }
}

/// About how many days until landfill `b` is full, from yesterday's burial (shared among the landfills by what each
/// took in today; before the first midnight, from today's intake so far). `None`: it is not filling.
pub fn full_in_days(w: &World, b: BuildingId) -> Option<f32> {
    let p = w.buildings.get(b)?.placed?;
    let holds = p.spec().holds;
    let wst = &w.services.waste;
    let room = holds - wst.filled.get(&b).copied().unwrap_or(0.0);
    if room <= 0.0 {
        return Some(0.0);
    }
    let taken = |id: BuildingId| wst.taken.get(&id).copied().unwrap_or(0.0);
    let open: Vec<BuildingId> = w
        .buildings
        .iter()
        .filter(|(id, x)| {
            x.placed.is_some_and(|q| q.facility == Facility::Landfill) && waste::fill_share(w, *id) < 0.999
        })
        .map(|(id, _)| id)
        .collect();
    let all_today: f32 = open.iter().map(|&id| taken(id)).sum();
    let rate = if wst.yesterday.buried > 0.0 {
        if all_today > 0.0 {
            wst.yesterday.buried * taken(b) / all_today
        } else {
            wst.yesterday.buried / open.len().max(1) as f32
        }
    } else {
        let gone = w.time.tick_of_day as f32 / balance::TICKS_PER_DAY as f32;
        if gone < 0.1 {
            return None;
        }
        taken(b) / gone
    };
    (rate > 0.01).then(|| room / rate)
}

/// "full in about 4 days", "full within a day", "room for years".
pub fn full_in_text(days: f32) -> String {
    if days < 1.0 {
        "full within a day".into()
    } else if days > 365.0 {
        "room for years".into()
    } else {
        format!("full in about {} days", days.round() as u32)
    }
}

/// Where a refuse lorry is on its round, in a few words ("to stop 3 of 8", "emptying bins at stop 3 of 8", "to the
/// landfill", "back to the depot").
pub fn stage_words(w: &World, r: &RoundView) -> String {
    let n = r.stops.max(1);
    let tip = |b: Option<BuildingId>| match b {
        Some(b) => crate::ui::people::station_ref(w, b, "tip"),
        None => "out of town".into(),
    };
    match r.stage {
        RoundStage::ToStop(k) => format!("to stop {} of {n}", k as usize + 1),
        RoundStage::Collecting { stop, .. } => format!("emptying bins at stop {} of {n}", stop as usize + 1),
        RoundStage::ToTip(Some(b)) => format!("full, to {}", tip(Some(b))),
        RoundStage::ToTip(None) => "taking it out of town: no tip has room".into(),
        RoundStage::Unloading { tip: Some(b), .. } => format!("unloading at {}", tip(Some(b))),
        RoundStage::Unloading { tip: None, .. } => "unloading out of town".into(),
        RoundStage::Home => "back to the depot".into(),
        RoundStage::Away { then, .. } => match then {
            AwayThen::Stop(k) => format!("to stop {} of {n}, off the map", k as usize + 1),
            AwayThen::Tip => "to its tip, off the map".into(),
            AwayThen::Home => "back to the depot, off the map".into(),
        },
    }
}

/// A refuse building's figures in one line for its tooltip ("4 refuse lorries · 16 staff · rounds within 4 min",
/// "takes 400 t/day · holds 2,500 t · 6 staff").
pub fn facility_detail(spec: &Spec) -> Option<String> {
    let mut parts = Vec::new();
    match spec.facility {
        Facility::WasteDepot => {
            parts.push(crate::ui::civic::vehicles_word(
                citysim_sim::VehicleClass::RefuseLorry,
                spec.vehicles as u32,
            ));
            parts.push(format!("{} each", tonnes(balance::LORRY_T)));
            parts.push(format!(
                "rounds within {}",
                crate::ui::civic::response_text(balance::WASTE_ROUND_S)
            ));
        }
        Facility::Landfill => {
            parts.push(format!("takes {}", per_day(spec.tip)));
            parts.push(format!("holds {}", tonnes(spec.holds)));
        }
        Facility::RecyclingYard => {
            parts.push(format!("sorts up to {}", per_day(spec.tip)));
            parts.push(format!(
                "{} of what reaches a tip",
                super::format::percent(balance::RECYCLE_SHARE)
            ));
        }
        Facility::Incinerator => {
            parts.push(format!("burns {}", per_day(spec.tip)));
            if let Some((Service::Power, mw)) = spec.provides {
                parts.push(format!(
                    "up to {} while burning",
                    crate::ui::readout::amount_text(Service::Power, mw)
                ));
            }
        }
        _ => return None,
    }
    parts.push(format!("{} staff", spec.staff));
    Some(parts.join(" · "))
}

/// The cursor card's lines for a refuse building being placed: what it takes in and holds (the depot's lorries are
/// its "provides" line already).
pub fn place_lines(spec: &Spec) -> Vec<(&'static str, String)> {
    match spec.facility {
        Facility::Landfill => vec![
            ("Takes", per_day(spec.tip)),
            ("Holds", format!("{} before it is full", tonnes(spec.holds))),
        ],
        Facility::RecyclingYard => vec![("Sorts", format!("up to {}", per_day(spec.tip)))],
        Facility::Incinerator => vec![("Burns", per_day(spec.tip))],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_read_well() {
        assert_eq!(tonnes(0.0), "0 t");
        assert_eq!(tonnes(0.007), "7 kg");
        assert_eq!(tonnes(0.44), "0.4 t");
        assert_eq!(tonnes(3.0), "3 t");
        assert_eq!(tonnes(1240.4), "1,240 t");
        assert_eq!(per_day(400.0), "400 t/day");
        assert_eq!(days_text(0.01), "under an hour");
        assert_eq!(days_text(0.25), "6 hours");
        assert_eq!(days_text(1.2), "1 day");
        assert_eq!(days_text(2.4), "over 2 days");
        assert_eq!(days_text(3.7), "3 days");
        assert_eq!(days_text(balance::WASTE_PILE_CAP_DAYS), "6 days or more");
        assert_eq!(full_in_text(0.4), "full within a day");
        assert_eq!(full_in_text(4.4), "full in about 4 days");
        assert_eq!(
            facility_detail(Facility::Landfill.spec()).as_deref(),
            Some("takes 400 t/day · holds 2,500 t · 6 staff")
        );
        assert_eq!(
            facility_detail(Facility::WasteDepot.spec()).as_deref(),
            Some("4 refuse lorries · 10 t each · rounds within 4 min · 16 staff")
        );
        assert!(facility_detail(Facility::GasPlant.spec()).is_none());
    }

    #[test]
    fn a_new_town_has_nothing_to_tell() {
        let w = World::new(1);
        assert!(!has_tips(&w) && !tips_with_room(&w, None));
        assert!(export_toast(&w).text.contains("No landfill or incinerator"));
    }
}

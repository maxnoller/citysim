//! The city window: the pages of figures (statistics, people, safety, refuse, education, budget) in
//! one large plate between the top edge and the bar, centred (left of the
//! side panel while that is open). A header with the page's name, a live
//! line and the close button; a side list of the pages; the page itself
//! scrolls. Charts of the history the simulation keeps (`chart.rs`), live
//! figures as tiles, and the tables the drawers used to show.
//!
//! The game keeps running behind it (the clock, speed and the side panel
//! stay usable, the map can still be clicked around it); picking a build
//! tool closes it. Esc closes it, Tab / Shift+Tab change the page, F6 moves
//! the keyboard into it (arrows, Enter). P, U and the statistics button
//! open it on their page, again closes it.

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiGlobalTransform};
use bevy::window::PrimaryWindow;
use citysim_sim::citizens::LifeStage;
use citysim_sim::{TripPurpose, World};

use super::chart::{self, ChartData, ChartNodes, Column};
use super::format;
use super::people;
use super::plate::{PlateCache, PlateMaterial, PlateStyle};
use super::theme::{self as t, UiFonts, icon};
use super::widgets::{
    ActiveMark, ButtonFg, ButtonKind, Tooltip, UiAction, UiButton, approach, caps, figure, label, layout, plate_node,
    plate_shadow, spawn_button, spawn_key,
};
use super::{CityPage, UiState};
use crate::shared::{GameSet, SimWorld};

mod charts;
mod layout;
mod place;
mod tiles;
pub use charts::*;
pub use layout::*;
use place::*;
pub use tiles::*;

pub struct CityPlugin;

impl Plugin for CityPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowArea>()
            .init_resource::<LossHistory>()
            .add_systems(Startup, spawn_window)
            .add_systems(
                Update,
                window_keys.in_set(GameSet::Input).after(super::controls::control_keys),
            )
            .add_systems(
                Update,
                (
                    perf_room,
                    warm_pages.before(place_window),
                    place_window.after(perf_room),
                    update_header,
                    update_tiles,
                    record_losses,
                    update_charts,
                )
                    .in_set(GameSet::Render),
            )
            .add_systems(PostUpdate, window_area.after(bevy::ui::UiSystems::Layout));
    }
}

/// Business tax lost to traffic per booked day, read from the history
/// (`DaySummary::traffic`; days booked by older saves have none and are
/// left out): (day, tax lost, time lost per commute).
#[derive(Resource, Debug, Default)]
pub struct LossHistory {
    key: Option<(u64, usize)>,
    pub days: Vec<(u32, i64, f32)>,
}

fn record_losses(sim: Res<SimWorld>, mut h: ResMut<LossHistory>) {
    let e = &sim.world.economy;
    let key = Some((sim.generation, e.history.len()));
    if h.key == key {
        return;
    }
    h.key = key;
    h.days = e
        .history
        .iter()
        .filter_map(|d| d.traffic.map(|t| (d.day, t.business_tax, t.per_commute_s())))
        .collect();
    let extra = h.days.len().saturating_sub(DAYS);
    h.days.drain(..extra);
}

/// Where the window's plate is on screen while it shows, in interface
/// (logical) px and in physical px: the cursor readout keeps off it, the
/// keyboard focus stays in it.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct WindowArea {
    pub logical: Option<Rect>,
    pub physical: Option<Rect>,
}

#[derive(Component)]
struct CityWindow {
    /// 0 closed .. 1 open.
    t: f32,
    shown: Option<CityPage>,
}

#[derive(Component)]
pub struct WindowPlate;

/// The body of a page (shown while its page is).
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct PageBody(pub CityPage);

/// Where a page's sheet goes (filled by `panel/`): the people page's, the safety page's, the refuse page's.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct CitySheetBody(pub CityPage);

/// Where the budget's tables go (filled by `budget.rs`).
#[derive(Component)]
pub struct BudgetBody;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum HeaderText {
    Title,
    Subtitle,
    Clock,
}

/// A live figure tile: page, index, caption (else value).
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Tile(CityPage, usize, bool);

/// The line under the statistics tiles: why people are out of work.
#[derive(Component)]
struct JobsNote;

/// The line under the safety tiles: its caption (`true`) or its text: the grace while it lasts, else today's calls.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct SafetyNote(bool);

/// The line under the refuse or the education tiles: its caption (`true`) or its text (refuse taken out of town,
/// else the tips; what the schools need, else today).
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct PageNote(CityPage, bool);

/// The page's scrolling body.
#[derive(Component)]
struct PageScroll;

/// Margins around the window (logical px).
const TOP: f32 = 60.0;
const SIDE: f32 = 18.0;
const BOTTOM: f32 = t::BAR_H + 12.0;
/// The window's largest size.
const MAX_W: f32 = 1480.0;
const MAX_H: f32 = 940.0;
/// Width of the side list of pages.
const LIST_W: f32 = 196.0;

/// Days the charts show (the newest on the right).
pub const DAYS: usize = 30;

// Chart ids.
const C_POPULATION: u32 = 1;
const C_JOBS: u32 = 2;
const C_MONEY: u32 = 3;
const C_COMMUTE: u32 = 4;
const C_TRAFFIC: u32 = 5;
const C_BUILDINGS: u32 = 6;
const C_STAGES: u32 = 10;
const C_HAPPY: u32 = 11;
const C_HOURS: u32 = 12;
const C_HOUSEHOLDS: u32 = 13;
pub const C_FLOWS: u32 = 20;
const C_LOSS: u32 = 21;

const STATS_TILES: usize = 12;
const PEOPLE_TILES: usize = 6;
const SAFETY_TILES: usize = 7;
const WASTE_TILES: usize = 6;
const EDUCATION_TILES: usize = 6;

// ---------------------------------------------------------------- systems

/// A per-tick share eased over a few seconds (it jumps with every light);
/// the city window and the maps drawer each keep their own.
#[derive(Default)]
pub(super) struct Smoothed(pub(super) f32, bool);

impl Smoothed {
    pub(super) fn add(&mut self, v: f32, dt: f32) {
        if !self.1 {
            *self = Smoothed(v, true);
        } else {
            self.0 += (v - self.0) * (dt / 3.0).min(1.0);
        }
    }
}

// ---------------------------------------------------------------- chart data

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_cycle_both_ways() {
        assert_eq!(CityPage::Stats.next(1), CityPage::People);
        assert_eq!(CityPage::Budget.next(1), CityPage::Stats);
        assert_eq!(CityPage::Stats.next(-1), CityPage::Budget);
    }

    #[test]
    fn charts_read_a_new_city_without_history() {
        let w = World::new(1);
        for page in CityPage::ALL {
            for &id in charts_of(page) {
                let d = chart_data(id, &w, &[]);
                // No day booked yet: either the live column or the note.
                assert!(d.columns.len() <= DAYS + 1, "{id}");
                if d.columns.is_empty() {
                    assert!(!d.empty.is_empty(), "{id}");
                }
            }
        }
    }
}

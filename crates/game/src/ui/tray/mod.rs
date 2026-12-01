//! The tray: a drawer standing on the bottom bar for the active tool or
//! info slot. A title block, picture slots for what can be built (the
//! selected one framed with corner brackets, a locked one hatched), joined
//! switches for the options, lit switches for the snapping rules, and the
//! live figures as large numerals.
//!
//! Pages: roads, zones, junctions, maps: the trays of tools (the pages of
//! figures are in the city window, `city/`; the bulldozer has no drawer).
//! One page shows at a time; the drawer rises from behind the bar when it
//! opens and sinks when it closes.
//!
//! Keyboard: F6 moves the focus through what is open (the city window, the
//! drawer, the side panel; Shift+F6 backwards) and out again; the arrow
//! keys move it to the nearest control in that direction (a scrolling
//! page or panel scrolls it into view), Enter presses it, Esc leaves. The
//! camera ignores the arrows meanwhile.

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::prelude::*;
use bevy::ui::ComputedNode;
use citysim_sim::Zone;

use super::context::{Band, JAM_CRAWL_MPS, junction_card, pct, road_price};
use super::format;
use super::plate::{PlateCache, PlateMaterial, PlateStyle};
use super::readout::{self, Figure, Tone};
use super::theme::{self as t, UiFonts, icon};
use super::tools::{SnapRule, ToolOptions, ToolState};
use super::widgets::{
    ActiveFill, ButtonFg, ButtonKind, Disabled, Focused, Tooltip, UiAction, UiButton, approach, caps, figure, label,
    layout, paragraph, plate_node, plate_shadow, spawn_brackets, spawn_button, spawn_segments, spawn_stepper,
    spawn_toggle, title_tick,
};
use super::{InfoTray, UiState};
use crate::shared::{
    ActiveTool, CONGESTION_BUSY, CONGESTION_JAM, GameSet, OverlayMode, RoadChoice, RoadMode, SimWorld, ToolModes,
    WorldHighlight, WorldTarget, ZoneMode,
};

mod focus;
mod pages;
mod parts;
mod update;
pub use focus::*;
use pages::*;
pub use parts::*;
pub use update::*;

pub struct TrayPlugin;

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TrayExtent>()
            .add_systems(Startup, spawn_tray)
            .add_systems(
                Update,
                (
                    show_page,
                    slide_tray,
                    tray_shape,
                    compact_tray,
                    update_figures,
                    update_conditions,
                    update_junction,
                    update_maps,
                    update_locks,
                )
                    .in_set(GameSet::Render),
            )
            // After Esc was seen by the other keys (it only leaves the focus).
            .add_systems(
                Update,
                tray_keys.in_set(GameSet::Input).after(super::controls::control_keys),
            );
    }
}

/// Height of the drawer standing on the bar (logical px), 0 while none
/// is up: the side panel keeps above it.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct TrayExtent(pub f32);

/// Which page of the tray.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Road,
    Zone,
    Junction,
    Maps,
    /// The catalogue of buildings to place: power, water and sewage, parking.
    Services,
}

/// The page the tray should show now.
pub fn current_page(tool: ActiveTool, modes: ToolModes, ui: &UiState) -> Option<Page> {
    if ui.menu_open {
        return None;
    }
    match tool {
        ActiveTool::Road if modes.road == RoadMode::Junction => Some(Page::Junction),
        ActiveTool::Road => Some(Page::Road),
        ActiveTool::Zone(_) => Some(Page::Zone),
        // The bulldozer has no drawer: its two modes sit on its switch in
        // the bar, what a click does is at the cursor.
        ActiveTool::Bulldoze => None,
        ActiveTool::Place(_) | ActiveTool::Line | ActiveTool::Track => Some(Page::Services),
        ActiveTool::Inspect => ui.tray.map(|t| match t {
            InfoTray::Maps => Page::Maps,
        }),
    }
}

#[derive(Component)]
pub struct TrayRoot {
    /// 0 down behind the bar .. 1 up.
    t: f32,
    shown: Option<Page>,
}

#[derive(Component)]
struct TrayPlate;

/// A big figure of a page: `(page, index, is_caption)`.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct FigText(Page, usize, bool);

/// Shown only while a condition holds.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum ShowWhen {
    GridMode,
    ParallelOn,
    TrafficMap,
    ZonesMap,
    ParkingMap,
    NoMap,
    /// The air, noise or land value map is shown.
    FieldMap(OverlayMode),
    JunctionHovered,
    NoJunctionHovered,
    ServiceGroup(citysim_sim::services::Group),
    /// A networked service's map (power, water, sewage).
    ServiceMap,
    /// The fire, police or health map (any of them, or `Some` that one).
    CoverMap(Option<citysim_sim::Service>),
    /// The waste map.
    WasteMap,
    /// The education map.
    SchoolMap,
}

/// Disabled while a condition does not hold.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum EnableWhen {
    Frontage,
    CanUndo,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum TrayLabel {
    Block,
    Parallel,
    RoadPrice(RoadChoice),
    ZoneDemand(Zone),
    ZoneHint,
    JunctionTitle,
    /// Label and value of junction row `i`.
    JunctionLabel(usize),
    JunctionValue(usize),
    JunctionHint,
    MapFigure(usize, bool),
    ZoneCount(Zone),
    /// Where the wind comes from and how strong it is.
    Wind,
    /// A catalogue card's price, or the residents it waits for.
    FacilityPrice(citysim_sim::Facility),
    /// The line tool's card: how many lines run.
    LinePrice,
    /// The track tool's card: how much track there is.
    TrackLength,
    /// The grace of fire, police and health while it lasts (empty after).
    Grace,
    /// The legend line of a fire, police or health map under its bands.
    CoverNote,
    /// The line under the waste map's legend: refuse taken out of town today, or how the map is worked out.
    WasteNote,
    /// The line under the education map's legend: children without a place today, or how the map is worked out.
    SchoolNote,
}

#[derive(Component, Clone, Copy)]
struct JunctionRow(usize);

const JUNCTION_ROWS: usize = 8;

fn spawn_tray(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    mut cache: ResMut<PlateCache>,
    mut mats: ResMut<Assets<PlateMaterial>>,
) {
    let fonts = fonts.into_inner();
    // The drawer: a trapezoid, top corners pulled in.
    let _ = (&mut cache, &mut mats);
    let hatch = cache.get(
        &mut mats,
        PlateStyle::fill(t::alpha(Color::BLACK, 0.4), t::alpha(Color::BLACK, 0.4), Color::NONE).hatched(1.0),
    );
    commands
        .spawn((
            Name::new("Tray"),
            TrayRoot { t: 0.0, shown: None },
            layout(Node {
                position_type: PositionType::Absolute,
                left: px(0),
                right: px(0),
                bottom: px(t::BAR_H - t::LW),
                justify_content: JustifyContent::Center,
                ..default()
            }),
            UiTransform::default(),
            GlobalZIndex(28),
            Visibility::Hidden,
        ))
        .with_children(|root| {
            root.spawn((
                TrayPlate,
                plate_node(
                    Node {
                        min_height: px(t::TRAY_H),
                        min_width: px(560),
                        max_width: percent(96),
                        padding: UiRect::new(px(TRAY_PAD[0]), px(TRAY_PAD[0]), px(10), px(10)),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    UiRect::new(px(t::LW), px(t::LW), px(t::LW), px(0)),
                    [0.0; 4],
                ),
                super::plate::PlateAnim::new(tray_style(t::TRAY_H)),
                plate_shadow(),
            ))
            .with_children(|tray| {
                road_page(tray, fonts, &hatch);
                zone_page(tray, fonts, &hatch);
                junction_page(tray, fonts);
                services_page(tray, fonts);
                maps_page(tray, fonts);
            });
        });
}

// ---------------------------------------------------------------- systems

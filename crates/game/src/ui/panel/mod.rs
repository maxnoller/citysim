//! The selection panel, attached to the right edge: whatever is inspected
//! or selected — a person (now and next, the trip, household, money,
//! happiness with its reasons, journal), a home with its households, a
//! workplace with its people, a car with its occupants, a road stretch, a
//! junction. One language: a header strip with the name, a portrait or
//! symbol with two lines, the trip box, label / value rows, meters, and an
//! action bar (follow, home, work). Back and links between views.
//!
//! Also the city's people (the People page of the city window) and following:
//! the camera stays on whoever is followed (`CameraFollow`).
//!
//! Thin widgets: everything shown comes from `people.rs` sheets and
//! `context.rs` cards.

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::ComputedNode;
use citysim_sim::{Command, JunctionSetting, junction};

use super::people::{self, FoldKey, Item, Portrait, Sheet, SheetKind, Target};
use super::plate::{PlateCache, PlateMaterial, PlateStyle};
use super::readout::Tone;
use super::theme::{self as t, UiFonts, icon};
use super::toasts::{Toast, ToastKind};
use super::widgets::{
    ButtonFg, ButtonKind, Tooltip, UiAction, UiButton, approach, caps, figure, hrule, label, layout, paragraph,
    plate_node, plate_shadow, spawn_button, spawn_key,
};
use super::{CityPage, UiState};
use crate::shared::{
    ActiveTool, CameraFollow, DrawnPoses, FollowOn, GameSet, SimCommand, SimWorld, WorldCamera, WorldHighlight,
    WorldTarget,
};

mod draw;
mod ellipsis;
mod input;
mod leader;
mod sheet;
mod spawn;
use draw::*;
pub use ellipsis::*;
use input::*;
use leader::*;
use sheet::*;
use spawn::*;

/// What the panel shows of people, places and cars: the last of `stack`
/// (earlier entries are "back").
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct PeopleView {
    pub stack: Vec<Target>,
    /// The world the targets belong to (`SimWorld::generation`): a new world closes the panel, as its ids name
    /// other things there.
    pub generation: u64,
}

impl PeopleView {
    pub fn current(&self) -> Option<Target> {
        self.stack.last().copied()
    }

    pub fn open(&mut self, t: Target) {
        if self.current() != Some(t) {
            self.stack.push(t);
            if self.stack.len() > 12 {
                self.stack.remove(0);
            }
        }
    }
}

/// Sections of the side panel the player folded or opened (others keep
/// `FoldKey::open_by_default`).
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct Folds(pub std::collections::BTreeMap<FoldKey, bool>);

impl Folds {
    pub fn open(&self, k: FoldKey) -> bool {
        self.0.get(&k).copied().unwrap_or(k.open_by_default())
    }
}

/// Where the side panel's plate is on screen (logical px), while it shows.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct PanelArea(pub Option<Rect>);

/// The plate of the side panel.
#[derive(Component)]
pub struct PanelPlate;

/// The line from what is selected to the panel, and its two ends.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Leader {
    Line,
    Dot,
    Tip,
}

pub struct PanelPlugin;

impl Plugin for PanelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PeopleView>()
            .init_resource::<PanelArea>()
            .init_resource::<Folds>()
            .add_systems(Startup, (spawn_panel, spawn_leader))
            // The leader line is placed before the layout (so it shows this
            // frame) with the camera of this frame; the panel's area is
            // measured after it (one frame old for the line: it moves only
            // while the panel slides).
            .add_systems(PostUpdate, panel_area.after(bevy::ui::UiSystems::Layout))
            .add_systems(PostUpdate, leader.before(bevy::ui::UiSystems::Layout))
            .add_systems(
                Update,
                (
                    people_input,
                    follow,
                    draw_sheets,
                    add_ellipsis,
                    fit_ellipsis,
                    slide_panel,
                    scroll_bodies,
                )
                    .chain()
                    .in_set(GameSet::Render),
            );
    }
}

/// Which sheet a widget belongs to.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Root {
    /// The right-edge panel.
    Panel,
    /// The city's people in the tray.
    City,
}

#[derive(Component)]
struct PanelRoot {
    t: f32,
    open: bool,
}

/// Where a sheet's widgets go (rebuilt when its shape changes).
#[derive(Component, Clone, Copy)]
struct Body(Root);

/// Which text of a sheet an entity shows.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum SheetText {
    Title,
    Headline,
    Subtitle,
    TripTitle,
    /// The trip bar's icon: a car, or footprints on foot.
    TripIcon,
    TripLeft,
    TripFrom,
    TripTo,
    MoodValue,
    MoodReason,
    Section(usize),
    Label(usize, usize),
    Value(usize, usize),
}

/// Which bar of a sheet an entity fills.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum SheetBar {
    Trip,
    Item(usize, usize),
}

/// The trip's position marker.
#[derive(Component)]
struct TripMark;

/// Mood pip `i` (of 10).
#[derive(Component, Clone, Copy)]
struct Pip(usize);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Of(Root);

/// Room above and below the panel (logical px).
const PANEL_MARGIN_TOP: f32 = 62.0;
const PANEL_MARGIN_BOTTOM: f32 = t::BAR_H + 14.0;

fn spawn_panel(mut commands: Commands, mut cache: ResMut<PlateCache>, mut mats: ResMut<Assets<PlateMaterial>>) {
    let mat = cache.get(&mut mats, PlateStyle::PANEL);
    commands
        .spawn((
            Name::new("Selection panel"),
            PanelRoot { t: 0.0, open: false },
            layout(Node {
                position_type: PositionType::Absolute,
                right: px(0),
                top: px(PANEL_MARGIN_TOP),
                bottom: px(PANEL_MARGIN_BOTTOM),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::End,
                ..default()
            }),
            UiTransform::default(),
            GlobalZIndex(22),
            Visibility::Hidden,
        ))
        .with_children(|r| {
            r.spawn((
                PanelPlate,
                plate_node(
                    Node {
                        width: px(t::PANEL_W),
                        max_height: percent(100),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                    UiRect::new(px(t::LW), px(0), px(t::LW), px(t::LW)),
                    [t::CUT, 0.0, 0.0, t::CUT],
                ),
                mat,
                plate_shadow(),
            ))
            .with_child((
                Body(Root::Panel),
                // Shrinks to the plate (whose height the screen bounds), so
                // the sheet's body scrolls instead of running under the bar.
                layout(Node {
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 1.0,
                    min_height: px(0),
                    width: percent(100),
                    ..default()
                }),
            ));
        });
}

fn slide_panel(
    time: Res<Time<Real>>,
    tool: Res<ActiveTool>,
    modes: Res<crate::shared::ToolModes>,
    ui: Res<UiState>,
    extent: Res<super::tray::TrayExtent>,
    mut q: Query<(&mut PanelRoot, &mut UiTransform, &mut Visibility, &mut Node)>,
) {
    let Ok((mut r, mut tf, mut vis, mut node)) = q.single_mut() else {
        return;
    };
    // Keep above the tray (as tall as its page) while one is up.
    let tray = super::tray::current_page(*tool, *modes, &ui).is_some();
    let bottom = px(PANEL_MARGIN_BOTTOM + if tray { extent.0.max(t::TRAY_H) + 8.0 } else { 0.0 });
    if node.bottom != bottom {
        node.bottom = bottom;
    }
    let target = if r.open { 1.0 } else { 0.0 };
    let tau = if r.open { 0.07 } else { 0.04 };
    r.t += (target - r.t) * approach(time.delta_secs(), tau);
    if (target - r.t).abs() < 0.003 {
        r.t = target;
    }
    let e = 1.0 - (1.0 - r.t).powi(2);
    let x = Val2::px((1.0 - e) * (t::PANEL_W + 24.0), 0.0);
    if tf.translation != x {
        tf.translation = x;
    }
    vis.set_if_neq(if r.t > 0.0 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

/// Mouse wheel over a scrolling body scrolls it.
fn scroll_bodies(scroll: Res<AccumulatedMouseScroll>, mut bodies: Query<(&Hovered, &mut ScrollPosition)>) {
    let dy = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y * 40.0,
        MouseScrollUnit::Pixel => scroll.delta.y,
    };
    if dy == 0.0 {
        return;
    }
    for (h, mut pos) in &mut bodies {
        if h.get() {
            pos.0.y = (pos.0.y - dy).max(0.0);
        }
    }
}

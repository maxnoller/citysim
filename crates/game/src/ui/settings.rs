//! Settings plate (from the pause menu): graphics quality, interface
//! scale, edge scrolling, lot markers for zoned-but-empty land, the
//! performance panel; the key reference plate; and the new-game card (the
//! map's size: 2 to 12 km, the standard 2 km first). Display settings gfx honours live in `shared::DisplaySettings`.
//!
//! The choices persist between sessions in `settings.cfg` in the folder `shared::SettingsFile` names (the platform
//! config directory, or `CITYSIM_CONFIG_DIR`). Windowless and scripted development runs have none: they start from
//! the defaults and never write the player's file.

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::prelude::*;
use bevy::ui::ComputedNode;

use super::UiState;
use super::menu::{MenuIndex, menu_row, modal_header};
use super::plate::{PlateCache, PlateMaterial, PlateStyle};
use super::theme::{self as t, UiFonts, icon};
use super::widgets::{
    ButtonKind, UiAction, UiButton, approach, caps, label, layout, plate_node, plate_shadow, spawn_button, spawn_key,
};
use crate::shared::{DisplaySettings, GameSet, GraphicsQuality, PerfDetail, SettingsFile};

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (load_settings, spawn_settings, spawn_new_game))
            .add_systems(
                Update,
                (show_settings, save_settings, update_new_game_note).in_set(GameSet::Render),
            );
    }
}

// ---------------------------------------------------------------- persistence

/// What is remembered between sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Saved {
    pub quality: GraphicsQuality,
    pub ui_scale: usize,
    pub edge_scroll: bool,
    pub lot_markers: bool,
    pub perf: PerfDetail,
}

const SETTINGS_FILE: &str = "settings.cfg";

impl Saved {
    pub fn to_text(self) -> String {
        let q = match self.quality {
            GraphicsQuality::Low => "low",
            GraphicsQuality::Medium => "medium",
            GraphicsQuality::High => "high",
        };
        let perf = match self.perf {
            PerfDetail::Off => "off",
            PerfDetail::Small => "small",
            PerfDetail::Full => "full",
        };
        format!(
            "# CitySim settings\nquality={q}\ninterface_size={}\nedge_scroll={}\nlot_markers_always={}\nperformance_panel={perf}\n",
            self.ui_scale, self.edge_scroll, self.lot_markers
        )
    }

    /// Read `key=value` lines over `self`; unknown or broken lines are
    /// ignored.
    pub fn read(mut self, text: &str) -> Self {
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "quality" => {
                    self.quality = match v {
                        "low" => GraphicsQuality::Low,
                        "medium" => GraphicsQuality::Medium,
                        "high" => GraphicsQuality::High,
                        _ => self.quality,
                    }
                }
                "interface_size" => {
                    if let Ok(i) = v.parse::<usize>()
                        && i < UI_SCALES.len()
                    {
                        self.ui_scale = i;
                    }
                }
                "edge_scroll" => self.edge_scroll = v.parse().unwrap_or(self.edge_scroll),
                "lot_markers_always" => self.lot_markers = v.parse().unwrap_or(self.lot_markers),
                "performance_panel" => {
                    self.perf = match v {
                        "off" => PerfDetail::Off,
                        "small" => PerfDetail::Small,
                        "full" => PerfDetail::Full,
                        _ => self.perf,
                    }
                }
                _ => {}
            }
        }
        self
    }
}

fn current(quality: GraphicsQuality, state: &UiState, display: &DisplaySettings) -> Saved {
    Saved {
        quality,
        ui_scale: state.ui_scale,
        edge_scroll: display.edge_scroll,
        lot_markers: display.lot_markers,
        perf: state.perf_choice,
    }
}

fn load_settings(
    file: Res<SettingsFile>,
    mut quality: ResMut<GraphicsQuality>,
    mut state: ResMut<UiState>,
    mut display: ResMut<DisplaySettings>,
) {
    // `CITYSIM_UI_SCALE=i` (development: captures at every interface size)
    // picks `UI_SCALES[i]` over the saved one.
    let forced_scale = std::env::var("CITYSIM_UI_SCALE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&i| i < UI_SCALES.len());
    if let Some(i) = forced_scale {
        state.ui_scale = i;
    }
    let Some(dir) = &file.dir else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(dir.join(SETTINGS_FILE)) else {
        return;
    };
    let s = current(*quality, &state, &display).read(&text);
    // A quality forced for development wins over the saved one.
    if std::env::var_os("CITYSIM_GFX_QUALITY").is_none() {
        *quality = s.quality;
    }
    state.ui_scale = forced_scale.unwrap_or(s.ui_scale);
    display.edge_scroll = s.edge_scroll;
    display.lot_markers = s.lot_markers;
    state.perf = s.perf;
    state.perf_choice = s.perf;
    info!("settings loaded from {}", dir.display());
}

/// Write the file whenever a remembered choice changes (not at startup).
fn save_settings(
    file: Res<SettingsFile>,
    quality: Res<GraphicsQuality>,
    state: Res<UiState>,
    display: Res<DisplaySettings>,
    mut last: Local<Option<Saved>>,
) {
    let now = current(*quality, &state, &display);
    match *last {
        None => *last = Some(now),
        Some(prev) if prev == now => {}
        Some(_) => {
            *last = Some(now);
            let Some(dir) = &file.dir else {
                return;
            };
            let res = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(SETTINGS_FILE), now.to_text()));
            if let Err(e) = res {
                warn!("cannot save settings to {}: {e}", dir.display());
            }
        }
    }
}

/// Interface scale steps offered (multiplied with the automatic scale).
pub const UI_SCALES: [(f32, &str); 4] = [(0.85, "85%"), (1.0, "100%"), (1.15, "115%"), (1.3, "130%")];

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Modal {
    Settings,
    Keys,
    NewGame,
}

/// The line under the new game's map sizes: what the chosen one is.
#[derive(Component)]
struct NewGameNote;

/// The map sizes a new game offers, as the card shows them.
const MAP_LABELS: [&str; 5] = ["2 km", "4 km", "6 km", "8 km", "12 km"];

/// What a map of `cells` a side is, for the new-game card.
fn map_note(cells: i32) -> String {
    let std = citysim_sim::MapSize::STANDARD.cells();
    let km = cells as f32 * citysim_sim::CELL_SIZE / 1000.0;
    if cells == std {
        format!("{km:.1} x {km:.1} km · the standard map")
    } else {
        let k = (cells / std) * (cells / std);
        let times = if cells % std == 0 {
            format!("{k} times")
        } else {
            format!("{:.1} times", (cells as f32 / std as f32).powi(2))
        };
        format!("{km:.1} x {km:.1} km · {times} the land · a city of hundreds of thousands runs slowly for now")
    }
}

#[derive(Component)]
struct ModalCard;

/// Key reference, grouped.
const KEYS: [(&str, &[(&str, &str)]); 3] = [
    (
        "Camera",
        &[
            ("WASD", "Pan (Shift: faster)"),
            ("Q  E", "Rotate"),
            ("Wheel", "Zoom"),
            ("Middle drag", "Orbit and tilt"),
            ("F", "Follow the person or car shown"),
        ],
    ),
    (
        "Building",
        &[
            ("I", "Inspect · click homes, shops, cars"),
            ("R", "Roads · again: street / avenue"),
            ("J", "Junctions: lights or priority"),
            ("Z", "Zones · again: next zone type"),
            ("B", "Bulldozer on / off · back to the tool"),
            ("Tab", "Next mode of the tool · window page"),
            ("Enter", "Build the road (or double-click)"),
            ("Backspace", "Remove the last point"),
            ("Alt", "Hold: place without snapping"),
            ("[  ]", "Grid block size"),
            ("Ctrl+Z", "Undo the last road, zoning or demolition"),
            ("Esc", "Step back · Inspect · menu"),
        ],
    ),
    (
        "Game",
        &[
            ("Space", "Pause"),
            ("1  2  3  4", "Speed"),
            ("P", "City window: people"),
            ("U", "City window: budget"),
            ("O", "Maps · cycle"),
            ("T", "Traffic map on / off"),
            ("G", "Graphics quality"),
            ("F3", "Performance panel · small, full, off"),
            ("F6", "Keyboard into window, drawer, side panel"),
            ("F5  F9", "Save · load"),
        ],
    ),
];

/// A setting: caps caption above a row of joined segments.
fn setting(p: &mut ChildSpawnerCommands, fonts: &UiFonts, glyph: char, text: &str, items: &[(UiAction, &'static str)]) {
    p.spawn(layout(Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(7),
        margin: UiRect::bottom(px(14)),
        ..default()
    }))
    .with_children(|c| {
        c.spawn(layout(Node {
            align_items: AlignItems::Center,
            column_gap: px(8),
            ..default()
        }))
        .with_children(|r| {
            r.spawn(super::widgets::icon(fonts, glyph, 14.0, t::TEXT_MUTED));
            r.spawn(caps(fonts, text, t::FONT_CAP, t::TEXT_MUTED));
        });
        c.spawn(layout(Node::default())).with_children(|seg| {
            for (i, &(action, name)) in items.iter().enumerate() {
                spawn_button(
                    seg,
                    UiButton::new(action, ButtonKind::Segment),
                    Node {
                        flex_grow: 1.0,
                        flex_basis: px(0),
                        height: px(34),
                        margin: UiRect::left(px(if i == 0 { 0.0 } else { -1.0 })),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    None,
                    |b, id| super::widgets::button_face(b, fonts, id, None, name),
                );
            }
        });
    });
}

fn modal_root(which: Modal, name: &'static str) -> impl Bundle {
    (
        Name::new(name),
        which,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px(0),
            bottom: px(0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            display: Display::None,
            ..default()
        },
        BackgroundColor(t::BACKDROP),
        // Above toasts (300): modal.
        GlobalZIndex(320),
    )
}

fn spawn_settings(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    mut cache: ResMut<PlateCache>,
    mut mats: ResMut<Assets<PlateMaterial>>,
) {
    let fonts = fonts.into_inner();
    let mat = cache.get(&mut mats, PlateStyle::PANEL);
    commands
        .spawn(modal_root(Modal::Settings, "Settings"))
        .with_children(|root| {
            root.spawn((
                ModalCard,
                plate_node(
                    Node {
                        width: px(420),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::bottom(px(12)),
                        ..default()
                    },
                    UiRect::all(px(t::LW)),
                    [t::CUT, 0.0, t::CUT, 0.0],
                ),
                mat.clone(),
                plate_shadow(),
                UiTransform::default(),
            ))
            .with_children(|c| {
                modal_header(c, fonts, "Settings");
                c.spawn(layout(Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::new(px(26), px(26), px(18), px(4)),
                    ..default()
                }))
                .with_children(|l| {
                    setting(
                        l,
                        fonts,
                        icon::MONITOR,
                        "Graphics quality · G",
                        &[
                            (UiAction::Quality(GraphicsQuality::Low), "Low"),
                            (UiAction::Quality(GraphicsQuality::Medium), "Medium"),
                            (UiAction::Quality(GraphicsQuality::High), "High"),
                        ],
                    );
                    let scales: Vec<(UiAction, &'static str)> = UI_SCALES
                        .iter()
                        .enumerate()
                        .map(|(i, &(_, n))| (UiAction::UiScale(i), n))
                        .collect();
                    setting(l, fonts, icon::SCALING, "Interface size", &scales);
                    setting(
                        l,
                        fonts,
                        icon::MOVE,
                        "Edge scrolling",
                        &[(UiAction::EdgeScroll(true), "On"), (UiAction::EdgeScroll(false), "Off")],
                    );
                    setting(
                        l,
                        fonts,
                        icon::ZONE,
                        "Mark empty zoned lots",
                        &[
                            (UiAction::LotMarkers(false), "While zoning"),
                            (UiAction::LotMarkers(true), "Always"),
                        ],
                    );
                    setting(
                        l,
                        fonts,
                        icon::GAUGE,
                        "Performance panel · F3",
                        &[
                            (UiAction::Perf(PerfDetail::Off), "Off"),
                            (UiAction::Perf(PerfDetail::Small), "Small"),
                            (UiAction::Perf(PerfDetail::Full), "Full"),
                        ],
                    );
                });
                menu_row(
                    c,
                    fonts,
                    UiAction::CloseSettings,
                    icon::CHEVRON_LEFT,
                    "Back to the menu",
                    Some("Esc"),
                    ButtonKind::Row,
                    0,
                );
            });
        });
    commands.spawn(modal_root(Modal::Keys, "Keys")).with_children(|root| {
        root.spawn((
            ModalCard,
            plate_node(
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::bottom(px(12)),
                    ..default()
                },
                UiRect::all(px(t::LW)),
                [t::CUT, 0.0, t::CUT, 0.0],
            ),
            mat,
            plate_shadow(),
            UiTransform::default(),
        ))
        .with_children(|c| {
            modal_header(c, fonts, "Keys");
            c.spawn(layout(Node {
                column_gap: px(34),
                padding: UiRect::new(px(26), px(26), px(16), px(8)),
                ..default()
            }))
            .with_children(|cols| {
                for (group, keys) in KEYS.iter() {
                    cols.spawn(layout(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(6),
                        ..default()
                    }))
                    .with_children(|r| {
                        r.spawn(layout(Node {
                            align_items: AlignItems::Center,
                            column_gap: px(8),
                            margin: UiRect::bottom(px(4)),
                            ..default()
                        }))
                        .with_children(|h| {
                            h.spawn((
                                layout(Node {
                                    width: px(3),
                                    height: px(11),
                                    ..default()
                                }),
                                BackgroundColor(t::ACCENT),
                            ));
                            h.spawn(caps(fonts, *group, t::FONT_CAP, t::TEXT));
                        });
                        for (k, what) in keys.iter() {
                            r.spawn(layout(Node {
                                align_items: AlignItems::Center,
                                column_gap: px(10),
                                ..default()
                            }))
                            .with_children(|row| {
                                row.spawn(layout(Node {
                                    width: px(84),
                                    flex_shrink: 0.0,
                                    ..default()
                                }))
                                .with_children(|kc| {
                                    spawn_key(kc, fonts, k, t::SLOT_INK);
                                });
                                row.spawn(label(fonts, *what, t::FONT_BODY, t::W_MEDIUM, t::TEXT_MUTED));
                            });
                        }
                    });
                }
            });
            menu_row(
                c,
                fonts,
                UiAction::Keys,
                icon::CHEVRON_LEFT,
                "Back to the menu",
                Some("Esc"),
                ButtonKind::Row,
                0,
            );
        });
    });
    let _ = MenuIndex(0);
}

/// The new-game card (from the pause menu): the map's size, then start.
fn spawn_new_game(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    mut cache: ResMut<PlateCache>,
    mut mats: ResMut<Assets<PlateMaterial>>,
) {
    let fonts = fonts.into_inner();
    let mat = cache.get(&mut mats, PlateStyle::PANEL);
    commands
        .spawn(modal_root(Modal::NewGame, "New game"))
        .with_children(|root| {
            root.spawn((
                ModalCard,
                plate_node(
                    Node {
                        width: px(460),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::bottom(px(12)),
                        ..default()
                    },
                    UiRect::all(px(t::LW)),
                    [t::CUT, 0.0, t::CUT, 0.0],
                ),
                mat,
                plate_shadow(),
                UiTransform::default(),
            ))
            .with_children(|c| {
                modal_header(c, fonts, "New game");
                c.spawn(layout(Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::new(px(26), px(26), px(18), px(4)),
                    ..default()
                }))
                .with_children(|l| {
                    let sizes: Vec<(UiAction, &'static str)> = MAP_LABELS
                        .iter()
                        .enumerate()
                        .map(|(i, &n)| (UiAction::MapSize(i), n))
                        .collect();
                    setting(l, fonts, icon::MAP_PIN, "Map size", &sizes);
                    l.spawn((
                        label(
                            fonts,
                            map_note(citysim_sim::MapSize::STANDARD.cells()),
                            t::FONT_BODY,
                            t::W_MEDIUM,
                            t::TEXT_MUTED,
                        ),
                        NewGameNote,
                    ));
                    l.spawn((
                        caps(
                            fonts,
                            "The city of now is lost unless saved · F5",
                            t::FONT_CAP,
                            t::TEXT_FAINT,
                        ),
                        Node {
                            margin: UiRect::new(px(0), px(0), px(10), px(6)),
                            ..default()
                        },
                    ));
                });
                menu_row(
                    c,
                    fonts,
                    UiAction::StartNewGame,
                    icon::PLAY,
                    "Start the new city",
                    None,
                    ButtonKind::Row,
                    0,
                );
                menu_row(
                    c,
                    fonts,
                    UiAction::NewGame,
                    icon::CHEVRON_LEFT,
                    "Back to the menu",
                    Some("Esc"),
                    ButtonKind::Row,
                    1,
                );
            });
        });
}

/// The note under the map sizes follows the choice.
fn update_new_game_note(state: Res<UiState>, mut note: Query<&mut Text, With<NewGameNote>>) {
    if !state.new_game_open {
        return;
    }
    let cells = citysim_sim::MapSize::CHOICES[state.new_map.min(citysim_sim::MapSize::CHOICES.len() - 1)];
    let want = map_note(cells);
    for mut t in &mut note {
        if t.0 != want {
            t.0 = want.clone();
        }
    }
}

#[allow(clippy::type_complexity)]
fn show_settings(
    time: Res<Time<Real>>,
    state: Res<UiState>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut roots: Query<(&Modal, &mut Node, &Children)>,
    mut cards: Query<(&mut UiTransform, &ComputedNode), With<ModalCard>>,
    mut anim: Local<f32>,
) {
    for (which, mut node, children) in &mut roots {
        let open = state.menu_open
            && match which {
                Modal::Settings => state.settings_open,
                Modal::Keys => state.keys_open,
                Modal::NewGame => state.new_game_open,
            };
        let d = if open { Display::Flex } else { Display::None };
        if node.display != d {
            node.display = d;
            if open {
                *anim = 0.0;
            }
        }
        if !open {
            continue;
        }
        if *anim < 1.0 {
            *anim += (1.0 - *anim) * approach(time.delta_secs(), 0.07);
            if *anim > 0.995 {
                *anim = 1.0;
            }
        }
        for c in children.iter() {
            let Ok((mut tf, computed)) = cards.get_mut(c) else {
                continue;
            };
            // Shrink to fit a small window at a large interface size.
            let fit = match window.single() {
                Ok(w) if computed.size.y > 0.0 => (w.physical_height() as f32 * 0.96 / computed.size.y)
                    .min(w.physical_width() as f32 * 0.96 / computed.size.x)
                    .min(1.0),
                _ => 1.0,
            };
            let scale = Vec2::splat(fit);
            if tf.scale != scale {
                tf.scale = scale;
            }
            let shift = Val2::px(0.0, (1.0 - *anim) * 14.0);
            if tf.translation != shift {
                tf.translation = shift;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_ignore_junk() {
        let s = Saved {
            quality: GraphicsQuality::Medium,
            ui_scale: 2,
            edge_scroll: true,
            lot_markers: false,
            perf: PerfDetail::Full,
        };
        let base = Saved {
            quality: GraphicsQuality::High,
            ui_scale: 1,
            edge_scroll: false,
            lot_markers: true,
            perf: PerfDetail::Off,
        };
        assert_eq!(base.read(&s.to_text()), s);
        assert_eq!(
            base.read("quality=ultra\ninterface_size=9\nedge_scroll=maybe\nperformance_panel=huge\nnonsense"),
            base
        );
    }
}

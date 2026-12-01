//! The drawer's building blocks: plates, titles, rules, option rows, figure columns, items and their small
//! pictures.

use super::*;

/// The drawer's look for a height: its top corners pulled in by a fixed
/// 20 px whatever the height (slants are fractions of the height).
pub(super) fn tray_style(h: f32) -> PlateStyle {
    let s = 20.0 / h.max(40.0);
    PlateStyle::PANEL.slanted([s, 0.0, s, 0.0])
}

/// Keep the drawer's slanted sides at the same angle when a page is tall.
pub(super) fn tray_shape(mut q: Query<(&ComputedNode, &mut crate::ui::plate::PlateAnim), With<TrayPlate>>) {
    for (n, mut a) in &mut q {
        let h = n.size.y * n.inverse_scale_factor;
        if h <= 0.0 {
            continue;
        }
        let want = tray_style(h);
        if (a.style.slant[0] - want.slant[0]).abs() > 1e-4 {
            a.style = want;
        }
    }
}

pub(super) fn page(p: &mut ChildSpawnerCommands, which: Page, f: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn((
        which,
        Name::new(format!("Tray page {which:?}")),
        layout(Node {
            align_items: AlignItems::Center,
            column_gap: px(t::S6),
            display: Display::None,
            ..default()
        }),
    ))
    .with_children(f);
}

/// Title block: accent tick, title, caps subtitle, optional undo.
pub(super) fn title_block(p: &mut ChildSpawnerCommands, fonts: &UiFonts, title: &str, sub: &str, undo: bool) {
    p.spawn(layout(Node {
        flex_direction: FlexDirection::Column,
        min_width: px(98),
        ..default()
    }))
    .with_children(|c| {
        c.spawn(title_tick());
        c.spawn((
            Text::new(title.to_uppercase()),
            fonts.figures(t::FONT_TITLE, t::W_BOLD),
            t::caps_spacing(t::FONT_TITLE, 0.12),
            TextColor(t::TEXT),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
        ));
        c.spawn((
            caps(fonts, sub, t::FONT_CAP, t::TEXT_MUTED),
            Node {
                margin: UiRect::top(px(6)),
                ..default()
            },
        ));
        if undo {
            let id = spawn_button(
                c,
                UiButton::new(UiAction::Undo, ButtonKind::Ghost),
                Node {
                    margin: UiRect::new(px(-6), px(0), px(8), px(0)),
                    padding: UiRect::axes(px(6), px(3)),
                    column_gap: px(6),
                    align_items: AlignItems::Center,
                    align_self: AlignSelf::Start,
                    ..default()
                },
                Some(
                    Tooltip::new(
                        "Undo",
                        "Take back the last road, zoning or demolition: demolished buildings come back with their \
                         people. Rebuilt road is paid again.",
                    )
                    .key("Ctrl+Z"),
                ),
                |b, id| {
                    b.spawn((
                        crate::ui::widgets::icon(fonts, icon::UNDO, 13.0, t::TEXT_MUTED),
                        ButtonFg {
                            owner: id,
                            base: t::TEXT_MUTED,
                        },
                    ));
                    b.spawn((
                        caps(fonts, "Undo", 10.5, t::TEXT_MUTED),
                        ButtonFg {
                            owner: id,
                            base: t::TEXT_MUTED,
                        },
                    ));
                },
            );
            c.commands().entity(id).insert(EnableWhen::CanUndo);
        }
    });
}

/// The slanted rule between tray groups.
pub(super) fn tray_rule(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            width: px(t::LW),
            height: px(86),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(t::LINE),
        UiTransform {
            rotation: Rot2::degrees(9.0),
            ..default()
        },
        Pickable::IGNORE,
    ));
}

/// An option row: caps caption and its controls.
pub(super) fn opt_row(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    caption: &str,
    f: impl FnOnce(&mut ChildSpawnerCommands),
) {
    p.spawn(layout(Node {
        align_items: AlignItems::Center,
        column_gap: px(8),
        ..default()
    }))
    .with_children(|r| {
        r.spawn((
            caps(fonts, caption, t::FONT_CAP, t::TEXT_MUTED),
            Node {
                width: px(56),
                ..default()
            },
        ));
        f(r);
    });
}

pub(super) fn options(p: &mut ChildSpawnerCommands, f: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn(layout(Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(8),
        ..default()
    }))
    .with_children(f);
}

/// Gap between the drawer's figures: wide, compact.
pub(super) const FIGURE_GAP: [f32; 2] = [18.0, 10.0];
/// The drawer's padding left and right (clear of its slanted sides): wide, compact.
pub(super) const TRAY_PAD: [f32; 2] = [50.0, 34.0];

/// Width of a picture item: wide, compact.
pub(super) const ITEM_W: [f32; 2] = [116.0, 90.0];

/// Width of a map's item on the maps page: wide, compact; the height of its picture; maps in a row.
pub(super) const MAP_ITEM_W: [f32; 2] = [88.0, 66.0];
pub(super) const MAP_PIC_H: f32 = 40.0;
pub(super) const MAP_COLUMNS: usize = 7;
/// The gap between the maps' items.
pub(super) const MAP_GAP: f32 = 6.0;

/// A map's item (its width follows the compact drawer).
#[derive(Component)]
pub(super) struct TrayMapItem;

/// The grid of the maps' items (its width follows the compact drawer).
#[derive(Component)]
pub(super) struct TrayMapGrid;

/// The width of the maps' grid: wide, compact (a pixel to spare, so rounding at any interface scale never wraps a
/// row early).
pub(super) fn map_grid_w(k: usize) -> f32 {
    MAP_COLUMNS as f32 * MAP_ITEM_W[k] + (MAP_COLUMNS - 1) as f32 * MAP_GAP + 1.0
}

/// A picture item (its width follows the compact drawer).
#[derive(Component)]
pub(super) struct TrayItem;

/// Hidden in the compact drawer.
#[derive(Component)]
pub(super) struct TrayWide;

/// The row of a page's figures.
#[derive(Component)]
pub(super) struct TrayFigures;

/// The compact drawer (`UiState::compact`, a narrow window or a large interface size): less padding, narrower
/// items, closer figures, no locked Highway item, only the roads page's cost and not the zones page's cell count
/// (the plan's tooltip at the cursor says them), so the widest pages (four road kinds with a four-digit price; six
/// zones and de-zone) fit in `theme::MIN_LAYOUT`.
#[allow(clippy::type_complexity)]
pub(super) fn compact_tray(
    ui: Res<UiState>,
    mut wide: Query<&mut Node, (With<TrayWide>, Without<TrayFigures>, Without<TrayPlate>)>,
    mut figures: Query<&mut Node, (With<TrayFigures>, Without<TrayWide>, Without<TrayPlate>)>,
    mut plate: Query<&mut Node, (With<TrayPlate>, Without<TrayWide>, Without<TrayFigures>)>,
    mut items: Query<
        &mut Node,
        (
            With<TrayItem>,
            Without<TrayPlate>,
            Without<TrayWide>,
            Without<TrayFigures>,
        ),
    >,
    mut maps: Query<
        (&mut Node, Has<TrayMapGrid>),
        (
            Or<(With<TrayMapItem>, With<TrayMapGrid>)>,
            Without<TrayItem>,
            Without<TrayPlate>,
            Without<TrayWide>,
            Without<TrayFigures>,
        ),
    >,
    mut first: Local<bool>,
) {
    if !ui.is_changed() && *first {
        return;
    }
    *first = true;
    let k = ui.compact as usize;
    for mut n in &mut wide {
        let d = if ui.compact { Display::None } else { Display::Flex };
        if n.display != d {
            n.display = d;
        }
    }
    for mut n in &mut figures {
        let g = px(FIGURE_GAP[k]);
        if n.column_gap != g {
            n.column_gap = g;
        }
    }
    for mut n in &mut items {
        let w = px(ITEM_W[k]);
        if n.width != w {
            n.width = w;
        }
    }
    for (mut n, grid) in &mut maps {
        let w = px(if grid { map_grid_w(k) } else { MAP_ITEM_W[k] });
        if n.width != w {
            n.width = w;
        }
    }
    for mut n in &mut plate {
        let (l, r) = (px(TRAY_PAD[k]), px(TRAY_PAD[k]));
        if n.padding.left != l || n.padding.right != r {
            n.padding.left = l;
            n.padding.right = r;
        }
    }
}

/// Three live figures, the last one in the accent colour (cost); the zones page has only the first (the cells: the
/// area is the cells times 64 m², and zoning is free, as the page's subtitle says), for its six zones and de-zone.
pub(super) fn figures(p: &mut ChildSpawnerCommands, fonts: &UiFonts, which: Page) {
    p.spawn((
        layout(Node {
            column_gap: px(FIGURE_GAP[0]),
            margin: UiRect::left(px(6)),
            ..default()
        }),
        TrayFigures,
    ))
    .with_children(|r| {
        let n = if which == Page::Zone { 1 } else { 3 };
        for i in 0..n {
            let mut col = r.spawn(layout(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::End,
                row_gap: px(5),
                min_width: px(if i == 2 { 110.0 } else { 84.0 }),
                ..default()
            }));
            // The compact roads page keeps the cost; the compact zones page has room for none (the tooltip at the
            // cursor counts the cells).
            if (which == Page::Zone) || (which == Page::Road && i < 2) {
                col.insert(TrayWide);
            }
            col.with_children(|c| {
                c.spawn((
                    figure(fonts, "", if i == 2 { 30.0 } else { t::FONT_TITLE }, t::TEXT),
                    FigText(which, i, false),
                ));
                c.spawn((caps(fonts, "", t::FONT_CAP, t::TEXT_MUTED), FigText(which, i, true)));
            });
        }
    });
}

/// A picture item: picture, name and price/state in the footer.
#[allow(clippy::too_many_arguments)]
pub(super) fn item(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    action: UiAction,
    name: &str,
    tip: Tooltip,
    locked: Option<&MaterialNode<PlateMaterial>>,
    price: impl Bundle,
    pic: impl FnOnce(&mut ChildSpawnerCommands),
) -> Entity {
    let id = spawn_button(
        p,
        UiButton::new(action, ButtonKind::Item),
        Node {
            width: px(ITEM_W[0]),
            height: px(98),
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            ..default()
        },
        Some(tip),
        |b, id| {
            b.spawn(layout(Node {
                height: px(66),
                width: percent(100),
                overflow: Overflow::clip(),
                ..default()
            }))
            .insert(BackgroundColor(t::PIC_GRASS))
            .with_children(|pc| {
                pic(pc);
                if let Some(h) = locked {
                    pc.spawn((
                        layout(Node {
                            position_type: PositionType::Absolute,
                            left: px(0),
                            right: px(0),
                            top: px(0),
                            bottom: px(0),
                            ..default()
                        }),
                        h.clone(),
                    ));
                }
            });
            b.spawn((
                ActiveFill { owner: id },
                layout(Node {
                    height: px(30),
                    padding: UiRect::horizontal(px(9)),
                    border: UiRect::top(px(1)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    column_gap: px(4),
                    ..default()
                }),
                crate::ui::widgets::vgrad(Color::NONE, Color::NONE),
                BorderColor::all(t::LINE),
            ))
            .with_children(|f| {
                let base = if locked.is_some() { t::TEXT_MUTED } else { t::TEXT };
                f.spawn((
                    label(fonts, name, t::FONT_BODY, t::W_SEMIBOLD, base),
                    ButtonFg { owner: id, base },
                ));
                if locked.is_some() {
                    f.spawn(layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(3),
                        ..default()
                    }))
                    .with_children(|l| {
                        l.spawn(crate::ui::widgets::icon(fonts, icon::LOCK, 11.0, t::TEXT_MUTED));
                        l.spawn(label(fonts, "Locked", 11.5, t::W_SEMIBOLD, t::TEXT_MUTED));
                    });
                } else {
                    f.spawn((
                        price,
                        ButtonFg {
                            owner: id,
                            base: t::POSITIVE,
                        },
                    ));
                }
            });
            spawn_brackets(b, id);
        },
    );
    if locked.is_some() {
        p.commands().entity(id).insert(Disabled);
    }
    p.commands().entity(id).insert(TrayItem);
    id
}

/// A map's item on the maps page: a small picture and its name, in a grid of `MAP_COLUMNS` (thirteen maps fit beside
/// the legend and the figures).
pub(super) fn map_item(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    action: UiAction,
    name: &str,
    tip: Tooltip,
    mode: OverlayMode,
) -> Entity {
    let id = spawn_button(
        p,
        UiButton::new(action, ButtonKind::Item),
        Node {
            width: px(MAP_ITEM_W[0]),
            height: px(MAP_PIC_H + 26.0),
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            ..default()
        },
        Some(tip),
        |b, id| {
            b.spawn(layout(Node {
                height: px(MAP_PIC_H),
                width: percent(100),
                overflow: Overflow::clip(),
                ..default()
            }))
            .insert(BackgroundColor(t::PIC_GRASS))
            .with_children(|pc| map_pic(pc, mode, MAP_ITEM_W[0], MAP_PIC_H));
            b.spawn((
                ActiveFill { owner: id },
                layout(Node {
                    height: px(26),
                    padding: UiRect::horizontal(px(8)),
                    border: UiRect::top(px(1)),
                    align_items: AlignItems::Center,
                    ..default()
                }),
                crate::ui::widgets::vgrad(Color::NONE, Color::NONE),
                BorderColor::all(t::LINE),
            ))
            .with_children(|f| {
                f.spawn((
                    label(fonts, name, t::FONT_SMALL, t::W_SEMIBOLD, t::TEXT),
                    ButtonFg {
                        owner: id,
                        base: t::TEXT,
                    },
                ));
            });
            spawn_brackets(b, id);
        },
    );
    p.commands().entity(id).insert(TrayMapItem);
    id
}

/// A road seen from above: asphalt band with lane marks (and a median).
/// A road seen from above: `lanes` in all (0: a pedestrian street, paved;
/// 1: a narrow street's one carriageway).
pub(super) fn road_pic(p: &mut ChildSpawnerCommands, lanes: usize) {
    let w = match lanes {
        0 => 56.0,
        1 => 34.0,
        2 => 44.0,
        4 => 66.0,
        _ => 88.0,
    };
    let surface = if lanes == 0 { t::PIC_PAVING } else { t::PIC_ASPHALT };
    p.spawn(layout(Node {
        position_type: PositionType::Absolute,
        left: px((116.0 - w) / 2.0),
        width: px(w),
        top: px(0),
        bottom: px(0),
        ..default()
    }))
    .insert(BackgroundColor(surface))
    .with_children(|r| {
        for k in 1..lanes {
            let x = w / lanes as f32 * k as f32;
            if lanes > 2 && k == lanes / 2 {
                r.spawn((
                    layout(Node {
                        position_type: PositionType::Absolute,
                        left: px(x - 3.0),
                        width: px(6),
                        top: px(0),
                        bottom: px(0),
                        ..default()
                    }),
                    BackgroundColor(t::PIC_GRASS),
                ));
                continue;
            }
            for d in 0..6 {
                r.spawn((
                    layout(Node {
                        position_type: PositionType::Absolute,
                        left: px(x - 1.0),
                        width: px(2),
                        top: px(d as f32 * 12.0 - 2.0),
                        height: px(7),
                        ..default()
                    }),
                    BackgroundColor(t::alpha(Color::WHITE, 0.8)),
                ));
            }
        }
    });
}

/// Zoned lots seen from above: two rows of lots in the zone's colour along
/// a road.
pub(super) fn zone_pic(p: &mut ChildSpawnerCommands, zone: Option<Zone>) {
    p.spawn((
        layout(Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            bottom: px(0),
            height: px(12),
            ..default()
        }),
        BackgroundColor(t::PIC_ASPHALT),
    ));
    let c = match zone {
        Some(z) => t::zone_color(Some(z)),
        None => t::alpha(Color::WHITE, 0.0),
    };
    for row in 0..2 {
        for col in 0..4 {
            let mut n = Node {
                position_type: PositionType::Absolute,
                left: px(8.0 + col as f32 * 26.0),
                top: px(7.0 + row as f32 * 22.0),
                width: px(22),
                height: px(18),
                border: UiRect::all(px(1)),
                ..default()
            };
            if zone.is_none() {
                n.border = UiRect::all(px(1));
            }
            p.spawn((
                layout(n),
                BackgroundColor(if zone.is_some() { t::alpha(c, 0.85) } else { Color::NONE }),
                BorderColor::all(if zone.is_some() {
                    t::mix(c, Color::BLACK, 0.3)
                } else {
                    t::alpha(Color::WHITE, 0.55)
                }),
            ));
        }
    }
}

/// A little map tile for the maps tray.
pub(super) fn map_pic(p: &mut ChildSpawnerCommands, mode: OverlayMode, w: f32, h: f32) {
    // A crossroads: a horizontal and a vertical road.
    let road = |p: &mut ChildSpawnerCommands, n: Node, c: Color| {
        p.spawn((layout(n), BackgroundColor(c)));
    };
    if mode == OverlayMode::Zones {
        {
            for (i, z) in [Zone::Houses, Zone::Residential, Zone::Mixed, Zone::Industrial]
                .into_iter()
                .enumerate()
            {
                let (x, y) = ((i % 2) as f32, (i / 2) as f32);
                road(
                    p,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(4.0 + x * (w * 0.5 + 4.0)),
                        top: px(3.0 + y * (h * 0.5 + 3.0)),
                        width: px(w * 0.5 - 12.0),
                        height: px(h * 0.5 - 9.0),
                        ..default()
                    },
                    t::alpha(t::zone_color(Some(z)), 0.9),
                );
            }
        }
    }
    if let Some(scale) = crate::shared::field_scale(mode) {
        // Patches of the map's colours, the worst in the middle.
        for (k, &(_, rgb, _, _)) in scale.stops.iter().enumerate().rev() {
            let inset = (6.0 + k as f32 * 7.0) * h / 66.0;
            road(
                p,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(inset * 1.6),
                    right: px(inset * 1.6),
                    top: px(inset * 0.55),
                    bottom: px(inset * 0.55),
                    ..default()
                },
                t::alpha(Color::srgb(rgb[0], rgb[1], rgb[2]), 0.9),
            );
        }
    }
    let (across, down) = match mode {
        OverlayMode::Traffic => (t::POSITIVE, t::NEGATIVE),
        OverlayMode::Parking => (t::WARNING, t::POSITIVE),
        OverlayMode::Service(s) if s.is_emergency() => {
            let c = |b: crate::shared::CoverBand| {
                let [r, g, bl] = b.srgb();
                Color::srgb(r, g, bl)
            };
            (c(crate::shared::CoverBand::Covered), c(crate::shared::CoverBand::Near))
        }
        OverlayMode::Service(citysim_sim::Service::Waste) => {
            let c = |b: crate::shared::WasteBand| {
                let [r, g, bl] = b.srgb();
                Color::srgb(r, g, bl)
            };
            (c(crate::shared::WasteBand::Fresh), c(crate::shared::WasteBand::Overdue))
        }
        OverlayMode::Service(citysim_sim::Service::Education) => {
            let c = |b: crate::shared::SchoolBand| {
                let [r, g, bl] = b.srgb();
                Color::srgb(r, g, bl)
            };
            (c(crate::shared::SchoolBand::Place), c(crate::shared::SchoolBand::Full))
        }
        OverlayMode::Service(s) => (t::service_color(s), t::alpha(t::service_color(s), 0.55)),
        _ => (t::PIC_ASPHALT, t::PIC_ASPHALT),
    };
    road(
        p,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px((h - 10.0) * 0.5),
            height: px(10),
            ..default()
        },
        across,
    );
    road(
        p,
        Node {
            position_type: PositionType::Absolute,
            left: px((w - 10.0) * 0.5),
            width: px(10),
            top: px(0),
            bottom: px(0),
            ..default()
        },
        down,
    );
    if mode == OverlayMode::Traffic {
        road(
            p,
            Node {
                position_type: PositionType::Absolute,
                left: px((w - 10.0) * 0.5),
                width: px(10),
                top: px((h + 10.0) * 0.5),
                bottom: px(0),
                ..default()
            },
            t::WARNING,
        );
    }
}

/// Legend rows of the parking map: the same bands, for the share of spaces taken.
pub fn parking_bands() -> [(Band, &'static str, String); 3] {
    [
        (Band::Free, "Room", format!("under {} taken", pct(CONGESTION_BUSY))),
        (
            Band::Busy,
            "Filling",
            format!(
                "{}\u{2013}{} taken",
                (CONGESTION_BUSY * 100.0).round() as i64,
                pct(CONGESTION_JAM)
            ),
        ),
        (Band::Jammed, "Full", format!("over {} taken", pct(CONGESTION_JAM))),
    ]
}

/// Legend rows of the traffic map: band, name, what it means.
pub fn traffic_bands() -> [(Band, &'static str, String); 3] {
    [
        (Band::Free, "Free", format!("under {} full", pct(CONGESTION_BUSY))),
        (
            Band::Busy,
            "Busy",
            format!(
                "{}\u{2013}{} full",
                (CONGESTION_BUSY * 100.0).round() as i64,
                pct(CONGESTION_JAM)
            ),
        ),
        (
            Band::Jammed,
            "Jammed",
            format!(
                "over {} · under {} km/h",
                pct(CONGESTION_JAM),
                (JAM_CRAWL_MPS * 3.6).round() as i64
            ),
        ),
    ]
}

/// A building of the catalogue: its lot beside a street, to scale, with the service's icon on it; hatched while
/// the town is too small for it (`TrayLock`).
pub(super) fn facility_pic(p: &mut ChildSpawnerCommands, fonts: &UiFonts, f: citysim_sim::Facility) {
    let spec = f.spec();
    p.spawn((
        layout(Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            bottom: px(0),
            height: px(10),
            ..default()
        }),
        BackgroundColor(t::PIC_ASPHALT),
    ));
    let color = spec.provides.map_or(t::ACCENT, |x| t::service_color(x.0));
    let cell = 8.0;
    let (w, d) = (spec.size[0] as f32 * cell, spec.size[1] as f32 * cell);
    p.spawn((
        layout(Node {
            position_type: PositionType::Absolute,
            left: px((116.0 - w) / 2.0),
            bottom: px(12),
            width: px(w),
            height: px(d),
            border: UiRect::all(px(1)),
            ..default()
        }),
        BackgroundColor(t::alpha(color, 0.35)),
        BorderColor::all(t::alpha(color, 0.9)),
    ));
    // The service's sign over it.
    p.spawn(layout(Node {
        position_type: PositionType::Absolute,
        left: px(0),
        right: px(0),
        top: px(4),
        height: px(32),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    }))
    .with_children(|c| {
        c.spawn((
            layout(Node {
                width: px(30),
                height: px(30),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(px(15)),
                ..default()
            }),
            BackgroundColor(t::alpha(Color::BLACK, 0.45)),
        ))
        .with_children(|b| {
            b.spawn(crate::ui::widgets::icon(fonts, icon::facility(f), 18.0, color));
        });
    });
    p.spawn((
        layout(Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px(0),
            bottom: px(0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            display: Display::None,
            ..default()
        }),
        BackgroundColor(t::alpha(Color::BLACK, 0.55)),
        TrayLock(f),
    ))
    .with_children(|l| {
        l.spawn(crate::ui::widgets::icon(fonts, icon::LOCK, 16.0, t::TEXT_MUTED));
    });
}

/// The lock over a catalogue picture, shown while the town is too small for it.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrayLock(pub citysim_sim::Facility);

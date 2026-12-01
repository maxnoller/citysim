//! The cursor tag: a card drawn beside the pointer, kept clear of the window and the drawers, refreshed a few times
//! a second.

use super::*;

pub(super) fn tag_style(refused: bool, demolish: bool) -> PlateStyle {
    if refused {
        PlateStyle::fill(t::NEGATIVE_FILL_TOP, t::NEGATIVE_FILL_BOTTOM, t::NEGATIVE)
    } else if demolish {
        // The bulldozer's card: a warning-red edge (a click destroys).
        PlateStyle::fill(t::PLATE_BOTTOM, t::PLATE_BOTTOM, t::NEGATIVE)
    } else {
        PlateStyle::fill(t::PLATE_BOTTOM, t::PLATE_BOTTOM, t::ACCENT)
    }
}

pub(super) fn spawn_tag(mut commands: Commands, fonts: Res<UiFonts>) {
    let fonts = fonts.into_inner();
    commands
        .spawn((
            Name::new("Cursor readout"),
            TagRoot,
            layout(Node {
                position_type: PositionType::Absolute,
                ..default()
            }),
            GlobalZIndex(90),
            UiTransform::default(),
            Visibility::Hidden,
        ))
        .with_children(|r| {
            r.spawn((
                TagPlate,
                plate_node(
                    Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::new(px(12), px(14), px(5), px(7)),
                        row_gap: px(2),
                        max_width: px(420),
                        ..default()
                    },
                    UiRect::left(px(4)),
                    [0.0, 0.0, 9.0, 0.0],
                ),
                PlateAnim::new(tag_style(false, false)),
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                p.spawn(layout(Node {
                    align_items: AlignItems::Center,
                    column_gap: px(10),
                    ..default()
                }))
                .with_children(|top| {
                    top.spawn((
                        Text::new(""),
                        fonts.text(13.0, t::W_SEMIBOLD),
                        t::caps_spacing(13.0, 0.04),
                        TextColor(t::TEXT),
                        TextLayout::no_wrap(),
                        Pickable::IGNORE,
                        TagPart::Title,
                    ));
                    top.spawn((figure(fonts, "", 16.0, t::ACCENT_TEXT), TagPart::Price));
                });
                for i in 0..TAG_LINES {
                    p.spawn((
                        label(fonts, "", 12.0, t::W_MEDIUM, t::TEXT_MUTED),
                        TagPart::Line(i),
                        Node {
                            display: Display::None,
                            ..default()
                        },
                    ));
                }
                p.spawn((
                    label(fonts, "", 11.0, t::W_MEDIUM, t::TEXT_FAINT),
                    TagPart::Hint,
                    Node {
                        display: Display::None,
                        margin: UiRect::top(px(1)),
                        ..default()
                    },
                ));
            });
        });
}

/// What the tag shows: title, price, lines (text, colour), hint, refused.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tag {
    pub(super) title: String,
    pub(super) price: String,
    pub(super) lines: Vec<(String, Tone)>,
    pub(super) hint: String,
    pub(super) refused: bool,
    /// The bulldozer's card (red edge).
    pub(super) demolish: bool,
}

/// A card as a tag: the price row moves next to the title, short rows
/// read as "label value", the rest as sentences.
pub(super) fn tag_of(card: &Card) -> Tag {
    let mut price = String::new();
    let mut lines: Vec<(String, Tone)> = Vec::new();
    let mut title = card.full_title();
    let mut measured = false;
    for r in &card.rows {
        match r.role {
            // The road's length and tightest bend join the title, as in
            // "Avenue · curve · 212 m · radius 64 m".
            Role::Length => {
                title = format!("{title} · {}", r.value);
                measured = true;
            }
            Role::Bend => {
                title = format!("{title} · {}", r.value);
                if r.tone != Tone::Normal {
                    lines.push((r.text(), r.tone));
                }
            }
            Role::Price if price.is_empty() => {
                price = r.value.clone();
                if let Some(d) = &r.detail {
                    lines.push((d.clone(), Tone::Muted));
                }
            }
            Role::Plain | Role::Price => {
                let text = if r.label.is_empty() {
                    r.text()
                } else {
                    format!("{} · {}", r.label, r.text())
                };
                lines.push((text, r.tone));
            }
        }
    }
    // Refusals, snaps and warnings (what a road takes down) first: they
    // matter most at the cursor.
    lines.sort_by_key(|(_, tone)| match tone {
        Tone::Bad => 0,
        Tone::Accent => 1,
        Tone::Warn => 2,
        _ => 3,
    });
    lines.truncate(TAG_LINES);
    Tag {
        title,
        price,
        lines,
        // How to use the tool, until there is something to measure.
        hint: if measured { String::new() } else { card.hint.clone() },
        refused: card.refused,
        demolish: false,
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_tag(
    time: Res<Time<Real>>,
    tool: Res<ActiveTool>,
    (modes, kind): (Res<ToolModes>, Res<RoadChoice>),
    state: Res<ToolState>,
    (preview, opts, over_ui, ui): (Res<ToolPreview>, Res<ToolOptions>, Res<PointerOverUi>, Res<UiState>),
    (sim, ui_scale, overlay): (Res<SimWorld>, Res<UiScale>, Res<crate::shared::OverlayMode>),
    window: Query<&Window, With<PrimaryWindow>>,
    mut root: Query<(&mut Node, &mut Visibility, &mut UiTransform), With<TagRoot>>,
    plate: Query<&ComputedNode, With<TagPlate>>,
    mut plate_anim: Query<&mut PlateAnim, With<TagPlate>>,
    mut parts: Query<(&TagPart, &mut Text, &mut TextColor, &mut Node), Without<TagRoot>>,
    (highlight, panel): (Res<WorldHighlight>, Res<crate::ui::panel::PanelArea>),
    (extent, window_area): (Res<crate::ui::tray::TrayExtent>, Res<crate::ui::city::WindowArea>),
    mut slide: Local<f32>,
    mut cache: Local<TagCache>,
) {
    let Ok((mut node, mut vis, mut tf)) = root.single_mut() else {
        return;
    };
    let cursor = window
        .single()
        .ok()
        .and_then(|w| w.cursor_position().map(|c| (c, Vec2::new(w.width(), w.height()))));
    // The side panel already shows what is selected.
    let on_selected = *tool == ActiveTool::Inspect
        && highlight.selected.is_some()
        && highlight.hovered.is_some()
        && highlight.selected == highlight.hovered;
    let hidden = ui.menu_open || over_ui.0 || on_selected;
    let key = (
        *tool,
        *modes,
        *kind,
        highlight.hovered.clone(),
        hidden,
        sim.generation,
        *overlay,
    );
    cache.age += time.delta_secs();
    if cache.key.as_ref() != Some(&key) || preview.is_changed() || state.is_changed() || cache.age >= CARD_REFRESH_S {
        cache.key = Some(key);
        cache.age = 0.0;
        cache.tag = if hidden {
            None
        } else {
            tool_card(
                *tool,
                *modes,
                *kind,
                &state,
                &opts,
                &sim.world,
                highlight.hovered.as_ref(),
            )
            .map(|mut c| {
                // Under the education map, a home's card leads with its band.
                if *tool == ActiveTool::Inspect
                    && *overlay == crate::shared::OverlayMode::Service(citysim_sim::Service::Education)
                    && let Some(row) = highlight.hovered.as_ref().and_then(|h| school_row(&sim.world, h))
                {
                    c.rows.insert(0, row);
                }
                Tag {
                    demolish: *tool == ActiveTool::Bulldoze,
                    ..tag_of(&c)
                }
            })
        };
    }
    let (Some(tag), Some((cursor, win))) = (cache.tag.clone(), cursor) else {
        vis.set_if_neq(Visibility::Hidden);
        cache.shown = None;
        *slide = 0.0;
        return;
    };
    if cache.shown.as_ref() != Some(&tag) {
        if let Ok(mut a) = plate_anim.single_mut() {
            let st = tag_style(tag.refused, tag.demolish);
            if a.style != st {
                a.style = st;
            }
        }
        for (part, mut text, mut color, mut n) in &mut parts {
            let (v, c, show) = match *part {
                TagPart::Title => (tag.title.clone(), t::TEXT, true),
                TagPart::Price => (
                    tag.price.clone(),
                    if tag.refused { t::NEGATIVE } else { t::ACCENT_TEXT },
                    !tag.price.is_empty(),
                ),
                TagPart::Line(i) => match tag.lines.get(i) {
                    Some((l, tone)) => (
                        l.clone(),
                        match tone {
                            // The tag is red already: its reason reads in plain ink.
                            Tone::Bad if tag.refused => t::TEXT,
                            // Plain values in the tag's own ink.
                            Tone::Normal => t::SLOT_INK,
                            _ => t::tone_color(*tone),
                        },
                        true,
                    ),
                    None => (String::new(), t::TEXT_MUTED, false),
                },
                TagPart::Hint => (tag.hint.clone(), t::TEXT_FAINT, !tag.hint.is_empty()),
            };
            if text.0 != v {
                text.0 = v;
            }
            color.set_if_neq(TextColor(c));
            let d = if show { Display::Flex } else { Display::None };
            if n.display != d {
                n.display = d;
            }
        }
        cache.shown = Some(tag);
    }
    // Beside the cursor, flipping to stay inside the window and clear of
    // the bar and its tray.
    let scale = ui_scale.0.max(0.01);
    let cursor = cursor / scale;
    let screen = win / scale;
    let size = plate
        .single()
        .map(|c| c.size * c.inverse_scale_factor)
        .unwrap_or(Vec2::ZERO);
    let off = Vec2::new(22.0, 20.0);
    let mut pos = cursor + off;
    if pos.x + size.x > screen.x - 8.0 {
        pos.x = cursor.x - off.x - size.x;
    }
    // Above the drawer standing on the bar (whatever drawer is up).
    let floor = screen.y - t::BAR_H - extent.0 - 8.0;
    if pos.y + size.y > floor {
        pos.y = cursor.y - off.y * 0.6 - size.y;
    }
    // Clear of the side panel.
    if let Some(r) = panel.0
        && pos.x + size.x > r.min.x - 8.0
        && pos.y < r.max.y
        && pos.y + size.y > r.min.y
    {
        pos.x = (cursor.x - off.x - size.x).min(r.min.x - 8.0 - size.x);
    }
    pos = pos.max(Vec2::new(8.0, 64.0));
    // Never over the city window or a drawer: flip to the other side of the
    // cursor, and if it still would not fit, don't show it.
    let tag = |p: Vec2| Rect::from_corners(p, p + size);
    let blocked = |p: Vec2| {
        window_area.logical.is_some_and(|w| !w.intersect(tag(p)).is_empty())
            || (extent.0 > 0.0 && p.y + size.y > floor + 1.0)
    };
    if blocked(pos) {
        let flips = [
            Vec2::new(cursor.x - off.x - size.x, pos.y),
            Vec2::new(pos.x, cursor.y - off.y * 0.6 - size.y),
            Vec2::new(cursor.x - off.x - size.x, cursor.y - off.y * 0.6 - size.y),
        ];
        match flips
            .into_iter()
            .map(|p| p.max(Vec2::new(8.0, 64.0)))
            .find(|p| !blocked(*p))
        {
            Some(p) => pos = p,
            None => {
                vis.set_if_neq(Visibility::Hidden);
                return;
            }
        }
    }
    let (left, top) = (px(pos.x.round()), px(pos.y.round()));
    if node.left != left || node.top != top {
        node.left = left;
        node.top = top;
    }
    if *slide < 1.0 {
        *slide += (1.0 - *slide) * approach(time.delta_secs(), 0.05);
        if *slide > 0.995 {
            *slide = 1.0;
        }
        tf.translation = Val2::px(0.0, (1.0 - *slide) * 5.0);
    }
    if size.x > 0.0 {
        vis.set_if_neq(Visibility::Inherited);
    }
}

pub(super) type CardKey = (
    ActiveTool,
    ToolModes,
    RoadChoice,
    Option<WorldTarget>,
    bool,
    u64,
    crate::shared::OverlayMode,
);

/// Last tag built by `update_tag` and what it was built from.
#[derive(Default)]
pub(super) struct TagCache {
    pub(super) key: Option<CardKey>,
    pub(super) age: f32,
    pub(super) tag: Option<Tag>,
    /// Tag currently written into the entities.
    pub(super) shown: Option<Tag>,
}

/// Seconds between refreshes of the live numbers on the tag.
pub(super) const CARD_REFRESH_S: f32 = 0.25;

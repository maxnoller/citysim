//! Building a sheet's nodes: header, portrait, trip box, sections, rows, links, the city sheet's columns.

use super::*;

/// Header strip: accent bar, name, back and close.
pub(super) fn header(p: &mut ChildSpawnerCommands, fonts: &UiFonts, back: bool) {
    let of = Of(Root::Panel);
    p.spawn((
        layout(Node {
            height: px(44),
            padding: UiRect::new(px(24), px(8), px(0), px(0)),
            column_gap: px(10),
            align_items: AlignItems::Center,
            border: UiRect::bottom(px(t::LW)),
            flex_shrink: 0.0,
            ..default()
        }),
        BackgroundColor(t::HEAD),
        BorderColor::all(t::LINE),
    ))
    .with_children(|h| {
        h.spawn((
            layout(Node {
                width: px(5),
                height: px(22),
                flex_shrink: 0.0,
                ..default()
            }),
            BackgroundColor(t::ACCENT),
        ));
        h.spawn((
            Text::new(""),
            fonts.figures(t::FONT_HEAD, t::W_BOLD),
            t::caps_spacing(t::FONT_HEAD, 0.1),
            TextColor(t::TEXT),
            TextLayout::no_wrap(),
            Node {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: px(0),
                overflow: Overflow::clip(),
                ..default()
            },
            Pickable::IGNORE,
            SheetText::Title,
            of,
        ));
        if back {
            small(
                h,
                fonts,
                UiAction::PeopleBack,
                icon::CHEVRON_LEFT,
                "Back",
                "Back to the previous view",
            );
        }
        small(h, fonts, UiAction::ClosePeople, icon::CLOSE, "Close", "Close (Esc)");
    });
}

pub(super) fn small(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    action: UiAction,
    glyph: char,
    name: &'static str,
    tip: &'static str,
) {
    let id = spawn_button(
        p,
        UiButton::new(action, ButtonKind::Ghost),
        Node {
            width: px(30),
            height: px(30),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        },
        Some(Tooltip::new(name, tip)),
        |b, id| {
            b.spawn((
                crate::ui::widgets::icon(fonts, glyph, 18.0, t::TEXT_MUTED),
                ButtonFg {
                    owner: id,
                    base: t::TEXT_MUTED,
                },
            ));
        },
    );
    p.commands().entity(id).insert(Name::new(name));
}

/// The whole right-edge sheet.
pub(super) fn spawn_panel_sheet(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    s: &Sheet,
    controls: (bool, bool, bool, Option<JunctionSetting>),
    folds: &Folds,
) {
    let of = Of(Root::Panel);
    header(p, fonts, controls.0);
    // Scrolling body.
    p.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::new(px(22), px(16), px(14), px(12)),
            overflow: Overflow::scroll_y(),
            flex_shrink: 1.0,
            min_height: px(0),
            ..default()
        },
        ScrollPosition::default(),
        Hovered::default(),
    ))
    .with_children(|b| {
        // Who / what.
        b.spawn(layout(Node {
            column_gap: px(13),
            align_items: AlignItems::Center,
            ..default()
        }))
        .with_children(|w| {
            frame(w, fonts, s);
            w.spawn(layout(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(3),
                flex_shrink: 1.0,
                min_width: px(0),
                ..default()
            }))
            .with_children(|c| {
                c.spawn((
                    label(fonts, "", t::FONT_LEAD, t::W_SEMIBOLD, t::TEXT),
                    Node {
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    SheetText::Headline,
                    of,
                ));
                c.spawn((
                    paragraph(fonts, "", t::FONT_BODY, t::W_REGULAR, t::TEXT_MUTED),
                    SheetText::Subtitle,
                    of,
                ));
            });
        });
        if s.trip.is_some() {
            trip_box(b, fonts, of);
        }
        if s.mood.is_some() {
            b.spawn(layout(Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                height: px(31),
                margin: UiRect::top(px(6)),
                ..default()
            }))
            .with_children(|r| {
                r.spawn(caps(fonts, "Happiness", t::FONT_CAP, t::TEXT_MUTED));
                r.spawn(layout(Node {
                    align_items: AlignItems::Center,
                    ..default()
                }))
                .with_children(|v| {
                    v.spawn(layout(Node {
                        column_gap: px(2),
                        margin: UiRect::right(px(9)),
                        ..default()
                    }))
                    .with_children(|pp| {
                        for i in 0..10 {
                            pp.spawn((
                                layout(Node {
                                    width: px(9),
                                    height: px(13),
                                    ..default()
                                }),
                                BackgroundColor(pip_color(s.mood.unwrap_or(0.0), i)),
                                Pip(i),
                                of,
                            ));
                        }
                    });
                    v.spawn((figure(fonts, "", 15.0, t::TEXT), SheetText::MoodValue, of));
                    v.spawn((
                        label(fonts, "", 12.5, t::W_SEMIBOLD, t::WARNING),
                        Node {
                            margin: UiRect::left(px(8)),
                            ..default()
                        },
                        SheetText::MoodReason,
                        of,
                    ));
                });
            });
            b.spawn(hrule());
        }
        if let Some(setting) = controls.3 {
            junction_switch(b, fonts, setting);
        }
        sections(b, fonts, s, of, false, folds);
    });
    // Action bar.
    let follow = controls.2;
    if follow || !s.actions.is_empty() {
        p.spawn((
            layout(Node {
                border: UiRect::top(px(t::LW)),
                flex_shrink: 0.0,
                ..default()
            }),
            BorderColor::all(t::LINE),
        ))
        .with_children(|a| {
            if follow {
                let following = controls.1;
                let id = spawn_button(
                    a,
                    UiButton::new(
                        if following {
                            UiAction::StopFollow
                        } else {
                            UiAction::Follow
                        },
                        ButtonKind::Primary,
                    ),
                    action_node(true),
                    Some(
                        Tooltip::new(
                            if following { "Stop following" } else { "Follow" },
                            "The camera stays with them; a pan key or Esc lets go.",
                        )
                        .key("F"),
                    ),
                    |b, id| {
                        let fg = ButtonFg {
                            owner: id,
                            base: t::ACCENT_INK,
                        };
                        b.spawn((crate::ui::widgets::icon(fonts, icon::EYE, 15.0, t::ACCENT_INK), fg));
                        b.spawn((
                            caps(fonts, if following { "Stop" } else { "Follow" }, 12.5, t::ACCENT_INK),
                            fg,
                        ));
                        spawn_key(b, fonts, "F", t::ACCENT_INK);
                    },
                );
                a.commands().entity(id).insert(Name::new("Follow"));
            }
            for (i, l) in s.actions.iter().enumerate() {
                let glyph = match (l.kind, l.target) {
                    (LinkKind::Home, _) => icon::HOUSE,
                    (_, Target::Place(_)) => icon::BRIEFCASE,
                    (_, Target::Person(_)) => icon::USER,
                    (_, Target::Vehicle(_)) => icon::CAR,
                    (_, Target::Funding(..)) => icon::WALLET,
                    (_, Target::Line(_)) => icon::BUS,
                    (_, Target::Stop(_) | Target::StopBay(_)) => icon::SIGNPOST,
                    (_, Target::LineEdit(_)) => icon::PENCIL,
                    (_, Target::LineRemove(_)) => icon::DEMOLISH,
                    (_, Target::LineSet(..)) => icon::BUS,
                };
                let first = i == 0 && !follow;
                spawn_button(
                    a,
                    UiButton::new(action_of(l.target), ButtonKind::Action),
                    Node {
                        border: UiRect::left(px(if first { 0.0 } else { 1.0 })),
                        ..action_node(false)
                    },
                    Some(Tooltip::new(
                        match l.kind {
                            LinkKind::Home => "Home",
                            LinkKind::Work => "Work",
                            LinkKind::Driver => "Driver",
                            LinkKind::Other => "Open",
                        },
                        "",
                    )),
                    |b, id| {
                        let fg = ButtonFg {
                            owner: id,
                            base: t::SLOT_INK,
                        };
                        b.spawn((crate::ui::widgets::icon(fonts, glyph, 15.0, t::SLOT_INK), fg));
                        b.spawn((caps(fonts, &l.label, 12.5, t::SLOT_INK), fg));
                    },
                );
            }
        });
    }
}

pub(super) fn action_node(_primary: bool) -> Node {
    Node {
        flex_grow: 1.0,
        flex_basis: px(0),
        height: px(40),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        column_gap: px(7),
        ..default()
    }
}

/// Portrait (people) or symbol (places, cars, roads) in a square well with
/// an accent corner.
pub(super) fn frame(p: &mut ChildSpawnerCommands, fonts: &UiFonts, s: &Sheet) {
    p.spawn((
        layout(Node {
            width: px(62),
            height: px(62),
            border: UiRect::all(px(1)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        }),
        BackgroundColor(t::WELL),
        BorderColor::all(t::LINE),
    ))
    .with_children(|f| {
        match &s.portrait {
            Some(face) => spawn_portrait(f, face),
            None => {
                f.spawn(crate::ui::widgets::icon(fonts, kind_icon(s.kind), 32.0, t::ACCENT_TEXT));
            }
        }
        f.spawn((
            layout(Node {
                position_type: PositionType::Absolute,
                left: px(-1),
                bottom: px(-1),
                width: px(12),
                height: px(12),
                border: UiRect::new(px(3), px(0), px(0), px(3)),
                ..default()
            }),
            BorderColor::all(t::ACCENT),
        ));
    });
}

/// "Driving to work 0:40", a progress line with a marker, from and to.
pub(super) fn trip_box(p: &mut ChildSpawnerCommands, fonts: &UiFonts, of: Of) {
    p.spawn((
        layout(Node {
            flex_direction: FlexDirection::Column,
            margin: UiRect::top(px(13)),
            padding: UiRect::new(px(11), px(11), px(9), px(10)),
            border: UiRect::all(px(1)),
            ..default()
        }),
        BackgroundColor(t::WELL),
        BorderColor::all(t::LINE),
    ))
    .with_children(|b| {
        b.spawn(layout(Node {
            align_items: AlignItems::Center,
            column_gap: px(8),
            ..default()
        }))
        .with_children(|r| {
            r.spawn((
                crate::ui::widgets::icon(fonts, icon::CAR, 16.0, t::TEXT),
                SheetText::TripIcon,
            ));
            r.spawn((
                Text::new(""),
                fonts.text(t::FONT_BODY, t::W_BOLD),
                t::caps_spacing(t::FONT_BODY, t::CAPS_EM),
                TextColor(t::TEXT),
                TextLayout::no_wrap(),
                Pickable::IGNORE,
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
                SheetText::TripTitle,
                of,
            ));
            r.spawn((
                figure(fonts, "", 19.0, t::ACCENT_TEXT),
                SheetText::TripLeft,
                of,
                Tooltip::new("Still to go", "Expected time to arrive, in game hours and minutes."),
                Hovered::default(),
            ));
        });
        b.spawn((
            layout(Node {
                height: px(5),
                margin: UiRect::new(px(0), px(0), px(9), px(6)),
                ..default()
            }),
            BackgroundColor(t::LINE),
        ))
        .with_children(|bar| {
            bar.spawn((
                layout(Node {
                    width: percent(0),
                    height: percent(100),
                    ..default()
                }),
                BackgroundColor(t::ACCENT),
                SheetBar::Trip,
                of,
            ));
            bar.spawn((
                layout(Node {
                    position_type: PositionType::Absolute,
                    top: px(-4),
                    width: px(5),
                    height: px(13),
                    margin: UiRect::left(px(-2)),
                    left: percent(0),
                    ..default()
                }),
                BackgroundColor(t::TEXT),
                TripMark,
                of,
            ));
        });
        b.spawn(layout(Node {
            justify_content: JustifyContent::SpaceBetween,
            column_gap: px(10),
            ..default()
        }))
        .with_children(|r| {
            r.spawn((
                label(fonts, "", t::FONT_SMALL - 0.5, t::W_MEDIUM, t::TEXT_MUTED),
                SheetText::TripFrom,
                of,
            ));
            r.spawn((
                label(fonts, "", t::FONT_SMALL - 0.5, t::W_MEDIUM, t::TEXT_MUTED),
                SheetText::TripTo,
                of,
            ));
        });
    });
}

/// The junction's control as a switch (Auto / Lights / Priority).
pub(super) fn junction_switch(p: &mut ChildSpawnerCommands, fonts: &UiFonts, current: JunctionSetting) {
    p.spawn(layout(Node {
        align_items: AlignItems::Center,
        justify_content: JustifyContent::SpaceBetween,
        margin: UiRect::vertical(px(10)),
        ..default()
    }))
    .with_children(|r| {
        r.spawn(caps(fonts, "Control", t::FONT_CAP, t::TEXT_MUTED));
        r.spawn(layout(Node::default())).with_children(|g| {
            for (i, (s, text)) in [
                (JunctionSetting::Auto, "Auto"),
                (JunctionSetting::Signal, "Lights"),
                (JunctionSetting::Priority, "Priority"),
            ]
            .into_iter()
            .enumerate()
            {
                let on = s == current;
                spawn_button(
                    g,
                    UiButton::new(
                        UiAction::SetJunction(s),
                        if on { ButtonKind::Primary } else { ButtonKind::Segment },
                    ),
                    Node {
                        height: px(30),
                        padding: UiRect::horizontal(px(12)),
                        margin: UiRect::left(px(if i == 0 { 0.0 } else { -1.0 })),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    Some(Tooltip::new(
                        crate::ui::context::setting_name(s),
                        "How this junction is controlled.",
                    )),
                    |b, id| crate::ui::widgets::button_face(b, fonts, id, None, text),
                );
            }
        });
    });
}

/// Sections: caps titles, label / value rows, links, meters.
pub(super) fn sections(p: &mut ChildSpawnerCommands, fonts: &UiFonts, s: &Sheet, of: Of, city: bool, folds: &Folds) {
    for (si, sec) in s.sections.iter().enumerate() {
        section(p, fonts, si, sec, of, city, folds);
    }
}

/// One section: its title (a fold button when foldable) and its items.
pub(super) fn section(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    si: usize,
    sec: &people::Section,
    of: Of,
    city: bool,
    folds: &Folds,
) {
    {
        p.spawn(layout(Node {
            flex_direction: FlexDirection::Column,
            width: percent(100),
            margin: UiRect::top(px(if city || si == 0 && sec.title.is_empty() {
                4.0
            } else {
                10.0
            })),
            ..default()
        }))
        .with_children(|c| {
            let folded = sec.fold.is_some_and(|k| !folds.open(k));
            if let Some(k) = sec.fold {
                // A foldable title: the whole row is a button with a chevron.
                let id = spawn_button(
                    c,
                    UiButton::new(UiAction::Fold(k), ButtonKind::Row),
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: px(8),
                        min_height: px(26),
                        margin: UiRect::bottom(px(if folded { 0.0 } else { 3.0 })),
                        padding: UiRect::right(px(2)),
                        border: UiRect::bottom(px(if folded { 1.0 } else { 0.0 })),
                        ..default()
                    },
                    Some(Tooltip::new(
                        if folded { "Show" } else { "Hide" },
                        "Fold this part of the panel away; it stays folded for everyone you look at.",
                    )),
                    |h, id| {
                        h.spawn((
                            layout(Node {
                                width: px(3),
                                height: px(11),
                                flex_shrink: 0.0,
                                ..default()
                            }),
                            BackgroundColor(t::ACCENT),
                        ));
                        h.spawn((
                            caps(fonts, "", t::FONT_CAP, t::TEXT),
                            Node {
                                flex_grow: 1.0,
                                flex_shrink: 1.0,
                                min_width: px(0),
                                overflow: Overflow::clip(),
                                ..default()
                            },
                            SheetText::Section(si),
                            of,
                        ));
                        h.spawn((
                            crate::ui::widgets::icon(
                                fonts,
                                if folded {
                                    icon::CHEVRON_RIGHT
                                } else {
                                    icon::CHEVRON_DOWN
                                },
                                14.0,
                                t::TEXT_MUTED,
                            ),
                            ButtonFg {
                                owner: id,
                                base: t::TEXT_MUTED,
                            },
                        ));
                    },
                );
                c.commands().entity(id).insert(Name::new("Fold section"));
            } else if !sec.title.is_empty() {
                c.spawn(layout(Node {
                    align_items: AlignItems::Center,
                    column_gap: px(8),
                    margin: UiRect::bottom(px(3)),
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
                    h.spawn((
                        caps(fonts, "", t::FONT_CAP, t::TEXT),
                        Node {
                            flex_shrink: 1.0,
                            min_width: px(0),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        SheetText::Section(si),
                        of,
                    ));
                });
            }
            let n = sec.items.len();
            for (ii, it) in sec.items.iter().enumerate() {
                if folded {
                    break;
                }
                let last = ii + 1 == n;
                let tags = (SheetText::Label(si, ii), SheetText::Value(si, ii), of);
                match it {
                    Item::Line(l) if l.label.is_empty() => {
                        c.spawn((
                            paragraph(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::tone_color(l.tone)),
                            Node {
                                margin: UiRect::vertical(px(4)),
                                ..default()
                            },
                            tags.1,
                            tags.2,
                        ));
                    }
                    Item::Line(l) => row(c, fonts, tags, t::tone_color(l.tone), last, city),
                    Item::Link(l) => link_row(c, fonts, action_of(l.target), tags, last),
                    Item::Jump { .. } => link_row(c, fonts, UiAction::JumpToDestination, tags, last),
                    Item::Bar { share, .. } => {
                        row(c, fonts, tags, t::TEXT, true, city);
                        c.spawn((
                            layout(Node {
                                height: px(4),
                                margin: UiRect::bottom(px(5)),
                                ..default()
                            }),
                            BackgroundColor(t::RULE),
                        ))
                        .with_child((
                            layout(Node {
                                width: percent((share.clamp(0.0, 1.0) * 100.0).max(1.5)),
                                height: percent(100),
                                ..default()
                            }),
                            BackgroundColor(t::ACCENT),
                            SheetBar::Item(si, ii),
                            tags.2,
                        ));
                    }
                }
            }
        });
    }
}

pub(super) fn row(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    tags: (SheetText, SheetText, Of),
    color: Color,
    last: bool,
    city: bool,
) {
    p.spawn(layout(Node {
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        column_gap: px(10),
        min_height: px(if city { 21.0 } else { 29.0 }),
        border: UiRect::bottom(px(if last { 0.0 } else { 1.0 })),
        ..default()
    }))
    .insert(BorderColor::all(t::RULE))
    .with_children(|r| {
        r.spawn((
            caps(fonts, "", 10.5, t::TEXT_MUTED),
            tags.0,
            tags.2,
            Node {
                flex_shrink: 0.0,
                ..default()
            },
        ));
        r.spawn((
            label(
                fonts,
                "",
                if city { t::FONT_BODY } else { t::FONT_ROW },
                t::W_MEDIUM,
                color,
            ),
            Node {
                flex_shrink: 1.0,
                min_width: px(0),
                overflow: Overflow::clip(),
                ..default()
            },
            tags.1,
            tags.2,
        ));
    });
}

pub(super) fn link_row(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    action: UiAction,
    tags: (SheetText, SheetText, Of),
    last: bool,
) {
    let name = match action {
        UiAction::Person(_) => "Person link",
        UiAction::Place(_) => "Place link",
        UiAction::JumpToDestination => "Destination link",
        _ => "Vehicle link",
    };
    let glyph = if action == UiAction::JumpToDestination {
        icon::MAP_PIN
    } else {
        icon::CHEVRON_RIGHT
    };
    let id = spawn_button(
        p,
        UiButton::new(action, ButtonKind::Row),
        Node {
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: px(10),
            min_height: px(29),
            padding: UiRect::horizontal(px(6)),
            margin: UiRect::horizontal(px(-6)),
            border: UiRect::bottom(px(if last { 0.0 } else { 1.0 })),
            ..default()
        },
        None,
        move |b, id| {
            b.spawn((
                caps(fonts, "", 10.5, t::ACCENT_TEXT),
                ButtonFg {
                    owner: id,
                    base: t::ACCENT_TEXT,
                },
                tags.0,
                tags.2,
                Node {
                    flex_shrink: 0.0,
                    ..default()
                },
            ));
            b.spawn(layout(Node {
                column_gap: px(5),
                align_items: AlignItems::Center,
                flex_shrink: 1.0,
                min_width: px(0),
                ..default()
            }))
            .with_children(|r| {
                r.spawn((
                    label(fonts, "", t::FONT_ROW, t::W_MEDIUM, t::TEXT),
                    Node {
                        flex_shrink: 1.0,
                        min_width: px(0),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    tags.1,
                    tags.2,
                ));
                r.spawn((
                    crate::ui::widgets::icon(fonts, glyph, 13.0, t::TEXT_MUTED),
                    ButtonFg {
                        owner: id,
                        base: t::TEXT_MUTED,
                    },
                ));
            });
        },
    );
    // Rows keep the rule between them (the button's border colour animates
    // only for slots; give it the rule colour).
    p.commands()
        .entity(id)
        .insert((Name::new(name), BorderColor::all(t::RULE)));
}

/// The city's people in the city window: the sections in columns that
/// wrap to the window's width (which share a column, by index: ages;
/// households and money; work; right now; trips and the unhappy;
/// happiness by part).
pub(super) const CITY_COLUMNS: [&[usize]; 6] = [&[0], &[1, 6], &[2], &[3], &[4, 5], &[7]];

/// Width of a column of the city's people.
pub(super) const CITY_COL: f32 = 236.0;

/// The town's safety and health (fire, police, health), its refuse (collection, where it went, the tips) and its
/// education (schools, children, adults) side by side, a little wider (their lines are longer).
pub(super) const SAFETY_COLUMNS: [&[usize]; 3] = [&[0], &[1], &[2]];
pub(super) const SAFETY_COL: f32 = 300.0;

/// A city window page's sheet (the people page's, the safety page's) in its columns.
pub(super) fn spawn_city_sheet(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    s: &Sheet,
    _compact: bool,
    page: Option<CityPage>,
) {
    let of = Of(Root::City);
    let folds = Folds::default();
    let (columns, width): (&[&[usize]], f32) = match page {
        Some(CityPage::Safety | CityPage::Waste | CityPage::Education) => (&SAFETY_COLUMNS, SAFETY_COL),
        _ => (&CITY_COLUMNS, CITY_COL),
    };
    for group in columns {
        p.spawn(layout(Node {
            flex_direction: FlexDirection::Column,
            width: px(width),
            flex_shrink: 0.0,
            ..default()
        }))
        .with_children(|c| {
            for &si in *group {
                if let Some(sec) = s.sections.get(si) {
                    section(c, fonts, si, sec, of, true, &folds);
                }
            }
        });
    }
}

pub(super) fn srgb(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

/// A small face: shirt, head, hair (an illustration, so its shapes are
/// round; the frame around it is square).
pub(super) fn spawn_portrait(p: &mut ChildSpawnerCommands, f: &Portrait) {
    let size = 56.0;
    let child = matches!(
        f.stage,
        citysim_sim::citizens::LifeStage::Child | citysim_sim::citizens::LifeStage::Teen
    );
    let head = if child { 20.0 } else { 23.0 };
    p.spawn((layout(Node {
        width: px(size),
        height: px(size),
        overflow: Overflow::clip(),
        flex_shrink: 0.0,
        ..default()
    }),))
        .with_children(|b| {
            b.spawn((
                layout(Node {
                    position_type: PositionType::Absolute,
                    left: px(size * 0.14),
                    right: px(size * 0.14),
                    bottom: px(-6),
                    height: px(size * 0.36),
                    border_radius: BorderRadius::top(px(14)),
                    ..default()
                }),
                BackgroundColor(srgb(f.shirt)),
            ));
            let top = size * 0.2;
            let left = (size - head) * 0.5;
            if f.hair_style == 1 {
                b.spawn((
                    layout(Node {
                        position_type: PositionType::Absolute,
                        left: px(left - 3.0),
                        top: px(top - 2.0),
                        width: px(head + 6.0),
                        height: px(head + 10.0),
                        border_radius: BorderRadius::all(px(10)),
                        ..default()
                    }),
                    BackgroundColor(srgb(f.hair)),
                ));
            }
            b.spawn((
                layout(Node {
                    position_type: PositionType::Absolute,
                    left: px(left),
                    top: px(top),
                    width: px(head),
                    height: px(head * 1.1),
                    border_radius: BorderRadius::all(px(head * 0.5)),
                    ..default()
                }),
                BackgroundColor(srgb(f.skin)),
            ));
            if f.hair_style != 3 || f.stage != citysim_sim::citizens::LifeStage::Senior {
                b.spawn((
                    layout(Node {
                        position_type: PositionType::Absolute,
                        left: px(left - 1.0),
                        top: px(top - 2.0),
                        width: px(head + 2.0),
                        height: px(head * 0.42),
                        border_radius: BorderRadius::top(px(head * 0.5)),
                        ..default()
                    }),
                    BackgroundColor(srgb(f.hair)),
                ));
            }
            if f.hair_style == 2 {
                b.spawn((
                    layout(Node {
                        position_type: PositionType::Absolute,
                        left: px(size * 0.5 - 5.0),
                        top: px(top - 8.0),
                        width: px(10),
                        height: px(9),
                        border_radius: BorderRadius::all(px(5)),
                        ..default()
                    }),
                    BackgroundColor(srgb(f.hair)),
                ));
            }
        });
}

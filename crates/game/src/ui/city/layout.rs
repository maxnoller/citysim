//! Building the city window: the header, the side list of pages, and the statistics, people and budget pages'
//! groups of tiles and charts.

use super::*;

pub(super) fn spawn_window(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    mut cache: ResMut<PlateCache>,
    mut mats: ResMut<Assets<PlateMaterial>>,
) {
    let fonts = fonts.into_inner();
    let mat = cache.get(&mut mats, PlateStyle::PANEL);
    commands
        .spawn((
            Name::new("City window"),
            CityWindow { t: 0.0, shown: None },
            layout(Node {
                position_type: PositionType::Absolute,
                left: px(SIDE),
                top: px(TOP),
                width: px(MAX_W),
                height: px(600),
                ..default()
            }),
            UiTransform::default(),
            GlobalZIndex(40),
            Visibility::Hidden,
        ))
        .with_children(|root| {
            root.spawn((
                WindowPlate,
                plate_node(
                    Node {
                        width: percent(100),
                        height: percent(100),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                    UiRect::all(px(t::LW)),
                    [t::CUT, 0.0, t::CUT, 0.0],
                ),
                mat,
                plate_shadow(),
                // Catches the pointer: the map under it is not hovered.
                Pickable::default(),
            ))
            .with_children(|plate| {
                header(plate, fonts);
                plate
                    .spawn(layout(Node {
                        flex_grow: 1.0,
                        min_height: px(0),
                        ..default()
                    }))
                    .with_children(|body| {
                        side_list(body, fonts);
                        body.spawn((
                            PageScroll,
                            Node {
                                flex_grow: 1.0,
                                min_width: px(0),
                                flex_direction: FlexDirection::Column,
                                overflow: Overflow::scroll_y(),
                                padding: UiRect::new(px(26), px(24), px(20), px(24)),
                                ..default()
                            },
                            ScrollPosition::default(),
                            Hovered::default(),
                        ))
                        .with_children(|pages| {
                            stats_page(pages, fonts);
                            people_page(pages, fonts);
                            safety_page(pages, fonts);
                            waste_page(pages, fonts);
                            education_page(pages, fonts);
                            budget_page(pages, fonts);
                        });
                    });
            });
        });
}

/// The header strip: accent bar, the page's name, a live line, close.
pub(super) fn header(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    p.spawn((
        layout(Node {
            height: px(54),
            padding: UiRect::new(px(26), px(10), px(0), px(0)),
            column_gap: px(14),
            align_items: AlignItems::Center,
            border: UiRect::bottom(px(t::LW)),
            flex_shrink: 0.0,
            ..default()
        }),
        // No fill of its own: the plate's chamfered corner shows.
        BorderColor::all(t::LINE),
    ))
    .with_children(|h| {
        h.spawn((
            layout(Node {
                width: px(5),
                height: px(24),
                flex_shrink: 0.0,
                ..default()
            }),
            BackgroundColor(t::ACCENT),
        ));
        h.spawn((
            Text::new(""),
            fonts.figures(t::FONT_TITLE, t::W_BOLD),
            t::caps_spacing(t::FONT_TITLE, 0.12),
            TextColor(t::TEXT),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
            HeaderText::Title,
        ));
        h.spawn((
            label(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::TEXT_MUTED),
            Node {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: px(0),
                overflow: Overflow::clip(),
                ..default()
            },
            HeaderText::Subtitle,
        ));
        // Live: a lit dot and the clock.
        h.spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: px(8),
                flex_shrink: 0.0,
                ..default()
            },
            Tooltip::new(
                "Live",
                "The city keeps running behind this window; every figure follows it.",
            ),
            Hovered::default(),
        ))
        .with_children(|l| {
            l.spawn((
                layout(Node {
                    width: px(7),
                    height: px(7),
                    ..default()
                }),
                BackgroundColor(t::POSITIVE),
                BoxShadow(vec![ShadowStyle {
                    color: t::alpha(t::POSITIVE, 0.8),
                    x_offset: px(0),
                    y_offset: px(0),
                    spread_radius: px(0),
                    blur_radius: px(7),
                }]),
            ));
            l.spawn((caps(fonts, "", t::FONT_CAP, t::SLOT_INK), HeaderText::Clock));
        });
        h.spawn(layout(Node {
            width: px(t::LW),
            height: px(26),
            margin: UiRect::horizontal(px(4)),
            ..default()
        }))
        .insert(BackgroundColor(t::LINE));
        let id = spawn_button(
            h,
            UiButton::new(UiAction::CloseWindow, ButtonKind::Ghost),
            Node {
                height: px(36),
                padding: UiRect::horizontal(px(9)),
                column_gap: px(8),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                flex_shrink: 0.0,
                ..default()
            },
            Some(Tooltip::new("Close", "Back to the city.").key("Esc")),
            |b, id| {
                spawn_key(b, fonts, "Esc", t::TEXT_MUTED);
                b.spawn((
                    crate::ui::widgets::icon(fonts, icon::CLOSE, 20.0, t::TEXT_MUTED),
                    ButtonFg {
                        owner: id,
                        base: t::TEXT_MUTED,
                    },
                ));
            },
        );
        h.commands().entity(id).insert(Name::new("Close window"));
    });
}

pub(super) fn page_icon(p: CityPage) -> char {
    match p {
        CityPage::Stats => icon::CHART,
        CityPage::People => icon::USERS,
        CityPage::Safety => icon::SIREN,
        CityPage::Waste => icon::TRASH,
        CityPage::Education => icon::SCHOOL,
        CityPage::Budget => icon::WALLET,
    }
}

pub(super) fn page_key(p: CityPage) -> Option<&'static str> {
    match p {
        CityPage::Stats => None,
        CityPage::People => Some("P"),
        CityPage::Safety | CityPage::Waste | CityPage::Education => None,
        CityPage::Budget => Some("U"),
    }
}

pub(super) fn page_desc(p: CityPage) -> &'static str {
    match p {
        CityPage::Stats => "Population, work, money, commutes and traffic, day by day.",
        CityPage::People => "Ages, households, work, happiness and its reasons, trips.",
        CityPage::Safety => "Fire, police and health: calls, response times, cover, damage and patients.",
        CityPage::Waste => "Refuse: what the town puts out, the rounds that collect it, where it goes, the tips.",
        CityPage::Education => "Schools: places and pupils, the children without a place, what the adults finished.",
        CityPage::Budget => "Income and costs by line and by day, the tax rate.",
    }
}

/// The side list: one row per page, a hint at the foot.
pub(super) fn side_list(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    p.spawn((
        layout(Node {
            width: px(LIST_W),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            padding: UiRect::new(px(0), px(0), px(14), px(14)),
            border: UiRect::right(px(1)),
            row_gap: px(2),
            ..default()
        }),
        BorderColor::all(t::RULE),
        BackgroundColor(t::alpha(t::WELL, 0.35)),
    ))
    .with_children(|l| {
        for page in CityPage::ALL {
            let mut tip = Tooltip::new(page.title(), page_desc(page));
            tip.key = page_key(page);
            let id = spawn_button(
                l,
                UiButton::new(UiAction::CityPage(page), ButtonKind::Row),
                Node {
                    height: px(46),
                    padding: UiRect::new(px(20), px(14), px(0), px(0)),
                    column_gap: px(12),
                    align_items: AlignItems::Center,
                    ..default()
                },
                Some(tip),
                |b, id| {
                    b.spawn((
                        ActiveMark { owner: id },
                        layout(Node {
                            position_type: PositionType::Absolute,
                            left: px(0),
                            top: px(8),
                            bottom: px(8),
                            width: px(4),
                            ..default()
                        }),
                        BackgroundColor(t::ACCENT),
                        Visibility::Hidden,
                    ));
                    b.spawn((
                        crate::ui::widgets::icon(fonts, page_icon(page), t::ICON_MD, t::SLOT_INK),
                        ButtonFg {
                            owner: id,
                            base: t::SLOT_INK,
                        },
                    ));
                    b.spawn((
                        label(fonts, page.title(), t::FONT_ROW + 1.0, t::W_SEMIBOLD, t::SLOT_INK),
                        ButtonFg {
                            owner: id,
                            base: t::SLOT_INK,
                        },
                        Node {
                            flex_grow: 1.0,
                            ..default()
                        },
                    ));
                    if let Some(k) = page_key(page) {
                        spawn_key(b, fonts, k, t::TEXT_MUTED);
                    }
                },
            );
            l.commands()
                .entity(id)
                .insert(Name::new(format!("Page {}", page.title())));
        }
        l.spawn(layout(Node {
            flex_grow: 1.0,
            ..default()
        }));
        l.spawn((
            crate::ui::widgets::paragraph(
                fonts,
                "Tab: next page\nF6: keyboard into the window\nThe city keeps running",
                t::FONT_SMALL - 0.5,
                t::W_MEDIUM,
                t::TEXT_FAINT,
            ),
            Node {
                margin: UiRect::horizontal(px(20)),
                ..default()
            },
        ));
    });
}

pub(super) fn page(p: &mut ChildSpawnerCommands, which: CityPage, f: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn((
        PageBody(which),
        Name::new(format!("City page {which:?}")),
        layout(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(26),
            display: Display::None,
            width: percent(100),
            flex_shrink: 0.0,
            ..default()
        }),
    ))
    .with_children(f);
}

/// A titled group of a page.
pub(super) fn group(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    title: &str,
    f: impl FnOnce(&mut ChildSpawnerCommands),
) {
    p.spawn(layout(Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(12),
        width: percent(100),
        ..default()
    }))
    .with_children(|g| {
        if !title.is_empty() {
            g.spawn(layout(Node {
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            }))
            .with_children(|h| {
                h.spawn(caps(fonts, title, t::FONT_CAP + 0.5, t::TEXT_MUTED));
                h.spawn((
                    layout(Node {
                        flex_grow: 1.0,
                        height: px(1),
                        ..default()
                    }),
                    BackgroundColor(t::RULE),
                ));
            });
        }
        f(g);
    });
}

/// A grid of cells at least `min` px wide that share the row.
pub(super) fn grid(p: &mut ChildSpawnerCommands, f: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn(layout(Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(26),
        row_gap: px(22),
        width: percent(100),
        align_items: AlignItems::FlexStart,
        ..default()
    }))
    .with_children(f);
}

/// A cell of a grid: grows to share its row, never narrower than `min`.
pub fn cell(p: &mut ChildSpawnerCommands, min: f32, f: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn(layout(Node {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        flex_shrink: 1.0,
        flex_basis: px(min),
        min_width: px(min),
        ..default()
    }))
    .with_children(f);
}

/// A row of live figure tiles.
pub(super) fn tiles(p: &mut ChildSpawnerCommands, fonts: &UiFonts, page: CityPage, n: usize) {
    p.spawn(layout(Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(10),
        row_gap: px(10),
        width: percent(100),
        ..default()
    }))
    .with_children(|r| {
        for i in 0..n {
            r.spawn((
                layout(Node {
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::Center,
                    row_gap: px(6),
                    flex_grow: 1.0,
                    flex_basis: px(150),
                    min_width: px(140),
                    height: px(66),
                    padding: UiRect::horizontal(px(14)),
                    border: UiRect::left(px(3)),
                    ..default()
                }),
                BackgroundColor(t::alpha(t::WELL, 0.55)),
                BorderColor::all(t::LINE),
            ))
            .with_children(|c| {
                c.spawn((figure(fonts, "", 24.0, t::TEXT), Tile(page, i, false)));
                c.spawn((caps(fonts, "", 10.5, t::TEXT_MUTED), Tile(page, i, true)));
            });
        }
    });
}

pub(super) fn stats_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, CityPage::Stats, |pg| {
        group(pg, fonts, "Now", |g| {
            tiles(g, fonts, CityPage::Stats, STATS_TILES);
            // Why people are out of work (with the jobs figures).
            g.spawn(layout(Node {
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            }))
            .with_children(|r| {
                r.spawn(caps(fonts, "Work", t::FONT_CAP, t::TEXT_MUTED));
                r.spawn((label(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::SLOT_INK), JobsNote));
            });
        });
        group(pg, fonts, "Day by day", |g| {
            grid(g, |gr| {
                let s = &t::CHART_SERIES;
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(c, fonts, C_POPULATION, "Residents", DAYS + 1, 132.0, &[])
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(
                        c,
                        fonts,
                        C_JOBS,
                        "Jobs",
                        DAYS + 1,
                        132.0,
                        &[("Filled", s[0]), ("Vacant", s[4])],
                    )
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(c, fonts, C_MONEY, "Money in the bank", DAYS + 1, 132.0, &[])
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(c, fonts, C_COMMUTE, "Average commute", DAYS + 1, 132.0, &[])
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(
                        c,
                        fonts,
                        C_TRAFFIC,
                        "Cars on the road at the peak",
                        DAYS,
                        132.0,
                        &[
                            ("Flowing", t::POSITIVE),
                            ("Busy day", t::WARNING),
                            ("Jammed day", t::NEGATIVE),
                        ],
                    )
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(c, fonts, C_BUILDINGS, "Buildings", DAYS + 1, 132.0, &[])
                });
            });
        });
    });
}

pub(super) fn people_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, CityPage::People, |pg| {
        group(pg, fonts, "Now", |g| tiles(g, fonts, CityPage::People, PEOPLE_TILES));
        group(pg, fonts, "Day by day", |g| {
            grid(g, |gr| {
                let s = &t::CHART_SERIES;
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(
                        c,
                        fonts,
                        C_STAGES,
                        "Residents by age",
                        DAYS,
                        132.0,
                        &[
                            ("Children", s[1]),
                            ("Teenagers", s[2]),
                            ("Adults", s[0]),
                            ("Seniors", s[3]),
                        ],
                    )
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(c, fonts, C_HAPPY, "Happiness", DAYS, 132.0, &[])
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(
                        c,
                        fonts,
                        C_HOUSEHOLDS,
                        "Households",
                        DAYS,
                        132.0,
                        &[("Single", s[1]), ("Couple", s[2]), ("Family", s[0]), ("Seniors", s[3])],
                    )
                });
                cell(gr, 380.0, |c| {
                    chart::spawn_chart(
                        c,
                        fonts,
                        C_HOURS,
                        "Trips today by hour",
                        24,
                        132.0,
                        &[
                            ("Work", s[0]),
                            ("Home", s[1]),
                            ("Shops & leisure", s[2]),
                            ("Goods", s[4]),
                            ("Moving", s[3]),
                        ],
                    )
                });
            });
        });
        group(pg, fonts, "The people", |g| {
            g.spawn((
                CitySheetBody(CityPage::People),
                layout(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(26),
                    row_gap: px(16),
                    width: percent(100),
                    align_items: AlignItems::FlexStart,
                    ..default()
                }),
            ));
        });
    });
}

/// Fire, police and health: the cover and what is out now as tiles, the grace or today's calls in a line, then a
/// section per service (`people::safety_sheet`, drawn by `panel/` like the people page's).
pub(super) fn safety_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, CityPage::Safety, |pg| {
        group(pg, fonts, "Now", |g| {
            tiles(g, fonts, CityPage::Safety, SAFETY_TILES);
            g.spawn(layout(Node {
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            }))
            .with_children(|r| {
                r.spawn((caps(fonts, "", t::FONT_CAP, t::TEXT_MUTED), SafetyNote(true)));
                r.spawn((
                    label(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::SLOT_INK),
                    SafetyNote(false),
                ));
            });
        });
        group(pg, fonts, "Today and yesterday", |g| {
            g.spawn((
                CitySheetBody(CityPage::Safety),
                layout(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(26),
                    row_gap: px(16),
                    width: percent(100),
                    align_items: AlignItems::FlexStart,
                    ..default()
                }),
            ));
        });
    });
}

/// Refuse: what is put out, overdue, the lorries and the landfill as tiles, what went out of town in a line, then
/// collection, where it went and the tips (`people::waste_sheet`, drawn by `panel/` like the safety page's).
pub(super) fn waste_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, CityPage::Waste, |pg| {
        group(pg, fonts, "Now", |g| {
            tiles(g, fonts, CityPage::Waste, WASTE_TILES);
            g.spawn(layout(Node {
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            }))
            .with_children(|r| {
                r.spawn((
                    caps(fonts, "", t::FONT_CAP, t::TEXT_MUTED),
                    PageNote(CityPage::Waste, true),
                ));
                r.spawn((
                    label(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::SLOT_INK),
                    PageNote(CityPage::Waste, false),
                ));
            });
        });
        group(pg, fonts, "Today and yesterday", |g| {
            g.spawn((
                CitySheetBody(CityPage::Waste),
                layout(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(26),
                    row_gap: px(16),
                    width: percent(100),
                    align_items: AlignItems::FlexStart,
                    ..default()
                }),
            ));
        });
    });
}

/// Education: pupils, places, who goes without, attendance and the jobs that ask for more as tiles, what needs the
/// player in a line, then the schools, the children and young people, and the adults (`people::education_sheet`,
/// drawn by `panel/` like the refuse page's).
pub(super) fn education_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, CityPage::Education, |pg| {
        group(pg, fonts, "Now", |g| {
            tiles(g, fonts, CityPage::Education, EDUCATION_TILES);
            g.spawn(layout(Node {
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            }))
            .with_children(|r| {
                r.spawn((
                    caps(fonts, "", t::FONT_CAP, t::TEXT_MUTED),
                    PageNote(CityPage::Education, true),
                ));
                r.spawn((
                    label(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::SLOT_INK),
                    PageNote(CityPage::Education, false),
                ));
            });
        });
        group(pg, fonts, "Today and yesterday", |g| {
            g.spawn((
                CitySheetBody(CityPage::Education),
                layout(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(26),
                    row_gap: px(16),
                    width: percent(100),
                    align_items: AlignItems::FlexStart,
                    ..default()
                }),
            ));
        });
    });
}

pub(super) fn budget_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, CityPage::Budget, |pg| {
        pg.spawn((
            BudgetBody,
            layout(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(26),
                width: percent(100),
                ..default()
            }),
        ));
        group(pg, fonts, "Day by day", |g| {
            let s = &t::CHART_SERIES;
            chart::spawn_chart(
                g,
                fonts,
                C_FLOWS,
                "Income and costs per day",
                DAYS,
                150.0,
                &[
                    ("Residential tax", t::ZONE_RESIDENTIAL),
                    ("Commercial tax", t::ZONE_COMMERCIAL),
                    ("Industrial tax", t::ZONE_INDUSTRIAL),
                    ("Road upkeep", s[4]),
                    ("City services", s[3]),
                ],
            );
            chart::spawn_chart(
                g,
                fonts,
                C_LOSS,
                "Business tax lost to traffic per day",
                DAYS,
                110.0,
                &[],
            );
        });
    });
}

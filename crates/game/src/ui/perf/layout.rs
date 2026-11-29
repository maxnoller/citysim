//! Building the panel: the small strip and the full panel's two columns of sections, rows, meters and graphs.

use super::*;

#[derive(Component)]
pub(super) struct SmallRoot;

#[derive(Component)]
pub(in crate::ui) struct FullRoot {
    /// Eased fit scale.
    pub(in crate::ui) fit: f32,
}

/// A graph and its material.
#[derive(Component)]
pub(super) struct Graph {
    pub(super) detail: PerfDetail,
    pub(super) span: f64,
    pub(super) cols: usize,
    pub(super) material: Handle<GraphMaterial>,
}

/// Live texts.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Txt {
    SmallFps,
    SmallMs,
    Fps,
    Avg,
    Low,
    Ms,
    Max,
    Scale,
    CpuMain,
    CpuRender,
    Gpu,
    Limit,
    PassName(usize),
    PassMs(usize),
    SimStep,
    SimRate,
    SimState,
    ProcCpu,
    ProcMem,
    SysMem,
    GpuMem,
    Entities,
    Draws,
    Tris,
    Cars,
    Citizens,
    Buildings,
    Card,
    Api,
    Cpu,
    Screen,
}

/// The fill of a time meter.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Meter {
    CpuMain,
    CpuRender,
    Gpu,
}

/// A GPU pass row (hidden when there is no such pass).
#[derive(Component)]
pub(super) struct PassRow(pub(super) usize);

/// The line under the meters saying what sets the pace (hidden while it
/// has nothing to say).
#[derive(Component)]
pub(super) struct LimitLine;

/// The heading over the `PassRow`s.
#[derive(Component)]
pub(super) struct PassHeading;

/// The "60 fps" tag on the full graph's budget line.
#[derive(Component)]
pub(super) struct BudgetTag;

pub(super) fn value_text(fonts: &UiFonts, tag: Txt, size: f32) -> impl Bundle {
    (
        Text::new("\u{2014}"),
        fonts.figures(size, t::W_SEMIBOLD),
        TextColor(t::TEXT),
        bevy::text::LineHeight::RelativeToFont(1.1),
        TextLayout::no_wrap(),
        Pickable::IGNORE,
        tag,
    )
}

/// A caption with the accent tick.
pub(super) fn section(p: &mut ChildSpawnerCommands, fonts: &UiFonts, title: &str, top: f32) -> Entity {
    p.spawn(layout(Node {
        align_items: AlignItems::Center,
        column_gap: px(8),
        margin: UiRect::new(px(0), px(0), px(top), px(5)),
        ..default()
    }))
    .with_children(|h| {
        h.spawn((
            layout(Node {
                width: px(3),
                height: px(11),
                flex_shrink: 0.0,
                ..default()
            }),
            BackgroundColor(t::ACCENT),
        ));
        h.spawn(caps(fonts, title, t::FONT_CAP, t::TEXT));
    })
    .id()
}

/// Label left, live value right.
pub(super) fn row(p: &mut ChildSpawnerCommands, fonts: &UiFonts, name: &str, tag: Txt) -> Entity {
    p.spawn(layout(Node {
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        column_gap: px(12),
        min_height: px(21),
        ..default()
    }))
    .with_children(|r| {
        r.spawn(label(fonts, name, t::FONT_BODY, t::W_MEDIUM, t::TEXT_MUTED));
        // Cut with "…" when longer than the column (a software renderer's card and driver names).
        r.spawn((
            value_text(fonts, tag, 16.0),
            Ellipsis::default(),
            Node {
                flex_shrink: 1.0,
                min_width: px(0),
                overflow: Overflow::clip(),
                ..default()
            },
        ));
    })
    .id()
}

/// A time row with a meter under it.
pub(super) fn meter_row(p: &mut ChildSpawnerCommands, fonts: &UiFonts, name: &str, tag: Txt, meter: Meter) {
    p.spawn(layout(Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(3),
        margin: UiRect::bottom(px(5)),
        ..default()
    }))
    .with_children(|c| {
        row(c, fonts, name, tag);
        c.spawn((
            layout(Node {
                width: percent(100),
                height: px(5),
                ..default()
            }),
            BackgroundColor(t::WELL),
        ))
        .with_child((
            layout(Node {
                width: percent(0),
                height: percent(100),
                ..default()
            }),
            BackgroundColor(t::ACCENT),
            meter,
        ));
    });
}

/// A small caption and figure pair of the frames block.
pub(super) fn stat(p: &mut ChildSpawnerCommands, fonts: &UiFonts, name: &str, tag: Txt) {
    p.spawn(layout(Node {
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        width: px(150),
        min_height: px(19),
        ..default()
    }))
    .with_children(|r| {
        r.spawn(caps(fonts, name, t::FONT_KEY + 0.5, t::TEXT_MUTED));
        r.spawn(value_text(fonts, tag, 16.0));
    });
}

pub(super) fn graph_node(
    p: &mut ChildSpawnerCommands,
    mats: &mut Assets<GraphMaterial>,
    detail: PerfDetail,
    span: f64,
    cols: usize,
    node: Node,
    grid: f32,
) -> Entity {
    let material = mats.add(GraphMaterial::new(cols, grid));
    p.spawn((
        layout(node),
        MaterialNode(material.clone()),
        Graph {
            detail,
            span,
            cols,
            material,
        },
    ))
    .id()
}

pub(super) fn spawn_panels(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    mut cache: ResMut<PlateCache>,
    mut plates: ResMut<Assets<PlateMaterial>>,
    mut graphs: ResMut<Assets<GraphMaterial>>,
) {
    let fonts = fonts.into_inner();
    // Small: a plate under the city plate, slanted on the right like it.
    let small_mat = cache.get(&mut plates, PlateStyle::PANEL.slanted([0.0, 0.0, 0.0, 0.5]));
    commands
        .spawn((
            Name::new("Performance (small)"),
            SmallRoot,
            plate_node(
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(TOP),
                    height: px(SMALL_H),
                    padding: UiRect::new(px(22), px(30), px(0), px(0)),
                    align_items: AlignItems::Center,
                    column_gap: px(8),
                    display: Display::None,
                    ..default()
                },
                UiRect::new(px(0), px(t::LW), px(t::LW), px(t::LW)),
                [0.0; 4],
            ),
            small_mat,
            plate_shadow(),
            GlobalZIndex(25),
            info_tip(
                "Performance",
                "Frames per second, frame time and the last three seconds of frames. F3: the full panel.",
            ),
        ))
        .with_children(|s| {
            s.spawn(layout(Node {
                align_items: AlignItems::Baseline,
                column_gap: px(5),
                ..default()
            }))
            .with_children(|f| {
                f.spawn((
                    value_text(fonts, Txt::SmallFps, 24.0),
                    Node {
                        min_width: px(34),
                        ..default()
                    },
                ));
                f.spawn(caps(fonts, "fps", t::FONT_CAP, t::TEXT_MUTED));
            });
            s.spawn(slant_rule(20.0));
            s.spawn(layout(Node {
                align_items: AlignItems::Baseline,
                column_gap: px(5),
                ..default()
            }))
            .with_children(|f| {
                f.spawn((
                    value_text(fonts, Txt::SmallMs, 18.0),
                    Node {
                        min_width: px(30),
                        ..default()
                    },
                ));
                f.spawn(caps(fonts, "ms", t::FONT_CAP, t::TEXT_MUTED));
            });
            s.spawn((
                layout(Node {
                    width: px(66),
                    height: px(22),
                    margin: UiRect::left(px(4)),
                    border: UiRect::all(px(1)),
                    ..default()
                }),
                BorderColor::all(t::RULE),
            ))
            .with_children(|w| {
                graph_node(
                    w,
                    &mut graphs,
                    PerfDetail::Small,
                    SPARK_SPAN_S,
                    SPARK_COLS,
                    Node {
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    0.0,
                );
            });
            icon_button(
                s,
                fonts,
                UiAction::Perf(PerfDetail::Full),
                icon::CHEVRON_RIGHT,
                "Full panel",
            );
        });

    // Full: docked at the left edge, two columns.
    let full_mat = cache.get(&mut plates, PlateStyle::PANEL);
    commands
        .spawn((
            Name::new("Performance (full)"),
            FullRoot { fit: 1.0 },
            plate_node(
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(TOP),
                    width: px(FULL_W),
                    flex_direction: FlexDirection::Column,
                    display: Display::None,
                    ..default()
                },
                UiRect::new(px(0), px(t::LW), px(t::LW), px(t::LW)),
                [0.0, 0.0, t::CUT, 0.0],
            ),
            full_mat,
            plate_shadow(),
            UiTransform::default(),
            GlobalZIndex(25),
        ))
        .with_children(|p| {
            // Header strip.
            p.spawn((
                layout(Node {
                    height: px(40),
                    padding: UiRect::new(px(22), px(8), px(0), px(0)),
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
                        height: px(20),
                        flex_shrink: 0.0,
                        ..default()
                    }),
                    BackgroundColor(t::ACCENT),
                ));
                h.spawn((
                    Text::new("PERFORMANCE"),
                    fonts.figures(t::FONT_HEAD, t::W_BOLD),
                    t::caps_spacing(t::FONT_HEAD, 0.1),
                    TextColor(t::TEXT),
                    TextLayout::no_wrap(),
                    Node {
                        flex_grow: 1.0,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
                crate::ui::widgets::spawn_key(h, fonts, "F3", t::TEXT_MUTED);
                icon_button(h, fonts, UiAction::Perf(PerfDetail::Small), icon::MINUS, "Small panel");
                icon_button(h, fonts, UiAction::Perf(PerfDetail::Off), icon::CLOSE, "Close");
            });
            p.spawn(layout(Node {
                padding: UiRect::new(px(PAD), px(PAD), px(12), px(16)),
                column_gap: px(GAP),
                ..default()
            }))
            .with_children(|body| {
                body.spawn(layout(Node {
                    width: px(COL_A),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.0,
                    ..default()
                }))
                .with_children(|a| column_a(a, fonts, &mut graphs));
                body.spawn((
                    layout(Node {
                        width: px(1),
                        flex_shrink: 0.0,
                        ..default()
                    }),
                    BackgroundColor(t::RULE),
                ));
                body.spawn(layout(Node {
                    width: px(COL_B),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.0,
                    ..default()
                }))
                .with_children(|b| column_b(b, fonts));
            });
        });
}

pub(super) fn icon_button(
    p: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    action: UiAction,
    glyph: char,
    name: &'static str,
) {
    let tip = match action {
        UiAction::Perf(PerfDetail::Off) => Tooltip::new(name, "Close the performance panel.").key("F3"),
        UiAction::Perf(PerfDetail::Small) => Tooltip::new(name, "Frames per second and frame time only."),
        _ => Tooltip::new(name, "Frames, CPU against GPU, simulation, resources, scene and setup.").key("F3"),
    };
    let id = spawn_button(
        p,
        UiButton::new(action, ButtonKind::Ghost),
        Node {
            width: px(28),
            height: px(28),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        },
        Some(tip),
        |b, id| {
            b.spawn((
                crate::ui::widgets::icon(fonts, glyph, 16.0, t::TEXT_MUTED),
                ButtonFg {
                    owner: id,
                    base: t::TEXT_MUTED,
                },
            ));
        },
    );
    p.commands().entity(id).insert(Name::new(name));
}

pub(super) fn column_a(a: &mut ChildSpawnerCommands, fonts: &UiFonts, graphs: &mut Assets<GraphMaterial>) {
    // Frames: the big figure and three small ones.
    a.spawn(layout(Node {
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        ..default()
    }))
    .with_children(|r| {
        r.spawn(layout(Node {
            align_items: AlignItems::Baseline,
            column_gap: px(7),
            ..default()
        }))
        .with_children(|f| {
            f.spawn((
                Text::new("\u{2014}"),
                fonts.figures(46.0, t::W_BOLD),
                TextColor(t::TEXT),
                bevy::text::LineHeight::RelativeToFont(1.0),
                TextLayout::no_wrap(),
                Pickable::IGNORE,
                Txt::Fps,
                Node {
                    min_width: px(66),
                    ..default()
                },
            ));
            f.spawn(caps(fonts, "fps", t::FONT_CAP + 1.0, t::TEXT_MUTED));
        });
        r.spawn(layout(Node {
            flex_direction: FlexDirection::Column,
            ..default()
        }))
        .with_children(|c| {
            stat(c, fonts, "10 s average", Txt::Avg);
            stat(c, fonts, "Slowest 1 %", Txt::Low);
            stat(c, fonts, "Frame", Txt::Ms);
        });
    });
    // The graph.
    a.spawn(layout(Node {
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        margin: UiRect::top(px(10)),
        ..default()
    }))
    .with_children(|r| {
        section(r, fonts, "Frame time · 5 s", 0.0);
        r.spawn((
            label(fonts, "", t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED),
            Txt::Max,
            Node {
                margin: UiRect::bottom(px(5)),
                ..default()
            },
        ));
    });
    a.spawn((
        layout(Node {
            width: percent(100),
            height: px(GRAPH_H),
            border: UiRect::all(px(1)),
            ..default()
        }),
        BorderColor::all(t::RULE),
    ))
    .with_children(|w| {
        graph_node(
            w,
            graphs,
            PerfDetail::Full,
            GRAPH_SPAN_S,
            GRAPH_COLS,
            Node {
                width: percent(100),
                height: percent(100),
                ..default()
            },
            3.0,
        );
        w.spawn((
            layout(Node {
                position_type: PositionType::Absolute,
                left: px(0),
                top: px(0),
                padding: UiRect::new(px(4), px(5), px(1), px(2)),
                ..default()
            }),
            BackgroundColor(t::alpha(t::WELL, 0.85)),
        ))
        .with_child((label(fonts, "", t::FONT_KEY, t::W_SEMIBOLD, t::TEXT_MUTED), Txt::Scale));
        w.spawn((
            label(fonts, "60 fps", t::FONT_KEY, t::W_SEMIBOLD, t::TEXT_MUTED),
            BudgetTag,
            Node {
                position_type: PositionType::Absolute,
                right: px(4),
                top: px(0),
                ..default()
            },
            Visibility::Hidden,
        ));
    });
    // Where the frame goes.
    section(a, fonts, "Where the frame goes", 12.0);
    meter_row(a, fonts, "CPU · game update", Txt::CpuMain, Meter::CpuMain);
    meter_row(a, fonts, "CPU · render thread", Txt::CpuRender, Meter::CpuRender);
    meter_row(a, fonts, "GPU", Txt::Gpu, Meter::Gpu);
    a.spawn((
        label(fonts, "", t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED),
        Txt::Limit,
        LimitLine,
    ));
    // Shown only with passes under it (none in the `ui`-only build, on a
    // backend without timestamp queries, or before gfx's first sample).
    let heading = section(a, fonts, "Slowest GPU passes", 12.0);
    a.commands().entity(heading).insert(PassHeading);
    for i in 0..PASSES {
        a.spawn((
            layout(Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                min_height: px(19),
                ..default()
            }),
            PassRow(i),
        ))
        .with_children(|r| {
            r.spawn((
                label(fonts, "", t::FONT_BODY, t::W_MEDIUM, t::TEXT_MUTED),
                Txt::PassName(i),
            ));
            r.spawn(value_text(fonts, Txt::PassMs(i), 15.0));
        });
    }
}

pub(super) fn column_b(b: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    section(b, fonts, "Simulation", 2.0);
    row(b, fonts, "Time per step", Txt::SimStep);
    row(b, fonts, "Steps a second", Txt::SimRate);
    row(b, fonts, "Keeping up", Txt::SimState);
    section(b, fonts, "Resources", 12.0);
    row(b, fonts, "Game CPU", Txt::ProcCpu);
    row(b, fonts, "Game memory", Txt::ProcMem);
    row(b, fonts, "System memory", Txt::SysMem);
    row(b, fonts, "GPU memory", Txt::GpuMem);
    section(b, fonts, "Scene", 12.0);
    row(b, fonts, "Entities", Txt::Entities);
    row(b, fonts, "Draw calls", Txt::Draws);
    row(b, fonts, "Triangles", Txt::Tris);
    row(b, fonts, "Cars drawn", Txt::Cars);
    row(b, fonts, "Citizens", Txt::Citizens);
    row(b, fonts, "Buildings", Txt::Buildings);
    section(b, fonts, "Setup", 12.0);
    row(b, fonts, "Card", Txt::Card);
    row(b, fonts, "API", Txt::Api);
    row(b, fonts, "CPU", Txt::Cpu);
    row(b, fonts, "Screen", Txt::Screen);
}

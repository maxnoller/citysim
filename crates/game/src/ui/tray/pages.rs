//! The pages of the drawer: roads (its junction mode a page of its own), zones, services, maps.

use super::*;

pub(super) fn road_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts, hatch: &MaterialNode<PlateMaterial>) {
    page(p, Page::Road, |pg| {
        title_block(pg, fonts, "Roads", "6 types", true);
        pg.spawn(layout(Node {
            column_gap: px(8),
            ..default()
        }))
        .with_children(|items| {
            for (kind, lanes, desc) in [
                (
                    RoadChoice::Narrow,
                    1,
                    "One narrow carriageway, 30 km/h, wide pavements. The cheapest; for housing and the town \
                     centre (no workshops beside it).",
                ),
                (
                    RoadChoice::Street,
                    2,
                    "One lane each way, 40 km/h. Fine for every zone.",
                ),
                (
                    RoadChoice::Avenue,
                    4,
                    "Two lanes each way with a median, faster. Needs gentler bends (radius 24 m).",
                ),
                (
                    RoadChoice::Pedestrian,
                    0,
                    "Paved wall to wall for people on foot; cars only to reach its buildings, never through. \
                     Shops, cafés and the town centre front it, and draw more customers.",
                ),
            ] {
                let name = crate::ui::context::road_kind_name(kind);
                // The card's label beside its price is short (the compact drawer's cards are narrow); the tooltip
                // names it in full.
                let label = match kind {
                    RoadChoice::Narrow => "Narrow",
                    RoadChoice::Pedestrian => "Car-free",
                    _ => name,
                };
                item(
                    items,
                    fonts,
                    UiAction::RoadKind(kind),
                    label,
                    Tooltip::new(name, desc)
                        .key("R")
                        .price(format!("{} per 8 m", format::money(road_price(kind)))),
                    None,
                    (figure(fonts, "", 15.0, t::POSITIVE), TrayLabel::RoadPrice(kind)),
                    |pc| road_pic(pc, lanes),
                );
            }
            // The highway and its ramps (#115): left out of the compact drawer, which has no room for them.
            let _ = hatch;
            for (kind, lanes, desc) in [
                (
                    RoadChoice::Highway,
                    6,
                    "Two lanes each way at 100 km/h, no pavements: build it on from where it enters the map. Nothing \
                     grows beside it but noise.",
                ),
                (
                    RoadChoice::Ramp,
                    2,
                    "Joins the highway along its length at a shallow angle: traffic leaves it from the kerb lane on \
                     its right and joins it giving way. Spreads the town's traffic over several entries.",
                ),
            ] {
                let name = crate::ui::context::road_kind_name(kind);
                let e = item(
                    items,
                    fonts,
                    UiAction::RoadKind(kind),
                    name,
                    Tooltip::new(name, desc).price(format!("{} per 8 m", format::money(road_price(kind)))),
                    None,
                    (figure(fonts, "", 15.0, t::POSITIVE), TrayLabel::RoadPrice(kind)),
                    |pc| road_pic(pc, lanes),
                );
                items.commands().entity(e).insert(TrayWide);
            }
        });
        tray_rule(pg);
        options(pg, |o| {
            shape_row(o, fonts);
            opt_row(o, fonts, "Snap", |r| {
                r.spawn(layout(Node::default())).with_children(|g| {
                    for (i, (rule, text, title, desc)) in [
                        (
                            SnapRule::Nodes,
                            "Ends",
                            "Road ends",
                            "Ends and junctions of existing roads.",
                        ),
                        (
                            SnapRule::Roads,
                            "Roads",
                            "Onto roads",
                            "A point on a road makes a T junction.",
                        ),
                        (
                            SnapRule::Angles,
                            "15°",
                            "Angles",
                            "Straight on and at right angles to the road you start from, and every 15°.",
                        ),
                        (
                            SnapRule::Lengths,
                            "8 m",
                            "Whole cells",
                            "Lengths in whole cells of 8 m.",
                        ),
                        (
                            SnapRule::Lattice,
                            "Lots",
                            "Line up with lots",
                            "The lattice of nearby zoning blocks, so lots line up across the street.",
                        ),
                        (
                            SnapRule::Parallel,
                            "Parallel",
                            "Parallel roads",
                            "Parallel to a nearby road at the set distance.",
                        ),
                        (
                            SnapRule::Extensions,
                            "Lines",
                            "Road extensions",
                            "The lines of dead ends, continued.",
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        spawn_toggle(
                            g,
                            fonts,
                            UiAction::Snap(rule),
                            text,
                            Tooltip::new(title, desc).key("Alt: all off"),
                            i == 0,
                        );
                    }
                });
            });
            opt_row(o, fonts, "Spacing", |r| {
                r.spawn((
                    layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(4),
                        margin: UiRect::right(px(14)),
                        ..default()
                    }),
                    ShowWhen::GridMode,
                ))
                .with_children(|s| {
                    spawn_stepper(
                        s,
                        fonts,
                        UiAction::BlockSize(-1),
                        icon::MINUS,
                        Tooltip::new("Smaller blocks", "").key("["),
                    );
                    s.spawn((
                        figure(fonts, "", 17.0, t::TEXT),
                        TrayLabel::Block,
                        Node {
                            min_width: px(44),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        crate::ui::widgets::Justified(Justify::Center),
                    ));
                    spawn_stepper(
                        s,
                        fonts,
                        UiAction::BlockSize(1),
                        icon::PLUS,
                        Tooltip::new("Bigger blocks", "").key("]"),
                    );
                });
                r.spawn((caps(fonts, "Blocks", 10.5, t::TEXT_FAINT), ShowWhen::GridMode));
                r.spawn((
                    layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(4),
                        margin: UiRect::left(px(6)),
                        ..default()
                    }),
                    ShowWhen::ParallelOn,
                ))
                .with_children(|s| {
                    spawn_stepper(
                        s,
                        fonts,
                        UiAction::ParallelStep(-1),
                        icon::MINUS,
                        Tooltip::new("Closer parallel roads", ""),
                    );
                    s.spawn((
                        figure(fonts, "", 17.0, t::TEXT),
                        TrayLabel::Parallel,
                        Node {
                            min_width: px(40),
                            ..default()
                        },
                        crate::ui::widgets::Justified(Justify::Center),
                    ));
                    spawn_stepper(
                        s,
                        fonts,
                        UiAction::ParallelStep(1),
                        icon::PLUS,
                        Tooltip::new("Wider parallel roads", ""),
                    );
                });
                r.spawn((caps(fonts, "Parallel", 10.5, t::TEXT_FAINT), ShowWhen::ParallelOn));
            });
        });
        tray_rule(pg);
        figures(pg, fonts, Page::Road);
    });
}

pub(super) fn zone_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts, hatch: &MaterialNode<PlateMaterial>) {
    let _ = hatch;
    page(p, Page::Zone, |pg| {
        title_block(pg, fonts, "Zones", "Free", true);
        pg.spawn(layout(Node {
            column_gap: px(8),
            ..default()
        }))
        .with_children(|items| {
            for (zone, name, desc) in [
                (
                    Some(Zone::Houses),
                    "Houses",
                    "Houses: detached and semi-detached houses with gardens. They stay houses however \
                     full the district gets.",
                ),
                (
                    Some(Zone::Residential),
                    "Town",
                    "Town housing: terraces, then rows of flats round courtyards, built to the pavement. \
                     Many homes on a short street.",
                ),
                (
                    Some(Zone::Mixed),
                    "Centre",
                    "Town centre: shops, cafés and offices on the ground floor, flats above. \
                     People live above the shop and walk to it.",
                ),
                (
                    Some(Zone::Commercial),
                    "Shops",
                    "Shops and offices: jobs, and customers from all around.",
                ),
                (
                    Some(Zone::Industrial),
                    "Industry",
                    "Industrial: factories and depots. Many jobs; keep them away from homes.",
                ),
                (
                    Some(Zone::Square),
                    "Square",
                    "A square: a paved public place. Nothing is built on it; people walk there, and the \
                     shops and cafés facing it draw more customers.",
                ),
                (None, "De-zone", "Remove zoning from empty lots."),
            ] {
                let price = (
                    caps(fonts, "", 10.5, t::TEXT_MUTED),
                    zone.map_or(TrayLabel::ZoneHint, TrayLabel::ZoneDemand),
                );
                item(
                    items,
                    fonts,
                    UiAction::Tool(ActiveTool::Zone(zone)),
                    name,
                    Tooltip::new(crate::ui::widgets::zone_name(zone), desc)
                        .key("Z")
                        .price("Free"),
                    None,
                    price,
                    |pc| zone_pic(pc, zone),
                );
            }
        });
        tray_rule(pg);
        options(pg, |o| {
            opt_row(o, fonts, "Mode", |r| {
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::ZoneMode(ZoneMode::Paint),
                            Some(icon::BRUSH),
                            "Paint",
                            Some(Tooltip::new("Paint", "Drag over the lots to zone them cell by cell.").key("Tab")),
                        ),
                        (
                            UiAction::ZoneMode(ZoneMode::Frontage),
                            Some(icon::ROUTE),
                            "Along road",
                            Some(
                                Tooltip::new(
                                    "Along a road",
                                    "Click one side of a road to zone it between two junctions, or drag along a \
                                     road.",
                                )
                                .key("Tab"),
                            ),
                        ),
                        (
                            UiAction::ZoneMode(ZoneMode::Fill),
                            Some(icon::PAINT_BUCKET),
                            "Fill",
                            Some(
                                Tooltip::new("Fill", "Click to zone all the connected land around the cursor.")
                                    .key("Tab"),
                            ),
                        ),
                        (
                            UiAction::ZoneMode(ZoneMode::Marquee),
                            Some(icon::SCAN),
                            "Rectangle",
                            Some(
                                Tooltip::new(
                                    "Rectangle",
                                    "Drag a rectangle; it follows the lots of the block you start on.",
                                )
                                .key("Tab"),
                            ),
                        ),
                    ],
                );
            });
            opt_row(o, fonts, "Depth", |r| {
                r.spawn(layout(Node::default())).with_children(|g| {
                    for (d, text, desc) in [
                        (1, "1 row", "Only the row of lots along the road (along-road mode)."),
                        (
                            2,
                            "2 rows",
                            "Two rows: lots as deep as their buildings (along-road mode).",
                        ),
                        (4, "4 rows", "Four rows: lots with gardens and yards (along-road mode)."),
                        (
                            citysim_sim::balance::BLOCK_DEPTH,
                            "Full",
                            "As deep as the land goes, up to where the lots of the next road begin (along-road mode).",
                        ),
                    ] {
                        let id = spawn_button(
                            g,
                            UiButton::new(UiAction::ZoneDepth(d), ButtonKind::Segment),
                            Node {
                                height: px(32),
                                padding: UiRect::horizontal(px(12)),
                                margin: UiRect::left(px(if d == 1 { 0.0 } else { -1.0 })),
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            Some(Tooltip::new("Depth", desc)),
                            |b, id| crate::ui::widgets::button_face(b, fonts, id, None, text),
                        );
                        g.commands().entity(id).insert(EnableWhen::Frontage);
                    }
                });
            });
        });
        tray_rule(pg);
        figures(pg, fonts, Page::Zone);
    });
}

/// The road tool's modes: the shapes a road is drawn in, changing a road's
/// type, and junctions (control and roundabouts) (#135: one Roads tab).
fn shape_row(o: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    opt_row(o, fonts, "Shape", |r| {
        spawn_segments(
            r,
            fonts,
            &[
                (
                    UiAction::RoadMode(RoadMode::Straight),
                    Some(icon::SLASH),
                    "Straight",
                    Some(
                        Tooltip::new(
                            "Straight",
                            "Click (or drag) from point to point; pieces chain into one road. Enter or \
                             double-click builds.",
                        )
                        .key("Tab"),
                    ),
                ),
                (
                    UiAction::RoadMode(RoadMode::Curve),
                    Some(icon::SPLINE),
                    "Curve",
                    Some(
                        Tooltip::new(
                            "Curve",
                            "Three clicks: the start, the corner where the two directions meet, the end.",
                        )
                        .key("Tab"),
                    ),
                ),
                (
                    UiAction::RoadMode(RoadMode::Continuous),
                    Some(icon::ROUTE),
                    "Chain",
                    Some(
                        Tooltip::new(
                            "Continuous",
                            "Click along the way: every piece leaves the last one smoothly.",
                        )
                        .key("Tab"),
                    ),
                ),
                (
                    UiAction::RoadMode(RoadMode::Grid),
                    Some(icon::GRID),
                    "Grid",
                    Some(
                        Tooltip::new(
                            "Street grid",
                            "Three clicks: a corner, the width, the length. Any angle, blocks of the \
                             chosen size.",
                        )
                        .key("Tab"),
                    ),
                ),
                (
                    UiAction::RoadMode(RoadMode::Upgrade),
                    Some(icon::UPGRADE),
                    "Upgrade",
                    Some(
                        Tooltip::new(
                            "Change road type",
                            "Click a road for the stretch between junctions, or drag along it, to make it \
                             the chosen type.",
                        )
                        .key("Tab"),
                    ),
                ),
                (
                    UiAction::RoadMode(RoadMode::Junction),
                    Some(icon::WAYPOINTS),
                    "Junctions",
                    Some(
                        Tooltip::new(
                            "Junctions and roundabouts",
                            "Point at a junction, or where two roads join, to see it; click to set its control or \
                             build a roundabout.",
                        )
                        .key("J"),
                    ),
                ),
            ],
        );
    });
}

/// The Roads tab in its junction mode: the modes, how a junction is
/// controlled, the roundabout sizes and the junction under the cursor.
pub(super) fn junction_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, Page::Junction, |pg| {
        title_block(pg, fonts, "Roads", "Junctions & roundabouts", false);
        tray_rule(pg);
        options(pg, |o| {
            shape_row(o, fonts);
            opt_row(o, fonts, "Control", |r| {
                use citysim_sim::JunctionSetting as S;
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::JunctionBrush(None),
                            Some(icon::ROTATE),
                            "Next",
                            Some(Tooltip::new(
                                "Switch in turn",
                                "Each click moves a junction on: automatic, traffic lights, priority.",
                            )),
                        ),
                        (
                            UiAction::JunctionBrush(Some(S::Auto)),
                            None,
                            "Auto",
                            Some(Tooltip::new(
                                "Automatic",
                                "The city decides: lights where busy roads meet, priority signs elsewhere.",
                            )),
                        ),
                        (
                            UiAction::JunctionBrush(Some(S::Signal)),
                            None,
                            "Lights",
                            Some(Tooltip::new("Traffic lights", "Signal phases in turn.")),
                        ),
                        (
                            UiAction::JunctionBrush(Some(S::Priority)),
                            None,
                            "Priority",
                            Some(Tooltip::new(
                                "Priority",
                                "The main road goes first; side roads give way.",
                            )),
                        ),
                    ],
                );
            });
            opt_row(o, fonts, "Ring", |r| {
                use citysim_sim::RoundaboutSize as R;
                let tip = |s: R, title: &'static str, desc: &'static str| {
                    let mut t = Tooltip::new(title, desc);
                    t.price = Some(format!(
                        "{} · {} a day",
                        crate::ui::format::money(s.cost()),
                        crate::ui::format::money(s.upkeep_per_day())
                    ));
                    Some(t)
                };
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::RingBrush(R::Mini),
                            None,
                            "Mini",
                            tip(
                                R::Mini,
                                "Mini roundabout",
                                "17 m across, about a street crossing's land; a low island trucks drive over. Streets only.",
                            ),
                        ),
                        (
                            UiAction::RingBrush(R::Small),
                            None,
                            "Small",
                            tip(
                                R::Small,
                                "Small roundabout",
                                "26 m across, one lane round a planted island.",
                            ),
                        ),
                        (
                            UiAction::RingBrush(R::Compact),
                            None,
                            "Compact",
                            tip(
                                R::Compact,
                                "Compact roundabout",
                                "30 m across, two narrow lanes: fits a dense grid where avenues meet streets. Lane by exit.",
                            ),
                        ),
                        (
                            UiAction::RingBrush(R::Medium),
                            None,
                            "Medium",
                            tip(
                                R::Medium,
                                "Medium roundabout",
                                "38 m across, two lanes: an avenue meeting streets. Lane by exit.",
                            ),
                        ),
                        (
                            UiAction::RingBrush(R::Large),
                            None,
                            "Large",
                            tip(
                                R::Large,
                                "Large roundabout",
                                "54 m across, two wide lanes round a big island: avenues crossing.",
                            ),
                        ),
                        (
                            UiAction::RingBrush(R::Grand),
                            None,
                            "Grand",
                            tip(
                                R::Grand,
                                "Grand roundabout",
                                "60 m across, three lanes each kept to its exits, and a slip lane for every right turn: \
                                 where the highway meets avenues.",
                            ),
                        ),
                    ],
                );
            });
            o.spawn((
                paragraph(
                    fonts,
                    "Point at a junction to see its phases and queues, click to apply. A ring also fits where two \
                     roads join, and where the highway meets the town; it takes the land it needs. Ctrl+Z puts \
                     everything back.",
                    t::FONT_BODY,
                    t::W_MEDIUM,
                    t::TEXT_MUTED,
                ),
                Node {
                    width: px(360),
                    ..default()
                },
            ));
        });
        tray_rule(pg);
        // The hovered junction.
        pg.spawn(layout(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            width: px(470),
            ..default()
        }))
        .with_children(|c| {
            c.spawn((
                label(fonts, "", t::FONT_LEAD, t::W_SEMIBOLD, t::TEXT),
                TrayLabel::JunctionTitle,
            ));
            c.spawn((
                caps(fonts, "No junction under the cursor", t::FONT_CAP, t::TEXT_FAINT),
                ShowWhen::NoJunctionHovered,
            ));
            c.spawn((
                layout(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(18),
                    row_gap: px(2),
                    ..default()
                }),
                ShowWhen::JunctionHovered,
            ))
            .with_children(|g| {
                for i in 0..JUNCTION_ROWS {
                    g.spawn((
                        JunctionRow(i),
                        layout(Node {
                            width: px(226),
                            justify_content: JustifyContent::SpaceBetween,
                            column_gap: px(8),
                            height: px(20),
                            align_items: AlignItems::Center,
                            display: Display::None,
                            ..default()
                        }),
                    ))
                    .with_children(|r| {
                        r.spawn((caps(fonts, "", 10.5, t::TEXT_MUTED), TrayLabel::JunctionLabel(i)));
                        r.spawn((
                            label(fonts, "", t::FONT_SMALL, t::W_SEMIBOLD, t::TEXT),
                            TrayLabel::JunctionValue(i),
                            Node {
                                max_width: px(150),
                                overflow: Overflow::clip(),
                                ..default()
                            },
                        ));
                    });
                }
            });
            c.spawn((
                caps(fonts, "", 10.5, t::TEXT_FAINT),
                TrayLabel::JunctionHint,
                ShowWhen::JunctionHovered,
            ));
        });
    });
}

pub(super) fn maps_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    page(p, Page::Maps, |pg| {
        title_block(pg, fonts, "Maps", "Over the city", false);
        pg.spawn(layout(Node {
            column_gap: px(8),
            ..default()
        }))
        .with_children(|items| {
            for (mode, name, desc) in [
                (OverlayMode::None, "Off", "The city as it is."),
                (
                    OverlayMode::Traffic,
                    "Traffic",
                    "Roads coloured by how full they are: green flows, red is jammed.",
                ),
                (OverlayMode::Zones, "Zones", "Zoning in strong colours over every lot."),
                (
                    OverlayMode::Parking,
                    "Parking",
                    "Kerbs and car parks coloured by how full they are: green has room, red is full.",
                ),
                (
                    OverlayMode::Air,
                    "Air",
                    "Smoke from the works and exhaust from traffic, carried by the wind.",
                ),
                (
                    OverlayMode::Noise,
                    "Noise",
                    "Traffic, works and late bars; rows of buildings keep it out of courtyards.",
                ),
                (
                    OverlayMode::LandValue,
                    "Land value",
                    "What land is worth: parks, shops and quiet raise it, noise and smoke lower it.",
                ),
                (
                    OverlayMode::Service(citysim_sim::Service::Power),
                    "Power",
                    "Which buildings have power and which go without, and where the power stations are.",
                ),
                (
                    OverlayMode::Service(citysim_sim::Service::Water),
                    "Water",
                    "Which buildings have water and which go without, and where it comes from.",
                ),
                (
                    OverlayMode::Service(citysim_sim::Service::Sewage),
                    "Sewage",
                    "Which buildings' sewage is taken away and where it backs up.",
                ),
                (
                    OverlayMode::Transit,
                    "Buses",
                    "Every bus line in its colour; the stops by how many wait there.",
                ),
            ] {
                item(
                    items,
                    fonts,
                    UiAction::Overlay(mode),
                    name,
                    Tooltip::new(name, desc).key(match mode {
                        OverlayMode::Traffic => "T",
                        OverlayMode::Parking => "K",
                        OverlayMode::Air => "H",
                        OverlayMode::Noise => "N",
                        OverlayMode::LandValue => "L",
                        _ => "O",
                    }),
                    None,
                    Text::new(""),
                    |pc| map_pic(pc, mode),
                );
            }
        });
        tray_rule(pg);
        // Legend.
        pg.spawn(layout(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(7),
            min_width: px(260),
            ..default()
        }))
        .with_children(|l| {
            l.spawn((caps(fonts, "Legend", t::FONT_CAP, t::TEXT_MUTED), ShowWhen::TrafficMap));
            for (band, name, what) in traffic_bands() {
                l.spawn((
                    layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(9),
                        ..default()
                    }),
                    ShowWhen::TrafficMap,
                ))
                .with_children(|r| {
                    r.spawn((
                        layout(Node {
                            width: px(26),
                            height: px(7),
                            ..default()
                        }),
                        BackgroundColor(band.color()),
                    ));
                    r.spawn((
                        label(fonts, name, t::FONT_BODY, t::W_SEMIBOLD, t::TEXT),
                        Node {
                            width: px(62),
                            ..default()
                        },
                    ));
                    r.spawn(label(fonts, what, t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED));
                });
            }
            l.spawn((
                caps(fonts, "Spaces taken", t::FONT_CAP, t::TEXT_MUTED),
                ShowWhen::ParkingMap,
            ));
            for (band, name, what) in super::parts::parking_bands() {
                l.spawn((
                    layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(9),
                        ..default()
                    }),
                    ShowWhen::ParkingMap,
                ))
                .with_children(|r| {
                    r.spawn((
                        layout(Node {
                            width: px(26),
                            height: px(7),
                            ..default()
                        }),
                        BackgroundColor(band.color()),
                    ));
                    r.spawn((
                        label(fonts, name, t::FONT_BODY, t::W_SEMIBOLD, t::TEXT),
                        Node {
                            width: px(62),
                            ..default()
                        },
                    ));
                    r.spawn(label(fonts, what, t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED));
                });
            }
            for (mode, title) in [
                (OverlayMode::Air, "Air at street level, the day's"),
                (OverlayMode::Noise, "Noise, the day's"),
                (OverlayMode::LandValue, "Land value"),
            ] {
                let Some(scale) = crate::shared::field_scale(mode) else { continue };
                l.spawn((caps(fonts, title, t::FONT_CAP, t::TEXT_MUTED), ShowWhen::FieldMap(mode)));
                for &(_, rgb, name, what) in scale.stops {
                    l.spawn((
                        layout(Node {
                            align_items: AlignItems::Center,
                            column_gap: px(9),
                            ..default()
                        }),
                        ShowWhen::FieldMap(mode),
                    ))
                    .with_children(|r| {
                        r.spawn((
                            layout(Node {
                                width: px(26),
                                height: px(7),
                                ..default()
                            }),
                            BackgroundColor(Color::srgb(rgb[0], rgb[1], rgb[2])),
                        ));
                        r.spawn((
                            label(fonts, name, t::FONT_BODY, t::W_SEMIBOLD, t::TEXT),
                            Node {
                                width: px(70),
                                ..default()
                            },
                        ));
                        r.spawn(label(fonts, what, t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED));
                    });
                }
                if mode == OverlayMode::Air {
                    l.spawn((
                        label(fonts, "", t::FONT_SMALL, t::W_SEMIBOLD, t::TEXT_MUTED),
                        TrayLabel::Wind,
                        ShowWhen::FieldMap(mode),
                    ));
                }
            }
            l.spawn((caps(fonts, "Service", t::FONT_CAP, t::TEXT_MUTED), ShowWhen::ServiceMap));
            for (c, name, what) in [
                (t::POSITIVE, "Served", "has what it needs"),
                (t::NEGATIVE, "Without", "goes without: furthest first"),
                (
                    t::alpha(t::NEGATIVE, 0.7),
                    "Short",
                    "roads of a network that cannot serve all",
                ),
            ] {
                l.spawn((
                    layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(9),
                        ..default()
                    }),
                    ShowWhen::ServiceMap,
                ))
                .with_children(|r| {
                    r.spawn((
                        layout(Node {
                            width: px(26),
                            height: px(7),
                            ..default()
                        }),
                        BackgroundColor(c),
                    ));
                    r.spawn((
                        label(fonts, name, t::FONT_BODY, t::W_SEMIBOLD, t::TEXT),
                        Node {
                            width: px(62),
                            ..default()
                        },
                    ));
                    r.spawn(label(fonts, what, t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED));
                });
            }
            l.spawn((
                caps(fonts, "Built on zoned land", t::FONT_CAP, t::TEXT_MUTED),
                ShowWhen::ZonesMap,
            ));
            for zone in [
                Zone::Houses,
                Zone::Residential,
                Zone::Mixed,
                Zone::Commercial,
                Zone::Industrial,
            ] {
                l.spawn((
                    layout(Node {
                        align_items: AlignItems::Center,
                        column_gap: px(9),
                        ..default()
                    }),
                    ShowWhen::ZonesMap,
                ))
                .with_children(|r| {
                    r.spawn((
                        layout(Node {
                            width: px(14),
                            height: px(14),
                            ..default()
                        }),
                        BackgroundColor(t::zone_color(Some(zone))),
                    ));
                    r.spawn((
                        label(
                            fonts,
                            crate::ui::widgets::zone_name(Some(zone)),
                            t::FONT_BODY,
                            t::W_SEMIBOLD,
                            t::TEXT,
                        ),
                        Node {
                            width: px(92),
                            ..default()
                        },
                    ));
                    r.spawn((
                        label(fonts, "", t::FONT_SMALL, t::W_MEDIUM, t::TEXT_MUTED),
                        TrayLabel::ZoneCount(zone),
                    ));
                });
            }
            l.spawn((
                paragraph(
                    fonts,
                    "Pick a map to see traffic, zoning, air, noise or land value over the city. O cycles them; T, K, H, N and L show one.",
                    t::FONT_BODY,
                    t::W_MEDIUM,
                    t::TEXT_MUTED,
                ),
                Node {
                    width: px(260),
                    ..default()
                },
                ShowWhen::NoMap,
            ));
        });
        tray_rule(pg);
        pg.spawn(layout(Node {
            column_gap: px(18),
            ..default()
        }))
        .with_children(|r| {
            for i in 0..MAP_FIGS {
                r.spawn(layout(Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::End,
                    row_gap: px(5),
                    min_width: px(76),
                    ..default()
                }))
                .with_children(|c| {
                    c.spawn((
                        figure(fonts, "", t::FONT_TITLE, t::TEXT),
                        TrayLabel::MapFigure(i, false),
                    ));
                    c.spawn((
                        caps(fonts, "", t::FONT_CAP, t::TEXT_MUTED),
                        TrayLabel::MapFigure(i, true),
                    ));
                });
            }
        });
    });
}

/// The catalogue of buildings to place: a group switch (power, water and sewage, parking), the buildings of the
/// group (a locked one hatched until the town is big enough), the rotate key, and the group's network at a glance.
pub(super) fn services_page(p: &mut ChildSpawnerCommands, fonts: &UiFonts) {
    use citysim_sim::services::{CATALOGUE, Group};
    page(p, Page::Services, |pg| {
        title_block(pg, fonts, "Services", "Build and run", true);
        pg.spawn(layout(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(8),
            ..default()
        }))
        .with_children(|col| {
            spawn_segments(
                col,
                fonts,
                &Group::ALL.map(|g| {
                    let (glyph, tip) = match g {
                        Group::Power => (
                            icon::ZAP,
                            "Power stations: every road carries power to the buildings on it.",
                        ),
                        Group::Water => (
                            icon::DROPLET,
                            "Water from the river or wells, towers for the peaks, sewage taken away and cleaned.",
                        ),
                        Group::Parking => (icon::PARKING, "Car parks and garages for districts with full kerbs."),
                        Group::Transit => (
                            icon::BUS,
                            "A depot for the buses: lines send their vehicles out from it.",
                        ),
                    };
                    (
                        UiAction::ServiceGroup(g),
                        Some(glyph),
                        g.name(),
                        Some(Tooltip::new(g.name(), tip)),
                    )
                }),
            );
            col.spawn(layout(Node {
                column_gap: px(8),
                ..default()
            }))
            .with_children(|items| {
                for spec in CATALOGUE.iter() {
                    let f = spec.facility;
                    let tip = Tooltip::new(spec.name, spec.blurb).key("V").price(if spec.unlock > 0 {
                        format!(
                            "{} · {}/day · from {} residents",
                            format::money(spec.price),
                            format::money(spec.upkeep),
                            format::group(spec.unlock as u64)
                        )
                    } else {
                        format!("{} · {}/day", format::money(spec.price), format::money(spec.upkeep))
                    });
                    let id = item(
                        items,
                        fonts,
                        UiAction::Tool(ActiveTool::Place(f)),
                        short_name(f),
                        tip,
                        None,
                        (caps(fonts, "", 10.5, t::TEXT_MUTED), TrayLabel::FacilityPrice(f)),
                        |pc| facility_pic(pc, fonts, f),
                    );
                    items.commands().entity(id).insert(ShowWhen::ServiceGroup(spec.group));
                }
                // Public transport: the line tool beside the depot.
                let id = item(
                    items,
                    fonts,
                    UiAction::LineTool,
                    "Line",
                    Tooltip::new(
                        "Draw a line",
                        "Click stops along the streets and avenues; Enter builds the line. A depot sends its buses \
                         out; a tram line's stops go on track, and a tram depot sends its trams out.",
                    )
                    .key("X"),
                    None,
                    (caps(fonts, "", 10.5, t::TEXT_MUTED), TrayLabel::LinePrice),
                    |pc| {
                        pc.spawn(crate::ui::widgets::icon(fonts, icon::BUS, 30.0, t::ACCENT));
                    },
                );
                items
                    .commands()
                    .entity(id)
                    .insert(ShowWhen::ServiceGroup(Group::Transit));
                let id = item(
                    items,
                    fonts,
                    UiAction::TrackTool,
                    "Track",
                    Tooltip::new(
                        "Lay tram track",
                        "Click places on the roads: the track follows the roads between them; Enter lays it. On an \
                         avenue, a reserved strip in its middle (cars keep off it); elsewhere in the street.",
                    )
                    .key("Y"),
                    None,
                    (caps(fonts, "", 10.5, t::TEXT_MUTED), TrayLabel::TrackLength),
                    |pc| {
                        pc.spawn(crate::ui::widgets::icon(fonts, icon::TRACK, 30.0, t::ACCENT));
                    },
                );
                items
                    .commands()
                    .entity(id)
                    .insert(ShowWhen::ServiceGroup(Group::Transit));
            });
        });
        tray_rule(pg);
        options(pg, |o| {
            opt_row(o, fonts, "Line", |r| {
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::LineLooped(false),
                            Some(icon::BACK_AND_FORTH),
                            "There and back",
                            Some(Tooltip::new(
                                "There and back",
                                "The line runs to its last stop and back the same way.",
                            )),
                        ),
                        (
                            UiAction::LineLooped(true),
                            Some(icon::REPEAT),
                            "Loop",
                            Some(Tooltip::new(
                                "Loop",
                                "After its last stop the line goes on to its first.",
                            )),
                        ),
                    ],
                );
            });
            opt_row(o, fonts, "Runs", |r| {
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::LineTram(false),
                            Some(icon::BUS),
                            "Buses",
                            Some(Tooltip::new("Buses", "A new line runs buses on the roads.")),
                        ),
                        (
                            UiAction::LineTram(true),
                            Some(icon::TRAIN),
                            "Trams",
                            Some(Tooltip::new(
                                "Trams",
                                "A new line runs 30 m trams on track: three buses' worth each, priority at signals.",
                            )),
                        ),
                    ],
                );
            });
            opt_row(o, fonts, "Track", |r| {
                use citysim_sim::transit::TrackKind;
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::TrackKind(Some(TrackKind::Reserved)),
                            None,
                            "Strip",
                            Some(Tooltip::new(
                                "Reserved strip",
                                "On avenues, the track takes the inner lanes and the middle: cars keep off it but to \
                                 turn. Elsewhere it is laid in the street.",
                            )),
                        ),
                        (
                            UiAction::TrackKind(Some(TrackKind::Street)),
                            None,
                            "Street",
                            Some(Tooltip::new(
                                "In the street",
                                "Trams share their lane with cars (the inner lane on an avenue).",
                            )),
                        ),
                        (
                            UiAction::TrackKind(None),
                            None,
                            "Lift",
                            Some(Tooltip::new(
                                "Lift track",
                                "Take the track away; tram lines over it are cut until it is laid again.",
                            )),
                        ),
                    ],
                );
            });
            opt_row(o, fonts, "Bays", |r| {
                spawn_segments(
                    r,
                    fonts,
                    &[
                        (
                            UiAction::LineBays(true),
                            None,
                            "Bays",
                            Some(Tooltip::new(
                                "Bays at new stops",
                                "Where the street has a parking lane, the bus pulls into it at the stop.",
                            )),
                        ),
                        (
                            UiAction::LineBays(false),
                            None,
                            "In the lane",
                            Some(Tooltip::new(
                                "Stops in the lane",
                                "The bus stops in its lane; the cars behind wait.",
                            )),
                        ),
                    ],
                );
            });
            opt_row(o, fonts, "Turn", |r| {
                spawn_stepper(
                    r,
                    fonts,
                    UiAction::Rotate,
                    icon::ROTATE,
                    Tooltip::new("Turn", "Face the building to the next road side near the pointer.").key("R"),
                );
            });
        });
        tray_rule(pg);
        figures(pg, fonts, Page::Services);
    });
}

/// The card's short label (the tooltip names it in full).
fn short_name(f: citysim_sim::Facility) -> &'static str {
    use citysim_sim::Facility as F;
    match f {
        F::GasPlant => "Gas",
        F::WindTurbine => "Wind",
        F::SolarField => "Solar",
        F::CoalPlant => "Coal",
        F::WaterPump => "Pump",
        F::Well => "Well",
        F::WaterTower => "Tower",
        F::TreatmentWorks => "Works",
        F::Outfall => "Outfall",
        F::CarPark => "Car park",
        F::Garage => "Garage",
        F::BusDepot => "Depot",
        F::TramDepot => "Tram depot",
    }
}

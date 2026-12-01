//! Keeping the drawer current: the page shown, sliding in and out, the figures, enabled and shown rows, the
//! junction and maps pages' live values.

use super::*;

/// Show the page that belongs to the tool / info slot.
#[allow(clippy::type_complexity)]
pub(super) fn show_page(
    tool: Res<ActiveTool>,
    modes: Res<ToolModes>,
    ui: Res<UiState>,
    mut root: Query<&mut TrayRoot>,
    mut pages: Query<(&Page, &mut Node)>,
) {
    let Ok(mut r) = root.single_mut() else { return };
    let want = current_page(*tool, *modes, &ui);
    // Switch pages only while the drawer is down (it sinks, then rises).
    if r.t <= 0.001 && r.shown != want {
        r.shown = want;
        for (p, mut n) in &mut pages {
            let d = if Some(*p) == want { Display::Flex } else { Display::None };
            if n.display != d {
                n.display = d;
            }
        }
    }
}

pub(super) fn slide_tray(
    time: Res<Time<Real>>,
    tool: Res<ActiveTool>,
    modes: Res<ToolModes>,
    ui: Res<UiState>,
    mut root: Query<(&mut TrayRoot, &mut UiTransform, &mut Visibility, &ComputedNode)>,
    mut extent: ResMut<TrayExtent>,
) {
    let Ok((mut r, mut tf, mut vis, computed)) = root.single_mut() else {
        return;
    };
    let want = current_page(*tool, *modes, &ui);
    let up = if want.is_some() {
        (computed.size.y * computed.inverse_scale_factor).max(t::TRAY_H)
    } else {
        0.0
    };
    extent.set_if_neq(TrayExtent(up));
    let target = if want.is_some() && want == r.shown { 1.0 } else { 0.0 };
    // Rise calmly, sink quickly (a switch between pages stays short).
    let tau = if target > r.t { 0.07 } else { 0.035 };
    r.t += (target - r.t) * approach(time.delta_secs(), tau);
    if (target - r.t).abs() < 0.003 {
        r.t = target;
    }
    let h = (computed.size.y * computed.inverse_scale_factor).max(t::TRAY_H);
    let e = 1.0 - (1.0 - r.t).powi(2);
    let y = Val2::px(0.0, (1.0 - e) * (h + 4.0));
    if tf.translation != y {
        tf.translation = y;
    }
    vis.set_if_neq(if r.t > 0.0 && r.shown.is_some() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_figures(
    tool: Res<ActiveTool>,
    modes: Res<ToolModes>,
    state: Res<ToolState>,
    opts: Res<ToolOptions>,
    sim: Res<SimWorld>,
    kind: Res<RoadChoice>,
    (civic, refuse, schools): (
        Res<crate::ui::civic::CivicFigures>,
        Res<crate::ui::waste::WasteFigures>,
        Res<crate::ui::education::EducationFigures>,
    ),
    mut figs: Query<(&FigText, &mut Text, &mut TextColor), Without<TrayLabel>>,
    mut labels: Query<(&TrayLabel, &mut Text, &mut TextColor), Without<FigText>>,
) {
    let plan = &state.plan;
    let road = match *tool {
        ActiveTool::Road if modes.road.draws() || modes.road == RoadMode::Upgrade => {
            let mut f = readout::road_figures(modes.road, plan);
            // An upgrade pointed at shows its own cost.
            let pointing = matches!(&plan.pending, crate::ui::tools::Pending::Upgrade { ops, .. } if !ops.is_empty());
            if state.draft.is_empty() && !matches!(plan.pending, crate::ui::tools::Pending::Road { .. }) && !pointing {
                // Nothing drawn yet: what a cell of this road costs.
                let k = crate::ui::tools::road_kind(*kind);
                f[2] = Figure {
                    caption: "Per 8 m",
                    value: format::money(k.cost_per_cell()),
                    tone: Tone::Accent,
                };
            }
            Some(f)
        }
        _ => None,
    };
    let zone = matches!(*tool, ActiveTool::Zone(_)).then(|| readout::zone_figures(plan));
    let services = matches!(*tool, ActiveTool::Place(_)).then(|| {
        service_figures(
            &sim.world,
            opts.service_group,
            civic.view.as_ref(),
            refuse.view.as_ref(),
            schools.view.as_ref(),
        )
    });
    for (f, mut text, mut color) in &mut figs {
        let set = match f.0 {
            Page::Road => road.as_ref(),
            Page::Zone => zone.as_ref(),
            Page::Services => services.as_ref(),
            _ => None,
        };
        let Some(set) = set else { continue };
        let fig = &set[f.1];
        let (v, c) = if f.2 {
            (fig.caption.to_uppercase(), t::TEXT_MUTED)
        } else {
            (fig.value.clone(), t::tone_color(fig.tone))
        };
        if text.0 != v {
            text.0 = v;
        }
        color.set_if_neq(TextColor(c));
    }
    let w = &sim.world;
    for (l, mut text, mut color) in &mut labels {
        let (v, c) = match l {
            TrayLabel::Block => (format!("{} m", opts.block_m() as i64), t::TEXT),
            TrayLabel::Parallel => (format!("{} m", opts.parallel_m() as i64), t::TEXT),
            TrayLabel::RoadPrice(k) => (format::money(road_price(*k)), t::POSITIVE),
            TrayLabel::ZoneDemand(z) => {
                let d = w.demand.of(*z);
                let (word, c) = demand_word(d);
                (word.to_uppercase(), c)
            }
            TrayLabel::ZoneHint => (String::new(), t::TEXT_MUTED),
            TrayLabel::LinePrice => match w.transit.lines.len() {
                0 => ("no lines".into(), t::TEXT_MUTED),
                1 => ("1 line".into(), t::TEXT_MUTED),
                n => (format!("{n} lines"), t::TEXT_MUTED),
            },
            TrayLabel::TrackLength => {
                let m: f32 = w.transit.tracks.values().map(|t| t.length).sum();
                if m < 1.0 {
                    ("no track".into(), t::TEXT_MUTED)
                } else {
                    (format!("{:.1} km", m / 1000.0), t::TEXT_MUTED)
                }
            }
            TrayLabel::Grace => {
                let days = w.services.civic.grace_until.saturating_sub(w.time.tick) as f32
                    / citysim_sim::balance::TICKS_PER_DAY as f32;
                (crate::ui::civic::grace_text(days).unwrap_or_default(), t::ACCENT_TEXT)
            }
            TrayLabel::FacilityPrice(f) => {
                let spec = f.spec();
                // (Short: a card's name and price share its narrow footer; the tooltip has them in full.)
                if w.stats.population < spec.unlock {
                    (
                        format!("{} res.", format::group_short(spec.unlock as u64)),
                        t::TEXT_MUTED,
                    )
                } else {
                    (format::money_short(spec.price), t::POSITIVE)
                }
            }
            _ => continue,
        };
        if text.0 != v {
            text.0 = v;
        }
        color.set_if_neq(TextColor(c));
    }
}

/// The services drawer's figures for a group: its network's supply against demand and who goes without (parking:
/// how full the car parks and kerbs are).
pub fn service_figures(
    w: &citysim_sim::World,
    g: citysim_sim::services::Group,
    civic: Option<&citysim_sim::services::CivicView>,
    refuse: Option<&citysim_sim::services::waste::WasteView>,
    schools: Option<&citysim_sim::services::education::SchoolView>,
) -> [Figure; 3] {
    use citysim_sim::Service;
    use citysim_sim::services::Group;
    let fig = |caption: &'static str, value: String, tone: Tone| Figure { caption, value, tone };
    let none = || "\u{2014}".to_string();
    let cover = |i: usize| match civic {
        Some(v) => (pct(v.covered[i]), crate::ui::civic::cover_tone(v.covered[i])),
        None => (none(), Tone::Muted),
    };
    match g {
        Group::Safety => {
            let (fire, fire_t) = cover(0);
            let (police, police_t) = cover(1);
            let open = civic.map(|v| v.open[0] + v.open[1]);
            [
                fig("Fire cover", fire, fire_t),
                fig("Police cover", police, police_t),
                fig(
                    "Calls open",
                    open.map_or_else(none, |n| format::group(n as u64)),
                    if open.unwrap_or(0) > 0 {
                        Tone::Warn
                    } else {
                        Tone::Normal
                    },
                ),
            ]
        }
        Group::Health => {
            let (health, health_t) = cover(2);
            [
                fig("Ambulance cover", health, health_t),
                fig(
                    "Beds taken",
                    civic.map_or_else(none, |v| format!("{} / {}", v.beds.0, v.beds.1)),
                    Tone::Normal,
                ),
                fig(
                    "Ill at home",
                    civic.map_or_else(none, |v| format::group(v.sick as u64)),
                    Tone::Normal,
                ),
            ]
        }
        Group::Waste => {
            let overdue = refuse.map(|v| v.overdue);
            [
                fig(
                    "Overdue",
                    overdue.map_or_else(none, pct),
                    match overdue {
                        Some(o) if o > 0.25 => Tone::Bad,
                        Some(o) if o > 0.05 => Tone::Warn,
                        Some(_) => Tone::Good,
                        None => Tone::Muted,
                    },
                ),
                fig(
                    "Lorries out",
                    refuse.map_or_else(none, |v| format!("{} / {}", v.lorries.0, v.lorries.1)),
                    Tone::Normal,
                ),
                match refuse {
                    Some(v) if v.landfill.1 > 0.0 => {
                        let share = v.landfill.0 / v.landfill.1;
                        fig(
                            "Landfill full",
                            pct(share),
                            if share >= crate::ui::waste::FILL_WARN {
                                Tone::Bad
                            } else {
                                Tone::Normal
                            },
                        )
                    }
                    Some(v) => fig(
                        "Out of town",
                        crate::ui::waste::tonnes(v.today.exported),
                        if v.today.exported > 0.0 {
                            Tone::Warn
                        } else {
                            Tone::Muted
                        },
                    ),
                    None => fig("Landfill full", none(), Tone::Muted),
                },
            ]
        }
        Group::Education => {
            let g = |n: u32| format::group(n as u64);
            let without = schools.map(|v| v.today.without_place);
            [
                fig(
                    "Places taken",
                    schools.map_or_else(none, |v| {
                        format!("{} / {}", g(v.taken.iter().sum()), g(v.places.iter().sum()))
                    }),
                    Tone::Normal,
                ),
                fig(
                    "Skilled jobs open",
                    schools.map_or_else(none, |v| g(v.open_for_want)),
                    Tone::Normal,
                ),
                fig(
                    "Without a place",
                    without.map_or_else(none, g),
                    match without {
                        Some(n) if n > 0 => Tone::Warn,
                        Some(_) => Tone::Good,
                        None => Tone::Muted,
                    },
                ),
            ]
        }
        Group::Parking => {
            let p = citysim_sim::parking::totals(w);
            let share = |(a, b): (u32, u32)| {
                if b == 0 {
                    "\u{2014}".to_string()
                } else {
                    pct(a as f32 / b as f32)
                }
            };
            [
                fig("Car parks taken", share(p.lot), Tone::Normal),
                fig("Kerbs taken", share(p.kerb), Tone::Normal),
                fig(
                    "Cars out of sight",
                    share((p.away, p.cars)),
                    if p.cars > 0 && p.away * 3 > p.cars {
                        Tone::Warn
                    } else {
                        Tone::Muted
                    },
                ),
            ]
        }
        _ => {
            let s = if g == Group::Power {
                Service::Power
            } else {
                Service::Water
            };
            let n = citysim_sim::services::totals(w, s);
            [
                fig(
                    "Supply",
                    readout::amount_text(s, n.supply + n.stored.min(1.0) * 0.0),
                    Tone::Normal,
                ),
                fig("Demand", readout::amount_text(s, n.demand), Tone::Normal),
                fig(
                    "Going without",
                    format::group(n.short as u64),
                    if n.short > 0 { Tone::Bad } else { Tone::Good },
                ),
            ]
        }
    }
}

/// The figures beside a fire, police or health map's legend.
fn cover_figures(
    sv: citysim_sim::Service,
    v: Option<&citysim_sim::services::CivicView>,
) -> [(&'static str, String); 4] {
    use citysim_sim::Service;
    let Some(v) = v else {
        return [
            ("In cover", "\u{2014}".into()),
            ("", String::new()),
            ("", String::new()),
            ("", String::new()),
        ];
    };
    let i = sv.emergency_index().unwrap_or(0);
    let g = |n: u32| format::group(n as u64);
    let out = format!("{} of {}", v.out[i], v.vehicles[i]);
    match sv {
        Service::Fire => [
            ("In cover", pct(v.covered[i])),
            ("Fire stations", g(v.stations[i])),
            ("Engines out", out),
            ("Fires today", g(v.today.calls[0] as u32)),
        ],
        Service::Police => [
            ("In cover", pct(v.covered[i])),
            ("Police stations", g(v.stations[i])),
            ("Cars out", out),
            ("Break-ins today", g(v.today.calls[1] as u32)),
        ],
        _ => [
            ("In cover", pct(v.covered[i])),
            ("Beds taken", format!("{} of {}", v.beds.0, v.beds.1)),
            ("Ambulances out", out),
            ("Ill at home", g(v.sick)),
        ],
    }
}

/// The figures beside the waste map's legend.
/// The figures beside the education map's legend.
fn school_figures(v: Option<&citysim_sim::services::education::SchoolView>) -> [(&'static str, String); 4] {
    let Some(v) = v else {
        return [
            ("Without a place", "\u{2014}".into()),
            ("", String::new()),
            ("", String::new()),
            ("", String::new()),
        ];
    };
    let g = |n: u32| format::group(n as u64);
    let (taken, places) = (v.taken.iter().sum::<u32>(), v.places.iter().sum::<u32>());
    [
        ("Without a place", g(v.today.without_place)),
        ("Pupils", g(taken)),
        (
            "Places taken",
            if places == 0 {
                "\u{2014}".into()
            } else {
                pct(taken as f32 / places as f32)
            },
        ),
        ("Schools", g(v.schools.iter().sum())),
    ]
}

fn waste_figures(v: Option<&citysim_sim::services::waste::WasteView>) -> [(&'static str, String); 4] {
    use crate::ui::waste::{per_day, tonnes};
    let Some(v) = v else {
        return [
            ("Overdue", "\u{2014}".into()),
            ("", String::new()),
            ("", String::new()),
            ("", String::new()),
        ];
    };
    [
        ("Overdue", pct(v.overdue)),
        ("Put out", per_day(v.made_t_day)),
        ("Lorries out", format!("{} of {}", v.lorries.0, v.lorries.1)),
        (
            "Landfill",
            if v.landfill.1 > 0.0 {
                format!("{} full", pct(v.landfill.0 / v.landfill.1))
            } else if v.today.exported > 0.0 {
                format!("none · {} out", tonnes(v.today.exported))
            } else {
                "none".into()
            },
        ),
    ]
}

/// Plain reading of a demand value (`-1..=1`).
pub fn demand_word(v: f32) -> (&'static str, Color) {
    if v >= 0.5 {
        ("High", t::POSITIVE)
    } else if v >= 0.15 {
        ("Some", t::TEXT)
    } else if v > -0.15 {
        ("None", t::TEXT_MUTED)
    } else {
        ("Surplus", t::WARNING)
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_conditions(
    mut commands: Commands,
    modes: Res<ToolModes>,
    opts: Res<ToolOptions>,
    overlay: Res<OverlayMode>,
    highlight: Res<WorldHighlight>,
    state: Res<ToolState>,
    mut shows: Query<(&ShowWhen, &mut Node)>,
    enables: Query<(Entity, &EnableWhen, Has<Disabled>)>,
) {
    let hovered_junction = matches!(highlight.hovered, Some(WorldTarget::Junction { .. }));
    for (w, mut n) in &mut shows {
        let show = match w {
            ShowWhen::GridMode => modes.road == RoadMode::Grid,
            ShowWhen::ParallelOn => opts.rule(SnapRule::Parallel),
            ShowWhen::TrafficMap => *overlay == OverlayMode::Traffic,
            ShowWhen::ZonesMap => *overlay == OverlayMode::Zones,
            ShowWhen::ParkingMap => *overlay == OverlayMode::Parking,
            ShowWhen::NoMap => *overlay == OverlayMode::None,
            ShowWhen::FieldMap(m) => *overlay == *m,
            ShowWhen::JunctionHovered => hovered_junction,
            ShowWhen::NoJunctionHovered => !hovered_junction,
            ShowWhen::ServiceGroup(g) => opts.service_group == *g,
            ShowWhen::ServiceMap => {
                matches!(*overlay, OverlayMode::Service(s) if citysim_sim::Service::NETWORKED.contains(&s))
            }
            ShowWhen::WasteMap => *overlay == OverlayMode::Service(citysim_sim::Service::Waste),
            ShowWhen::SchoolMap => *overlay == OverlayMode::Service(citysim_sim::Service::Education),
            ShowWhen::CoverMap(None) => matches!(*overlay, OverlayMode::Service(s) if s.is_emergency()),
            ShowWhen::CoverMap(Some(m)) => *overlay == OverlayMode::Service(*m),
        };
        let d = if show { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    for (e, w, disabled) in &enables {
        let on = match w {
            EnableWhen::Frontage => modes.zone == ZoneMode::Frontage,
            EnableWhen::CanUndo => state.can_undo(),
        };
        if on && disabled {
            commands.entity(e).remove::<Disabled>();
        } else if !on && !disabled {
            commands.entity(e).insert(Disabled);
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn update_junction(
    time: Res<Time<Real>>,
    tool: Res<ActiveTool>,
    modes: Res<ToolModes>,
    sim: Res<SimWorld>,
    highlight: Res<WorldHighlight>,
    mut rows: Query<(&JunctionRow, &mut Node)>,
    mut labels: Query<(&TrayLabel, &mut Text, &mut TextColor)>,
    mut age: Local<f32>,
) {
    if !(*tool == ActiveTool::Road && modes.road == RoadMode::Junction) {
        return;
    }
    *age += time.delta_secs();
    if *age < 0.2 && !highlight.is_changed() {
        return;
    }
    *age = 0.0;
    let card = match &highlight.hovered {
        Some(WorldTarget::Junction { node, .. }) => junction_card(&sim.world, *node),
        _ => None,
    };
    let n = card.as_ref().map_or(0, |c| c.rows.len().min(JUNCTION_ROWS));
    for (r, mut node) in &mut rows {
        let d = if r.0 < n { Display::Flex } else { Display::None };
        if node.display != d {
            node.display = d;
        }
    }
    let Some(card) = card else {
        for (l, mut text, _) in &mut labels {
            if matches!(l, TrayLabel::JunctionTitle) && !text.0.is_empty() {
                text.0.clear();
            }
        }
        return;
    };
    for (l, mut text, mut color) in &mut labels {
        let (v, c) = match l {
            TrayLabel::JunctionTitle => (card.title.clone(), t::TEXT),
            TrayLabel::JunctionHint => (card.hint.to_uppercase(), t::TEXT_FAINT),
            TrayLabel::JunctionLabel(i) => match card.rows.get(*i) {
                Some(r) => (r.label.to_uppercase(), t::TEXT_MUTED),
                None => continue,
            },
            TrayLabel::JunctionValue(i) => match card.rows.get(*i) {
                Some(r) => (r.text(), r.color()),
                None => continue,
            },
            _ => continue,
        };
        if text.0 != v {
            text.0 = v;
        }
        color.set_if_neq(TextColor(c));
    }
}

pub(super) type MapsKey = (OverlayMode, u32, u32, [u32; 3], u32, u32, u32, u64);

/// Figures beside the maps legend.
pub(super) const MAP_FIGS: usize = 4;

pub(super) fn update_maps(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    overlay: Res<OverlayMode>,
    (sim, civic, refuse, schools): (
        Res<SimWorld>,
        Res<crate::ui::civic::CivicFigures>,
        Res<crate::ui::waste::WasteFigures>,
        Res<crate::ui::education::EducationFigures>,
    ),
    mut labels: Query<(&TrayLabel, &mut Text)>,
    mut last: Local<Option<MapsKey>>,
    mut smooth: Local<crate::ui::city::Smoothed>,
) {
    if ui.tray != Some(InfoTray::Maps) {
        return;
    }
    smooth.add(sim.world.traffic.stopped_share, time.delta_secs());
    let s = &sim.world.stats;
    let delay = crate::ui::city::delay_stat(&sim.world);
    let key = (
        *overlay,
        (s.avg_speed * 10.0) as u32,
        (s.congestion_share * 1000.0) as u32,
        s.buildings_by_kind,
        s.buildings_mixed,
        (smooth.0 * 100.0) as u32,
        (citysim_sim::traffic::delay_factor(&sim.world) * 100.0) as u32,
        sim.world.services.version
            ^ if overlay.field().is_some() {
                // (The land figures move slowly: a few times a minute.)
                sim.world.time.tick / 200
            } else if matches!(*overlay, OverlayMode::Service(sv) if sv.is_emergency()) {
                // (The town's cover figures refresh twice a second.)
                civic.version.wrapping_mul(0x9e37_79b9)
            } else if *overlay == OverlayMode::Service(citysim_sim::Service::Waste) {
                // (So do the town's refuse figures.)
                refuse.version.wrapping_mul(0x85eb_ca6b)
            } else if *overlay == OverlayMode::Service(citysim_sim::Service::Education) {
                // (And its schooling.)
                schools.version.wrapping_mul(0xc2b2_ae35)
            } else {
                0
            },
    );
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let figs: [(&str, String); MAP_FIGS] = match *overlay {
        OverlayMode::Traffic | OverlayMode::None => [
            (
                "Moving at",
                if s.avg_speed > 0.0 {
                    crate::ui::context::kmh(s.avg_speed)
                } else {
                    "\u{2014}".into()
                },
            ),
            ("Standing", pct(smooth.0)),
            (delay.0, delay.1),
            ("Busy roads", pct(s.congestion_share)),
        ],
        OverlayMode::Transit => {
            let t = &sim.world.transit;
            let (today, yesterday) = (t.today, t.yesterday);
            let rides = if yesterday.boardings > 0 {
                yesterday.boardings
            } else {
                today.boardings
            };
            [
                ("Lines", format::group(t.lines.len() as u64)),
                ("Buses out", format::group(t.buses.values().count() as u64)),
                (
                    "Waiting",
                    format::group(t.stops.values().map(|s| s.queue.len() as u64).sum()),
                ),
                ("Rides a day", format::group(rides as u64)),
            ]
        }
        OverlayMode::Parking => {
            let p = citysim_sim::parking::totals(&sim.world);
            let share = |(a, b): (u32, u32)| {
                if b == 0 {
                    "\u{2014}".to_string()
                } else {
                    pct(a as f32 / b as f32)
                }
            };
            [
                ("Kerbs taken", share(p.kerb)),
                ("Car parks taken", share(p.lot)),
                ("Cars out of sight", share((p.away, p.cars))),
                ("Looking for a space", format::group(p.searching as u64)),
            ]
        }
        OverlayMode::Air | OverlayMode::Noise | OverlayMode::LandValue => {
            let l = citysim_sim::inspect::land_summary(&sim.world);
            match *overlay {
                OverlayMode::Air => [
                    ("In dirty air", pct(l.residents_bad_air)),
                    ("Worst at a home", format!("{:.0}", l.worst_air)),
                    ("In noise", pct(l.residents_noisy)),
                    ("Declining homes", format::group(l.declining_homes as u64)),
                ],
                OverlayMode::Noise => [
                    ("In noise", pct(l.residents_noisy)),
                    ("In dirty air", pct(l.residents_bad_air)),
                    (
                        "Homes' land",
                        format!("${}/m\u{b2}", format::group(l.home_price_m2 as u64)),
                    ),
                    ("Declining homes", format::group(l.declining_homes as u64)),
                ],
                _ => [
                    (
                        "Homes' land",
                        format!("${}/m\u{b2}", format::group(l.home_price_m2 as u64)),
                    ),
                    ("Value", citysim_sim::inspect::value_band(l.home_value).to_string()),
                    ("Declining homes", format::group(l.declining_homes as u64)),
                    ("In dirty air", pct(l.residents_bad_air)),
                ],
            }
        }
        OverlayMode::Service(sv) if sv.is_emergency() => cover_figures(sv, civic.view.as_ref()),
        OverlayMode::Service(citysim_sim::Service::Waste) => waste_figures(refuse.view.as_ref()),
        OverlayMode::Service(citysim_sim::Service::Education) => school_figures(schools.view.as_ref()),
        OverlayMode::Service(sv) => {
            let n = citysim_sim::services::totals(&sim.world, sv);
            [
                ("Supply", readout::amount_text(sv, n.supply)),
                ("Demand", readout::amount_text(sv, n.demand)),
                ("Going without", format::group(n.short as u64)),
                (
                    if sv == citysim_sim::Service::Power {
                        "Bought in"
                    } else {
                        "Stored"
                    },
                    if sv == citysim_sim::Service::Power {
                        readout::amount_text(sv, n.import)
                    } else {
                        format!("{:.0} m³", n.stored)
                    },
                ),
            ]
        }
        OverlayMode::Zones => [
            ("Buildings", format::group(s.buildings as u64)),
            ("Residents", format::group(s.population as u64)),
            ("Jobs", format::group(s.jobs as u64)),
            ("Vacant jobs", format::group(s.vacant_jobs as u64)),
        ],
    };
    for (l, mut text) in &mut labels {
        let v = match l {
            TrayLabel::MapFigure(i, cap) => {
                let (c, v) = &figs[*i];
                if *cap { c.to_uppercase() } else { v.clone() }
            }
            TrayLabel::Wind => {
                let w = citysim_sim::fields::wind(&sim.world);
                format!(
                    "Wind from the {}, {:.0} m/s: smoke drifts {}",
                    compass(w.toward_rad + std::f32::consts::PI),
                    w.speed_mps,
                    compass_word(w.toward_rad)
                )
            }
            TrayLabel::CoverNote => {
                let days = sim.world.services.civic.grace_until.saturating_sub(sim.world.time.tick) as f32
                    / citysim_sim::balance::TICKS_PER_DAY as f32;
                crate::ui::civic::grace_text(days)
                    .unwrap_or_else(|| "By road from the nearest station, slowed by the traffic its runs met.".into())
            }
            TrayLabel::WasteNote => {
                let d = &sim.world.services.waste.today;
                if d.exported > 0.0 {
                    format!(
                        "{} taken out of town today for want of a tip, at {}",
                        crate::ui::waste::tonnes(d.exported),
                        format::money(d.export_cost.round() as i64)
                    )
                } else {
                    "Each building's refuse waits from the last time a lorry emptied its street.".into()
                }
            }
            TrayLabel::SchoolNote => match &schools.view {
                Some(v) if v.today.without_place > 0 => format!(
                    "{} today. A home shows the worse of its two schools.",
                    crate::ui::education::without_text(v.today.without_place)
                ),
                _ => {
                    "A home shows the worse of its primary and secondary school; a college takes the whole town.".into()
                }
            },
            TrayLabel::ZoneCount(z) => {
                let n = match z {
                    Zone::Mixed => s.buildings_mixed,
                    Zone::Houses => s.buildings_houses,
                    Zone::Square => 0,
                    Zone::Residential => s.buildings_by_kind[0],
                    Zone::Commercial => s.buildings_by_kind[1],
                    Zone::Industrial => s.buildings_by_kind[2],
                };
                format!("{} buildings", format::group(n as u64))
            }
            _ => continue,
        };
        if text.0 != v {
            text.0 = v;
        }
    }
}

/// The compass point of a heading in sim axes (the map's +y is south: the
/// camera looks north along -y by default).
fn compass(rad: f32) -> &'static str {
    // Sim +x is east, sim +y is south.
    let deg = (-rad.to_degrees()).rem_euclid(360.0);
    const POINTS: [&str; 16] = [
        "east",
        "east-north-east",
        "north-east",
        "north-north-east",
        "north",
        "north-north-west",
        "north-west",
        "west-north-west",
        "west",
        "west-south-west",
        "south-west",
        "south-south-west",
        "south",
        "south-south-east",
        "south-east",
        "east-south-east",
    ];
    POINTS[((deg / 22.5).round() as usize) % 16]
}

/// "east", "north-east" ... as where something drifts to.
fn compass_word(rad: f32) -> &'static str {
    compass(rad)
}

/// The locks over the catalogue's pictures: shown while the town is smaller than the building's milestone.
pub(super) fn update_locks(sim: Res<SimWorld>, mut locks: Query<(&TrayLock, &mut Node)>) {
    let pop = sim.world.stats.population;
    for (l, mut n) in &mut locks {
        let d = if pop < l.0.spec().unlock {
            Display::Flex
        } else {
            Display::None
        };
        if n.display != d {
            n.display = d;
        }
    }
}

//! The live figures: the header's subtitle, the statistics and people tiles, the note on why people are jobless.

use super::*;

#[allow(clippy::type_complexity)]
pub(super) fn update_header(
    ui: Res<UiState>,
    sim: Res<SimWorld>,
    mut texts: Query<(&HeaderText, &mut Text)>,
    mut last: Local<Option<(Option<CityPage>, u32, u32, u32, u32)>>,
) {
    let Some(page) = ui.window else {
        *last = None;
        return;
    };
    let w = &sim.world;
    let step = ((w.time.hour() * 6.0) as u32).min(143);
    let key = (
        Some(page),
        w.time.day,
        step,
        w.stats.population,
        w.people.stats.households,
    );
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    for (which, mut text) in &mut texts {
        let v = match which {
            HeaderText::Title => page.title().to_uppercase(),
            HeaderText::Subtitle => subtitle(w, page),
            HeaderText::Clock => format!(
                "Live · {} · {:02}:{:02}",
                crate::ui::bar::day_label(w.time.day),
                step / 6,
                step % 6 * 10
            )
            .to_uppercase(),
        };
        if text.0 != v {
            text.0 = v;
        }
    }
}

pub(super) fn subtitle(w: &World, page: CityPage) -> String {
    let name = crate::ui::top::city_name(w.seed);
    match page {
        CityPage::Stats => format!(
            "{name} · {} residents · {} jobs",
            format::group(w.stats.population as u64),
            format::group(w.stats.jobs as u64)
        ),
        CityPage::People => format!(
            "{name} · {} residents in {} households",
            format::group(w.people.stats.population as u64),
            format::group(w.people.stats.households as u64)
        ),
        CityPage::Safety => {
            let c = &w.services.civic;
            let open = c.incidents.len();
            let grace = c.grace_until.saturating_sub(w.time.tick) as f32 / citysim_sim::balance::TICKS_PER_DAY as f32;
            let calls = match open {
                0 => "no calls open".to_string(),
                1 => "1 call open".to_string(),
                n => format!("{n} calls open"),
            };
            if grace > 0.0 {
                format!("{name} · {calls} · neighbours help for {grace:.1} more days")
            } else {
                format!("{name} · {calls}")
            }
        }
        CityPage::Waste => {
            let wst = &w.services.waste;
            let out = wst.rounds.len();
            let lorries = match out {
                0 => "no lorries out".to_string(),
                1 => "1 lorry out on its round".to_string(),
                n => format!("{n} lorries out on rounds"),
            };
            format!(
                "{name} · {lorries} · {} collected today",
                crate::ui::waste::tonnes(wst.today.collected)
            )
        }
        CityPage::Education => {
            let s = &w.services.schools;
            let schools = w
                .buildings
                .values()
                .filter(|b| b.placed.is_some_and(|p| p.facility.school_level().is_some()))
                .count();
            let without = match s.today.without_place {
                0 => String::new(),
                n => format!(" · {n} without a place"),
            };
            format!(
                "{name} · {} pupils in {schools} {}{without}",
                format::group(s.pupils.len() as u64),
                if schools == 1 { "school" } else { "schools" }
            )
        }
        CityPage::Budget if w.economy.history.is_empty() => format!(
            "{name} · {} in the bank · the first day is booked at midnight",
            format::money(w.economy.money)
        ),
        CityPage::Budget => format!(
            "{name} · {} in the bank · {} an hour, settled at midnight",
            format::money(w.economy.money),
            format::signed_money(w.economy.last_day.net() / 24)
        ),
    }
}

/// "+40%": how much longer car trips take than on empty roads.
pub fn delay_stat(w: &World) -> (&'static str, String, Color) {
    let f = citysim_sim::traffic::delay_factor(w);
    let extra = f - 1.0;
    (
        "Trip delay",
        if w.stats.vehicles_on_road == 0 && extra < 0.005 {
            "\u{2014}".into()
        } else {
            format!("+{}", crate::ui::context::pct(extra))
        },
        if extra > 1.0 {
            t::NEGATIVE
        } else if extra > 0.5 {
            t::WARNING
        } else {
            t::TEXT
        },
    )
}

/// Trips made on foot today against all trips started (by car, lift or on
/// foot): yesterday's until today has a few.
pub(super) fn walk_stat(w: &World) -> (&'static str, String, Color) {
    let st = &w.walking.stats;
    let (on_foot, other) = if st.walked_today + st.other_today >= 50 {
        (st.walked_today, st.other_today)
    } else {
        (st.walked_yesterday, st.other_yesterday)
    };
    let all = on_foot + other;
    (
        "Trips on foot today",
        if all == 0 {
            "\u{2014}".into()
        } else {
            format!(
                "{} · {}",
                crate::ui::context::pct(on_foot as f32 / all as f32),
                format::group(on_foot as u64)
            )
        },
        t::TEXT,
    )
}

/// The statistics page's live figures (what the statistics drawer showed).
pub(super) fn stats_tiles(w: &World, standing: f32) -> [(&'static str, String, Color); STATS_TILES] {
    let s = &w.stats;
    let g = |v: u32| format::group(v as u64);
    [
        ("Residents", g(s.population), t::TEXT),
        walk_stat(w),
        ("Workforce", g(s.workforce), t::TEXT),
        ("Employed", g(s.employed), t::TEXT),
        (
            "Jobless",
            g(s.unemployed),
            if s.unemployment > 0.15 { t::NEGATIVE } else { t::TEXT },
        ),
        ("Jobs", g(s.jobs), t::TEXT),
        ("Vacant jobs", g(s.vacant_jobs), t::TEXT),
        (
            "Avg commute",
            crate::ui::bar::commute_text(s.avg_commute_s),
            crate::ui::bar::commute_color(s.avg_commute_s),
        ),
        (
            "Cars · people on foot",
            format!("{} · {}", g(s.vehicles_on_road), g(w.walking.walkers.len() as u32)),
            t::TEXT,
        ),
        (
            "Cars standing",
            crate::ui::context::pct(standing),
            if standing > 0.5 { t::WARNING } else { t::TEXT },
        ),
        delay_stat(w),
        (
            "Homes · shops · industry",
            format!(
                "{} · {} · {}",
                s.buildings_by_kind[0], s.buildings_by_kind[1], s.buildings_by_kind[2]
            ),
            t::TEXT,
        ),
    ]
}

pub(super) fn people_tiles(w: &World) -> [(&'static str, String, Color); PEOPLE_TILES] {
    let st = &w.people.stats;
    let g = |v: u32| format::group(v as u64);
    let h = st.avg_happiness;
    [
        ("Residents", g(st.population), t::TEXT),
        ("Households", g(st.households), t::TEXT),
        (
            "Happiness",
            format!("{} · {}", (h * 100.0).round() as i64, people::mood_word(h)),
            t::mood_color(h),
        ),
        (
            "Unhappy",
            g(st.unhappy),
            if st.unhappy as f32 > st.population as f32 * 0.15 {
                t::WARNING
            } else {
                t::TEXT
            },
        ),
        ("Average savings", format::money(st.avg_money as i64), t::TEXT),
        ("Rent of income", format::percent(st.avg_rent_burden), t::TEXT),
    ]
}

/// The safety page's live figures: cover per service, what is out now, beds, patients at home, damage (the calls
/// open are in the subtitle).
pub(super) fn safety_tiles(v: &citysim_sim::services::CivicView) -> [(&'static str, String, Color); SAFETY_TILES] {
    let cover = |i: usize| {
        (
            format::percent((v.covered[i] * 100.0).round() / 100.0),
            t::tone_color(crate::ui::civic::cover_tone(v.covered[i])),
        )
    };
    let (fire, fire_c) = cover(0);
    let (police, police_c) = cover(1);
    let (health, health_c) = cover(2);
    let vehicles: u32 = v.vehicles.iter().sum();
    let out: u32 = v.out.iter().sum();
    [
        ("Fire cover", fire, fire_c),
        ("Police cover", police, police_c),
        ("Ambulance cover", health, health_c),
        ("Vehicles out", format!("{out} of {vehicles}"), t::TEXT),
        ("Beds taken", format!("{} of {}", v.beds.0, v.beds.1), t::TEXT),
        ("Ill at home", format::group(v.sick as u64), t::TEXT),
        (
            "Damaged · ruins",
            format!("{} · {}", v.damaged, v.ruins),
            if v.damaged + v.ruins > 0 { t::WARNING } else { t::TEXT },
        ),
    ]
}

/// The line under the safety tiles: the grace while it lasts, else today's calls by kind.
pub(super) fn safety_note(v: &citysim_sim::services::CivicView) -> (&'static str, String, Color) {
    if let Some(g) = crate::ui::civic::grace_text(v.grace_days) {
        return ("Grace", g, t::ACCENT_TEXT);
    }
    let parts: Vec<String> = citysim_sim::services::IncidentKind::ALL
        .iter()
        .map(|k| people::kind_count(*k, v.today.calls[k.index()] as u32))
        .collect();
    ("Calls today", parts.join(" · "), t::SLOT_INK)
}

/// The refuse page's live figures: what the town puts out, the share overdue, collected today, the lorries out, how
/// full the landfills are, what went out of town today.
pub(super) fn waste_tiles(v: &citysim_sim::services::waste::WasteView) -> [(&'static str, String, Color); WASTE_TILES] {
    use crate::ui::waste::{per_day, tonnes};
    let overdue_c = if v.overdue > 0.25 {
        t::NEGATIVE
    } else if v.overdue > 0.05 {
        t::WARNING
    } else {
        t::TEXT
    };
    let (held, room) = v.landfill;
    let fill = if room > 0.0 { held / room } else { 0.0 };
    [
        ("Put out", per_day(v.made_t_day), t::TEXT),
        (
            "Overdue",
            format::percent((v.overdue * 100.0).round() / 100.0),
            overdue_c,
        ),
        ("Collected today", tonnes(v.today.collected), t::TEXT),
        (
            "Lorries out",
            format!("{} of {}", v.lorries.0, v.lorries.1),
            if v.lorries.1 == 0 { t::WARNING } else { t::TEXT },
        ),
        (
            "Landfill",
            if room > 0.0 {
                format!("{} full", format::percent((fill * 100.0).round() / 100.0))
            } else {
                "none".into()
            },
            if fill >= crate::ui::waste::FILL_WARN {
                t::NEGATIVE
            } else {
                t::TEXT
            },
        ),
        (
            "Out of town today",
            if v.today.exported > 0.0 {
                format!(
                    "{} · {}",
                    tonnes(v.today.exported),
                    format::money(v.today.export_cost.round() as i64)
                )
            } else {
                "none".into()
            },
            if v.today.exported > 0.0 { t::WARNING } else { t::TEXT },
        ),
    ]
}

/// The line under the refuse tiles: what went where today, or why refuse goes out of town.
pub(super) fn waste_note(w: &World, v: &citysim_sim::services::waste::WasteView) -> (&'static str, String, Color) {
    use crate::ui::waste::tonnes;
    if v.depots == 0 {
        return (
            "No depot",
            "Nobody collects the refuse: it piles up by the buildings. A refuse depot sends lorries on rounds.".into(),
            t::WARNING,
        );
    }
    if v.today.exported > 0.0 {
        let tips = w.buildings.values().any(|b| {
            b.placed.is_some_and(|p| {
                matches!(
                    p.facility,
                    citysim_sim::Facility::Landfill | citysim_sim::Facility::Incinerator
                )
            })
        });
        return (
            "Out of town",
            if tips {
                "The tips have no room left today: lorries drive it to the highway, where a neighbour takes it at a price."
                    .into()
            } else {
                "No landfill or incinerator: lorries drive it to the highway, where a neighbour takes it at a price."
                    .into()
            },
            t::WARNING,
        );
    }
    (
        "Today",
        format!(
            "{} buried · {} burnt · {} sorted again",
            tonnes(v.today.buried),
            tonnes(v.today.burnt),
            tonnes(v.today.recycled)
        ),
        t::SLOT_INK,
    )
}

/// The education page's live figures: pupils, places taken, without a place today, at school today, finished
/// yesterday, the skilled and professional jobs open.
pub(super) fn education_tiles(
    v: &citysim_sim::services::education::SchoolView,
) -> [(&'static str, String, Color); EDUCATION_TILES] {
    let g = |n: u32| format::group(n as u64);
    let (taken, places) = (v.taken.iter().sum::<u32>(), v.places.iter().sum::<u32>());
    let without = v.today.without_place;
    [
        ("Pupils", g(taken), t::TEXT),
        (
            "Places taken",
            format!("{} of {}", g(taken), g(places)),
            if places > 0 && taken >= places {
                t::WARNING
            } else {
                t::TEXT
            },
        ),
        (
            "Without a place",
            g(without),
            if without > 0 { t::WARNING } else { t::TEXT },
        ),
        ("At school today", g(v.today.attended), t::TEXT),
        (
            "Finished yesterday",
            g(v.yesterday.finished.iter().map(|&n| n as u32).sum()),
            t::TEXT,
        ),
        (
            "Skilled jobs open",
            g(v.open_for_want),
            if v.open_for_want > 0 { t::WARNING } else { t::TEXT },
        ),
    ]
}

/// Why people are out of work, with the free jobs and the land for work.
pub(super) fn jobs_note(w: &World) -> (String, Color) {
    use citysim_sim::demand::JoblessReason as R;
    let j = citysim_sim::demand::jobs_view(w);
    let mut parts = vec![format!(
        "{} jobless · {}",
        format::percent((j.rate() * 1000.0).round() / 1000.0),
        j.reason.text()
    )];
    if j.vacancies > 0 {
        parts.push(if j.vacancies_reachable < j.vacancies {
            format!(
                "{} free jobs, {} within reach",
                format::group(j.vacancies as u64),
                format::group(j.vacancies_reachable as u64)
            )
        } else {
            format!("{} free jobs", format::group(j.vacancies as u64))
        });
    }
    if let Some(z) = j.short_of {
        parts.push(format!(
            "short of {} land",
            crate::ui::widgets::zone_name(Some(z)).to_lowercase()
        ));
    }
    let c = match j.reason {
        R::None => t::TEXT_MUTED,
        R::Searching => t::SLOT_INK,
        _ => t::WARNING,
    };
    (parts.join(" · "), c)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_tiles(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    sim: Res<SimWorld>,
    (civic, refuse, schools): (
        Res<crate::ui::civic::CivicFigures>,
        Res<crate::ui::waste::WasteFigures>,
        Res<crate::ui::education::EducationFigures>,
    ),
    mut tiles: Query<(&Tile, &mut Text, &mut TextColor), (Without<JobsNote>, Without<SafetyNote>, Without<PageNote>)>,
    mut note: Query<(&mut Text, &mut TextColor), (With<JobsNote>, Without<SafetyNote>, Without<PageNote>)>,
    mut safety: Query<(&SafetyNote, &mut Text, &mut TextColor), (Without<JobsNote>, Without<PageNote>)>,
    mut page_line: Query<(&PageNote, &mut Text, &mut TextColor), (Without<JobsNote>, Without<SafetyNote>)>,
    mut age: Local<f32>,
    mut smooth: Local<Smoothed>,
) {
    smooth.add(sim.world.traffic.stopped_share, time.delta_secs());
    let Some(page) = ui.window else { return };
    *age += time.delta_secs();
    if *age < 0.3 && !ui.is_changed() {
        return;
    }
    *age = 0.0;
    let w = &sim.world;
    let stats = (page == CityPage::Stats).then(|| stats_tiles(w, smooth.0));
    if page == CityPage::Stats
        && let Ok((mut text, mut color)) = note.single_mut()
    {
        let (v, c) = jobs_note(w);
        if text.0 != v {
            text.0 = v;
        }
        color.set_if_neq(TextColor(c));
    }
    let ppl = (page == CityPage::People).then(|| people_tiles(w));
    let civic_view = civic.view.as_ref().filter(|_| page == CityPage::Safety);
    let safe = civic_view.map(safety_tiles);
    if let Some(v) = civic_view {
        let (cap, text, c) = safety_note(v);
        for (which, mut shown, mut color) in &mut safety {
            let (value, col) = if which.0 {
                (cap.to_uppercase(), t::TEXT_MUTED)
            } else {
                (text.clone(), c)
            };
            if shown.0 != value {
                shown.0 = value;
            }
            color.set_if_neq(TextColor(col));
        }
    }
    let waste_view = refuse.view.as_ref().filter(|_| page == CityPage::Waste);
    let refuse_tiles = waste_view.map(waste_tiles);
    let school_view = schools.view.as_ref().filter(|_| page == CityPage::Education);
    let school_tiles = school_view.map(education_tiles);
    let line = match (waste_view, school_view) {
        (Some(v), _) => Some(waste_note(w, v)),
        (_, Some(v)) => {
            let (cap, text, warn) = people::education_note(w, v, schools.lack.as_ref());
            Some((cap, text, if warn { t::WARNING } else { t::SLOT_INK }))
        }
        _ => None,
    };
    if let Some((cap, text, c)) = line {
        for (which, mut shown, mut color) in &mut page_line {
            if which.0 != page {
                continue;
            }
            let (value, col) = if which.1 {
                (cap.to_uppercase(), t::TEXT_MUTED)
            } else {
                (text.clone(), c)
            };
            if shown.0 != value {
                shown.0 = value;
            }
            color.set_if_neq(TextColor(col));
        }
    }
    for (tile, mut text, mut color) in &mut tiles {
        let row = match tile.0 {
            CityPage::Stats => stats.as_ref().and_then(|s| s.get(tile.1)),
            CityPage::People => ppl.as_ref().and_then(|s| s.get(tile.1)),
            CityPage::Safety => safe.as_ref().and_then(|s| s.get(tile.1)),
            CityPage::Waste => refuse_tiles.as_ref().and_then(|s| s.get(tile.1)),
            CityPage::Education => school_tiles.as_ref().and_then(|s| s.get(tile.1)),
            CityPage::Budget => None,
        };
        let Some((c, v, col)) = row else { continue };
        let (v, col) = if tile.2 {
            (c.to_uppercase(), t::TEXT_MUTED)
        } else {
            (v.clone(), *col)
        };
        if text.0 != v {
            text.0 = v;
        }
        color.set_if_neq(TextColor(col));
    }
}

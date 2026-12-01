//! The charts: day by day from the economy's and the people's history, their axes and colours.

use super::*;

pub(super) fn day_label(d: u32) -> String {
    format!("Day {d}")
}

pub(super) fn axis(first: Option<u32>, n: usize, live: bool) -> (String, String) {
    match first {
        Some(d) if n > 0 => (
            day_label(d),
            if live {
                "Now".into()
            } else {
                day_label(d + n as u32 - 1)
            },
        ),
        _ => (String::new(), String::new()),
    }
}

pub(super) const NO_DAYS: &str = "The first day's figures come at midnight";

/// One chart's data from the economy's day history, plus a live column.
pub(super) fn daily(
    w: &World,
    value: impl Fn(&citysim_sim::DaySummary) -> (Vec<(f32, Color)>, String),
    now: Option<(Vec<(f32, Color)>, String)>,
    top: impl Fn(f32) -> String,
) -> ChartData {
    let h = &w.economy.history;
    let days = &h[h.len().saturating_sub(DAYS)..];
    let mut columns: Vec<Column> = days
        .iter()
        .map(|d| {
            let (parts, value) = value(d);
            Column {
                parts,
                label: day_label(d.day),
                value,
            }
        })
        .collect();
    let live = now.is_some();
    if let Some((parts, value)) = now {
        columns.push(Column {
            parts,
            label: "Now".into(),
            value,
        });
    }
    let max = columns
        .iter()
        .map(|c| c.parts.iter().map(|p| p.0.max(0.0)).sum::<f32>())
        .fold(0.0, f32::max);
    let (first, last) = axis(days.first().map(|d| d.day), days.len(), live);
    ChartData {
        first,
        last,
        top: if max > 0.0 { top(max) } else { String::new() },
        empty: NO_DAYS.into(),
        live_last: live,
        pick: None,
        columns: if days.is_empty() && !live { Vec::new() } else { columns },
    }
}

pub(super) fn people_daily(
    w: &World,
    value: impl Fn(&citysim_sim::PeopleDay) -> (Vec<(f32, Color)>, String),
    top: impl Fn(f32) -> String,
) -> ChartData {
    let h = &w.people.history;
    let days = &h[h.len().saturating_sub(DAYS)..];
    let columns: Vec<Column> = days
        .iter()
        .map(|d| {
            let (parts, value) = value(d);
            Column {
                parts,
                label: day_label(d.day),
                value,
            }
        })
        .collect();
    let max = columns
        .iter()
        .map(|c| c.parts.iter().map(|p| p.0.max(0.0)).sum::<f32>())
        .fold(0.0, f32::max);
    let (first, last) = axis(days.first().map(|d| d.day), days.len(), false);
    ChartData {
        first,
        last,
        top: if max > 0.0 { top(max) } else { String::new() },
        empty: NO_DAYS.into(),
        live_last: false,
        pick: None,
        columns,
    }
}

pub(super) fn group_top(v: f32) -> String {
    format::group(v.round() as u64)
}

/// A commute's column: the accent while fine, amber and red when long.
pub(super) fn commute_bar(secs: f32) -> Color {
    let c = crate::ui::bar::commute_color(secs);
    if c == t::TEXT { t::CHART_SERIES[0] } else { c }
}

pub(super) fn traffic_color(peak_congestion: f32) -> Color {
    if peak_congestion > 0.25 {
        t::NEGATIVE
    } else if peak_congestion > 0.1 {
        t::WARNING
    } else {
        t::POSITIVE
    }
}

/// The data of chart `id` now.
pub fn chart_data(id: u32, w: &World, losses: &[(u32, i64, f32)]) -> ChartData {
    let s = &t::CHART_SERIES;
    let st = &w.stats;
    match id {
        C_POPULATION => daily(
            w,
            |d| {
                (
                    vec![(d.population as f32, s[0])],
                    format!("{} residents", format::group(d.population as u64)),
                )
            },
            Some((
                vec![(st.population as f32, s[0])],
                format!("{} residents", format::group(st.population as u64)),
            )),
            group_top,
        ),
        C_JOBS => daily(
            w,
            |d| {
                let vacant = d.jobs.saturating_sub(d.employed);
                (
                    vec![(d.employed as f32, s[0]), (vacant as f32, s[4])],
                    format!(
                        "{} jobs · {} vacant",
                        format::group(d.jobs as u64),
                        format::group(vacant as u64)
                    ),
                )
            },
            Some((
                vec![
                    (st.jobs.saturating_sub(st.vacant_jobs) as f32, s[0]),
                    (st.vacant_jobs as f32, s[4]),
                ],
                format!(
                    "{} jobs · {} vacant",
                    format::group(st.jobs as u64),
                    format::group(st.vacant_jobs as u64)
                ),
            )),
            group_top,
        ),
        C_MONEY => {
            let col = |m: i64| if m < 0 { t::NEGATIVE } else { s[0] };
            daily(
                w,
                |d| (vec![(d.money as f32, col(d.money))], format::money(d.money)),
                Some((
                    vec![(w.economy.money as f32, col(w.economy.money))],
                    format::money(w.economy.money),
                )),
                |v| format::money(v.round() as i64),
            )
        }
        C_COMMUTE => daily(
            w,
            |d| {
                (
                    vec![(d.avg_commute_s, commute_bar(d.avg_commute_s))],
                    crate::ui::bar::commute_text(d.avg_commute_s),
                )
            },
            Some((
                vec![(st.avg_commute_s, commute_bar(st.avg_commute_s))],
                crate::ui::bar::commute_text(st.avg_commute_s),
            )),
            crate::ui::bar::commute_text,
        ),
        C_TRAFFIC => daily(
            w,
            |d| {
                (
                    vec![(d.peak_vehicles as f32, traffic_color(d.peak_congestion))],
                    format!(
                        "{} cars · {} busy",
                        format::group(d.peak_vehicles as u64),
                        crate::ui::context::pct(d.peak_congestion)
                    ),
                )
            },
            None,
            group_top,
        ),
        C_BUILDINGS => daily(
            w,
            |d| {
                (
                    vec![(d.buildings as f32, s[1])],
                    format!("{} buildings", format::group(d.buildings as u64)),
                )
            },
            Some((
                vec![(st.buildings as f32, s[1])],
                format!("{} buildings", format::group(st.buildings as u64)),
            )),
            group_top,
        ),
        C_STAGES => people_daily(
            w,
            |d| {
                let order = [
                    (LifeStage::Child, s[1]),
                    (LifeStage::Teen, s[2]),
                    (LifeStage::Adult, s[0]),
                    (LifeStage::Senior, s[3]),
                ];
                (
                    order.iter().map(|(k, c)| (d.by_stage[k.index()] as f32, *c)).collect(),
                    format!(
                        "{} · {} children · {} seniors",
                        format::group(d.population as u64),
                        format::group(d.by_stage[LifeStage::Child.index()] as u64),
                        format::group(d.by_stage[LifeStage::Senior.index()] as u64)
                    ),
                )
            },
            group_top,
        ),
        C_HAPPY => people_daily(
            w,
            |d| {
                let h = d.avg_happiness;
                (
                    vec![(h * 100.0, t::mood_color(h))],
                    format!("{} · {}", (h * 100.0).round() as i64, people::mood_word(h)),
                )
            },
            |_| "100".into(),
        )
        .with_top_fixed(100.0),
        C_HOUSEHOLDS => people_daily(
            w,
            |d| {
                let kinds = citysim_sim::HouseholdKind::ALL;
                let cols = [s[1], s[2], s[0], s[3]];
                (
                    kinds
                        .iter()
                        .zip(cols)
                        .map(|(k, c)| (d.by_kind[k.index()] as f32, c))
                        .collect(),
                    format!("{} households", format::group(d.by_kind.iter().sum::<u32>() as u64)),
                )
            },
            group_top,
        ),
        C_HOURS => {
            let by = &w.people.trips_by_hour;
            let hour_now = (w.time.hour() as usize).min(23);
            let groups: [(&[TripPurpose], Color); 5] = [
                (&[TripPurpose::ToWork], s[0]),
                (&[TripPurpose::ToHome], s[1]),
                (&[TripPurpose::Shopping, TripPurpose::Leisure], s[2]),
                (&[TripPurpose::Goods], s[4]),
                (&[TripPurpose::MoveIn, TripPurpose::MoveOut], s[3]),
            ];
            let columns: Vec<Column> = (0..24)
                .map(|hr| {
                    let row = &by[hr];
                    let parts: Vec<(f32, Color)> = if hr <= hour_now {
                        groups
                            .iter()
                            .map(|(ps, c)| (ps.iter().map(|p| row[p.index()]).sum::<u32>() as f32, *c))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let total: f32 = parts.iter().map(|p| p.0).sum();
                    Column {
                        parts,
                        label: format!("{hr:02}:00"),
                        value: if hr <= hour_now {
                            format!("{} trips", format::group(total as u64))
                        } else {
                            "Still to come".into()
                        },
                    }
                })
                .collect();
            let max = columns
                .iter()
                .map(|c| c.parts.iter().map(|p| p.0).sum::<f32>())
                .fold(0.0, f32::max);
            ChartData {
                first: "00:00".into(),
                last: "23:00".into(),
                top: if max > 0.0 { group_top(max) } else { String::new() },
                empty: String::new(),
                live_last: false,
                pick: Some(hour_now),
                columns,
            }
        }
        C_FLOWS => {
            let h = &w.economy.history;
            let days = &h[h.len().saturating_sub(DAYS)..];
            let columns: Vec<Column> = days
                .iter()
                .map(|d| {
                    let b = &d.budget;
                    Column {
                        parts: vec![
                            (b.residential_tax as f32, t::ZONE_RESIDENTIAL),
                            (b.commercial_tax as f32, t::ZONE_COMMERCIAL),
                            (b.industrial_tax as f32, t::ZONE_INDUSTRIAL),
                            (-(b.road_upkeep as f32), s[4]),
                            (-(b.services as f32), s[3]),
                        ],
                        label: day_label(d.day),
                        value: format!(
                            "{} in · {} out · {} net",
                            format::money(d.income),
                            format::money(d.expenses),
                            format::signed_money(d.income - d.expenses)
                        ),
                    }
                })
                .collect();
            let max = columns
                .iter()
                .map(|c| c.parts.iter().map(|p| p.0.max(0.0)).sum::<f32>())
                .fold(0.0, f32::max);
            let (first, last) = axis(days.first().map(|d| d.day), days.len(), false);
            ChartData {
                first,
                last,
                top: if max > 0.0 {
                    format::money(max.round() as i64)
                } else {
                    String::new()
                },
                empty: NO_DAYS.into(),
                live_last: false,
                pick: None,
                columns,
            }
        }
        C_LOSS => {
            let columns: Vec<Column> = losses
                .iter()
                .map(|&(day, lost, per)| Column {
                    parts: vec![(lost as f32, t::WARNING)],
                    label: day_label(day),
                    value: format!(
                        "{} lost · {} a commute",
                        format::money(lost),
                        crate::ui::bar::commute_text(per)
                    ),
                })
                .collect();
            let max = columns.iter().map(|c| c.parts[0].0).fold(0.0, f32::max);
            ChartData {
                first: losses.first().map(|d| day_label(d.0)).unwrap_or_default(),
                last: losses.last().map(|d| day_label(d.0)).unwrap_or_default(),
                top: if max > 0.0 {
                    format::money(max.round() as i64)
                } else {
                    String::new()
                },
                empty: "Booked at each midnight".into(),
                live_last: false,
                pick: None,
                columns,
            }
        }
        _ => ChartData::default(),
    }
}

impl ChartFixed for ChartData {
    fn with_top_fixed(mut self, top: f32) -> Self {
        // An invisible part keeps the scale's top.
        if let Some(c) = self.columns.first_mut() {
            let v: f32 = c.parts.iter().map(|p| p.0).sum();
            if v < top {
                c.parts.push((top - v, Color::NONE));
            }
        }
        self
    }
}

pub(super) trait ChartFixed {
    /// Keep the scale's top at `top` at least (a share out of 100).
    fn with_top_fixed(self, top: f32) -> Self;
}

/// Which charts each page shows.
pub(super) fn charts_of(page: CityPage) -> &'static [u32] {
    match page {
        CityPage::Stats => &[C_POPULATION, C_JOBS, C_MONEY, C_COMMUTE, C_TRAFFIC, C_BUILDINGS],
        CityPage::People => &[C_STAGES, C_HAPPY, C_HOUSEHOLDS, C_HOURS],
        CityPage::Safety | CityPage::Waste | CityPage::Education => &[],
        CityPage::Budget => &[C_FLOWS, C_LOSS],
    }
}

/// Refill the open page's charts when their data or the hovered column
/// changed (checked twice a second; hovering answers at once).
pub(super) fn update_charts(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    sim: Res<SimWorld>,
    losses: Res<LossHistory>,
    mut nodes: ChartNodes,
    mut shown: Local<Vec<(u32, ChartData, Option<usize>)>>,
    mut age: Local<f32>,
) {
    let Some(page) = ui.window else {
        shown.clear();
        return;
    };
    *age += time.delta_secs();
    let ids = charts_of(page);
    let hovers: Vec<Option<usize>> = ids.iter().map(|&id| nodes.hovered(id)).collect();
    let hover_changed = ids
        .iter()
        .zip(&hovers)
        .any(|(id, h)| shown.iter().find(|s| s.0 == *id).is_none_or(|s| s.2 != *h));
    if *age < 0.5 && !hover_changed && !ui.is_changed() {
        return;
    }
    *age = 0.0;
    for (&id, &hover) in ids.iter().zip(&hovers) {
        let data = chart_data(id, &sim.world, &losses.days);
        let same = shown.iter().any(|s| s.0 == id && s.1 == data && s.2 == hover);
        if same {
            continue;
        }
        nodes.fill(id, &data, hover);
        shown.retain(|s| s.0 != id);
        shown.push((id, data, hover));
    }
}

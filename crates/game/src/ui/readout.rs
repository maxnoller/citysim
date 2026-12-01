//! What the tools say at the cursor, as plain data (no colours, no
//! layout): length, angle to the previous piece, tightest bend, price,
//! what the point snapped to, why the simulation refuses, how many zoning
//! cells change. A card, a tooltip or a side panel can show it.

use citysim_sim::{Curve, RoadKind, World, Zone};

use super::format;
use super::fsnap::{Snapped, turn_deg};
use super::shapes::tightest;
use super::tools::{Pending, ToolPlan};
use crate::shared::{BulldozeMode, RoadMode, SnapTarget, ZoneMode};

/// How a line should read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Accent,
    Good,
    Warn,
    Bad,
}

/// What a line says, where a layout treats it apart: the cursor tag puts the length and the tightest bend into its
/// title and the price beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    Plain,
    /// The length of what is drawn or removed.
    Length,
    /// The tightest bend's radius.
    Bend,
    /// What it costs (`detail`: the upkeep).
    Price,
}

/// One label / value line ("" label: the value is a plain sentence). `detail` is a second part of the value, shown
/// after it ("212 m · this piece 40 m"); a short form shows the value alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub label: String,
    pub value: String,
    pub detail: Option<String>,
    pub tone: Tone,
    pub role: Role,
}

impl Line {
    pub fn new(label: impl Into<String>, value: impl Into<String>, tone: Tone) -> Line {
        Line {
            label: label.into(),
            value: value.into(),
            detail: None,
            tone,
            role: Role::Plain,
        }
    }

    pub fn text(value: impl Into<String>, tone: Tone) -> Line {
        Line::new("", value, tone)
    }

    /// The same line with a role.
    pub fn role(self, role: Role) -> Line {
        Line { role, ..self }
    }

    /// The same line with a second part.
    pub fn detail(self, detail: impl Into<String>) -> Line {
        Line {
            detail: Some(detail.into()),
            ..self
        }
    }
}

/// Which symbol goes with a readout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Road,
    Curve,
    Grid,
    Upgrade,
    Zone(Option<Zone>),
    Bulldoze,
    Place(citysim_sim::Facility),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Readout {
    pub symbol: Symbol,
    pub title: String,
    /// The action would be refused.
    pub refused: bool,
    pub lines: Vec<Line>,
    pub hint: String,
}

pub fn kind_name(k: RoadKind) -> &'static str {
    match k {
        RoadKind::Street => "Street",
        RoadKind::Avenue => "Avenue",
        RoadKind::Highway => "Highway",
        RoadKind::Narrow => "Narrow street",
        RoadKind::Pedestrian => "Pedestrian street",
        RoadKind::Ramp => "Ramp",
    }
}

pub fn metres(m: f32) -> String {
    if m >= 1000.0 {
        format!("{:.2} km", m / 1000.0)
    } else {
        format!("{} m", m.round() as i64)
    }
}

/// Price and daily upkeep.
fn price_line(cost: i64, upkeep_per_day: f64) -> Line {
    let up = upkeep_per_day.round() as i64;
    let price = if cost > 0 { format::money(cost) } else { "free".into() };
    let line = Line::new("Price", price, Tone::Normal).role(Role::Price);
    if up > 0 {
        line.detail(format!("upkeep {}/day", format::money(up)))
    } else {
        line
    }
}

/// A demolition this large in one action gets a stronger warning: more
/// than this many buildings, or more people (residents and jobs).
pub const LARGE_LOSS_BUILDINGS: usize = 10;
pub const LARGE_LOSS_PEOPLE: usize = 100;

/// Roundabouts a road plan leaves too little room, one line each: "Medium
/// roundabout becomes small (less room)", "Small roundabout goes (no room)".
pub fn ring_lines(changes: &[citysim_sim::command::RoundaboutChange]) -> Vec<Line> {
    changes
        .iter()
        .filter_map(|c| {
            let before = c.before?;
            let name = |s: citysim_sim::RoundaboutSize| {
                let n = s.name();
                let mut ch = n.chars();
                ch.next()
                    .map_or(String::new(), |f| f.to_uppercase().collect::<String>() + ch.as_str())
            };
            Some(match c.after {
                Some(after) => Line::text(
                    format!("{} roundabout becomes {} (less room)", name(before), after.name()),
                    Tone::Warn,
                ),
                None => Line::text(format!("{} roundabout goes (no room left)", name(before)), Tone::Bad),
            })
        })
        .collect()
}

pub fn large_loss(buildings: usize, people: usize) -> bool {
    buildings > LARGE_LOSS_BUILDINGS || people > LARGE_LOSS_PEOPLE
}

/// What taking these buildings down means, in the readout's words, on one
/// line: "Demolishes 3 homes, 11 residents · $6", "2 homes, 1 shop · 23
/// residents, 6 jobs"; for a large loss a warning line too. `cost`: what the demolition adds to a
/// road's price (shown with the buildings when not zero).
pub fn loss_lines(world: &World, ids: &[citysim_sim::BuildingId], cost: Option<i64>) -> Vec<Line> {
    let mut lines = Vec::new();
    if ids.is_empty() {
        return lines;
    }
    let mut kinds = [0u32; 3];
    let (mut residents, mut jobs) = (0u32, 0u32);
    for b in ids.iter().filter_map(|b| world.buildings.get(*b)) {
        // A town-centre building counts as a home and a shop.
        let i = match b.zone {
            Zone::Residential | Zone::Mixed | Zone::Houses | Zone::Square => 0,
            Zone::Commercial => 1,
            Zone::Industrial => 2,
        };
        kinds[i] += 1;
        residents += b.residents();
        jobs += b.uses.workers();
    }
    let words: Vec<String> = [("home", "homes"), ("shop", "shops"), ("works", "works")]
        .iter()
        .zip(kinds)
        .filter(|(_, n)| *n > 0)
        .map(|((one, many), n)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect();
    let mut who = Vec::new();
    if residents > 0 {
        who.push(format!(
            "{} {}",
            format::group(residents as u64),
            if residents == 1 { "resident" } else { "residents" }
        ));
    }
    if jobs > 0 {
        who.push(format!(
            "{} {}",
            format::group(jobs as u64),
            if jobs == 1 { "job" } else { "jobs" }
        ));
    }
    // "3 homes, 11 residents", "2 homes, 1 shop · 23 residents, 6 jobs".
    let mut value = words.join(", ");
    if !who.is_empty() {
        value.push_str(if words.len() == 1 && who.len() == 1 {
            ", "
        } else {
            " · "
        });
        value.push_str(&who.join(", "));
    }
    if let Some(c) = cost.filter(|&c| c > 0) {
        value = format!("{value} · {}", format::money(c));
    }
    lines.push(Line::new("Demolishes", value, Tone::Warn));
    let people = (residents + jobs) as usize;
    if large_loss(ids.len(), people) {
        lines.push(Line::text(
            format!(
                "Large demolition: {} buildings, {} people lose home or job",
                ids.len(),
                format::group(people as u64)
            ),
            Tone::Bad,
        ));
    }
    lines
}

/// "turns 30° left" (sim axes: positive = right).
pub fn turn_words(deg: f32) -> String {
    let a = deg.abs().round() as i64;
    if a == 0 {
        "straight on".into()
    } else if a == 180 {
        "turns back".into()
    } else {
        format!("turns {a}° {}", if deg > 0.0 { "right" } else { "left" })
    }
}

/// What the live point snapped to, in the player's words.
pub fn snap_words(s: &Snapped, suspended: bool) -> Option<String> {
    if suspended {
        return Some("Snapping off (Alt)".into());
    }
    let has = |t: SnapTarget| s.matched.contains(&t);
    let mut parts: Vec<String> = Vec::new();
    match s.target {
        SnapTarget::Node => parts.push("joins the road end / junction".into()),
        SnapTarget::Road => parts.push("makes a junction on the road".into()),
        SnapTarget::Extension => parts.push("continues a road's line".into()),
        SnapTarget::Perpendicular => parts.push("straight on / at right angles".into()),
        SnapTarget::Parallel => parts.push(match s.spacing_m {
            Some(m) => {
                let rows = super::fsnap::rows_between(m);
                let n = rows.round() as i32;
                if (rows - n as f32).abs() < 0.01 && n >= 2 {
                    // Whole rows of lots between the kerbs, back to back.
                    let lots = if n % 2 == 0 {
                        format!("2 × {} rows of lots", n / 2)
                    } else {
                        format!("{n} rows of lots")
                    };
                    format!("parallel, {} from the road · {lots}", metres(m))
                } else {
                    format!("parallel, {} from the road", metres(m))
                }
            }
            None => "parallel to the road".into(),
        }),
        SnapTarget::Angle => parts.push("15° step".into()),
        SnapTarget::Grid => parts.push("lined up with the lots".into()),
        SnapTarget::Length | SnapTarget::None => {}
    }
    if s.target != SnapTarget::Road && has(SnapTarget::Road) {
        parts.push("on the road".into());
    }
    if s.target != SnapTarget::Extension && has(SnapTarget::Extension) {
        parts.push("on a road's line".into());
    }
    if s.target != SnapTarget::Perpendicular && has(SnapTarget::Perpendicular) {
        parts.push("right angle".into());
    }
    if has(SnapTarget::Length) {
        parts.push("whole cells".into());
    }
    if parts.is_empty() {
        return None;
    }
    let mut out = parts.join(" · ");
    if let Some(f) = out.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    Some(out)
}

/// The road tool: what the road being drawn would be.
pub fn road(
    world: &World,
    mode: RoadMode,
    plan: &ToolPlan,
    live: Option<&Snapped>,
    start_road_dir: Option<[f32; 2]>,
    suspended: bool,
) -> Option<Readout> {
    let Pending::Road { curves, kind, grid, .. } = &plan.pending else {
        return None;
    };
    let mut lines = Vec::new();
    let symbol = match mode {
        RoadMode::Curve | RoadMode::Continuous => Symbol::Curve,
        RoadMode::Grid => Symbol::Grid,
        _ => Symbol::Road,
    };
    let what = match mode {
        RoadMode::Straight => "straight",
        RoadMode::Curve => "curve",
        RoadMode::Continuous => "continuous",
        _ => "",
    };
    let title = match grid {
        Some(g) => format!("{} grid · {} x {} blocks", kind_name(*kind), g.nu, g.nv.max(1)),
        None if curves.len() > 1 => format!("{} · {what} · {} pieces", kind_name(*kind), curves.len()),
        None => format!("{} · {what}", kind_name(*kind)),
    };
    let total: f32 = curves.iter().map(Curve::length).sum();
    if let Some(g) = grid {
        lines.push(Line::new(
            "Size",
            format!("{} x {}", metres(g.width_m()), metres(g.depth_m())),
            Tone::Normal,
        ));
        lines.push(Line::new("Streets", format!("{} of road", metres(total)), Tone::Normal));
    } else {
        let mut length = Line::new("Length", metres(total), Tone::Normal).role(Role::Length);
        if curves.len() > 1
            && let Some(last) = curves.last()
        {
            length = length.detail(format!("this piece {}", metres(last.length())));
        }
        lines.push(length);
        // Angle to the previous piece, or to the road it starts from.
        let angle = match curves.as_slice() {
            [.., a, b] => Some(turn_words(turn_deg(a.end_dir(), b.start_dir()))),
            [only] => leaving_angle(world, plan, only, start_road_dir),
            _ => None,
        };
        if let Some(a) = angle {
            lines.push(Line::new("Angle", a, Tone::Normal));
        }
        if let Some((_, _, r, _)) = tightest(curves) {
            let min = kind.min_radius_m();
            let tone = if r < min {
                Tone::Bad
            } else if r < min * 1.5 {
                Tone::Warn
            } else {
                Tone::Normal
            };
            lines.push(
                Line::new("Tightest bend", format!("radius {}", metres(r)), tone)
                    .role(Role::Bend)
                    .detail(format!("needs {}", metres(min))),
            );
        }
    }
    let error = plan.error();
    if error.is_some() {
        // Nothing is built: what it would cost as drawn.
        let cost = (total as f64 * kind.cost_per_m()).round() as i64;
        lines.push(Line::new(
            "Price",
            format!("about {} if it could be built", format::money(cost)),
            Tone::Muted,
        ));
    } else {
        let upkeep = plan.eval.length_m as f64 * kind.upkeep_per_m();
        lines.push(price_line(plan.eval.cost, upkeep));
    }
    // The grown buildings in the road's way go with it; those with only
    // their yard in the way stay on a shorter lot (nothing goes or shrinks
    // while a piece is refused).
    lines.extend(loss_lines(world, &plan.eval.doomed(), Some(demolition_cost(plan))));
    let n = plan.eval.doomed_lots().len();
    if n > 0 {
        let what = if n == 1 {
            "1 garden, the house stays".to_string()
        } else {
            format!("{n} gardens, the houses stay")
        };
        lines.push(Line::new("Shortens", what, Tone::Accent));
    }
    lines.extend(ring_lines(&plan.eval.rings()));
    if let Some(s) = live.and_then(|s| snap_words(s, suspended)) {
        lines.push(Line::text(s, Tone::Accent));
    }
    if let Some(e) = error {
        lines.push(Line::text(super::context::error_text_in(world, e), Tone::Bad));
    }
    let hint = match mode {
        RoadMode::Grid => "Click a corner, the width, then the length · [ ] block size · Esc".to_string(),
        RoadMode::Curve => "Click start, corner, end · Enter or double-click builds · Backspace · Esc".to_string(),
        _ => "Click to add points · Enter or double-click builds · Backspace · Esc".to_string(),
    };
    Some(Readout {
        symbol,
        title,
        refused: error.is_some(),
        lines,
        hint,
    })
}

/// The angle between a single piece and the road it leaves, as the simulation builds it: the checked plan's first
/// new piece (which may start from a road's end a little off the click, #84), else the drawn one. `None` when the
/// piece simply runs on along that road.
fn leaving_angle(world: &World, plan: &ToolPlan, drawn: &Curve, start_road_dir: Option<[f32; 2]>) -> Option<String> {
    let built = plan
        .pieces
        .iter()
        .find(|(_, change)| *change == citysim_sim::command::PieceChange::New)
        .map(|(c, _)| *c);
    let (piece, road) = match built {
        Some(c) => {
            let road = super::fsnap::on_net(world, c.start(), 0.5, 0.3)
                .and_then(|on| super::fsnap::direction_at(world, on, None));
            (c, road)
        }
        None => (*drawn, start_road_dir),
    };
    let deg = turn_deg(road?, piece.start_dir()).abs();
    let deg = if deg > 90.0 { 180.0 - deg } else { deg };
    let shown = deg.round() as i64;
    (shown > 0).then(|| format!("{shown}° to the road it leaves"))
}

/// What the plan's demolitions add to its price.
fn demolition_cost(plan: &ToolPlan) -> i64 {
    plan.eval
        .steps
        .iter()
        .filter_map(|s| s.result.as_ref().ok())
        .map(|p| p.demolition_cost)
        .sum()
}

/// The road tool before the first point: what a click would start.
pub fn road_idle(mode: RoadMode, kind: RoadKind, live: Option<&Snapped>, block_m: f32) -> Readout {
    let (symbol, title, hint) = match mode {
        RoadMode::Curve => (
            Symbol::Curve,
            format!("{} · curve", kind_name(kind)),
            "Click the start, the corner where the directions meet, then the end",
        ),
        RoadMode::Continuous => (
            Symbol::Curve,
            format!("{} · continuous", kind_name(kind)),
            "Click along the way: each piece leaves the last one smoothly",
        ),
        RoadMode::Grid => (
            Symbol::Grid,
            format!("{} grid · blocks of {}", kind_name(kind), metres(block_m)),
            "Click a corner, then the width, then the length",
        ),
        _ => (
            Symbol::Road,
            format!("{} · straight", kind_name(kind)),
            "Click (or drag) from point to point; Enter builds",
        ),
    };
    let mut lines = vec![Line::new(
        "Price",
        format!(
            "{} per 8 m · upkeep {}/day",
            format::money(kind.cost_per_cell()),
            format::money(kind.upkeep_per_cell())
        ),
        Tone::Muted,
    )];
    if let Some(s) = live.and_then(|s| snap_words(s, false)) {
        lines.push(Line::text(s, Tone::Accent));
    }
    Readout {
        symbol,
        title,
        refused: false,
        lines,
        hint: hint.into(),
    }
}

/// The upgrade mode.
pub fn upgrade(world: &World, plan: &ToolPlan, dragging: bool) -> Option<Readout> {
    let Pending::Upgrade { kind, hint, ops, .. } = &plan.pending else {
        return None;
    };
    let mut lines = Vec::new();
    let error = plan.error();
    if let Some(h) = hint {
        lines.push(Line::text(*h, Tone::Muted));
    } else {
        let len: f32 = ops
            .iter()
            .filter_map(|o| match o {
                super::plan::Op::Kind(c, _) => Some(c.length()),
                _ => None,
            })
            .sum();
        lines.push(Line::new("Length", metres(len), Tone::Normal).role(Role::Length));
        lines.push(price_line(plan.eval.cost, len as f64 * kind.upkeep_per_m()));
        // What the change does to the daily bill (the other kind is what
        // is there now).
        let other = if *kind == RoadKind::Avenue {
            RoadKind::Street
        } else {
            RoadKind::Avenue
        };
        let delta = (len as f64 * (kind.upkeep_per_m() - other.upkeep_per_m())).round() as i64;
        if delta != 0 && len > 0.0 {
            lines.push(Line::text(
                format!("{}/day upkeep against now", format::signed_money(delta)),
                Tone::Muted,
            ));
        }
        lines.extend(loss_lines(world, &plan.eval.doomed(), Some(demolition_cost(plan))));
        lines.extend(ring_lines(&plan.eval.rings()));
        if let Some(e) = error {
            lines.push(Line::text(super::context::error_text_in(world, e), Tone::Bad));
        }
    }
    let title = if *kind == RoadKind::Avenue {
        "Upgrade to avenue"
    } else {
        "Change to street"
    };
    Some(Readout {
        symbol: Symbol::Upgrade,
        title: title.into(),
        refused: error.is_some(),
        lines,
        hint: if dragging {
            "Release to change this part".into()
        } else {
            "Click for the stretch between junctions · drag along it for a part".into()
        },
    })
}

/// Zoning modes: how many cells change.
pub fn zone(plan: &ToolPlan, mode: ZoneMode, dragging: bool) -> Option<Readout> {
    let Pending::Zone { zone, hint, .. } = &plan.pending else {
        return None;
    };
    let name = super::widgets::zone_name(*zone);
    let title = match zone {
        Some(_) => format!("Zone {}", name.to_lowercase()),
        None => "Remove zoning".into(),
    };
    let mut lines = Vec::new();
    let n = plan.eval.zone_cells().len();
    if let Some(h) = hint {
        lines.push(Line::text(*h, Tone::Muted));
    } else if n == 0 {
        lines.push(Line::text(
            if zone.is_some() {
                "Already zoned, built on or not beside a road"
            } else {
                "Nothing zoned here"
            },
            Tone::Muted,
        ));
    } else {
        let what = if zone.is_some() { "zoned" } else { "unzoned" };
        lines.push(Line::new(
            "Cells",
            format!("{} {what} · free", format::group(n as u64)),
            Tone::Normal,
        ));
    }
    let hint = match mode {
        ZoneMode::Paint if dragging => "Release to zone what you painted",
        ZoneMode::Paint => "Drag over the lots to paint them",
        ZoneMode::Frontage => "Click a side of a road · drag along it for a part",
        ZoneMode::Fill => "Click to fill the land around the cursor",
        ZoneMode::Marquee => "Drag a rectangle along the lots",
    };
    Some(Readout {
        symbol: Symbol::Zone(*zone),
        title,
        refused: false,
        lines,
        hint: hint.into(),
    })
}

/// The bulldozer: what a click removes, what it costs, what it saves, and
/// who it affects (the cursor card is the tool's only readout).
/// The placing tool's card: the building, its price, its upkeep, what it
/// provides and needs, or why it can't stand there.
pub fn place(plan: &ToolPlan, world: &World) -> Option<Readout> {
    let Pending::Place { facility, hint, .. } = &plan.pending else {
        return None;
    };
    let spec = facility.spec();
    let mut lines = Vec::new();
    if let Some(h) = hint {
        lines.push(Line::text(*h, Tone::Muted));
    }
    lines.push(Line::new("Price", format::money(spec.price), Tone::Accent).role(Role::Price));
    lines.push(Line::new(
        "Upkeep",
        format!("{}/day", format::money(spec.upkeep)),
        Tone::Muted,
    ));
    if let Some((s, amount)) = spec.provides {
        let what = match *facility {
            citysim_sim::Facility::CarPark | citysim_sim::Facility::Garage => {
                let n = facility_spaces(*facility);
                format!("{n} spaces")
            }
            citysim_sim::Facility::WaterTower => format!("stores {:.0} m³", spec.store),
            citysim_sim::Facility::WindTurbine | citysim_sim::Facility::SolarField => {
                format!("up to {}", amount_text(s, amount))
            }
            _ => amount_text(s, amount),
        };
        lines.push(Line::new(s.name(), what, Tone::Good));
    }
    for (label, what) in super::waste::place_lines(spec)
        .into_iter()
        .chain(super::education::place_lines(spec))
    {
        lines.push(Line::new(label, what, Tone::Good));
    }
    for &(s, amount) in spec.needs {
        lines.push(Line::new(
            "Needs",
            format!("{} {}", amount_text(s, amount), s.name().to_lowercase()),
            Tone::Muted,
        ));
    }
    if spec.fuel_per_unit > 0.0 {
        lines.push(Line::new(
            "Fuel",
            format!("{}/MWh made", format::money(spec.fuel_per_unit.round() as i64)),
            Tone::Muted,
        ));
    }
    if let Some(e) = plan.error() {
        lines.push(Line::text(super::context::error_text_in(world, e), Tone::Bad));
    }
    Some(Readout {
        symbol: Symbol::Place(*facility),
        title: spec.name.into(),
        refused: plan.error().is_some(),
        lines,
        hint: "Click: place · R: turn to the next road side · Esc".into(),
    })
}

/// An amount of a service in its unit ("12 MW", "180 m³/h").
pub fn amount_text(s: citysim_sim::Service, amount: f32) -> String {
    match s {
        citysim_sim::Service::Power if amount < 1.0 => format!("{:.0} kW", amount * 1000.0),
        citysim_sim::Service::Power => format!("{amount:.1} MW").replace(".0 MW", " MW"),
        citysim_sim::Service::Water | citysim_sim::Service::Sewage => format!("{amount:.0} m³/h"),
        citysim_sim::Service::Parking => format!("{amount:.0} spaces"),
        citysim_sim::Service::Fire | citysim_sim::Service::Police | citysim_sim::Service::Health => {
            format!("{amount:.0} vehicles")
        }
        citysim_sim::Service::Waste => format!("{amount:.0} lorries"),
        citysim_sim::Service::Education => format!("{amount:.0} places"),
    }
}

/// The spaces a car park or garage holds (its lot's rows on every deck).
pub fn facility_spaces(f: citysim_sim::Facility) -> u32 {
    let spec = f.spec();
    let (w, d) = (
        spec.size[0] as f32 * citysim_sim::CELL_SIZE,
        spec.size[1] as f32 * citysim_sim::CELL_SIZE,
    );
    let per_row = ((w - 1.0) / citysim_sim::balance::LOT_BAY_W_M).floor() as u32;
    let mut rows = 0;
    let mut z = 1.0;
    let mut k = 0;
    while z + citysim_sim::balance::LOT_ROW_M <= d - 0.5 {
        rows += 1;
        z += citysim_sim::balance::LOT_ROW_M;
        if k % 2 == 0 {
            z += citysim_sim::balance::LOT_AISLE_M;
        }
        k += 1;
    }
    per_row * rows * spec.storeys.max(1) as u32
}

pub fn bulldoze(plan: &ToolPlan, world: &World, mode: BulldozeMode) -> Option<Readout> {
    let Pending::Bulldoze { hint, building, .. } = &plan.pending else {
        return None;
    };
    let mut lines = Vec::new();
    let removed = plan.eval.removed();
    let road: f32 = removed.iter().map(|(c, _)| c.length()).sum();
    let upkeep: f64 = removed.iter().map(|(c, k)| c.length() as f64 * k.upkeep_per_m()).sum();
    let houses = plan.eval.doomed();
    if let Some(h) = hint {
        lines.push(Line::text(*h, Tone::Muted));
    }
    if road > 0.0 {
        // "Length" joins the card's title ("Demolish road · 120 m").
        lines.push(Line::new("Length", metres(road), Tone::Normal).role(Role::Length));
    }
    lines.extend(loss_lines(world, &houses, None));
    lines.extend(ring_lines(&plan.eval.rings()));
    if hint.is_none() && road == 0.0 && houses.is_empty() && plan.error().is_none() {
        lines.push(Line::text("Nothing to remove here", Tone::Muted));
    }
    if road > 0.0 || !houses.is_empty() {
        let price = if plan.eval.cost > 0 {
            format::money(plan.eval.cost)
        } else {
            "Free".into()
        };
        lines.push(
            Line::new("Price", price, Tone::Accent)
                .role(Role::Price)
                .detail("no refund"),
        );
    }
    if upkeep >= 0.5 {
        lines.push(Line::new(
            "Upkeep saved",
            format!("{}/day", format::money(upkeep.round() as i64)),
            Tone::Good,
        ));
    }
    if let Some(e) = plan.error() {
        lines.push(Line::text(super::context::error_text_in(world, e), Tone::Bad));
    }
    let title = match (building.is_some(), mode) {
        (true, _) => "Demolish building",
        (false, BulldozeMode::Road) => "Demolish road",
        (false, BulldozeMode::Area) => "Demolish area",
    };
    Some(Readout {
        symbol: Symbol::Bulldoze,
        title: title.into(),
        refused: plan.error().is_some(),
        lines,
        hint: match mode {
            BulldozeMode::Road => "Click: a stretch or a building · drag along a road: a part · Tab: area",
            BulldozeMode::Area => "Drag a rectangle over roads and buildings · Tab: road or building",
        }
        .into(),
    })
}

/// One big figure of a build tray: caption, value, tone.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    pub caption: &'static str,
    pub value: String,
    pub tone: Tone,
}

impl Figure {
    fn new(caption: &'static str, value: impl Into<String>, tone: Tone) -> Figure {
        Figure {
            caption,
            value: value.into(),
            tone,
        }
    }
}

const DASH: &str = "\u{2014}";

/// The three live figures of the road tray (length, tightest radius, cost;
/// a grid's size and blocks; an upgrade's upkeep).
pub fn road_figures(mode: RoadMode, plan: &ToolPlan) -> [Figure; 3] {
    let refused = plan.error().is_some();
    let cost_tone = if refused { Tone::Bad } else { Tone::Accent };
    match &plan.pending {
        Pending::Road { curves, kind, grid, .. } => {
            let total: f32 = curves.iter().map(Curve::length).sum();
            let cost = if refused {
                (total as f64 * kind.cost_per_m()).round() as i64
            } else {
                plan.eval.cost
            };
            if let Some(g) = grid {
                return [
                    Figure::new(
                        "Size",
                        format!("{}x{}", g.width_m().round() as i64, g.depth_m().round() as i64),
                        Tone::Normal,
                    ),
                    Figure::new("Blocks", format!("{}x{}", g.nu, g.nv.max(1)), Tone::Normal),
                    Figure::new("Cost", format::money(cost), cost_tone),
                ];
            }
            let radius = match tightest(curves) {
                Some((_, _, r, _)) => {
                    let tone = if r < kind.min_radius_m() {
                        Tone::Bad
                    } else {
                        Tone::Normal
                    };
                    Figure::new("Radius", metres(r), tone)
                }
                None if total > 0.0 => Figure::new("Radius", "straight", Tone::Muted),
                None => Figure::new("Radius", DASH, Tone::Muted),
            };
            [
                Figure::new(
                    "Length",
                    if total > 0.0 { metres(total) } else { DASH.into() },
                    Tone::Normal,
                ),
                radius,
                Figure::new(
                    "Cost",
                    if total > 0.0 { format::money(cost) } else { DASH.into() },
                    cost_tone,
                ),
            ]
        }
        Pending::Upgrade { ops, kind, .. } => {
            let len: f32 = ops
                .iter()
                .filter_map(|o| match o {
                    super::plan::Op::Kind(c, _) => Some(c.length()),
                    _ => None,
                })
                .sum();
            let up = (len as f64 * kind.upkeep_per_m()).round() as i64;
            [
                Figure::new(
                    "Length",
                    if len > 0.0 { metres(len) } else { DASH.into() },
                    Tone::Normal,
                ),
                Figure::new(
                    "Upkeep",
                    if len > 0.0 {
                        format!("{}/d", format::money(up))
                    } else {
                        DASH.into()
                    },
                    Tone::Normal,
                ),
                Figure::new(
                    "Cost",
                    if len > 0.0 {
                        format::money(plan.eval.cost)
                    } else {
                        DASH.into()
                    },
                    cost_tone,
                ),
            ]
        }
        _ => {
            let _ = mode;
            [
                Figure::new("Length", DASH, Tone::Muted),
                Figure::new("Radius", DASH, Tone::Muted),
                Figure::new("Cost", DASH, Tone::Muted),
            ]
        }
    }
}

/// The zone tray's figures: cells, area, price.
pub fn zone_figures(plan: &ToolPlan) -> [Figure; 3] {
    let n = match &plan.pending {
        Pending::Zone { .. } => plan.eval.zone_cells().len(),
        _ => 0,
    };
    let cell = citysim_sim::CELL_SIZE * citysim_sim::CELL_SIZE;
    [
        Figure::new(
            "Cells",
            if n > 0 { format::group(n as u64) } else { DASH.into() },
            Tone::Normal,
        ),
        Figure::new(
            "Area",
            if n > 0 {
                format!("{} m²", format::group((n as f32 * cell) as u64))
            } else {
                DASH.into()
            },
            Tone::Normal,
        ),
        Figure::new("Cost", "Free", Tone::Good),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_read_naturally() {
        assert_eq!(turn_words(0.2), "straight on");
        assert_eq!(turn_words(30.4), "turns 30° right");
        assert_eq!(turn_words(-90.0), "turns 90° left");
        assert_eq!(metres(1234.0), "1.23 km");
        assert_eq!(metres(64.4), "64 m");
    }

    #[test]
    fn snap_words_name_every_rule_that_agrees() {
        let s = Snapped {
            point: [0.0, 0.0],
            target: SnapTarget::Perpendicular,
            matched: vec![SnapTarget::Perpendicular, SnapTarget::Extension, SnapTarget::Length],
            guides: Vec::new(),
            on: None,
            spacing_m: None,
        };
        assert_eq!(
            snap_words(&s, false).unwrap(),
            "Straight on / at right angles · on a road's line · whole cells"
        );
        assert_eq!(snap_words(&s, true).unwrap(), "Snapping off (Alt)");
    }
}

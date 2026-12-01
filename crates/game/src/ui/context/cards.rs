//! The cards: what the active tool would do, and what the pointer is over (a person on foot, a car, a building, a
//! road, a junction).

use super::*;

/// A card showing a readout.
pub fn readout_card(r: &Readout) -> Card {
    let (glyph, color) = match r.symbol {
        Symbol::Road => (icon::ROAD, t::ACCENT),
        Symbol::Curve => (icon::SPLINE, t::ACCENT),
        Symbol::Grid => (icon::GRID, t::ACCENT),
        Symbol::Upgrade => (icon::ROUTE, t::ACCENT),
        Symbol::Zone(z) => (zone_icon(z), t::zone_color(z)),
        Symbol::Bulldoze => (icon::BULLDOZE, t::NEGATIVE),
        Symbol::Place(f) if f.spec().group == citysim_sim::services::Group::Waste => {
            (icon::facility(f), t::service_color(citysim_sim::Service::Waste))
        }
        Symbol::Place(f) => (
            icon::facility(f),
            f.spec().provides.map_or(t::ACCENT, |p| t::service_color(p.0)),
        ),
    };
    let mut card = Card::new(glyph, color);
    card.title = r.title.clone();
    if r.refused {
        card.refused = true;
        card.color = t::NEGATIVE;
    }
    card.rows = r.lines.iter().map(Row::of).collect();
    card.rows.truncate(MAX_ROWS);
    card.hint = r.hint.clone();
    card
}

/// Card for the current tool and what it points at; `None` hides it.
pub fn tool_card(
    tool: ActiveTool,
    modes: ToolModes,
    kind: RoadChoice,
    state: &ToolState,
    opts: &ToolOptions,
    world: &World,
    hovered: Option<&WorldTarget>,
) -> Option<Card> {
    let plan = &state.plan;
    let dragging = state.press.is_some_and(|p| p.moved);
    match tool {
        ActiveTool::Inspect => inspect_card(world, hovered?),
        ActiveTool::Road if modes.road == RoadMode::Junction => {
            let Some(WorldTarget::Junction { node, .. }) = hovered else {
                state.cursor.filter(|_| state.on_map)?;
                let mut card = Card::new(icon::WAYPOINTS, t::ACCENT);
                card.title = "Junctions".into();
                card.rows
                    .push(Row::line("Point at a junction, or where two roads join", Tone::Muted));
                card.hint = "Lights or priority signs are chosen automatically".into();
                return Some(card);
            };
            // A roundabout size picked: what that ring would be here.
            if let Some(size) = opts.ring_brush {
                let mut card = Card::new(icon::WAYPOINTS, t::ACCENT);
                let ways = world.roads.nodes.get(*node).map_or(0, |n| n.segments.len());
                card.title = format!("{} · {ways} ways", ring_name(size));
                let now = junction::junction(world, *node).and_then(|j| j.ring);
                if let Some(now) = now {
                    card.rows.push(Row::new("Now", ring_name(now), Tone::Muted));
                }
                match state
                    .ring_preview
                    .as_ref()
                    .filter(|p| p.0.node == *node && p.0.size == size)
                {
                    Some((_, Ok(p))) => {
                        card.rows.push(Row {
                            role: Role::Price,
                            ..Row::new("Price", format::money(p.cost), Tone::Normal)
                        });
                        card.rows.push(Row::new(
                            "Upkeep",
                            format!("{} a day", format::money(size.upkeep_per_day())),
                            Tone::Muted,
                        ));
                        // The land it takes, as a road clearing its way says it.
                        for l in readout::loss_lines(world, &p.buildings, Some(p.demolition_cost)) {
                            card.rows.push(Row::of(&l));
                        }
                        card.hint = "Click: build it · Ctrl+Z: undo".into();
                    }
                    Some((_, Err(e))) => {
                        card.refused = true;
                        card.color = t::NEGATIVE;
                        card.rows.push(Row::line(error_text(e), Tone::Bad));
                        card.hint = "Pick another size, or another junction".into();
                    }
                    None => {}
                }
                card.rows.truncate(MAX_ROWS);
                return Some(card);
            }
            // The tray shows the phases and queues; the tag stays short.
            let mut card = junction_card(world, *node)?;
            card.rows.truncate(1);
            if junction::junction(world, *node).is_some_and(|j| j.ring.is_some()) {
                let s = opts
                    .junction_brush
                    .map_or("an ordinary junction".to_string(), |b| setting_name(b).to_lowercase());
                card.hint = format!("Click: back to {s}");
                return Some(card);
            }
            let setting = junction::junction(world, *node).map(|j| j.setting).unwrap_or_default();
            card.hint = format!(
                "Click: switch to {}",
                setting_name(next_setting(setting)).to_lowercase()
            );
            Some(card)
        }
        ActiveTool::Road if modes.road == RoadMode::Upgrade => {
            state.cursor.filter(|_| state.on_map || state.busy())?;
            readout::upgrade(world, plan, dragging).map(|r| readout_card(&r))
        }
        ActiveTool::Road => {
            let live = state.live.as_ref();
            if state.draft.is_empty() {
                state.cursor.filter(|_| state.on_map)?;
                let k = crate::ui::tools::road_kind(kind);
                let mut card = readout_card(&readout::road_idle(modes.road, k, live, opts.block_m()));
                if world.economy.money < k.cost_per_cell() {
                    card.rows.push(Row::line(
                        format!("You have {}", format::money(world.economy.money)),
                        Tone::Bad,
                    ));
                }
                return Some(card);
            }
            let start = state
                .draft
                .pieces
                .first()
                .map(|c| c.start())
                .or(state.draft.points.first().copied());
            let start_dir = start
                .and_then(|p| fsnap::on_net(world, p, 0.5, 0.3))
                .and_then(|on| fsnap::direction_at(world, on, None));
            readout::road(world, modes.road, plan, live, start_dir, state.snap_off).map(|r| readout_card(&r))
        }
        ActiveTool::Zone(_) => {
            state.cursor.filter(|_| state.on_map || state.busy())?;
            readout::zone(plan, modes.zone, dragging).map(|r| readout_card(&r))
        }
        ActiveTool::Bulldoze => {
            state.cursor.filter(|_| state.on_map || state.busy())?;
            readout::bulldoze(plan, world, modes.bulldoze).map(|r| readout_card(&r))
        }
        ActiveTool::Place(_) => {
            state.cursor.filter(|_| state.on_map)?;
            readout::place(plan, world).map(|r| readout_card(&r))
        }
        ActiveTool::Line => {
            state.cursor.filter(|_| state.on_map)?;
            Some(line_tool_card(world, state, opts))
        }
        ActiveTool::Track => {
            state.cursor.filter(|_| state.on_map)?;
            Some(track_tool_card(state, opts))
        }
    }
}

/// Seconds as travel time ("1 min 40 s").
fn secs_text(s: f32) -> String {
    crate::ui::people::travel((s.max(0.0) * citysim_sim::TICKS_PER_SECOND as f32) as u64)
}

/// The track tool's card: how much track the way laid would be and what it costs, or why not.
fn track_tool_card(state: &crate::ui::tools::ToolState, opts: &ToolOptions) -> Card {
    use citysim_sim::transit::TrackKind;
    let mut card = Card::new(icon::TRACK, t::ACCENT);
    card.title = match opts.track_kind {
        Some(TrackKind::Reserved) => "Track · reserved strip on avenues".into(),
        Some(TrackKind::Street) => "Track in the street".into(),
        None => "Lift track".into(),
    };
    let plan = &state.plan;
    let preview = plan
        .eval
        .steps
        .first()
        .and_then(|s| s.result.as_ref().ok())
        .and_then(|p| p.line.as_ref());
    match (plan.error(), preview) {
        (Some(e), _) if state.line.points.len() >= 2 => {
            card.refused = true;
            card.rows.push(Row::line(error_text(e), Tone::Bad));
        }
        (_, Some(p)) => {
            card.headline = format!("{:.2} km of roads", p.length_m / 1000.0);
            card.rows.push(Row {
                role: Role::Price,
                ..Row::new("Price", format::money(plan.eval.cost), Tone::Normal)
            });
        }
        _ => {}
    }
    card.hint = if state.line.points.is_empty() {
        "Click on the roads where the track starts".into()
    } else {
        "Click: the track follows the roads there · Enter: lay it · Backspace, Esc".into()
    };
    card
}

/// The line tool's card: what the line would be (stops, length, a round, vehicles, price) or why not.
fn line_tool_card(world: &World, state: &crate::ui::tools::ToolState, opts: &ToolOptions) -> Card {
    let editing = state.line.line.and_then(|l| world.transit.lines.get(l));
    let tram = editing.map_or(opts.line_tram, |l| l.fleet.is_tram());
    let mut card = Card::new(if tram { icon::TRAIN } else { icon::BUS }, t::ACCENT);
    card.title = match editing {
        Some(l) => format!("Line {} · new route", l.number),
        None if tram => "New tram line".into(),
        None => "New bus line".into(),
    };
    let plan = &state.plan;
    let preview = plan
        .eval
        .steps
        .first()
        .and_then(|s| s.result.as_ref().ok())
        .and_then(|p| p.line.as_ref());
    match (plan.error(), preview) {
        (Some(e), _) if state.line.points.len() >= 2 => {
            card.refused = true;
            card.rows.push(Row::line(error_text(e), Tone::Bad));
        }
        (_, Some(p)) => {
            card.headline = format!("{} stops · {:.1} km", p.stops.len(), p.length_m / 1000.0);
            card.rows.push(Row::new("A round", secs_text(p.cycle_s), Tone::Normal));
            if p.vehicles > 0 {
                card.rows.push(Row::new(
                    if tram { "Trams" } else { "Buses" },
                    format!(
                        "{} · one every {}",
                        p.vehicles,
                        secs_text(p.cycle_s / p.vehicles as f32)
                    ),
                    Tone::Normal,
                ));
            }
            card.rows.push(Row {
                role: Role::Price,
                ..Row::new("Price", format::money(plan.eval.cost), Tone::Normal)
            });
        }
        _ => {}
    }
    card.hint = if state.line.points.is_empty() {
        "Click on the roads for the stops · Shift: a point to pass".into()
    } else {
        "Click: a stop · on a stop: take it out · Enter: done · Backspace, Esc".into()
    };
    card
}

/// A stop: its name, the lines calling, people waiting, the next buses.
pub(super) fn stop_card(world: &World, id: citysim_sim::StopId) -> Option<Card> {
    let v = citysim_sim::transit::stop_view(world, id)?;
    let mut card = Card::new(icon::SIGNPOST, t::ACCENT);
    card.title = v.name.clone();
    card.headline = v
        .lines
        .iter()
        .map(|l| format!("Line {}", l.1))
        .collect::<Vec<_>>()
        .join(" · ");
    card.rows.push(Row::new(
        "Waiting",
        format::group((v.waiting[0] + v.waiting[1]) as u64),
        Tone::Normal,
    ));
    for (n, _, eta) in v.next.iter().take(2) {
        card.rows.push(Row::new(
            format!("Line {n}"),
            format!("in {}", secs_text(*eta)),
            Tone::Muted,
        ));
    }
    card.hint = "Click to see the stop".into();
    Some(card)
}

pub(super) fn zone_slot(z: Zone) -> usize {
    match z {
        Zone::Residential => 0,
        Zone::Commercial => 1,
        Zone::Industrial => 2,
        Zone::Mixed => 3,
        Zone::Houses => 4,
        Zone::Square => 0,
    }
}

/// Inspect card for a thing in the world.
pub fn inspect_card(world: &World, target: &WorldTarget) -> Option<Card> {
    match target {
        WorldTarget::Building(id) => building_card(world, *id, world.buildings.get(*id)?),
        WorldTarget::Road(stretch) => road_card(world, &stretch.segments),
        WorldTarget::Junction { node, .. } => junction_card(world, *node),
        WorldTarget::Vehicle(v) => vehicle_card(world, *v),
        WorldTarget::Walker(c) => walker_card(world, *c),
        WorldTarget::Stop(s) => stop_card(world, *s),
        WorldTarget::Line(_) => None,
    }
}

/// A home's band on the education map as a card row ("Schools · a school with room within reach"); `None` for
/// anything but a building with homes.
pub(super) fn school_row(world: &World, target: &WorldTarget) -> Option<Row> {
    let WorldTarget::Building(id) = target else { return None };
    let b = world.buildings.get(*id)?;
    if b.is_placed() || !b.has_homes() {
        return None;
    }
    let band = crate::shared::school_band(world, *id);
    let (_, what) = crate::ui::education::band_words(band);
    let tone = match band {
        crate::shared::SchoolBand::Place => Tone::Good,
        crate::shared::SchoolBand::Full => Tone::Warn,
        crate::shared::SchoolBand::Beyond => Tone::Bad,
        crate::shared::SchoolBand::NoSchool => Tone::Muted,
    };
    Some(Row::new("Schools", what, tone))
}

/// A person walking on the map: who, why, from where to where, how far.
pub(super) fn walker_card(world: &World, id: citysim_sim::CitizenId) -> Option<Card> {
    let (_, w) = citysim_sim::walk::walker_of(world, id)?;
    let t = citysim_sim::inspect::citizen(world, id)?.trip?;
    let mut card = Card::new(icon::USER, t::ACCENT);
    card.title = format!("{} · on foot", crate::ui::people::name(world, id));
    card.rows.push(Row::new(
        "Walking",
        crate::ui::people::trip_word(world, id, &t).to_string(),
        Tone::Normal,
    ));
    if let Some(from) = w.from {
        card.rows.push(Row::new(
            "From",
            crate::ui::people::building_name(world, from),
            Tone::Muted,
        ));
    }
    card.rows.push(Row::new(
        "To",
        crate::ui::people::building_name(world, w.to),
        Tone::Normal,
    ));
    card.rows.push(Row::new(
        "Still to go",
        crate::ui::readout::metres(w.left_m()),
        Tone::Muted,
    ));
    if !w.party.is_empty() {
        let n = w.party.len();
        card.rows.push(Row::new(
            "With",
            if n == 1 {
                "a child".to_string()
            } else {
                format!("{n} children")
            },
            Tone::Muted,
        ));
    }
    card.hint = if w.state == citysim_sim::walk::WalkState::Waiting {
        "Waiting to cross · click to follow".into()
    } else {
        "Click to follow".into()
    };
    Some(card)
}

/// A car or truck: who is in it and where it goes.
pub(super) fn vehicle_card(world: &World, id: citysim_sim::VehicleId) -> Option<Card> {
    let v = world.vehicles.get(id)?;
    let (title, lines) = crate::ui::people::vehicle_lines(world, id)?;
    let truck = world
        .traffic
        .trips
        .get(id)
        .is_some_and(|t| t.purpose == citysim_sim::TripPurpose::Goods)
        || v.class == citysim_sim::VehicleClass::RefuseLorry;
    let mut card = Card::new(if truck { icon::TRUCK } else { icon::CAR }, t::ACCENT);
    card.title = title;
    for l in lines.iter().take(MAX_ROWS - 1) {
        card.rows.push(Row::of(l));
    }
    card.rows.push(Row::new("Speed", kmh(v.speed), Tone::Muted));
    card.hint = "Click to see who is in it".into();
    Some(card)
}

pub(super) fn building_card(world: &World, id: BuildingId, b: &Building) -> Option<Card> {
    if let Some(v) = citysim_sim::services::facility_view(world, id) {
        let spec = v.spec;
        let refuse = spec.group == citysim_sim::services::Group::Waste;
        let color = if refuse {
            t::service_color(citysim_sim::Service::Waste)
        } else {
            spec.provides.map_or(t::ACCENT, |p| t::service_color(p.0))
        };
        let mut card = Card::new(icon::facility(v.placed.facility), color);
        card.title = spec.name.into();
        if refuse && let Some((share, rows)) = refuse_rows(world, id, &v) {
            card.bar = Some((share.clamp(0.0, 1.0), color));
            card.rows.extend(rows);
            card.rows.push(Row::new(
                "Upkeep",
                format!("{}/day · {}% funded", format::money(v.upkeep), v.placed.funding),
                Tone::Muted,
            ));
            for sv in v.lack.services() {
                card.rows.push(Row::line(
                    format!("No {}: it stands idle", sv.name().to_lowercase()),
                    Tone::Bad,
                ));
            }
            card.hint = "Click: its panel and budget".into();
            return Some(card);
        }
        if let Some(level) = v.placed.facility.school_level() {
            use citysim_sim::services::education;
            let (taken, places) = (education::taken(world, id), education::places(world, id));
            card.bar = Some(((taken as f32 / places.max(1) as f32).clamp(0.0, 1.0), color));
            card.rows
                .push(Row::new("Places", format!("{taken} / {places} taken"), Tone::Normal));
            card.rows.push(Row::new(
                "Pupils",
                format!("{} at school now", crate::ui::people::pupils_in(world, id)),
                Tone::Normal,
            ));
            card.rows.push(Row::new(
                "Ages",
                format!(
                    "{} · {}",
                    crate::ui::education::ages_text(level),
                    crate::ui::education::catchment_text(v.placed.facility)
                ),
                Tone::Muted,
            ));
            card.rows.push(Row::new(
                "Upkeep",
                format!("{}/day · {}% funded", format::money(v.upkeep), v.placed.funding),
                Tone::Muted,
            ));
            for sv in v.lack.services() {
                card.rows.push(Row::line(
                    format!("No {}: it stands idle", sv.name().to_lowercase()),
                    Tone::Bad,
                ));
            }
            card.hint = "Click: its pupils and budget".into();
            return Some(card);
        }
        let (used, of) = if v.placed.facility.is_parking() {
            (v.spaces.0 as f32, v.spaces.1 as f32)
        } else if spec.store > 0.0 {
            (v.stored, spec.store)
        } else {
            (v.output.used, v.capacity)
        };
        card.bar = Some(((used / of.max(1e-3)).clamp(0.0, 1.0), color));
        if let Some((s, _)) = spec.provides {
            let text = if v.placed.facility.is_parking() {
                format!("{} / {} spaces", v.spaces.0, v.spaces.1)
            } else if spec.store > 0.0 {
                format!("{:.0} / {:.0} m³", v.stored, spec.store)
            } else {
                format!(
                    "{} / {}",
                    readout::amount_text(s, v.output.used),
                    readout::amount_text(s, v.capacity)
                )
            };
            card.rows.push(Row::new(s.name(), text, Tone::Normal));
        }
        card.rows.push(Row::new(
            "Upkeep",
            format!("{}/day · {}% funded", format::money(v.upkeep), v.placed.funding),
            Tone::Muted,
        ));
        for sv in v.lack.services() {
            card.rows.push(Row::line(
                format!("No {}: it stands idle", sv.name().to_lowercase()),
                Tone::Bad,
            ));
        }
        card.hint = "Click: its budget".into();
        return Some(card);
    }
    let lack = world.services.lack(id);
    let zone = Some(b.zone);
    let mut card = Card::new(zone_icon(zone), t::zone_color(zone));
    let what = crate::ui::people::uses_title(&b.uses);
    let max_level = balance::MAX_LEVEL[zone_slot(b.zone)];
    card.title = format!("{what} · level {} of {max_level}", b.level);
    let of = |a: u32, b: u32| format!("{} / {}", format::group(a as u64), format::group(b as u64));
    let capacity: u32 = b.uses.iter().map(|u| u.capacity).sum();
    let fill = if capacity > 0 {
        b.uses.occupants() as f32 / capacity as f32
    } else {
        0.0
    };
    card.bar = Some((fill, card.color));
    if b.has_homes() {
        card.rows.push(Row::new(
            "Residents",
            of(b.residents(), b.home_capacity()),
            Tone::Normal,
        ));
        let (mut homes, mut jobless) = (0usize, 0usize);
        for h in world.households.values().filter(|h| h.home == id) {
            homes += 1;
            jobless += h.job.is_none() as usize;
        }
        if homes > 0 {
            // One worker per household (the sim's workforce).
            card.rows.push(Row::new(
                "Households",
                match jobless {
                    0 => format!("{} · all employed", format::group(homes as u64)),
                    n if n == homes => format!("{} · none employed", format::group(homes as u64)),
                    n => format!(
                        "{} · {} employed",
                        format::group(homes as u64),
                        format::group((homes - n) as u64)
                    ),
                },
                if jobless > 0 { Tone::Warn } else { Tone::Normal },
            ));
        }
        card.hint = "Residents drive to work and to the shops".into();
    }
    if b.has_jobs() {
        card.rows
            .push(Row::new("Workers", of(b.uses.workers(), b.uses.jobs()), Tone::Normal));
        let open = b.uses.jobs().saturating_sub(b.uses.workers());
        card.rows.push(Row::new(
            "Open jobs",
            format::group(open as u64),
            if open > 0 { Tone::Normal } else { Tone::Muted },
        ));
        card.hint = if b.makes_goods() {
            "Workers come in; trucks deliver goods to shops".into()
        } else if b.has_homes() {
            "Shops below, flats above: residents shop downstairs".into()
        } else {
            "Workers come in; residents come to shop".into()
        };
    }
    // Deep lots: the sim folds the second row into the lot of the building
    // that fronts the road.
    let (w, h) = b.size();
    if w * h > 1 {
        let side = match b.facing {
            citysim_sim::Facing::PlusX => "east",
            citysim_sim::Facing::PlusY => "south",
            citysim_sim::Facing::MinusX => "west",
            citysim_sim::Facing::MinusY => "north",
        };
        let deep = if w == h { "large lot" } else { "deep lot" };
        card.rows.push(Row::new(
            "Lot",
            format!("{w} x {h} cells · {deep}, faces {side}"),
            Tone::Muted,
        ));
    }
    // What it goes without (city services).
    for sv in lack.services() {
        let what = match sv {
            citysim_sim::Service::Power => "No power",
            citysim_sim::Service::Water => "No water",
            citysim_sim::Service::Sewage => "Sewage backing up",
            _ => continue,
        };
        card.rows.insert(0, Row::line(what, Tone::Bad));
    }
    if lack.dirty_water() {
        card.rows
            .push(Row::line("Unsafe water: drawn downstream of sewage", Tone::Warn));
    }
    // Refuse, only once it is overdue (the panel always says it).
    let days = citysim_sim::services::waste::days_waiting(world, id);
    if crate::shared::waste_band(days) == crate::shared::WasteBand::Overdue && !b.uses.is_empty() {
        card.rows.push(Row::line(
            format!("Refuse waits {}", crate::ui::waste::days_text(days)),
            Tone::Warn,
        ));
    }
    // At-risk state, from the sim's own bookkeeping (`world.growth`).
    let meta = world.growth.meta.get(id).copied().unwrap_or_default();
    let now = world.time.tick;
    if let Some(since) = meta.unreachable_since {
        card.rows.push(Row::line("Cut off from the road network", Tone::Bad));
        card.rows.push(Row::line(
            format!(
                "Abandoned in ~{} unless reconnected",
                hours_text(abandon_in_ticks(since, now))
            ),
            Tone::Bad,
        ));
    }
    if b.uses.empty() {
        let who = if b.has_homes() { "residents" } else { "workers" };
        let young = now.saturating_sub(b.created_tick) < balance::TICKS_PER_DAY as u64;
        if young {
            card.rows
                .push(Row::line(format!("New · waiting for {who}"), Tone::Muted));
        } else {
            // Counted at midnight; abandoned at the midnight that reaches
            // `ABANDON_EMPTY_DAYS`.
            let left = balance::ABANDON_EMPTY_DAYS.saturating_sub(meta.empty_days).max(1);
            card.rows.push(Row::line(
                if left == 1 {
                    format!("No {who} · abandoned at midnight if still empty")
                } else {
                    format!("No {who} · abandoned after {left} more empty midnights")
                },
                Tone::Warn,
            ));
        }
    }
    // Its own parking (a driveway, a car park).
    let (used, all) = citysim_sim::parking::lot_use(world, id);
    if all > 0 {
        let b = Band::of(used as f32 / all as f32);
        let what = if all == 1 { "Driveway" } else { "Car park" };
        card.rows
            .push(Row::new(what, format!("{used} of {all} spaces taken"), b.tone()));
    }
    if card.rows.iter().any(|r| r.tone == Tone::Bad) {
        card.color = t::NEGATIVE;
        card.glyph = icon::ALERT;
    }
    card.rows.truncate(MAX_ROWS);
    Some(card)
}

/// A stretch of road (its segments) with live traffic numbers.
pub(super) fn road_card(world: &World, ids: &[citysim_sim::SegmentId]) -> Option<Card> {
    let roads = &world.roads;
    let segs: Vec<&RoadSegment> = ids.iter().filter_map(|&s| roads.segments.get(s)).collect();
    if segs.is_empty() {
        return None;
    }
    let highway = segs.iter().any(|s| s.kind == RoadKind::Highway);
    let worst = segs.iter().map(|s| s.congestion()).fold(0.0f32, f32::max);
    let band = Band::of(worst);
    let mut card = Card::new(icon::ROAD, band.color());
    let avenue = segs.iter().any(|s| s.kind == RoadKind::Avenue);
    let length: f32 = segs.iter().map(|s| s.length).sum();
    card.title = match (highway, avenue) {
        (true, _) => "Highway".into(),
        (false, true) => "Avenue".into(),
        _ => "Street".into(),
    };
    if !highway {
        let lanes = if avenue { "2 lanes each way" } else { "1 lane each way" };
        card.headline = format!("{lanes} · {}", readout::metres(length));
    }
    let verdict = match band {
        Band::Free => "Free flow",
        Band::Busy => "Busy",
        Band::Jammed => "Jammed",
    };
    card.rows.push(Row::new("Traffic", verdict, band.tone()));
    card.bar = Some((worst, band.color()));
    // Cars per lane right now, per segment and direction (kerb lane first).
    let mut lane_cars: std::collections::HashMap<(citysim_sim::SegmentId, bool), [u32; 4]> = Default::default();
    for v in world.vehicles.values() {
        if let Some(sid) = v.segment.filter(|s| ids.contains(s)) {
            lane_cars.entry((sid, v.forward)).or_default()[(v.lane as usize).min(3)] += 1;
        }
    }
    let dir_row = |name: &str, s: &RoadSegment, forward: bool| {
        let d = RoadSegment::dir(forward);
        let c = s.congestion_in(forward);
        let b = Band::of(c);
        // "30 cars, room for 26 · jammed"; on two lanes "(12 + 18)" after
        // the count, kerb lane first.
        let n = s.load[d].round() as u64;
        let mut count = format!("{} {}", format::group(n), if n == 1 { "car" } else { "cars" });
        let lanes = s.lane_count() as usize;
        if lanes > 1 {
            let id = ids.iter().copied().find(|&i| roads.segments.get(i) == Some(s));
            let per = id
                .and_then(|i| lane_cars.get(&(i, forward)).copied())
                .unwrap_or_default();
            let parts: Vec<String> = (0..lanes.min(4)).map(|l| per[l].to_string()).collect();
            count = format!("{count} ({})", parts.join(" + "));
        }
        let value = format!(
            "{count}, room for {} · {}",
            format::group(s.capacity[d].floor().max(1.0) as u64),
            b.word()
        );
        Row::new(name, value, b.tone())
    };
    // Both directions of the busiest piece of the stretch.
    if let Some(s) = segs
        .iter()
        .copied()
        .max_by(|a, b| a.congestion().total_cmp(&b.congestion()))
    {
        let (pa, pb) = (roads.node_pos(s.a), roads.node_pos(s.b));
        let busiest = if segs.len() > 1 { " (busiest part)" } else { "" };
        card.rows
            .push(dir_row(&format!("{}{busiest}", heading_name(pa, pb)), s, true));
        card.rows.push(dir_row(heading_name(pb, pa), s, false));
    }
    // Kerb parking along the stretch: spaces taken of all.
    let (used, all) = ids.iter().fold((0, 0), |(u, a), &s| {
        let (x, y) = citysim_sim::parking::segment_use(world, s);
        (u + x, a + y)
    });
    if all > 0 {
        let b = Band::of(used as f32 / all as f32);
        card.rows.push(Row::new(
            "Kerb parking",
            format!("{used} of {all} spaces taken"),
            b.tone(),
        ));
    }
    // Cars on these segments right now (the sim's per-direction loads are
    // vehicle counts) and how fast they actually go.
    let (mut n, mut speed) = (0u32, 0.0f32);
    for v in world.vehicles.values() {
        if v.segment.is_some_and(|s| ids.contains(&s)) {
            n += 1;
            speed += v.speed;
        }
    }
    card.rows.push(Row::new(
        "Cars on it now",
        if n > 0 {
            format!("{} · avg {}", format::group(n as u64), kmh(speed / n as f32))
        } else {
            "none".into()
        },
        Tone::Normal,
    ));
    let limit = segs.iter().map(|s| s.speed_limit).fold(0.0f32, f32::max);
    card.hint = match band {
        Band::Free if avenue => format!(
            "Speed limit {} · upkeep {}/cell a day",
            kmh(limit),
            format::money(RoadKind::Avenue.upkeep_per_cell())
        ),
        Band::Free => format!("Speed limit {}", kmh(limit)),
        Band::Busy => format!("Cars slow down here · limit {}", kmh(limit)),
        Band::Jammed => format!(
            "Over {} full: cars crawl (~{}) · add a route",
            pct(CONGESTION_JAM),
            kmh(JAM_CRAWL_MPS)
        ),
    };
    card.rows.truncate(MAX_ROWS);
    Some(card)
}

/// Card for the junction at node `n`: control, signal phases, and the
/// aspect and queue of every approach.
pub fn junction_card(world: &World, n: citysim_sim::NodeId) -> Option<Card> {
    let view = junction::junction_view(world, n)?;
    let state = junction::junction(world, n)?;
    let signal = view.control == JunctionControl::Signal;
    let mut card = Card::new(icon::WAYPOINTS, if signal { t::WARNING } else { t::ACCENT });
    card.title = match state.ring {
        Some(r) => ring_name(r),
        None if signal => "Traffic lights".into(),
        None => "Priority junction".into(),
    };
    card.headline = format!("{} ways", view.approaches.len());
    card.rows.push(Row::new(
        "Control",
        match (state.ring, view.setting) {
            (Some(r), _) => format!(
                "Give way to the ring · {} m across",
                (r.dims().outer_r * 2.0).round() as i64
            ),
            (None, JunctionSetting::Auto) => format!("{} · automatic", control_name(view.control)),
            _ => format!("{} · set by you", control_name(view.control)),
        },
        Tone::Normal,
    ));
    if let (Some(plan), Some((cur, stage))) = (&state.plan, view.phase) {
        let names: Vec<String> = plan
            .phases
            .iter()
            .map(|p| {
                let arms: Vec<&str> = p
                    .arms
                    .iter()
                    .filter_map(|&a| state.arms.get(a as usize).map(|arm| compass_letter(arm.dir)))
                    .collect();
                format!("{}{}", arms.join("+"), if p.left_only { " left" } else { "" })
            })
            .collect();
        let now = names.get(cur as usize).cloned().unwrap_or_default();
        let stage = match stage {
            SignalStage::Green => "green",
            SignalStage::Yellow => "yellow",
            SignalStage::AllRed => "all red",
        };
        card.rows.push(Row::new(
            format!("Phase {} of {}", cur as usize + 1, names.len()),
            format!("{now} {stage}"),
            Tone::Normal,
        ));
        card.rows.push(Row::new("Cycle", names.join(" › "), Tone::Muted));
    }
    for (i, a) in view.approaches.iter().enumerate() {
        let from = state.arms.get(i).map(|arm| compass(arm.dir)).unwrap_or("?");
        let queue = if a.queue > 0 {
            format!("{} waiting", a.queue)
        } else {
            "none waiting".into()
        };
        let (value, tone) = match a.aspect {
            Some(asp) => {
                let mut v = aspect_word(asp).to_string();
                if let Some(l) = a.left_aspect
                    && l != asp
                {
                    v += &format!(", left {}", aspect_word(l).to_lowercase());
                } else if a.left_protected {
                    v += ", left protected";
                }
                if let Some(s) = a.time_to_change_s.filter(|&s| asp != Aspect::Yellow && s >= 0.5) {
                    v += &format!(" {}s", s.ceil() as i64);
                }
                (format!("{v} · {queue}"), aspect_tone(asp))
            }
            None if a.major => (format!("Main road · {queue}"), Tone::Normal),
            None => (format!("Gives way · {queue}"), Tone::Muted),
        };
        card.rows.push(Row::new(format!("From {from}"), value, tone));
    }
    card.hint = if view.peak_per_minute > 0 {
        format!("Busiest minute yesterday: {} cars", view.peak_per_minute)
    } else {
        "J: junction tool to change control".into()
    };
    card.rows.truncate(MAX_ROWS);
    Some(card)
}

/// A refuse building's card: its bar (lorries out, landfill filled, sorted or taken in today) and rows.
fn refuse_rows(world: &World, id: BuildingId, v: &citysim_sim::services::FacilityView) -> Option<(f32, Vec<Row>)> {
    use crate::ui::waste::{full_in_days, full_in_text, tonnes};
    use citysim_sim::Facility;
    use citysim_sim::services::waste;
    let w = &world.services.waste;
    let taken = w.taken.get(&id).copied().unwrap_or(0.0);
    let room = v.spec.tip * v.placed.share();
    Some(match v.placed.facility {
        Facility::WasteDepot => {
            let (out, all) = waste::lorries(world, id);
            (
                out as f32 / all.max(1) as f32,
                vec![Row::new(
                    "Lorries",
                    format!("{out} of {all} out on rounds"),
                    Tone::Normal,
                )],
            )
        }
        Facility::Landfill => {
            let share = waste::fill_share(world, id);
            let held = w.filled.get(&id).copied().unwrap_or(0.0);
            let mut rows = vec![
                Row::new(
                    "Filled",
                    format!("{} / {}", tonnes(held), tonnes(v.spec.holds)),
                    if share >= crate::ui::waste::FILL_WARN {
                        Tone::Bad
                    } else {
                        Tone::Normal
                    },
                ),
                Row::new("Today", format!("{} taken in", tonnes(taken)), Tone::Muted),
            ];
            if share >= 0.999 {
                rows.push(Row::line("Full: it takes no more", Tone::Bad));
            } else if let Some(d) = full_in_days(world, id) {
                rows.push(Row::line(crate::ui::civic::capital(&full_in_text(d)), Tone::Muted));
            }
            (share, rows)
        }
        Facility::RecyclingYard => (
            taken / room.max(1e-3),
            vec![Row::new(
                "Sorted today",
                format!("{} / {}", tonnes(taken), tonnes(room)),
                Tone::Normal,
            )],
        ),
        Facility::Incinerator => {
            let bunker = w.bunker.get(&id).copied().unwrap_or(0.0);
            (
                v.output.available / v.capacity.max(1e-3),
                vec![
                    Row::new(
                        "Power",
                        if v.output.available > 0.0 {
                            format!(
                                "{} while burning",
                                readout::amount_text(citysim_sim::Service::Power, v.output.available)
                            )
                        } else {
                            "none: nothing to burn".into()
                        },
                        if v.output.available > 0.0 {
                            Tone::Normal
                        } else {
                            Tone::Warn
                        },
                    ),
                    Row::new("Bunker", format!("{} waiting", tonnes(bunker)), Tone::Normal),
                    Row::new(
                        "Today",
                        format!("{} / {} taken in", tonnes(taken), tonnes(room)),
                        Tone::Muted,
                    ),
                ],
            )
        }
        _ => return None,
    })
}

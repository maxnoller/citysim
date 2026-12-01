//! Refuse as sheets: the panels of a depot, a landfill, a recycling yard and an incinerator, a refuse lorry's on its
//! round, the town's refuse for the city window, and the refuse line of any other building.

use citysim_sim::services::waste::{self, RoundStage, RoundView, WasteDay, WasteView};
use citysim_sim::services::{self, Facility, FacilityView, Group, Service};
use citysim_sim::{VehicleClass, balance};

use super::*;
use crate::shared::WasteBand;
use crate::ui::civic::{capital, response_text, vehicles_word};
use crate::ui::waste::{FILL_WARN, days_text, full_in_days, full_in_text, per_day, stage_words, tonnes};

/// Is `f` one of the refuse buildings (depot, landfill, recycling yard, incinerator)?
pub fn is_refuse(f: Facility) -> bool {
    f.spec().group == Group::Waste
}

/// A refuse building's headline: lorries out, how full, sorted today, burning or idle.
pub(super) fn refuse_headline(world: &World, id: BuildingId, v: &FacilityView) -> String {
    let w = &world.services.waste;
    let taken = w.taken.get(&id).copied().unwrap_or(0.0);
    match v.placed.facility {
        Facility::WasteDepot => {
            let (out, all) = waste::lorries(world, id);
            match out {
                0 => format!("{} ready", capital(&vehicles_word(VehicleClass::RefuseLorry, all))),
                n => format!("{n} of {} out on rounds", vehicles_word(VehicleClass::RefuseLorry, all)),
            }
        }
        Facility::Landfill => {
            if waste::fill_share(world, id) >= 0.999 {
                "Full: it takes no more refuse".into()
            } else {
                format!(
                    "{} full · {}",
                    format::percent((waste::fill_share(world, id) * 100.0).round() / 100.0),
                    full_in_days(world, id).map_or("not filling now".into(), full_in_text)
                )
            }
        }
        Facility::RecyclingYard => format!(
            "Sorted {} of {} today",
            tonnes(taken),
            tonnes(v.spec.tip * v.placed.share())
        ),
        _ => {
            let bunker = w.bunker.get(&id).copied().unwrap_or(0.0);
            if v.output.available > 0.0 {
                format!(
                    "Burning · {} waiting · makes {}",
                    tonnes(bunker),
                    crate::ui::readout::amount_text(Service::Power, v.output.available)
                )
            } else {
                "Idle: nothing to burn".into()
            }
        }
    }
}

/// A refuse building's overview lines: a depot's lorries, staff and reach; a landfill's fill and intake; a yard's
/// sorting; an incinerator's bunker and intake.
pub(super) fn refuse_overview(world: &World, id: BuildingId, v: &FacilityView, sec: &mut Section) {
    let w = &world.services.waste;
    let taken = w.taken.get(&id).copied().unwrap_or(0.0);
    let room_today = v.spec.tip * v.placed.share();
    match v.placed.facility {
        Facility::WasteDepot => {
            let (out, all) = waste::lorries(world, id);
            sec.bar(
                "Refuse lorries",
                match out {
                    0 => format!("{all} ready at the depot"),
                    n => format!("{n} of {all} out on rounds"),
                },
                out as f32 / all.max(1) as f32,
            );
            let reached = services::cover::reach_count(world, id);
            let within = response_text(services::cover_s(Service::Waste));
            let (text, tone) = if !v.connected {
                ("Nowhere: its drive meets no road".to_string(), Tone::Bad)
            } else if reached == 0 {
                (format!("No street within {within}"), Tone::Warn)
            } else {
                (
                    format!("{} junctions within {within}", format::group(reached as u64)),
                    Tone::Normal,
                )
            };
            sec.line("Its rounds reach", text, tone);
            sec.line(
                "Each lorry",
                format!(
                    "carries {} · up to {} stops",
                    tonnes(balance::LORRY_T),
                    balance::WASTE_STOPS
                ),
                Tone::Muted,
            );
        }
        Facility::Landfill => {
            let held = w.filled.get(&id).copied().unwrap_or(0.0);
            let share = waste::fill_share(world, id);
            sec.bar("Filled", format!("{} of {}", tonnes(held), tonnes(v.spec.holds)), share);
            sec.line(
                "Taken in today",
                format!("{} of {}", tonnes(taken), per_day(room_today)),
                Tone::Normal,
            );
            let (text, tone) = if share >= 0.999 {
                ("Full: lorries go elsewhere or out of town".to_string(), Tone::Bad)
            } else {
                match full_in_days(world, id) {
                    Some(d) => (
                        full_in_text(d),
                        if d < 3.0 || share >= FILL_WARN {
                            Tone::Bad
                        } else if d < 10.0 {
                            Tone::Warn
                        } else {
                            Tone::Normal
                        },
                    ),
                    None => ("not filling now".to_string(), Tone::Muted),
                }
            };
            sec.line("At this pace", text, tone);
        }
        Facility::RecyclingYard => {
            sec.bar(
                "Sorted today",
                format!("{} of {}", tonnes(taken), tonnes(room_today)),
                taken / room_today.max(1e-3),
            );
            sec.line(
                "Takes off",
                format!(
                    "{} of what reaches a tip, until its day is full",
                    format::percent(balance::RECYCLE_SHARE)
                ),
                Tone::Muted,
            );
        }
        _ => {
            let bunker = w.bunker.get(&id).copied().unwrap_or(0.0);
            sec.line(
                "Bunker",
                if bunker > 0.01 {
                    format!("{} waiting to burn", tonnes(bunker))
                } else {
                    "empty: it makes no power".into()
                },
                if bunker > 0.01 { Tone::Normal } else { Tone::Warn },
            );
            sec.bar(
                "Taken in today",
                format!("{} of {}", tonnes(taken), tonnes(room_today)),
                taken / room_today.max(1e-3),
            );
            sec.line(
                "Burns",
                format!("up to {}, a little every hour", per_day(room_today)),
                Tone::Muted,
            );
        }
    }
    if let Some(b) = world.buildings.get(id) {
        let (filled, places) = (b.uses.occupied(Use::Public), b.uses.capacity(Use::Public));
        if places > 0 {
            sec.bar(
                "Staff",
                format!("{filled} of {places} places filled"),
                filled as f32 / places as f32,
            );
        }
    }
}

/// A depot's lorries out on rounds, each a link to its lorry.
pub(super) fn depot_rounds(world: &World, id: BuildingId) -> Section {
    let rounds: Vec<RoundView> = waste::rounds(world).into_iter().filter(|r| r.depot == id).collect();
    let mut sec = Section::folding(format!("Out on rounds · {}", rounds.len()), FoldKey::Runs);
    for r in rounds.iter().take(8) {
        let vehicle = world
            .services
            .waste
            .rounds
            .get(&r.round)
            .and_then(|x| x.vehicle)
            .filter(|v| world.vehicles.contains_key(*v));
        let text = format!("{} · {} aboard", stage_words(world, r), tonnes(r.load));
        match vehicle {
            Some(v) => sec.link("Refuse lorry", text, Target::Vehicle(v)),
            None => sec.line("Refuse lorry", text, Tone::Normal),
        }
    }
    if rounds.is_empty() {
        sec.line("", "All at the depot, ready", Tone::Muted);
    }
    sec
}

/// Refuse in the town, under a refuse building's panel: today's collection and where it went (cheap figures: no
/// sampling of the buildings).
pub(super) fn refuse_town(world: &World) -> Section {
    let w = &world.services.waste;
    let d = &w.today;
    let mut sec = Section::new("Refuse in the town today");
    sec.line(
        "Collected",
        format!("{} · {} rounds", tonnes(d.collected), d.rounds),
        Tone::Normal,
    );
    sec.line("Where it went", went_words(d), Tone::Normal);
    if d.exported > 0.0 {
        sec.line(
            "Out of town",
            format!(
                "{} · {}",
                tonnes(d.exported),
                format::money(d.export_cost.round() as i64)
            ),
            Tone::Warn,
        );
    }
    sec
}

/// "120 t buried · 40 t burnt · 25 t sorted" ("nothing yet").
fn went_words(d: &WasteDay) -> String {
    let mut parts = Vec::new();
    for (t, what) in [
        (d.buried, "buried"),
        (d.burnt, "burnt"),
        (d.recycled, "sorted"),
        (d.exported, "out of town"),
    ] {
        if t >= 0.05 {
            parts.push(format!("{} {what}", tonnes(t)));
        }
    }
    if parts.is_empty() {
        "nothing yet".into()
    } else {
        parts.join(" · ")
    }
}

/// A refuse lorry on its round: its depot, where it is on the round, its load.
pub fn refuse_lorry_sheet(world: &World, id: VehicleId, r: &RoundView) -> Option<Sheet> {
    let veh = world.vehicles.get(id)?;
    let depot_here = world.buildings.contains_key(r.depot);
    let depot = if depot_here {
        building_name(world, r.depot)
    } else {
        "A depot that is gone".into()
    };
    let where_ = stage_words(world, r);
    let speed = if veh.stopped() {
        "standing".to_string()
    } else {
        format!("moving at {}", crate::ui::context::kmh(veh.speed))
    };
    let stops_done = match r.stage {
        RoundStage::ToStop(k) => k as usize,
        RoundStage::Collecting { stop, .. } => stop as usize,
        RoundStage::Away {
            then: waste::AwayThen::Stop(k),
            ..
        } => k as usize,
        _ => r.stops,
    };
    let tip = match r.stage {
        RoundStage::ToTip(t) | RoundStage::Unloading { tip: t, .. } => t,
        _ => None,
    };
    let mut actions = Vec::new();
    if depot_here {
        actions.push(Link::new("Depot", depot.clone(), Target::Place(r.depot)).kind(LinkKind::Work));
    }
    if let Some(t) = tip.filter(|t| world.buildings.contains_key(*t)) {
        actions.push(Link::new("Tip", building_name(world, t), Target::Place(t)));
    }
    let mut s = Sheet {
        kind: SheetKind::ServiceVehicle(Service::Waste),
        title: capital(VehicleClass::RefuseLorry.name()),
        headline: capital(&where_),
        subtitle: format!("{depot} · {speed}"),
        actions,
        at: Some(citysim_sim::drive::vehicle_pose(world, veh).0),
        vehicle: Some(id),
        ..Default::default()
    };
    let mut sec = Section::new("The round");
    if depot_here {
        sec.link("From", depot, Target::Place(r.depot));
    } else {
        sec.line("From", depot, Tone::Muted);
    }
    sec.bar(
        "Stops",
        format!("{stops_done} of {} done", r.stops),
        stops_done as f32 / r.stops.max(1) as f32,
    );
    sec.bar(
        "Load",
        format!("{} of {}", tonnes(r.load), tonnes(balance::LORRY_T)),
        r.load / balance::LORRY_T,
    );
    match tip {
        Some(t) if world.buildings.contains_key(t) => sec.link("Tip", building_name(world, t), Target::Place(t)),
        None if matches!(
            r.stage,
            RoundStage::ToTip(None) | RoundStage::Unloading { tip: None, .. }
        ) =>
        {
            sec.line(
                "Tip",
                format!(
                    "none with room: out of town at {} a tonne",
                    format::money(balance::WASTE_EXPORT_PRICE.round() as i64)
                ),
                Tone::Warn,
            )
        }
        _ => {}
    }
    if let Some(started) = world.services.waste.rounds.get(&r.round).map(|x| x.started) {
        sec.line("Out for", travel(world.time.tick.saturating_sub(started)), Tone::Muted);
    }
    if let Some(pts) = crate::ui::route::vehicle_path(world, id) {
        sec.line(
            "Still to go",
            crate::ui::readout::metres(crate::ui::route::path_length(&pts)),
            Tone::Normal,
        );
        sec.jump("On the map", "Show where it goes");
    }
    s.sections.push(sec);
    Some(s)
}

/// A building's refuse in a line: how long it has waited, its pile (warning tone once overdue). `None` for the
/// buildings the player placed and for empty ones.
pub fn refuse_line(world: &World, id: BuildingId) -> Option<Line> {
    let b = world.buildings.get(id)?;
    if b.is_placed() || b.uses.is_empty() {
        return None;
    }
    let days = waste::days_waiting(world, id);
    let pile = waste::pile(world, id);
    // (The waste map's bands, so the panel and the map agree.)
    Some(match crate::shared::waste_band(days) {
        WasteBand::Overdue => Line::new(
            "Refuse",
            format!("waits {} · {}", days_text(days), tonnes(pile)),
            Tone::Warn,
        ),
        band => Line::new(
            "Refuse",
            format!("out for {} · {}", days_text(days), tonnes(pile)),
            if band == WasteBand::Fresh {
                Tone::Muted
            } else {
                Tone::Normal
            },
        ),
    })
}

/// The town's refuse for the city window: collection, where it went, the tips.
pub fn waste_sheet(world: &World, v: &WasteView) -> Sheet {
    let mut s = Sheet {
        kind: SheetKind::City,
        title: "Refuse".into(),
        ..Default::default()
    };
    let days = |a: f32, b: f32| format!("{} today · {} yesterday", tonnes(a), tonnes(b));
    let (today, yesterday) = (&v.today, &v.yesterday);
    // Collection.
    let mut sec = Section::new("Collection");
    sec.line("Put out", per_day(v.made_t_day), Tone::Normal);
    sec.line(
        "Depots",
        if v.depots == 0 {
            "none yet: refuse piles up".to_string()
        } else {
            format!(
                "{} · {}",
                v.depots,
                vehicles_word(VehicleClass::RefuseLorry, v.lorries.1)
            )
        },
        if v.depots == 0 { Tone::Bad } else { Tone::Normal },
    );
    sec.bar(
        "Out on rounds",
        format!("{} of {}", v.lorries.0, v.lorries.1),
        v.lorries.0 as f32 / v.lorries.1.max(1) as f32,
    );
    sec.line(
        "Rounds",
        format!("{} today · {} yesterday", today.rounds, yesterday.rounds),
        Tone::Normal,
    );
    sec.line("Collected", days(today.collected, yesterday.collected), Tone::Normal);
    sec.bar(
        "Overdue",
        format!(
            "{} of buildings wait over {} days",
            format::percent((v.overdue * 100.0).round() / 100.0),
            balance::WASTE_OVERDUE_DAYS.round() as u32
        ),
        v.overdue,
    );
    s.sections.push(sec);
    // Where it went.
    let mut sec = Section::new("Where it went");
    sec.line("Buried", days(today.buried, yesterday.buried), Tone::Normal);
    sec.line("Burnt", days(today.burnt, yesterday.burnt), Tone::Normal);
    sec.line("Sorted again", days(today.recycled, yesterday.recycled), Tone::Normal);
    sec.line(
        "Out of town",
        days(today.exported, yesterday.exported),
        if today.exported > 0.0 { Tone::Warn } else { Tone::Muted },
    );
    sec.line(
        "Cost",
        format!(
            "{} today · {} yesterday",
            format::money(today.export_cost.round() as i64),
            format::money(yesterday.export_cost.round() as i64)
        ),
        if today.export_cost > 0.0 {
            Tone::Bad
        } else {
            Tone::Muted
        },
    );
    sec.line(
        "",
        format!(
            "Without a tip with room, a neighbour takes it at {} a tonne",
            format::money(balance::WASTE_EXPORT_PRICE.round() as i64)
        ),
        Tone::Muted,
    );
    s.sections.push(sec);
    // The tips.
    let mut sec = Section::new("The tips");
    let (held, room) = v.landfill;
    if room > 0.0 {
        sec.bar(
            "Landfills",
            format!("{} of {} filled", tonnes(held), tonnes(room)),
            held / room,
        );
    } else {
        sec.line("Landfills", "none", Tone::Muted);
    }
    let mut landfills = 0;
    for (id, b) in world.buildings.iter() {
        let Some(p) = b.placed else { continue };
        if p.facility != Facility::Landfill {
            continue;
        }
        landfills += 1;
        if landfills > 4 {
            continue;
        }
        let share = waste::fill_share(world, id);
        let text = if share >= 0.999 {
            "full".to_string()
        } else {
            format!(
                "{} · {}",
                format::percent((share * 100.0).round() / 100.0),
                full_in_days(world, id).map_or("not filling now".into(), full_in_text)
            )
        };
        sec.link(format!("  Landfill {landfills}"), text, Target::Place(id));
    }
    let count = |f: Facility| {
        world
            .buildings
            .values()
            .filter(|b| b.placed.is_some_and(|p| p.facility == f))
            .count()
    };
    let (yards, burners) = (count(Facility::RecyclingYard), count(Facility::Incinerator));
    sec.line(
        "Recycling yards",
        if yards == 0 {
            "none".to_string()
        } else {
            format!("{yards} · sorted {} today", tonnes(today.recycled))
        },
        Tone::Normal,
    );
    sec.line(
        "Incinerators",
        if burners == 0 {
            "none".to_string()
        } else {
            let waiting: f32 = world.services.waste.bunker.values().sum();
            format!("{burners} · {} waiting to burn", tonnes(waiting))
        },
        Tone::Normal,
    );
    s.sections.push(sec);
    s
}

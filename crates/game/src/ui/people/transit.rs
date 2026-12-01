//! Public transport as the side panel shows it: a line (its service, which the player sets here, the day's figures,
//! its stops), a stop (who waits, the next buses, the lines), a line's bus (its line, load, next stop), and the rides
//! of a person's trip.

use citysim_sim::transit::{self, BusState, Fleet, RideStage};
use citysim_sim::{CitizenId, LineId, StopId, VehicleId, World};

use super::*;

/// What a line's service step changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKnob {
    Vehicles,
    Fare,
    Fleet,
    Colour,
}

/// Seconds as travel time.
pub fn secs(s: f32) -> String {
    travel((s.max(0.0) * citysim_sim::TICKS_PER_SECOND as f32) as u64)
}

pub fn line_sheet(world: &World, id: LineId) -> Option<Sheet> {
    let l = world.transit.lines.get(id)?;
    let p = &l.plan;
    let stops: Vec<StopId> = l.stops().collect();
    let running = transit::line_vehicles(world, id)
        .iter()
        .filter(|v| {
            world
                .transit
                .buses
                .get(**v)
                .is_some_and(|b| b.state != BusState::ToDepot)
        })
        .count();
    let mut s = Sheet {
        kind: SheetKind::Line,
        title: format!("Line {}", l.number),
        headline: format!(
            "{} · {} stops · {:.1} km",
            capitalise(l.fleet.name()),
            stops.len(),
            p.length() / 1000.0
        ),
        subtitle: match l.headway_s() {
            _ if !p.cut.is_empty() => "Cut by a road edit: not running".into(),
            Some(h) => format!(
                "A bus every {} · a round {}{}",
                secs(h),
                secs(p.cycle_s),
                if l.looped { "" } else { " there and back" }
            ),
            None => "No buses".into(),
        },
        at: stops.first().and_then(|s| world.transit.stops.get(*s)).map(|s| s.pos),
        ..Default::default()
    };
    s.actions.push(Link::new("Change route", "", Target::LineEdit(id)));
    s.actions.push(Link::new("Remove line", "", Target::LineRemove(id)));
    let mut sec = Section::new("Service");
    sec.line("Buses", format!("{} ({running} out)", l.vehicles), Tone::Normal);
    sec.link("Fewer buses", "−1", Target::LineSet(id, LineKnob::Vehicles, -1));
    sec.link("More buses", "+1", Target::LineSet(id, LineKnob::Vehicles, 1));
    sec.line("Fare", format::cents(l.fare as i64), Tone::Normal);
    sec.link("Cheaper", "−25¢", Target::LineSet(id, LineKnob::Fare, -25));
    sec.link("Dearer", "+25¢", Target::LineSet(id, LineKnob::Fare, 25));
    match l.fleet {
        Fleet::Tram => sec.line("Vehicles", "trams, 30 m", Tone::Normal),
        f => {
            let other = if f == Fleet::Bus {
                Fleet::Articulated
            } else {
                Fleet::Bus
            };
            sec.link(
                "Vehicles",
                format!("{} to {}", f.name(), other.name()),
                Target::LineSet(id, LineKnob::Fleet, 1),
            );
        }
    }
    sec.link("Colour", "next", Target::LineSet(id, LineKnob::Colour, 1));
    s.sections.push(sec);
    let d = if l.today.riders > 0 || l.yesterday.riders == 0 {
        (l.today, "Today")
    } else {
        (l.yesterday, "Yesterday")
    };
    let (day, when) = d;
    let mut fig = Section::new(when);
    fig.line("Riders", format::group(day.riders as u64), Tone::Normal);
    fig.line("Fares", format::money(day.fares.round() as i64), Tone::Normal);
    fig.line("Running cost", format::money(day.cost.round() as i64), Tone::Normal);
    let net = (day.fares - day.cost).round() as i64;
    fig.line("Net", format::money(net), if net < 0 { Tone::Bad } else { Tone::Good });
    let cap = l.fleet.capacity() as f32;
    let where_ = p
        .calls
        .get(day.peak_call as usize)
        .map(|c| transit::stop_name(world, c.stop))
        .unwrap_or_default();
    fig.bar(
        if where_.is_empty() {
            "Fullest".to_string()
        } else {
            format!("Fullest, from {where_}")
        },
        format!("{} of {}", day.peak_load, cap as u16),
        day.peak_load as f32 / cap.max(1.0),
    );
    fig.line(
        "Late at stops",
        if day.late_n == 0 {
            "\u{2014}".into()
        } else {
            secs(day.lateness_s())
        },
        if day.lateness_s() > 60.0 {
            Tone::Bad
        } else {
            Tone::Normal
        },
    );
    if day.left_behind > 0 {
        fig.line("Left behind (full)", format::group(day.left_behind as u64), Tone::Bad);
    }
    if day.gave_up > 0 {
        fig.line("Gave up waiting", format::group(day.gave_up as u64), Tone::Bad);
    }
    if l.yesterday.riders > 0 && when == "Today" {
        fig.line(
            "Riders yesterday",
            format::group(l.yesterday.riders as u64),
            Tone::Muted,
        );
    }
    s.sections.push(fig);
    let mut st = Section::new("Stops");
    for sid in stops {
        let waiting = world.transit.stops.get(sid).map_or(0, |x| x.queue.len());
        st.link(
            transit::stop_name(world, sid),
            if waiting > 0 {
                format!("{waiting} waiting")
            } else {
                String::new()
            },
            Target::Stop(sid),
        );
    }
    s.sections.push(st);
    Some(s)
}

pub fn stop_sheet(world: &World, id: StopId) -> Option<Sheet> {
    let v = transit::stop_view(world, id)?;
    let mut s = Sheet {
        kind: SheetKind::Stop,
        title: v.name.clone(),
        headline: if v.lines.is_empty() {
            "No line calls".into()
        } else {
            v.lines
                .iter()
                .map(|l| format!("Line {}", l.1))
                .collect::<Vec<_>>()
                .join(" · ")
        },
        subtitle: match (v.bay, v.bay_used) {
            (true, true) => "With a bay: buses pull in out of the lane".into(),
            (true, false) => "Bay asked for: no room here, buses stop in the lane".into(),
            _ => "Buses stop in the lane".into(),
        },
        at: Some(v.pos),
        ..Default::default()
    };
    s.actions.push(Link::new(
        if v.bay { "No bay" } else { "Add a bay" },
        "",
        Target::StopBay(id),
    ));
    let mut sec = Section::new("Waiting");
    sec.line(
        "Both ways",
        format::group((v.waiting[0] + v.waiting[1]) as u64),
        Tone::Normal,
    );
    for (n, _, eta) in &v.next {
        sec.line(format!("Line {n}"), format!("in {}", secs(*eta)), Tone::Muted);
    }
    s.sections.push(sec);
    let mut ls = Section::new("Lines");
    for (l, n, _) in &v.lines {
        ls.link(format!("Line {n}"), "", Target::Line(*l));
    }
    s.sections.push(ls);
    Some(s)
}

/// A line's bus (`None`: not one).
pub fn bus_sheet(world: &World, id: VehicleId) -> Option<Sheet> {
    let b = transit::bus_view(world, id)?;
    let mut s = Sheet {
        kind: SheetKind::Bus,
        title: format!("Line {} · {}", b.number, b.fleet.name()),
        headline: match b.state {
            BusState::ToLine => "Out of the depot to its first stop".into(),
            BusState::Running => "On its way".into(),
            BusState::AtStop if b.in_bay => "At a stop, in the bay".into(),
            BusState::AtStop => "At a stop".into(),
            BusState::ToDepot => "Back to the depot".into(),
        },
        subtitle: if b.late_s > 30.0 {
            format!("{} late", secs(b.late_s))
        } else {
            "On time".into()
        },
        vehicle: Some(id),
        at: world.vehicles.get(id).map(|v| v.pos),
        ..Default::default()
    };
    s.actions
        .push(Link::new("Line", format!("{}", b.number), Target::Line(b.line)));
    let mut sec = Section::new("Aboard");
    sec.bar(
        "People",
        format!("{} of {}", b.aboard, b.capacity),
        b.aboard as f32 / b.capacity.max(1) as f32,
    );
    if let Some(n) = b.next_stop {
        sec.link("Next stop", transit::stop_name(world, n), Target::Stop(n));
    }
    s.sections.push(sec);
    if let Some(bus) = world.transit.buses.get(id) {
        let mut who = Section::folding("Riders", FoldKey::Aboard);
        for a in bus.aboard.iter().take(12) {
            who.link(name(world, a.who), "", Target::Person(a.who));
        }
        if !who.items.is_empty() {
            s.sections.push(who);
        }
    }
    Some(s)
}

/// The rides of a person's trip by public transport, as a section (`None`: not riding).
pub fn ride_section(world: &World, c: CitizenId) -> Option<Section> {
    let r = transit::ride_view(world, c)?;
    let mut sec = Section::new("By bus");
    let doing = match r.stage {
        RideStage::ToStop => "Walking to the stop",
        RideStage::Waiting => "Waiting at the stop",
        RideStage::Riding(_) => "On the bus",
        RideStage::FromStop => "Walking from the stop",
    };
    sec.line("Now", doing, Tone::Normal);
    for (k, l) in r.legs.iter().enumerate() {
        let mark = if k == r.leg as usize { "Now: " } else { "" };
        sec.link(
            format!("{mark}Line {}", l.number),
            format!(
                "{} to {}",
                transit::stop_name(world, l.from),
                transit::stop_name(world, l.to)
            ),
            Target::Line(l.line),
        );
        if k + 1 < r.legs.len() {
            sec.line("Change", transit::stop_name(world, l.to), Tone::Muted);
        }
    }
    if let RideStage::Riding(v) = r.stage {
        sec.link("The bus", "", Target::Vehicle(v));
    }
    Some(sec)
}

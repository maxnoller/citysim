//! Fire, police and health as sheets: a station's panel (vehicles, calls, beds, staff, how far it reaches), a fire
//! engine's, police car's or ambulance's panel on a call, the town's safety and health for the city window, and the
//! lines a building's and a person's panels get (cover, damage, crime, illness).

use citysim_sim::services::{self, CivicDay, CivicView, FacilityView, IncidentKind, RunStage, RunView, Service};

use super::*;
use crate::shared::CoverBand;
use crate::ui::civic::{
    calls_word, capital, class_of, grace_text, in_time_text, in_time_tone, response_text, station_word, vehicles_word,
};

/// "a fire", "a break-in", "an accident at work".
pub fn incident_words(k: IncidentKind) -> String {
    let n = k.name();
    let article = if n.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {n}")
}

/// A kind of call as a short label ("Fires", "Accidents").
pub fn kind_label(k: IncidentKind) -> &'static str {
    match k {
        IncidentKind::Fire => "Fires",
        IncidentKind::Crime => "Break-ins",
        IncidentKind::Illness => "Taken ill",
        IncidentKind::Accident => "Accidents",
    }
}

/// A count of calls in words ("1 fire", "2 medical emergencies", "3 accidents at work").
pub fn kind_count(k: IncidentKind, n: u32) -> String {
    let (one, many) = match k {
        IncidentKind::Fire => ("fire", "fires"),
        IncidentKind::Crime => ("break-in", "break-ins"),
        IncidentKind::Illness => ("medical emergency", "medical emergencies"),
        IncidentKind::Accident => ("accident at work", "accidents at work"),
    };
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A station in a sentence: "the fire station", "the hospital" (a station is named for what it is).
pub fn station_ref(world: &World, b: BuildingId, fallback: &str) -> String {
    let name = world
        .buildings
        .get(b)
        .and_then(|x| x.placed)
        .map_or(fallback, |p| p.spec().name);
    format!("the {}", name.to_lowercase())
}

/// The share of the calls reached that were reached in time ("83% of 6 reached"; "none reached yet" today, "none
/// reached" for a day that is over).
pub fn reached_text(in_time: u32, reached: u32, today: bool) -> String {
    if reached == 0 {
        if today { "none reached yet" } else { "none reached" }.to_string()
    } else {
        format!("{} of {reached} reached", in_time_text(in_time, reached))
    }
}

/// "Fire engines", "Ambulances".
fn plural_title(s: Service) -> String {
    capital(&format!("{}s", class_of(s).name()))
}

/// A station's headline: its vehicles out and the calls it answered today.
pub(super) fn station_headline(world: &World, id: BuildingId, s: Service) -> String {
    let all = services::vehicles_of(world, id);
    let out = services::vehicles_out(world, id).min(all.max(1));
    let today = world.services.civic.stations.get(&id).map_or(0, |l| l.today);
    let vehicles = match out {
        0 => format!("{} ready", capital(&vehicles_word(class_of(s), all))),
        n => format!("{n} of {} out", vehicles_word(class_of(s), all)),
    };
    match today {
        0 => vehicles,
        1 => format!("{vehicles} · 1 call today"),
        n => format!("{vehicles} · {n} calls today"),
    }
}

/// A station's overview: its vehicles, beds and staff, how far it reaches in time and whom it cares for.
pub(super) fn station_overview(world: &World, id: BuildingId, v: &FacilityView, s: Service, sec: &mut Section) {
    let all = services::vehicles_of(world, id);
    let out = services::vehicles_out(world, id);
    sec.bar(
        plural_title(s),
        match out {
            0 => format!("{all} ready at the station"),
            n => format!("{n} of {all} out on calls"),
        },
        out as f32 / all.max(1) as f32,
    );
    if v.spec.beds > 0 {
        let (taken, beds) = services::beds(world, id);
        sec.bar(
            "Beds",
            format!("{taken} of {beds} taken"),
            taken as f32 / beds.max(1) as f32,
        );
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
    let cover = response_text(services::cover_s(s));
    let reached = services::cover::reach_count(world, id);
    let (text, tone) = if !v.connected {
        ("Nowhere: its drive meets no road".to_string(), Tone::Bad)
    } else if reached == 0 {
        (format!("No street within {cover}"), Tone::Warn)
    } else {
        (
            format!("{} junctions within {cover}", format::group(reached as u64)),
            Tone::Normal,
        )
    };
    sec.line("Reaches in time", text, tone);
    if v.spec.care_m > 0.0 {
        let reach = v.spec.care_m * v.placed.share().min(1.0).sqrt();
        sec.line(
            "Cares for",
            format!("the people living within {} m", reach.round() as i64),
            Tone::Normal,
        );
    }
}

/// A station's record: calls answered today and since it opened, the share in time, the average response, and how
/// much traffic slows its runs.
pub(super) fn station_record(world: &World, id: BuildingId, s: Service) -> Section {
    let log = world.services.civic.stations.get(&id).copied().unwrap_or_default();
    let mut sec = Section::new(format!("Calls · {}", calls_word(s)));
    sec.line("Answered today", format::group(log.today as u64), Tone::Normal);
    sec.line(
        "Since it opened",
        if log.calls == 0 {
            "none yet".to_string()
        } else {
            format!(
                "{} answered · {} in time",
                format::group(log.calls as u64),
                in_time_text(log.in_time, log.calls)
            )
        },
        in_time_tone(log.in_time, log.calls),
    );
    sec.line(
        "Average response",
        match log.mean_response_s() {
            Some(t) => format!(
                "{} · in time within {}",
                response_text(t),
                response_text(services::cover_s(s))
            ),
            None => "\u{2014}".to_string(),
        },
        Tone::Normal,
    );
    if log.calls > 0 && log.slowdown > 1.6 {
        sec.line(
            "Traffic",
            format!("its runs take {:.1}\u{d7} as long as on empty roads", log.slowdown),
            Tone::Warn,
        );
    }
    sec
}

/// Where a run is, in a few words ("to a fire at Holm Works", "back to the station").
fn run_words(world: &World, r: &RunView) -> String {
    let at = |b: BuildingId| {
        if world.buildings.contains_key(b) {
            building_name(world, b)
        } else {
            "a building".into()
        }
    };
    let call = r.kind.map_or("a call".to_string(), incident_words);
    match r.stage {
        RunStage::Out => format!("to {call} at {}", at(r.target)),
        RunStage::Working { .. } => format!("at work: {call} at {}", at(r.target)),
        RunStage::Back if r.patient.is_some() => "back with a patient aboard".into(),
        RunStage::Back => "back to the station".into(),
        RunStage::Away { back: true, .. } => "on its way back, off the map".into(),
        RunStage::Away { .. } => format!("to {call} at {}, off the map", at(r.target)),
    }
}

/// A station's vehicles out on calls, each a link to the vehicle (or to the call's building while it is not on the
/// road).
pub(super) fn station_runs(world: &World, id: BuildingId, s: Service) -> Section {
    let runs = services::runs_of(world, id);
    let mut sec = Section::folding(format!("Out on calls · {}", runs.len()), FoldKey::Runs);
    for r in runs.iter().take(8) {
        let label = capital(class_of(s).name());
        let vehicle = world
            .services
            .civic
            .runs
            .get(&r.run)
            .and_then(|x| x.vehicle)
            .filter(|v| world.vehicles.contains_key(*v));
        match (vehicle, world.buildings.contains_key(r.target)) {
            (Some(v), _) => sec.link(label, run_words(world, r), Target::Vehicle(v)),
            (None, true) => sec.link(label, run_words(world, r), Target::Place(r.target)),
            (None, false) => sec.line(label, run_words(world, r), Tone::Normal),
        }
    }
    if runs.is_empty() {
        sec.line("", "All at the station, ready", Tone::Muted);
    }
    sec
}

/// The service in the town, under a station's panel: its stations, the share of buildings in cover (sampled: only
/// when `view` is at hand), today's calls.
pub(super) fn station_town(world: &World, s: Service) -> Section {
    let mut sec = Section::new(format!("{} in the town", s.name()));
    let c = &world.services.civic;
    let k = kinds_of(s);
    let calls: u32 = k.iter().map(|&i| c.today.calls[i] as u32).sum();
    let in_time: u32 = k.iter().map(|&i| c.today.in_time[i] as u32).sum();
    let reached = s.emergency_index().map_or(0, |e| c.today.responses[e] as u32);
    let open = c.incidents.values().filter(|i| i.kind.service() == s).count();
    sec.line(
        format!("{} today", capital(calls_word(s))),
        format!("{calls} · {in_time} reached in time"),
        Tone::Normal,
    );
    sec.line(
        "In time",
        reached_text(in_time, reached, true),
        in_time_tone(in_time, reached),
    );
    sec.line(
        "Open now",
        format::group(open as u64),
        if open > 0 { Tone::Warn } else { Tone::Muted },
    );
    if let Some(t) = grace_text(c.grace_until.saturating_sub(world.time.tick) as f32 / balance::TICKS_PER_DAY as f32) {
        sec.line("", t, Tone::Accent);
    }
    sec
}

/// The kinds of call a service answers (`IncidentKind::ALL` indices).
fn kinds_of(s: Service) -> &'static [usize] {
    match s {
        Service::Fire => &[0],
        Service::Police => &[1],
        _ => &[2, 3],
    }
}

/// A fire engine, police car or ambulance on a call: what it is, its station, where it goes and why, the time since
/// the call against the estimate, a patient aboard.
pub fn service_vehicle_sheet(world: &World, id: VehicleId, r: &RunView) -> Option<Sheet> {
    let veh = world.vehicles.get(id)?;
    let class = capital(r.class.name());
    let target = world
        .buildings
        .contains_key(r.target)
        .then(|| building_name(world, r.target));
    let station = if world.buildings.contains_key(r.station) {
        building_name(world, r.station)
    } else {
        r.station_name.to_string()
    };
    let station_in_words = station_ref(world, r.station, r.station_name);
    let call = r.kind.map_or("a call".to_string(), incident_words);
    let headline = match r.stage {
        RunStage::Out => match &target {
            Some(t) => format!("On its way to {call} at {t}"),
            None => format!("On its way to {call}"),
        },
        RunStage::Back if r.patient.is_some() => format!("Taking a patient to {station_in_words}"),
        RunStage::Back => format!("Back to {station_in_words}"),
        RunStage::Working { .. } => format!("At work: {call}"),
        RunStage::Away { .. } => "On its way, off the map".to_string(),
    };
    let speed = if veh.stopped() {
        "standing in traffic".to_string()
    } else {
        format!("moving at {}", crate::ui::context::kmh(veh.speed))
    };
    let trip = (r.stage == RunStage::Out && r.estimate_s > 0.0).then(|| {
        let late = r.since_call_s > r.estimate_s;
        TripBar {
            title: format!("Out to {call}"),
            on_foot: false,
            left: if late {
                format!("{} over", response_text(r.since_call_s - r.estimate_s))
            } else {
                format!("about {}", response_text((r.estimate_s - r.since_call_s).max(1.0)))
            },
            late,
            progress: (r.since_call_s / r.estimate_s).clamp(0.0, 1.0),
            from: station.clone(),
            to: target.clone().unwrap_or_else(|| "the call".into()),
        }
    });
    let mut actions = vec![Link::new("Station", station.clone(), Target::Place(r.station)).kind(LinkKind::Work)];
    if let Some(p) = r.patient.filter(|p| world.citizens.contains_key(*p)) {
        actions.push(Link::new("Patient", name(world, p), Target::Person(p)).kind(LinkKind::Driver));
    }
    let mut s = Sheet {
        kind: SheetKind::ServiceVehicle(r.service),
        title: class.clone(),
        headline,
        subtitle: if r.siren {
            format!("{station} · lights and siren on, {speed}")
        } else {
            format!("{station} · {speed}")
        },
        trip,
        actions,
        at: Some(citysim_sim::drive::vehicle_pose(world, veh).0),
        vehicle: Some(id),
        ..Default::default()
    };
    let mut sec = Section::new("The call");
    if let Some(k) = r.kind {
        sec.line("What", capital(k.name()), Tone::Normal);
    }
    sec.link("From", station, Target::Place(r.station));
    match (r.stage, &target) {
        (RunStage::Back | RunStage::Away { back: true, .. }, _) => {
            sec.link("Going to", capital(&station_in_words), Target::Place(r.station))
        }
        (_, Some(t)) => sec.link("Going to", t.clone(), Target::Place(r.target)),
        _ => sec.line("Going to", "a building that is gone", Tone::Muted),
    }
    if r.stage == RunStage::Out {
        let late = r.since_call_s > r.estimate_s;
        sec.line(
            "Since the call",
            format!(
                "{} · expected there in about {}",
                response_text(r.since_call_s.max(1.0)),
                response_text(r.estimate_s)
            ),
            if late { Tone::Warn } else { Tone::Normal },
        );
    } else {
        sec.line("Since the call", response_text(r.since_call_s.max(1.0)), Tone::Normal);
    }
    if let Some(k) = r.kind.filter(|_| r.stage == RunStage::Out) {
        let reach = k.reach_s();
        sec.line(
            "In time if there within",
            if r.since_call_s > reach {
                format!("{}: too late", response_text(reach))
            } else {
                response_text(reach)
            },
            if r.since_call_s > reach { Tone::Bad } else { Tone::Muted },
        );
    }
    if let Some(p) = r.patient.filter(|p| world.citizens.contains_key(*p)) {
        let in_time = world.services.civic.runs.get(&r.run).is_some_and(|x| x.patient_in_time);
        sec.link(
            "Patient aboard",
            format!(
                "{} · {}",
                name(world, p),
                if in_time { "reached in time" } else { "reached late" }
            ),
            Target::Person(p),
        );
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

/// What a patient is going through now, in place of their day ("Being taken to the clinic", "Taken ill, waiting for
/// an ambulance"); `None` for anyone else (and for those ill at home or in a bed: `sick_lines` says so).
pub fn care_now(world: &World, id: CitizenId) -> Option<String> {
    let civic = &world.services.civic;
    if let Some(r) = civic.runs.values().find(|r| r.patient == Some(id)) {
        return Some(format!("Being taken to {}", station_ref(world, r.station, "hospital")));
    }
    let i = civic.incidents.values().find(|i| i.citizen == Some(id))?;
    let what = if i.kind == IncidentKind::Accident {
        "Hurt at work"
    } else {
        "Taken ill"
    };
    Some(match i.state {
        services::CallState::Waiting => format!("{what}, waiting for an ambulance"),
        services::CallState::Coming => format!("{what}: an ambulance is on its way"),
        services::CallState::Working => format!("{what}: the ambulance crew is with them"),
    })
}

/// A person who is ill: the ambulance they are in, the time since their call, or at home or in a bed until when, and
/// whether they were reached in time.
pub(super) fn sick_lines(world: &World, id: CitizenId, sec: &mut Section) {
    let now = world.time.tick;
    let civic = &world.services.civic;
    if let Some(r) = civic.runs.values().find(|r| r.patient == Some(id)) {
        if let Some(v) = r.vehicle.filter(|v| world.vehicles.contains_key(*v)) {
            sec.link("In", "the ambulance", Target::Vehicle(v));
        }
        return;
    }
    if let Some(i) = civic.incidents.values().find(|i| i.citizen == Some(id)) {
        let since = now.saturating_sub(i.started) as f32 / citysim_sim::TICKS_PER_SECOND as f32;
        sec.line("Since the call", response_text(since.max(1.0)), Tone::Warn);
        return;
    }
    let Some(s) = civic.sick.get(&id).filter(|s| s.until > now) else {
        return;
    };
    match s.bed.filter(|b| s.bed_until > now && world.buildings.contains_key(*b)) {
        Some(b) => sec.link(
            "In hospital",
            format!("{} · until {}", building_name(world, b), tick_clock(world, s.bed_until)),
            Target::Place(b),
        ),
        None => sec.line(
            "Ill at home",
            format!("off work until {}", tick_clock(world, s.until)),
            Tone::Warn,
        ),
    }
    if !s.treated {
        sec.line("", "Nobody reached them in time", Tone::Bad);
    }
}

/// A building's safety: fire engines, police and ambulances by their estimated response, crime nearby, damage by
/// fire. `None` for the stations themselves.
pub(super) fn safety_section(world: &World, id: BuildingId) -> Option<Section> {
    let b = world.buildings.get(id)?;
    if b.is_placed() {
        return None;
    }
    let fire = services::response_to(world, Service::Fire, id);
    let mut sec = Section::folding(
        match fire {
            Some(t) => format!("Safety · fire engines in about {}", response_text(t)),
            None => "Safety · no fire station reaches it".to_string(),
        },
        FoldKey::Safety,
    );
    if services::damaged(world, id).is_some() {
        sec.line("Fire", "Damaged: a second fire burns it out", Tone::Bad);
    }
    for s in Service::EMERGENCY {
        let label = plural_title(s);
        // (The bands of the fire, police and health maps, so the panel and the map agree.)
        let response = services::response_to(world, s, id);
        let tone = match crate::shared::cover_band(s, response) {
            CoverBand::Covered => Tone::Good,
            CoverBand::Near => Tone::Warn,
            CoverBand::Beyond | CoverBand::Unreached => Tone::Bad,
        };
        match response {
            Some(t) => sec.line(label, format!("about {}", response_text(t)), tone),
            None => sec.line(label, format!("no {} reaches it", station_word(s)), tone),
        }
    }
    let crime = services::crime_at(world, b.center());
    sec.line(
        "Crime nearby",
        crime_word(crime),
        if crime >= 0.5 {
            Tone::Bad
        } else if crime >= 0.2 {
            Tone::Warn
        } else {
            Tone::Muted
        },
    );
    let care = services::care_at(world, b.center());
    sec.line(
        "Doctors",
        if care >= 0.99 {
            "a clinic or hospital close by"
        } else if care > 0.0 {
            "a clinic or hospital within reach"
        } else {
            "none within reach"
        },
        if care > 0.0 { Tone::Muted } else { Tone::Warn },
    );
    Some(sec)
}

/// Crime near a place in a word (`services::crime_at`, 0..1).
pub fn crime_word(c: f32) -> &'static str {
    if c >= 0.5 {
        "many break-ins"
    } else if c >= 0.2 {
        "some break-ins"
    } else if c > 0.02 {
        "now and then"
    } else {
        "none"
    }
}

/// The town's safety and health, one section per service, for the city window.
pub fn safety_sheet(v: &CivicView) -> Sheet {
    let mut s = Sheet {
        kind: SheetKind::City,
        title: "Safety & health".into(),
        ..Default::default()
    };
    let (today, yesterday) = (&v.today, &v.yesterday);
    let sum =
        |d: &CivicDay, k: &[usize], f: fn(&CivicDay) -> &[u16; 4]| -> u32 { k.iter().map(|&i| f(d)[i] as u32).sum() };
    let days = |a: u16, b: u16| format!("{a} today · {b} yesterday");
    for (i, sv) in Service::EMERGENCY.into_iter().enumerate() {
        let k = kinds_of(sv);
        let mut sec = Section::new(match sv {
            Service::Fire => "Fire",
            Service::Police => "Police",
            _ => "Health",
        });
        sec.line(
            match sv {
                Service::Fire => "Fire stations",
                Service::Police => "Police stations",
                _ => "Clinics, hospitals",
            },
            if v.stations[i] == 0 {
                "none yet".to_string()
            } else {
                format!("{} · {}", v.stations[i], vehicles_word(class_of(sv), v.vehicles[i]))
            },
            if v.stations[i] == 0 { Tone::Warn } else { Tone::Normal },
        );
        sec.bar(
            "Out on calls",
            format!("{} of {}", v.out[i], v.vehicles[i]),
            v.out[i] as f32 / v.vehicles[i].max(1) as f32,
        );
        sec.bar(
            "In cover",
            format!(
                "{} of buildings",
                format::percent((v.covered[i] * 100.0).round() / 100.0)
            ),
            v.covered[i],
        );
        if sv == Service::Health {
            let (taken, all) = v.beds;
            sec.bar(
                "Beds",
                format!("{taken} of {all} taken"),
                taken as f32 / all.max(1) as f32,
            );
        }
        for &kind in k {
            let label = kind_label(IncidentKind::ALL[kind]);
            sec.line(label, days(today.calls[kind], yesterday.calls[kind]), Tone::Normal);
        }
        let in_time = sum(today, k, |d| &d.in_time);
        let reached = today.responses[i] as u32;
        sec.line(
            "In time today",
            reached_text(in_time, reached, true),
            in_time_tone(in_time, reached),
        );
        sec.line(
            "In time yesterday",
            reached_text(sum(yesterday, k, |d| &d.in_time), yesterday.responses[i] as u32, false),
            Tone::Muted,
        );
        sec.line(
            "Average response",
            match (today.mean_response_s(sv), yesterday.mean_response_s(sv)) {
                (Some(a), Some(b)) => format!("{} · {} yesterday", response_text(a), response_text(b)),
                (Some(a), None) => response_text(a),
                (None, Some(b)) => format!("{} yesterday", response_text(b)),
                (None, None) => "\u{2014}".to_string(),
            },
            Tone::Normal,
        );
        let open: u32 = k.iter().map(|&i| v.open[i]).sum();
        sec.line(
            "Open now",
            format::group(open as u64),
            if open > 0 { Tone::Warn } else { Tone::Muted },
        );
        let unanswered = sum(today, k, |d| &d.unanswered);
        if unanswered > 0 {
            sec.line("Nobody came", format!("{unanswered} today"), Tone::Bad);
        }
        match sv {
            Service::Fire => {
                sec.line(
                    "Damaged",
                    format!("{} today · {} under repair", today.damaged, v.damaged),
                    if today.damaged > 0 { Tone::Warn } else { Tone::Muted },
                );
                sec.line(
                    "Burnt out",
                    days(today.burnt, yesterday.burnt),
                    if today.burnt > 0 { Tone::Bad } else { Tone::Muted },
                );
                sec.line(
                    "Ruins",
                    format::group(v.ruins as u64),
                    if v.ruins > 0 { Tone::Warn } else { Tone::Muted },
                );
            }
            Service::Police => sec.line("Thieves caught", days(today.caught, yesterday.caught), Tone::Normal),
            _ => {
                sec.line("Ill at home", format::group(v.sick as u64), Tone::Normal);
                sec.line("Treated", days(today.treated, yesterday.treated), Tone::Normal);
                sec.line(
                    "Not reached",
                    days(today.untreated, yesterday.untreated),
                    if today.untreated > 0 { Tone::Warn } else { Tone::Muted },
                );
                sec.line(
                    "Died untreated",
                    days(today.deaths, yesterday.deaths),
                    if today.deaths + yesterday.deaths > 0 {
                        Tone::Bad
                    } else {
                        Tone::Muted
                    },
                );
            }
        }
        s.sections.push(sec);
    }
    s
}

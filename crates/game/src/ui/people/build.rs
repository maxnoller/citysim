//! Building the sheets the side panel and the city window show: a person, a place, a vehicle, the city.

use super::*;

/// Where to look for a person on the map now: their car (at its drawn
/// lane pose), the building they are in, or, on a trip the map does not
/// draw (on foot, or a car beyond the cars shown), the place they are
/// going: there is nothing to see on the way.
pub fn person_position(world: &World, id: CitizenId) -> Option<[f32; 2]> {
    if let Some((_, w)) = citysim_sim::walk::walker_of(world, id) {
        return Some(w.pos);
    }
    // At their parked car, about to pull out.
    if let Some(p) = citysim_sim::parking::car_position(world, id)
        && citysim_sim::inspect::citizen(world, id).is_some_and(|v| v.trip.is_some_and(|t| t.vehicle.is_none()))
    {
        return Some(p);
    }
    // On a bus or at a stop.
    if let Some(p) = citysim_sim::transit::where_is(world, id) {
        return Some(p);
    }
    let v = inspect::citizen(world, id)?;
    if let Some(t) = v.trip {
        return match t.vehicle.and_then(|c| world.vehicles.get(c)) {
            Some(car) => Some(citysim_sim::drive::vehicle_pose(world, car).0),
            None => world.buildings.get(t.to).map(|b| b.center()),
        };
    }
    inspect::citizen_pos(world, id)
}

/// A trip the map does not draw: on foot, a lift, or a car beyond the cars
/// shown.
pub fn trip_unseen(world: &World, t: &inspect::TripView) -> bool {
    t.vehicle.is_none_or(|c| !world.vehicles.contains_key(c))
        && !(t.mode == TravelMode::Walking && t.eta_tick.is_none())
}

/// Why a trip is not on the map, in words.
pub(super) fn unseen_words(t: &inspect::TripView) -> &'static str {
    match t.mode {
        TravelMode::Walking => {
            "On foot where the map shows nobody (too many walking at once): the marker shows where they should be \
             by now"
        }
        TravelMode::NoCar => "Without a car they go by lift or bus: the marker shows where they should be by now",
        TravelMode::Transit => {
            "Walking to or from a stop where the map shows nobody: the marker shows where they should be by now"
        }
        _ => {
            "Off screen: the map shows up to 125 cars per 1,000 residents, the rest drive in the same traffic. The \
             marker shows where they should be by now"
        }
    }
}

/// What a person is doing, in words, and what comes next.
pub(super) fn doing(world: &World, id: CitizenId) -> (String, String) {
    let Some(p) = inspect::plan(world, id) else {
        return (String::new(), String::new());
    };
    let now = world.time.tick;
    // Leisure at midday is a lunch: on the way there, or there now (then
    // back to work or home from lunch).
    let lunch_trip = p
        .trip
        .is_some_and(|t| matches!(t.reason, TripReason::LunchBreak | TripReason::OutForLunch));
    let at_lunch = p.trip.is_none()
        && p.activity == Activity::Leisure
        && p.next
            .is_some_and(|n| n.activity == Activity::Working || n.reason == Some(TripReason::HomeFromLunch));
    // A pupil at school, or on the way there.
    let at_school = p.trip.is_none() && super::education::at_school(world, id);
    let to_school = p.trip.is_some_and(|t| trip_word(world, id, &t) == "to school");
    let activity = |a: Activity, lunch: bool| {
        if lunch && a == Activity::Leisure {
            "At lunch"
        } else if at_school && a == Activity::Working {
            "At school"
        } else {
            activity_word(a)
        }
    };
    let doing = match p.trip {
        // On a car trip: to the car, looking for a space, from the car.
        Some(t) if let Some(w) = car_stage_word(world, id) => {
            format!("{w} · {} so far", travel(now.saturating_sub(t.departed_tick)))
        }
        Some(t) => {
            let how = match t.mode {
                TravelMode::Driving => "Driving",
                TravelMode::Passenger => "Riding",
                TravelMode::NoCar => "Getting a lift",
                TravelMode::Walking => "Walking",
                TravelMode::Transit => "By bus",
            };
            format!(
                "{how} {} · {} so far",
                trip_word(world, id, &t),
                travel(now.saturating_sub(t.departed_tick))
            )
        }
        None => match p.until_tick {
            Some(u) if u > now => format!("{} until {}", activity(p.activity, at_lunch), tick_clock(world, u)),
            _ => activity(p.activity, at_lunch).to_string(),
        },
    };
    let next = match p.next {
        Some(n) => {
            let when = n
                .at_tick
                .map(|t| format!(" at {}", tick_clock(world, t)))
                .unwrap_or_default();
            let place = n
                .place
                .filter(|_| n.activity != Activity::Home)
                .map(|b| format!(" · {}", building_name(world, b)))
                .unwrap_or_default();
            match (n.activity, n.purpose, p.trip.is_some()) {
                (_, _, true) if to_school => match n.at_tick {
                    Some(t) => format!("Expected about {}, then at school", tick_clock(world, t)),
                    None => "Then at school".into(),
                },
                (_, _, true) => match n.at_tick {
                    Some(t) => format!(
                        "Expected about {}, then {}",
                        tick_clock(world, t),
                        activity(n.activity, lunch_trip).to_lowercase()
                    ),
                    None => format!("Then {}", activity(n.activity, lunch_trip).to_lowercase()),
                },
                (Activity::Travelling, Some(TripPurpose::ToWork), _) => format!("Leaves for work{when}{place}"),
                (Activity::Travelling, Some(TripPurpose::ToHome), _) => match n.reason {
                    Some(
                        r @ (TripReason::HomeFromLunch | TripReason::HomeFromNightOut | TripReason::HomeFromShopping),
                    ) => {
                        format!("Heads {}{when}", reason_word(r))
                    }
                    _ => format!("Heads home{when}"),
                },
                (Activity::Travelling, Some(_), _) if let Some(r) = n.reason => {
                    format!("Sets off {}{when}", reason_word(r))
                }
                (Activity::Travelling, Some(_), _) => format!("Sets off{when}"),
                (Activity::Sleeping, _, _) => format!("Bed{when}"),
                // "Sleeping until 07:06" already says when they get up.
                (Activity::Home, _, _) if p.activity == Activity::Sleeping => String::new(),
                (a, _, _) => format!("Then {}{when}{place}", activity_word(a).to_lowercase()),
            }
        }
        None => String::new(),
    };
    (doing, next)
}

/// What someone on a car trip is doing when it is not the drive itself.
pub fn car_stage_word(world: &World, id: CitizenId) -> Option<&'static str> {
    use citysim_sim::parking::CarStage;
    match citysim_sim::parking::stage(world, id)? {
        CarStage::WalkingToCar => Some("Walking to their car"),
        CarStage::LookingForParking => Some("Looking for parking"),
        CarStage::WalkingFromCar => Some("Walking from the car"),
        CarStage::Driving => None,
    }
}

/// The trip bar of a journey (`who`: the person it is about, for the steps
/// of a car trip).
pub(super) fn trip_bar(world: &World, t: &inspect::TripView, who: Option<CitizenId>) -> TripBar {
    let now = world.time.tick;
    let stage = who.and_then(|w| car_stage_word(world, w));
    let how = match t.mode {
        TravelMode::Driving => "Driving",
        TravelMode::Passenger => "Riding",
        TravelMode::NoCar => "Getting a lift",
        TravelMode::Walking => "Walking",
        TravelMode::Transit => "By bus",
    };
    let done = now.saturating_sub(t.departed_tick);
    let late = now > t.expected_tick;
    let (left, progress) = if late {
        // Past the expected arrival: the bar shows the road still ahead
        // (at the car's way of going), never a full bar.
        let ahead = t
            .vehicle
            .and_then(|v| world.vehicles.get(v))
            .map_or(done / 10, |car| road_ahead_ticks(world, car));
        (
            format!("{} late", travel(now - t.expected_tick)),
            (done as f32 / (done + ahead).max(1) as f32).clamp(0.0, 0.97),
        )
    } else {
        let total = t.expected_tick.saturating_sub(t.departed_tick).max(1);
        (
            format!("{} to go", travel(t.expected_tick - now)),
            (done as f32 / total as f32).clamp(0.0, 1.0),
        )
    };
    TripBar {
        title: {
            let why = who.map_or_else(|| reason_word(t.reason), |w| trip_word(world, w, t));
            match stage {
                Some(w) => format!("{w}, {why}"),
                None => format!("{how} {why}"),
            }
        },
        on_foot: t.mode == TravelMode::Walking,
        left,
        late,
        progress,
        from: t.from.map_or("The highway".into(), |b| building_name(world, b)),
        to: building_name(world, t.to),
    }
}

/// Ticks a car still needs for the rest of its route, at the speed cars
/// manage in town right now (never below a crawl).
pub(super) fn road_ahead_ticks(world: &World, car: &citysim_sim::Vehicle) -> u64 {
    let len = |s| world.roads.segments.get(s).map_or(0.0, |seg| seg.length);
    let here = car.segment.map_or(0.0, |s| (len(s) - car.progress).max(0.0));
    // The last segment is driven part of the way: count half of it.
    let n = car.route.len();
    let rest: f32 = car
        .route
        .iter()
        .enumerate()
        .map(|(i, &s)| if i + 1 == n { len(s) * 0.5 } else { len(s) })
        .sum();
    let speed = world.stats.avg_speed.max(3.0);
    ((here + rest) / speed * citysim_sim::TICKS_PER_SECOND as f32) as u64
}

/// The selected person's trip, as the map draws it: where they are going
/// and why, how far and how long it still is, and a jump to the place.
/// Before a trip: the next one they will make, as planned.
pub(super) fn route_section(
    world: &World,
    id: CitizenId,
    trip: Option<&inspect::TripView>,
    bar: Option<&TripBar>,
    routes: &mut crate::ui::route::TripCache,
) -> Option<Section> {
    let r = routes.person(world, id)?;
    let dest = r.destination?;
    let to = dest
        .building
        .map_or("The highway".to_string(), |b| building_name(world, b));
    // (No length when nothing is drawn: a bus rider's way is the line's.)
    let km = Some(crate::ui::route::path_length(&r.points))
        .filter(|&m| m >= 1.0)
        .map(crate::ui::readout::metres);
    let mut sec;
    match (trip, r.state) {
        (Some(t), _) => {
            sec = Section::new("Route");
            sec.jump("Going to", to);
            sec.line("Why", super::education::trip_text(world, id, t), Tone::Normal);
            let time = bar.filter(|b| !b.late).map(|b| format!("about {}", b.left));
            let left = match (km, time) {
                (Some(k), Some(t)) => format!("{k} · {t}"),
                (Some(k), None) => k,
                (None, Some(t)) => t,
                (None, None) => String::new(),
            };
            if !left.is_empty() {
                sec.line("Still to go", left, Tone::Normal);
            }
            if r.state == crate::shared::RouteState::Unseen && r.at.is_none() {
                sec.line(
                    "",
                    "Dashed on the map: the way by road (not drawn under way)",
                    Tone::Muted,
                );
            }
        }
        (None, _) => {
            let p = inspect::plan(world, id)?;
            let next = p.next?;
            sec = Section::new("Next trip");
            sec.jump("Going to", to);
            if super::education::at_school(world, id) && next.purpose == Some(TripPurpose::ToHome) {
                sec.line("Why", "Going home from school", Tone::Normal);
            } else if let Some(r) = next.reason {
                sec.line("Why", r.text(), Tone::Normal);
            } else if let Some(pp) = next.purpose {
                sec.line("Why", purpose_title(pp), Tone::Normal);
            }
            if let Some(at) = next.at_tick {
                let now = world.time.tick;
                sec.line(
                    "Leaves",
                    if at > now {
                        format!("{} · in {}", tick_clock(world, at), span(at - now))
                    } else {
                        "Any moment".into()
                    },
                    Tone::Normal,
                );
            }
            if let Some(k) = km {
                sec.line("By road", k, Tone::Normal);
            }
            sec.line("", "Dashed on the map: the way they will drive", Tone::Muted);
        }
    }
    Some(sec)
}

/// Everything about one person (`routes`: their trip, traced once).
pub fn person_sheet(world: &World, id: CitizenId, routes: &mut crate::ui::route::TripCache) -> Option<Sheet> {
    let v = inspect::citizen(world, id)?;
    let c = v.citizen;
    let h = v.household;
    let headline = match c.job {
        Some(j) => format!(
            "{} job · {}",
            capitalise(tier_word(j.tier)),
            building_name(world, j.workplace)
        ),
        None if c.retired => "Retired".into(),
        None if c.homemaker => "Looks after the home".into(),
        None if let Some(h) = super::education::pupil_headline(world, id) => h,
        None if c.student() => "Student".into(),
        None if c.job_seeker() => "Looking for work".into(),
        None => capitalise(stage_word(c.stage)),
    };
    let mut actions = vec![Link::new("Home", building_name(world, v.home), Target::Place(v.home)).kind(LinkKind::Home)];
    if let Some(j) = c.job {
        actions.push(
            Link::new("Work", building_name(world, j.workplace), Target::Place(j.workplace)).kind(LinkKind::Work),
        );
    }
    let mood_reason = inspect::happiness_reasons(world, id).and_then(|rs| {
        rs.iter()
            .filter(|r| r.value < 0.6)
            .min_by(|a, b| a.value.total_cmp(&b.value))
            .map(|r| r.part.complaint().to_string())
    });
    let mut s = Sheet {
        kind: SheetKind::Person,
        title: name(world, id),
        headline,
        subtitle: format!("Age {} · household of {}", v.age_years(), v.members.len()),
        trip: v.trip.map(|t| trip_bar(world, &t, Some(id))),
        mood_reason,
        actions,
        portrait: Some(portrait(c.seed, c.stage)),
        mood: Some(c.happiness.total),
        at: routes
            .person(world, id)
            .and_then(|t| t.at)
            .or_else(|| person_position(world, id)),
        vehicle: v.trip.and_then(|t| t.vehicle),
        inside: v.inside,
        ..Default::default()
    };
    // Now and next.
    // (A patient's call or ride comes before their day.)
    let (now, next) = care_now(world, id).map_or_else(|| doing(world, id), |n| (n, String::new()));
    let mut sec = Section::new("Now");
    sec.line("", now, Tone::Normal);
    if !next.is_empty() {
        sec.line("", next, Tone::Muted);
    }
    if let Some(t) = v.trip {
        // (On foot to or from their car, or about to pull out: on the map.)
        let car_steps = citysim_sim::parking::stage(world, id)
            .is_some_and(|s| s != citysim_sim::parking::CarStage::Driving)
            || citysim_sim::walk::walker_of(world, id).is_some()
            // (On a bus, or waiting at a stop: on the map.)
            || citysim_sim::transit::where_is(world, id).is_some();
        if trip_unseen(world, &t) && !car_steps {
            sec.line("", unseen_words(&t), Tone::Muted);
        }
        if let Some(car) = t.vehicle.filter(|c| world.vehicles.contains_key(*c)) {
            sec.link("In", "their car", Target::Vehicle(car));
        }
        if let Some(from) = t.from {
            sec.link("From", building_name(world, from), Target::Place(from));
        }
        sec.link("To", building_name(world, t.to), Target::Place(t.to));
    } else if let Some(b) = v.inside
        && b != v.home
    {
        sec.link("At", building_name(world, b), Target::Place(b));
    }
    sick_lines(world, id, &mut sec);
    s.sections.push(sec);
    // A trip by bus: its rides, the one under way.
    if let Some(sec) = ride_section(world, id) {
        s.sections.push(sec);
    }
    // The trip on the map: where to, why, how far and how long.
    if let Some(sec) = route_section(world, id, v.trip.as_ref(), s.trip.as_ref(), routes) {
        s.sections.push(sec);
    }
    // Home and work.
    let mut sec = Section::folding("Life", FoldKey::Life);
    sec.link("Home", building_name(world, v.home), Target::Place(v.home));
    match c.job {
        Some(j) => {
            let shift = format!(
                "{}–{}",
                clock(j.shift.start as u64),
                clock((j.shift.start + j.shift.length) as u64 % balance::TICKS_PER_DAY as u64)
            );
            sec.link(
                "Work",
                format!("{} · {shift}", building_name(world, j.workplace)),
                Target::Place(j.workplace),
            );
            sec.line(
                "Wage",
                format!(
                    "{}/day · {}{}",
                    format::money(j.wage as i64),
                    tier_needs(j.tier),
                    if j.part_time { ", part time" } else { "" }
                ),
                Tone::Normal,
            );
        }
        None if c.retired => sec.line("Work", "Retired", Tone::Muted),
        None if c.homemaker => sec.line("Work", "Looks after the home", Tone::Muted),
        None if c.student() => sec.line("Work", "Studying", Tone::Muted),
        None if c.job_seeker() => sec.line(
            "Work",
            format!("Looking for a job ({} days)", c.unemployed_days),
            Tone::Warn,
        ),
        None => sec.line(
            "Work",
            if c.stage == LifeStage::Child {
                "Too young"
            } else {
                "None"
            },
            Tone::Muted,
        ),
    }
    super::education::school_lines(world, id, &mut sec);
    if c.last_commute_s > 0.0 && c.job.is_some() {
        sec.line(
            "Last commute",
            format!("{} by car", crate::ui::bar::commute_text(c.last_commute_s)),
            Tone::Muted,
        );
    }
    s.sections.push(sec);
    // Household.
    let mut sec = Section::folding(
        format!("{} household · {}", kind_word(h.kind), family_name(h.seed)),
        FoldKey::Household,
    );
    for &m in v.members {
        if m == id {
            continue;
        }
        if let Some(mc) = world.citizens.get(m) {
            let what = match (&mc.location, mc.activity) {
                _ if let Some(w) = super::education::pupil_state(world, m) => w.to_string(),
                (citysim_sim::citizens::Location::Travelling(_), _) => {
                    trip_reason(world, m).map_or("on the way".into(), |r| format!("on the way {}", reason_word(r)))
                }
                (_, a) => activity_word(a).to_lowercase(),
            };
            sec.link(
                format!("{} {}", given_name(world, m), mc.age_years()),
                what,
                Target::Person(m),
            );
        }
    }
    let income = citysim_sim::life::daily_income(world, v.household_id);
    sec.line(
        "Money",
        format!(
            "{} · income {}/day · rent {}/day",
            format::money(h.money),
            format::money(income),
            format::money(h.rent)
        ),
        if h.money < 0 { Tone::Bad } else { Tone::Normal },
    );
    if h.austerity {
        sec.line("", "Saving: only buys what they need", Tone::Warn);
    }
    s.sections.push(sec);
    // Happiness with its reasons.
    let mut sec = Section::folding(
        match &s.mood_reason {
            Some(r) => format!("{} · {}", mood_word(c.happiness.total), r.to_lowercase()),
            None => format!(
                "{} · {}",
                mood_word(c.happiness.total),
                format::percent((c.happiness.total * 100.0).round() / 100.0)
            ),
        },
        FoldKey::Happiness,
    );
    if let Some(reasons) = inspect::happiness_reasons(world, id) {
        for r in reasons {
            sec.bar(part_title(r.part), r.text, r.value);
        }
    }
    s.sections.push(sec);
    // Journal, newest first.
    let mut sec = Section::folding(
        match c.journal.last() {
            Some(e) => format!("Journal · {}", journal_words(world, e.event).to_lowercase()),
            None => "Journal".into(),
        },
        FoldKey::Journal,
    );
    for e in c.journal.iter().rev().take(6) {
        sec.line(format!("Day {}", e.day), journal_words(world, e.event), Tone::Muted);
    }
    if c.journal.is_empty() {
        sec.line("", "Nothing yet", Tone::Muted);
    }
    s.sections.push(sec);
    Some(s)
}

/// Who lives or works in a building.
/// The sheet of a building the player placed: what it makes and how much of it is used, its network, what it
/// costs, its funding (steps of 10 %), and what it goes without.
pub fn facility_sheet(world: &World, id: BuildingId) -> Option<Sheet> {
    use citysim_sim::services::{self, Service};
    let b = world.buildings.get(id)?;
    let v = services::facility_view(world, id)?;
    let spec = v.spec;
    let amount = |s: Service, a: f32| crate::ui::readout::amount_text(s, a);
    let station = spec.provides.map(|p| p.0).filter(|s| s.is_emergency());
    let headline = match spec.provides {
        _ if let Some(sv) = station => station_headline(world, id, sv),
        _ if is_refuse(v.placed.facility) => refuse_headline(world, id, &v),
        _ if is_school(v.placed.facility) => school_headline(world, id),
        _ if v.placed.facility.is_parking() => format!("{} of {} spaces taken", v.spaces.0, v.spaces.1),
        _ if spec.store > 0.0 => format!("Holds {:.0} of {:.0} m³", v.stored, spec.store),
        Some((s, _)) => format!(
            "Gives {} of {} it could",
            amount(s, v.output.used),
            amount(s, v.output.available)
        ),
        None => String::new(),
    };
    let group = spec.group.name();
    let mut s = Sheet {
        kind: SheetKind::Facility(v.placed.facility),
        title: spec.name.to_string(),
        headline,
        subtitle: format!("{group} · built by the town"),
        at: Some(b.center()),
        inside: Some(id),
        ..Default::default()
    };
    let refuse = is_refuse(v.placed.facility);
    let school = v.placed.facility.school_level();
    let mut sec = Section::new("Overview");
    if let Some(sv) = station {
        station_overview(world, id, &v, sv, &mut sec);
    } else if school.is_some() {
        school_overview(world, id, &v, &mut sec);
    } else if refuse && v.placed.facility != citysim_sim::Facility::Incinerator {
        refuse_overview(world, id, &v, &mut sec);
    } else if let Some((sv, _)) = spec.provides {
        if v.placed.facility.is_parking() {
            sec.bar(
                "Spaces",
                format!("{} of {} taken", v.spaces.0, v.spaces.1),
                v.spaces.0 as f32 / v.spaces.1.max(1) as f32,
            );
        } else if spec.store > 0.0 {
            sec.bar(
                "Water stored",
                format!("{:.0} of {:.0} m³", v.stored, spec.store),
                v.stored / spec.store.max(1.0),
            );
        } else {
            sec.bar(
                "In use",
                format!("{} of {}", amount(sv, v.output.used), amount(sv, v.capacity)),
                v.output.used / v.capacity.max(1e-3),
            );
        }
        if refuse {
            // (The incinerator: its power above, its refuse here.)
            refuse_overview(world, id, &v, &mut sec);
        }
    }
    for &(n, a) in spec.needs {
        let lacks = v.lack.has(n);
        sec.line(
            format!("Needs {}", n.name().to_lowercase()),
            if lacks {
                format!("{}: none, it stands idle", amount(n, a))
            } else {
                amount(n, a)
            },
            if lacks { Tone::Bad } else { Tone::Muted },
        );
    }
    if !v.connected {
        sec.line("Road", "Its drive meets no road", Tone::Bad);
    }
    sec.line("Upkeep", format!("{}/day", format::money(v.upkeep)), Tone::Normal);
    if spec.fuel_per_unit > 0.0 {
        sec.line(
            "Fuel",
            format!("{}/MWh made", format::money(spec.fuel_per_unit.round() as i64)),
            Tone::Muted,
        );
    }
    s.sections.push(sec);
    if let Some(sv) = station {
        s.sections.push(station_record(world, id, sv));
        s.sections.push(station_runs(world, id, sv));
    } else if v.placed.facility.is_depot() {
        s.sections.push(depot_rounds(world, id));
    } else if school.is_some() {
        s.sections.push(school_pupils(world, id));
    }
    let mut fund = Section::new("Budget");
    let f = v.placed.funding as f32;
    fund.bar(
        "Funding",
        format!("{f:.0}% · capacity and upkeep follow"),
        (f - services::FUNDING_MIN as f32) / (services::FUNDING_MAX - services::FUNDING_MIN) as f32,
    );
    if v.placed.funding > services::FUNDING_MIN {
        fund.link("Fund less", "−10%", Target::Funding(id, -10));
    }
    if v.placed.funding < services::FUNDING_MAX {
        fund.link("Fund more", "+10%", Target::Funding(id, 10));
    }
    s.sections.push(fund);
    if let Some(sv) = station {
        s.sections.push(station_town(world, sv));
    } else if refuse {
        s.sections.push(refuse_town(world));
    } else if let Some(level) = school {
        s.sections.push(school_town(world, level));
    } else if let Some((sv, _)) = spec.provides.filter(|_| !v.placed.facility.is_parking()) {
        let n = services::totals(world, sv);
        let mut net = Section::new(format!("{} in the town", sv.name()));
        net.line("Supply", amount(sv, n.supply), Tone::Normal);
        net.line("Demand", amount(sv, n.demand), Tone::Normal);
        net.line(
            "Going without",
            format!("{} buildings", n.short),
            if n.short > 0 { Tone::Bad } else { Tone::Good },
        );
        if n.import > 0.0 {
            net.line("Bought in at the highway", amount(sv, n.import), Tone::Muted);
        }
        if n.export > 0.0 {
            net.line("Sold at the highway", amount(sv, n.export), Tone::Good);
        }
        s.sections.push(net);
    }
    Some(s)
}

/// Lines for what a building goes without (power, water, sewers, clean water), for its sheet.
fn lack_lines(world: &World, id: BuildingId, sec: &mut Section) {
    use citysim_sim::Service;
    let l = world.services.lack(id);
    for sv in l.services() {
        let what = match sv {
            Service::Power => "No power: shops shut, lights out",
            Service::Water => "No water from the taps",
            Service::Sewage => "Sewage backing up",
            _ => continue,
        };
        sec.line(sv.name(), what, Tone::Bad);
    }
    if l.dirty_water() {
        sec.line("Water", "Drawn downstream of sewage: unsafe", Tone::Warn);
    }
}

pub fn place_sheet(world: &World, id: BuildingId) -> Option<Sheet> {
    let b = world.buildings.get(id)?;
    if b.is_placed() {
        return facility_sheet(world, id);
    }
    let v = inspect::building(world, id)?;
    let mut s = Sheet {
        kind: if b.has_homes() {
            SheetKind::Home
        } else {
            SheetKind::Workplace
        },
        title: building_name(world, id),
        headline: {
            let mut parts = Vec::new();
            if b.has_homes() {
                parts.push(format!(
                    "{} households · {} residents",
                    v.households.len(),
                    v.uses.residents()
                ));
            }
            if b.has_jobs() {
                parts.push(format!("{} of {} jobs filled", v.uses.workers(), v.uses.jobs()));
            }
            parts.join(" · ")
        },
        subtitle: format!("{} · level {}", uses_title(&v.uses), b.level),
        at: Some(b.center()),
        inside: Some(id),
        ..Default::default()
    };
    let mut sec = Section::new("Overview");
    // One bar per use, from the street up.
    for u in v.uses.iter() {
        let what = if u.kind == Use::Homes {
            "residents"
        } else {
            "jobs filled"
        };
        sec.bar(
            use_word(u.kind),
            format!("{} of {} {what}", u.occupied, u.capacity),
            u.occupied as f32 / u.capacity.max(1) as f32,
        );
    }
    lack_lines(world, id, &mut sec);
    if citysim_sim::services::damaged(world, id).is_some() {
        sec.line("Fire", "Damaged by fire: being repaired", Tone::Bad);
    }
    if let Some(l) = refuse_line(world, id) {
        sec.items.push(Item::Line(l));
    }
    if b.has_homes()
        && let Some(l) = home_school_line(world, id)
    {
        sec.items.push(Item::Line(l));
    }
    if b.has_homes() {
        let home = inspect::residents(world, id)
            .filter(|&c| world.citizens.get(c).is_some_and(|c| c.location.building() == Some(id)))
            .count();
        let guests = inspect::inside(world, id).count().saturating_sub(home);
        sec.line(
            "In right now",
            if guests > 0 {
                format!("{home} at home · {guests} visiting")
            } else {
                format!("{home} at home")
            },
            Tone::Normal,
        );
        sec.line(
            "Rent",
            format!("{}/day from all households", format::money(v.rent_per_day)),
            Tone::Normal,
        );
    }
    if b.has_jobs() {
        sec.line(
            "Inside now",
            format!("{} at work · {} visitors", v.staff_present, v.visitors),
            Tone::Normal,
        );
        sec.line("Wages", format!("{}/day", format::money(v.wages_per_day)), Tone::Normal);
        if v.stock_cap > 0.0 {
            sec.bar(
                "Shelves",
                format!("{:.0} of {:.0} · sold {:.0} today", v.stock, v.stock_cap, v.sold_today),
                v.stock / v.stock_cap,
            );
        }
    }
    s.sections.push(sec);
    if let Some(sec) = land_section(world, id) {
        s.sections.push(sec);
    }
    if let Some(sec) = safety_section(world, id) {
        s.sections.push(sec);
    }
    if b.has_homes() {
        // One foldable list: each household's name line, then its people.
        let mut sec = Section::folding(
            format!(
                "Who lives here · {} {}",
                v.households.len(),
                if v.households.len() == 1 {
                    "household"
                } else {
                    "households"
                }
            ),
            FoldKey::Residents,
        );
        for &hid in v.households.iter().take(8) {
            let Some(h) = world.households.get(hid) else { continue };
            sec.line(
                format!("{} · {}", family_name(h.seed), kind_word(h.kind).to_lowercase()),
                format!("rent {}/day", format::money(h.rent)),
                Tone::Muted,
            );
            for &m in &h.citizens {
                let Some(c) = world.citizens.get(m) else { continue };
                let here = c.location.building() == Some(id);
                let what = match &c.location {
                    _ if let Some(w) = super::education::pupil_state(world, m) => format!("out · {w}"),
                    citysim_sim::citizens::Location::Travelling(_) => {
                        trip_reason(world, m).map_or("out".into(), |r| format!("out, {}", reason_word(r)))
                    }
                    _ if here => format!("in · {}", activity_word(c.activity).to_lowercase()),
                    _ => format!("out · {}", activity_word(c.activity).to_lowercase()),
                };
                sec.link(
                    format!("  {} {}", given_name(world, m), c.age_years()),
                    what,
                    Target::Person(m),
                );
            }
        }
        if v.households.len() > 8 {
            sec.line(
                "",
                format!("and {} more households", v.households.len() - 8),
                Tone::Muted,
            );
        }
        s.sections.push(sec);
    } else {
        let mut sec = Section::folding(format!("Who works here · {}", v.workers.len()), FoldKey::Workers);
        let mut rows: Vec<(bool, CitizenId)> = v
            .workers
            .iter()
            .map(|&w| {
                (
                    world.citizens.get(w).is_some_and(|c| c.location.building() == Some(id)),
                    w,
                )
            })
            .collect();
        // Those inside first.
        rows.sort_by_key(|r| !r.0);
        for &(here, w) in rows.iter().take(10) {
            let Some(c) = world.citizens.get(w) else { continue };
            let wage = c.job.map_or(0, |j| j.wage as i64);
            sec.link(
                name(world, w),
                format!("{} · {}/day", if here { "in" } else { "away" }, format::money(wage)),
                Target::Person(w),
            );
        }
        if rows.len() > 10 {
            sec.line("", format!("and {} more", rows.len() - 10), Tone::Muted);
        }
        if rows.is_empty() {
            sec.line("", "Nobody yet", Tone::Muted);
        }
        s.sections.push(sec);
    }
    Some(s)
}

/// What a building's land is worth and why (`inspect::land`).
fn land_section(world: &World, id: BuildingId) -> Option<Section> {
    let l = inspect::land(world, id)?;
    let b = world.buildings.get(id)?;
    let mut sec = Section::folding(format!("Land · {}", l.band.to_lowercase()), FoldKey::Land);
    let tone = match l.band {
        "High" | "Good" => Tone::Good,
        "Low" => Tone::Warn,
        "Poor" => Tone::Bad,
        _ => Tone::Normal,
    };
    sec.line(
        "Land value",
        format!(
            "{}/m\u{b2} · {}",
            format::money(l.price_m2 as i64),
            l.band.to_lowercase()
        ),
        tone,
    );
    if let Some(d) = &l.declining {
        sec.line("", d.clone(), Tone::Bad);
    }
    let mut reasons: Vec<(String, bool)> = l.reasons.iter().take(6).map(|r| (r.text.clone(), r.good)).collect();
    // (Overdue refuse nearby lowers the land: said here while the land's own reasons leave it out.)
    let refuse = citysim_sim::services::waste::waste_at(world, b.center());
    if refuse > 0.15 && !reasons.iter().any(|r| r.0.to_lowercase().contains("refuse")) {
        reasons.push((
            if refuse > 0.6 {
                "Refuse piling up all around"
            } else {
                "Refuse piling up nearby"
            }
            .into(),
            false,
        ));
    }
    for (text, good) in reasons {
        sec.line(
            text,
            if good { "raises it" } else { "lowers it" },
            if good { Tone::Good } else { Tone::Bad },
        );
    }
    sec.line(
        "Noise · air",
        format!("{:.0} dB · {}", l.noise_db, air_word(l.air)),
        Tone::Muted,
    );
    let max = citysim_sim::balance::MAX_LEVEL[match b.zone {
        citysim_sim::Zone::Residential => 0,
        citysim_sim::Zone::Commercial => 1,
        citysim_sim::Zone::Industrial => 2,
        citysim_sim::Zone::Mixed => 3,
        _ => 4,
    }];
    if l.level_cap < max && b.level >= l.level_cap {
        sec.line("", format!("Its land keeps it at level {}", l.level_cap), Tone::Warn);
    }
    Some(sec)
}

/// Air in a word (as the air map's legend says it).
fn air_word(air: f32) -> String {
    let scale = crate::shared::field_scale(crate::shared::OverlayMode::Air);
    let name = scale
        .and_then(|s| s.stops.iter().rev().find(|st| air >= st.0).or(s.stops.first()))
        .map_or("clean", |st| st.2);
    format!("{} air", name.to_lowercase())
}

/// A car or truck.
pub fn vehicle_sheet(world: &World, id: VehicleId) -> Option<Sheet> {
    if let Some(r) = citysim_sim::services::run_of(world, id) {
        return service_vehicle_sheet(world, id, &r);
    }
    if let Some(r) = citysim_sim::services::waste::round_of_vehicle(world, id) {
        return refuse_lorry_sheet(world, id, &r);
    }
    let v = inspect::vehicle(world, id)?;
    let veh = world.vehicles.get(id)?;
    let truck = v.purpose == TripPurpose::Goods;
    // What the vehicle is, by its trip and class (gfx draws the same: a
    // moving van for a household moving; for goods a delivery van, a lorry
    // or an articulated lorry).
    let moving = matches!(v.purpose, TripPurpose::MoveIn | TripPurpose::MoveOut);
    let long_haul = truck && (v.origin == Place::Entry || v.destination == Place::Entry);
    let driver_trip = v
        .driver
        .or(v.owner)
        .and_then(|c| inspect::citizen(world, c))
        .and_then(|cv| cv.trip)
        .filter(|t| t.vehicle == Some(id));
    let mut actions = Vec::new();
    if let Some(d) = v.driver.or(v.owner) {
        actions.push(Link::new("Driver", name(world, d), Target::Person(d)).kind(LinkKind::Driver));
    }
    let mut s = Sheet {
        kind: SheetKind::Vehicle,
        headline: if long_haul && v.destination == Place::Entry {
            "Taking goods out of town".to_string()
        } else if long_haul {
            "Bringing goods into town".to_string()
        } else if truck {
            "Delivering goods".to_string()
        } else if moving {
            format!(
                "{} · {} aboard",
                if v.purpose == TripPurpose::MoveIn {
                    "Moving in"
                } else {
                    "Moving out"
                },
                v.occupants
            )
        } else {
            format!("Going {} · {} aboard", reason_word(v.reason), v.occupants)
        },
        trip: driver_trip.map(|t| trip_bar(world, &t, t.driver)),
        actions,
        // Goods go in the vehicle of the trip's class, which gfx draws: a
        // panel van, a rigid lorry or an articulated lorry.
        title: if truck {
            match veh.class {
                citysim_sim::VehicleClass::Van => "Delivery van",
                citysim_sim::VehicleClass::Lorry => "Lorry",
                _ => "Articulated lorry",
            }
            .into()
        } else if moving {
            match v.driver.or(v.owner) {
                Some(d) => format!("{}'s moving van", name(world, d)),
                None => "Moving van".into(),
            }
        } else if let Some(d) = v.driver.or(v.owner) {
            format!("{}'s car", name(world, d))
        } else {
            "A car".into()
        },
        subtitle: if veh.stopped() {
            "Standing in traffic".into()
        } else {
            format!("Moving at {}", crate::ui::context::kmh(veh.speed))
        },
        at: Some(citysim_sim::drive::vehicle_pose(world, veh).0),
        vehicle: Some(id),
        ..Default::default()
    };
    let mut sec = Section::new("Trip");
    let place = |p: Place, b: Option<BuildingId>| match (p, b) {
        (Place::Entry, _) => ("the highway".to_string(), None),
        (_, Some(b)) => (building_name(world, b), Some(b)),
        _ => ("somewhere".to_string(), None),
    };
    for (label, (text, b)) in [
        ("From", place(v.origin, v.origin_building)),
        ("To", place(v.destination, v.destination_building)),
    ] {
        match b {
            Some(b) => sec.link(label, text, Target::Place(b)),
            None => sec.line(label, text, Tone::Normal),
        }
    }
    sec.line("Why", v.reason.text(), Tone::Normal);
    if let Some(pts) = crate::ui::route::vehicle_path(world, id) {
        let left = s.trip.as_ref().map(|t| t.left.clone());
        sec.line(
            "Still to go",
            match left {
                Some(l) if !s.trip.as_ref().is_some_and(|t| t.late) => {
                    format!(
                        "{} · about {l}",
                        crate::ui::readout::metres(crate::ui::route::path_length(&pts))
                    )
                }
                _ => crate::ui::readout::metres(crate::ui::route::path_length(&pts)),
            },
            Tone::Normal,
        );
    }
    if v.destination_building.is_some() || v.destination == Place::Entry {
        sec.jump("On the map", "Show where it goes");
    }
    // Travel time: how long the trip has taken on screen (the clock runs
    // 90 times faster).
    sec.line(
        "On the way",
        travel(world.time.tick.saturating_sub(v.requested_tick)),
        Tone::Normal,
    );
    if truck && v.cargo > 0.0 {
        sec.line("Cargo", format!("{:.0} units of goods", v.cargo), Tone::Normal);
    }
    s.sections.push(sec);
    let mut sec = Section::folding(format!("In the car · {}", v.occupants), FoldKey::Aboard);
    for c in inspect::occupants(world, id) {
        let role = if Some(c) == v.driver { "driving" } else { "passenger" };
        let age = world.citizens.get(c).map_or(0, |c| c.age_years());
        sec.link(name(world, c), format!("{age} · {role}"), Target::Person(c));
    }
    if v.party > 0 {
        sec.line("", format!("{} people leaving the city", v.party), Tone::Muted);
    }
    if v.occupants == 0 {
        sec.line(
            "",
            if truck {
                "A driver from out of town"
            } else {
                "Nobody we know"
            },
            Tone::Muted,
        );
    }
    s.sections.push(sec);
    Some(s)
}

/// The whole city's people.
pub fn city_sheet(world: &World) -> Sheet {
    let st = &world.people.stats;
    let mut s = Sheet {
        kind: SheetKind::City,
        title: "People".into(),
        subtitle: format!(
            "{} residents · {} households · {}",
            format::group(st.population as u64),
            format::group(st.households as u64),
            mood_word(st.avg_happiness).to_lowercase()
        ),
        mood: Some(st.avg_happiness),
        ..Default::default()
    };
    let total = st.population.max(1) as f32;
    // The age pyramid: ten-year bands, oldest at the top.
    let mut sec = Section::new("Ages");
    let most = st.age_pyramid.iter().copied().max().unwrap_or(1).max(1) as f32;
    for b in (0..AGE_BANDS).rev() {
        let n = st.age_pyramid[b];
        let label = if b + 1 == AGE_BANDS {
            format!("{}+", b * 10)
        } else {
            format!("{}–{}", b * 10, b * 10 + 9)
        };
        sec.bar(label, format::group(n as u64), n as f32 / most);
    }
    s.sections.push(sec);
    let mut sec = Section::new("Households");
    let hh = st.households.max(1) as f32;
    for (k, n) in inspect::household_mix(world) {
        sec.bar(kind_word(k), format::group(n as u64), n as f32 / hh);
    }
    s.sections.push(sec);
    let mut sec = Section::new("Work");
    let wf = st.workforce.max(1) as f32;
    let unemployed = st.workforce.saturating_sub(st.employed);
    sec.bar("Employed", format::group(st.employed as u64), st.employed as f32 / wf);
    sec.bar(
        "Looking for work",
        format::group(unemployed as u64),
        unemployed as f32 / wf,
    );
    for (t, n) in inspect::employment_by_tier(world) {
        sec.line(format!("  {}", tier_word(t)), format::group(n as u64), Tone::Muted);
    }
    sec.line("Retired", format::group(st.retired as u64), Tone::Muted);
    sec.line(
        "Looking after the home",
        format::group(st.homemakers as u64),
        Tone::Muted,
    );
    s.sections.push(sec);
    let mut sec = Section::new("Right now");
    let shares = inspect::activity_shares(world);
    for a in Activity::ALL {
        let sh = shares[a.index()];
        sec.bar(activity_word(a), format!("{}", (sh * total).round() as i64), sh);
    }
    s.sections.push(sec);
    let mut sec = Section::new("Trips today");
    let trips = inspect::trips_today(world);
    let most = trips.iter().copied().max().unwrap_or(1).max(1) as f32;
    for p in TripPurpose::ALL {
        let n = trips[p.index()];
        if n > 0 || matches!(p, TripPurpose::ToWork | TripPurpose::ToHome) {
            sec.bar(purpose_title(p), format::group(n as u64), n as f32 / most);
        }
    }
    s.sections.push(sec);
    let mut sec = Section::new(format!(
        "Unhappy · {} of {}",
        format::group(st.unhappy as u64),
        format::group(st.population as u64)
    ));
    let mut any = false;
    for (p, n) in st.top_reasons(4) {
        any = true;
        sec.bar(
            p.complaint(),
            format::group(n as u64),
            n as f32 / st.unhappy.max(1) as f32,
        );
    }
    if !any {
        sec.line("", "Nobody is unhappy", Tone::Good);
    }
    s.sections.push(sec);
    let mut sec = Section::new("Money");
    sec.line("Average savings", format::money(st.avg_money as i64), Tone::Normal);
    sec.line(
        "Average rent",
        format!("{}/day", format::money(st.avg_rent as i64)),
        Tone::Normal,
    );
    sec.line("Rent of income", format::percent(st.avg_rent_burden), Tone::Normal);
    if st.broke > 0 {
        sec.line("Households in debt", format::group(st.broke as u64), Tone::Warn);
    }
    s.sections.push(sec);
    // What happiness is made of, city-wide (1 = content).
    let mut sec = Section::new(format!("Happiness · {}", mood_word(st.avg_happiness).to_lowercase()));
    for p in citysim_sim::citizens::HappinessPart::ALL {
        let v = st.avg_parts[p.index()];
        sec.bar(part_title(p), format!("{}", (v * 100.0).round() as i64), v);
    }
    s.sections.push(sec);
    s
}

/// Short words for a vehicle on the inspect card.
pub fn vehicle_lines(world: &World, id: VehicleId) -> Option<(String, Vec<Line>)> {
    let s = vehicle_sheet(world, id)?;
    let mut lines = Vec::new();
    for sec in &s.sections {
        for it in &sec.items {
            match it {
                Item::Line(l) => lines.push(l.clone()),
                Item::Link(l) => lines.push(Line::new(l.label.clone(), l.value.clone(), Tone::Normal)),
                Item::Bar { .. } | Item::Jump { .. } => {}
            }
        }
    }
    Some((s.title, lines))
}

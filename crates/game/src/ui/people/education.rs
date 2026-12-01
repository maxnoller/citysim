//! Schools as sheets: the panel of a school, a person's schooling, a home's children without a place, the town's
//! education for the city window, and the words of a pupil's day (at school, on the way to school).

use citysim_sim::Education;
use citysim_sim::citizens::Location;
use citysim_sim::services::education::{self, SchoolView};
use citysim_sim::services::{Facility, FacilityView};

use super::*;
use crate::ui::civic::capital;
use crate::ui::education::{
    LEVELS, Lack, Why, advice, ages_text, catchment_text, children_word, days_to_finish, level_index, plural,
    progress_text, wants_place, why_short, without_text,
};

/// When pupils go, in a line ("Weekdays from 08:00 to 14:00; a school day stands for a year of their life").
fn school_hours() -> String {
    let at = |h: f32| clock((h * balance::TICKS_PER_HOUR as f32) as u64);
    format!(
        "Weekdays from {} to {}; a school day stands for a year of their life",
        at(balance::SCHOOL_START_H),
        at(balance::SCHOOL_END_H)
    )
}

/// Is `f` a school (primary, secondary, college)?
pub fn is_school(f: Facility) -> bool {
    f.school_level().is_some()
}

/// The school pupil `id` goes to and the level, if they have a place.
fn place_of(world: &World, id: CitizenId) -> Option<(BuildingId, Education)> {
    world.services.schools.pupils.get(&id).map(|p| (p.school, p.level))
}

/// A pupil's trip to or from their school in a word ("to school", "home from school").
fn school_trip(world: &World, id: CitizenId, t: &inspect::TripView) -> Option<&'static str> {
    let (school, _) = place_of(world, id)?;
    match t.purpose {
        TripPurpose::ToWork if t.to == school => Some("to school"),
        TripPurpose::ToHome if t.from == Some(school) => Some("home from school"),
        _ => None,
    }
}

/// Why a trip is made, after a word of going: a pupil's to and from school, else by its reason ("to work").
pub fn trip_word(world: &World, id: CitizenId, t: &inspect::TripView) -> &'static str {
    school_trip(world, id, t).unwrap_or_else(|| reason_word(t.reason))
}

/// Why a trip is made as a sentence ("On the way to school", else `TripReason::text`).
pub(super) fn trip_text(world: &World, id: CitizenId, t: &inspect::TripView) -> &'static str {
    match school_trip(world, id, t) {
        Some("to school") => "On the way to school",
        Some(_) => "Going home from school",
        None => t.reason.text(),
    }
}

/// Is pupil `id` in their school now?
pub(super) fn at_school(world: &World, id: CitizenId) -> bool {
    place_of(world, id).is_some_and(|(s, _)| world.citizens.get(id).is_some_and(|c| c.location == Location::In(s)))
}

/// A pupil's state in a household list ("at school", "on the way to school", "home from school"); `None` for
/// everyone else and for a pupil doing anything else.
pub(super) fn pupil_state(world: &World, id: CitizenId) -> Option<&'static str> {
    if at_school(world, id) {
        return Some("at school");
    }
    let t = inspect::citizen(world, id)?.trip?;
    match school_trip(world, id, &t)? {
        "to school" => Some("on the way to school"),
        _ => Some("home from school"),
    }
}

/// A person's headline when they are a pupil ("At primary school", "At college").
pub(super) fn pupil_headline(world: &World, id: CitizenId) -> Option<String> {
    let (_, level) = place_of(world, id)?;
    Some(format!("At {}", level.name()))
}

/// A person's schooling for the Life section: what they finished, and for a pupil their school (a link) and how far
/// along; for a child of school age without a place, why.
pub(super) fn school_lines(world: &World, id: CitizenId, sec: &mut Section) {
    let Some(c) = world.citizens.get(id) else { return };
    let young = matches!(c.stage, LifeStage::Child | LifeStage::Teen);
    sec.line(
        "Education",
        match c.education {
            Education::None if young => "none yet".to_string(),
            Education::None => Education::None.name().to_string(),
            e => format!("finished {}", e.name()),
        },
        Tone::Normal,
    );
    if let Some(p) = world.services.schools.pupils.get(&id) {
        let state = if at_school(world, id) {
            "there now"
        } else {
            match inspect::citizen(world, id).and_then(|v| v.trip) {
                Some(t) if school_trip(world, id, &t) == Some("to school") => "on the way",
                _ => "weekdays",
            }
        };
        sec.link(
            "School",
            format!("{} · {state}", building_name(world, p.school)),
            Target::Place(p.school),
        );
        let need = days_to_finish(p.level);
        sec.bar(
            "Progress",
            format!("{} to finish {}", progress_text(p.attended, p.level), p.level.name()),
            p.attended as f32 / need.max(1) as f32,
        );
        return;
    }
    let Some(level) = wants_place(world, id) else { return };
    let Some(home) = world.households.get(c.household).map(|h| h.home) else {
        return;
    };
    let why = Why::of(education::reach(world, level, home));
    sec.line(
        "School",
        match why {
            Why::Free => why_short(level, why),
            _ => format!("no place: {}", why_short(level, why)),
        },
        if why == Why::Free || level == Education::Higher {
            Tone::Muted
        } else {
            Tone::Warn
        },
    );
}

/// What a job asks for, after its tier ("skilled, needs secondary school"; basic work asks for nothing).
pub fn tier_needs(t: JobTier) -> String {
    match Education::for_tier(t) {
        Education::None => tier_word(t).to_string(),
        e => format!("{}, needs {}", tier_word(t), e.name()),
    }
}

/// A home's children without a primary or secondary school place in a line ("2 children, no place: no primary school
/// in town"); `None` when every child of school age has one (or there are none). (Young people without a
/// college place are their own panel's business.)
pub fn home_school_line(world: &World, home: BuildingId) -> Option<Line> {
    let mut lacking = [0u32; 3];
    for h in world.households.values().filter(|h| h.home == home) {
        for &c in &h.citizens {
            if let Some(level) = wants_place(world, c).filter(|&l| l != Education::Higher) {
                lacking[level_index(level)] += 1;
            }
        }
    }
    let k = lacking.iter().position(|&n| n > 0)?;
    let level = LEVELS[k];
    let why = Why::of(education::reach(world, level, home));
    let n: u32 = lacking.iter().sum();
    let who = children_word(n, level);
    Some(if why == Why::Free {
        Line::new(
            "School",
            format!("{who} start tomorrow: a place is free near"),
            Tone::Muted,
        )
    } else {
        Line::new(
            "School",
            format!("{who}, no place: {}", why_short(level, why)),
            Tone::Warn,
        )
    })
}

/// A school's headline: places taken, pupils there now.
pub(super) fn school_headline(world: &World, id: BuildingId) -> String {
    let (taken, places) = (education::taken(world, id), education::places(world, id));
    match pupils_in(world, id) {
        0 => format!("{taken} of {places} places taken"),
        n => format!("{taken} of {places} places · {n} at school now"),
    }
}

/// Pupils of school `id` inside it now.
pub fn pupils_in(world: &World, id: BuildingId) -> usize {
    world
        .services
        .schools
        .pupils
        .iter()
        .filter(|(c, p)| p.school == id && world.citizens.get(**c).is_some_and(|c| c.location == Location::In(id)))
        .count()
}

/// A school's overview: its places (at its funding and at full), whom it teaches, its catchment, its staff.
pub(super) fn school_overview(world: &World, id: BuildingId, v: &FacilityView, sec: &mut Section) {
    let Some(level) = v.placed.facility.school_level() else {
        return;
    };
    let (taken, places) = (education::taken(world, id), education::places(world, id));
    let full = v.spec.places as u32;
    sec.bar(
        "Places",
        if places == full {
            format!("{taken} of {places} taken")
        } else {
            format!("{taken} of {places} taken · {full} at full funding")
        },
        taken as f32 / places.max(1) as f32,
    );
    sec.line(
        "Teaches",
        format!(
            "{} · ages {} · {} school days",
            capital(level.name()),
            ages_text(level),
            days_to_finish(level)
        ),
        Tone::Normal,
    );
    let (text, tone) = if v.connected {
        (catchment_text(v.placed.facility), Tone::Normal)
    } else {
        ("nowhere: its drive meets no road".to_string(), Tone::Bad)
    };
    sec.line("Takes", text, tone);
    if let Some(b) = world.buildings.get(id) {
        let (filled, staff) = (b.uses.occupied(Use::Public), b.uses.capacity(Use::Public));
        if staff > 0 {
            sec.bar(
                "Staff",
                format!("{filled} of {staff} places filled"),
                filled as f32 / staff as f32,
            );
        }
    }
}

/// A school's pupils: how many are there now and came today, then each with their age, home and where they are
/// (those at school first), each a link.
pub(super) fn school_pupils(world: &World, id: BuildingId) -> Section {
    let s = &world.services.schools;
    let today = world.time.day;
    let pupils: Vec<(CitizenId, u16, u32)> = s
        .pupils
        .iter()
        .filter(|(_, p)| p.school == id)
        .map(|(&c, p)| (c, p.attended, p.last_day))
        .collect();
    let mut sec = Section::folding(format!("Pupils · {}", pupils.len()), FoldKey::Pupils);
    if pupils.is_empty() {
        sec.line("", "None yet: places are given out at night", Tone::Muted);
        return sec;
    }
    let came = pupils.iter().filter(|p| p.2 == today && p.1 > 0).count();
    let here = pupils_in(world, id);
    sec.bar(
        "At school now",
        format!("{here} of {} · {came} came today", pupils.len()),
        here as f32 / pupils.len() as f32,
    );
    // Those at school first, then on the way, then the rest.
    let mut rows: Vec<(u8, CitizenId)> = pupils
        .iter()
        .map(|&(c, _, _)| {
            let rank = match pupil_state(world, c) {
                Some("at school") => 0,
                Some(_) => 1,
                None => 2,
            };
            (rank, c)
        })
        .collect();
    rows.sort_by_key(|r| r.0);
    for &(_, c) in rows.iter().take(8) {
        let Some(cz) = world.citizens.get(c) else { continue };
        let home = world.households.get(cz.household).map(|h| h.home);
        let state = match pupil_state(world, c) {
            Some(w) => w.to_string(),
            None if home.is_some() && cz.location.building() == home => "at home".to_string(),
            None => match &cz.location {
                Location::Travelling(_) => "out".to_string(),
                _ => activity_word(cz.activity).to_lowercase(),
            },
        };
        let from = home.map_or_else(String::new, |h| format!(" · {}", building_name(world, h)));
        sec.link(
            format!("{} {}", name(world, c), cz.age_years()),
            format!("{state}{from}"),
            Target::Person(c),
        );
    }
    if rows.len() > 8 {
        sec.line("", format!("and {} more", rows.len() - 8), Tone::Muted);
    }
    sec
}

/// Schooling in the town, under a school's panel: places of its level, who goes without, who finished yesterday
/// (cheap figures: a pass over the schools).
pub(super) fn school_town(world: &World, level: Education) -> Section {
    let k = level_index(level);
    let (mut schools, mut taken, mut places) = (0u32, 0u32, 0u32);
    for (id, b) in world.buildings.iter() {
        if b.placed.and_then(|p| p.facility.school_level()) == Some(level) {
            schools += 1;
            taken += education::taken(world, id);
            places += education::places(world, id);
        }
    }
    let s = &world.services.schools;
    let mut sec = Section::new("Schooling in the town");
    sec.line(
        capital(&plural(level)),
        format!("{schools} · {taken} of {places} places taken"),
        Tone::Normal,
    );
    if level != Education::Higher {
        let n = s.today.without_place;
        sec.line(
            "Without a place",
            if n == 0 {
                "nobody today".to_string()
            } else {
                children_word(n, Education::Primary)
            },
            if n > 0 { Tone::Warn } else { Tone::Good },
        );
    }
    sec.line(
        "At school today",
        format!("{} pupils, all schools", format::group(s.today.attended as u64)),
        Tone::Normal,
    );
    sec.line(
        "Finished yesterday",
        children_word(s.yesterday.finished[k] as u32, level),
        Tone::Muted,
    );
    sec
}

/// The town's education for the city window: the schools and their places, the children and young people and who
/// goes without, the adults by what they finished and the work that asks for more.
pub fn education_sheet(world: &World, v: &SchoolView, lack: Option<&Lack>) -> Sheet {
    let mut s = Sheet {
        kind: SheetKind::City,
        title: "Education".into(),
        ..Default::default()
    };
    // The schools.
    let mut sec = Section::new("Schools and places");
    for (k, level) in LEVELS.into_iter().enumerate() {
        let label = capital(&plural(level));
        if v.schools[k] == 0 {
            let lacking = lack.map_or(0, |l| l.without(level));
            sec.line(label, "none yet", if lacking > 0 { Tone::Warn } else { Tone::Muted });
        } else {
            sec.bar(
                label,
                format!(
                    "{} · {} of {} places taken",
                    v.schools[k],
                    format::group(v.taken[k] as u64),
                    format::group(v.places[k] as u64)
                ),
                v.taken[k] as f32 / v.places[k].max(1) as f32,
            );
        }
    }
    sec.line(
        "At school",
        format!(
            "{} today · {} yesterday",
            format::group(v.today.attended as u64),
            format::group(v.yesterday.attended as u64)
        ),
        Tone::Normal,
    );
    let f = &v.yesterday.finished;
    sec.line(
        "Finished yesterday",
        if f.iter().all(|&n| n == 0) {
            "nobody".to_string()
        } else {
            format!("{} primary · {} secondary · {} college", f[0], f[1], f[2])
        },
        Tone::Normal,
    );
    sec.line("", school_hours(), Tone::Muted);
    s.sections.push(sec);
    // The children and young people.
    let mut sec = Section::new("Children and young people");
    let with_place = v.taken[0] + v.taken[1];
    sec.line(
        "Of school age",
        format!(
            "{} · ages {} to {}",
            format::group(v.of_age as u64),
            balance::SCHOOL_AGES[0][0],
            balance::SCHOOL_AGES[1][1]
        ),
        Tone::Normal,
    );
    sec.bar(
        "With a place",
        format!(
            "{} of {}",
            format::group(with_place as u64),
            format::group(v.of_age as u64)
        ),
        with_place as f32 / v.of_age.max(1) as f32,
    );
    let n = v.today.without_place;
    sec.line(
        "Without a place",
        if n == 0 {
            "nobody today".to_string()
        } else {
            format!("{} today", children_word(n, Education::Primary))
        },
        if n > 0 { Tone::Warn } else { Tone::Good },
    );
    if let Some(l) = lack {
        for why in Why::ALL {
            let by: Vec<String> = (0..2)
                .filter(|&k| l.by[k][why as usize] > 0)
                .map(|k| format!("{} {}", l.by[k][why as usize], ["primary", "secondary"][k]))
                .collect();
            if by.is_empty() {
                continue;
            }
            let label = match why {
                Why::NoSchool => "  No school yet",
                Why::Beyond => "  Too far",
                Why::Full => "  Schools full",
                Why::Free => "  Start tomorrow",
            };
            sec.line(
                label,
                by.join(" · "),
                if why == Why::Free { Tone::Muted } else { Tone::Normal },
            );
        }
        if let Some((level, why, home)) = l.main() {
            match home.filter(|h| world.buildings.contains_key(*h)) {
                Some(h) if why != Why::NoSchool => {
                    sec.link("Most of them near", building_name(world, h), Target::Place(h));
                }
                _ => sec.line("", capital(&advice(world, level, why, home)), Tone::Muted),
            }
        }
        let college = l.without(Education::Higher);
        sec.line(
            "College",
            if college == 0 {
                format!("{} students", format::group(v.taken[2] as u64))
            } else {
                format!(
                    "{} students · {} without a place",
                    format::group(v.taken[2] as u64),
                    format::group(college as u64)
                )
            },
            Tone::Normal,
        );
    }
    s.sections.push(sec);
    // The adults and work.
    let mut sec = Section::new("Adults and work");
    let adults: u32 = v.adults.iter().sum();
    for e in Education::ALL {
        let n = v.adults[e.index()];
        sec.bar(
            capital(e.name()),
            format!(
                "{} · {}",
                format::group(n as u64),
                format::percent((n as f32 / adults.max(1) as f32 * 100.0).round() / 100.0)
            ),
            n as f32 / adults.max(1) as f32,
        );
    }
    sec.line(
        "Skilled jobs open",
        format::group(v.open_for_want as u64),
        if v.open_for_want > 0 { Tone::Warn } else { Tone::Muted },
    );
    sec.line(
        "",
        "Skilled work needs secondary school, the professions a college; newcomers bring theirs",
        Tone::Muted,
    );
    s.sections.push(sec);
    s
}

/// The sentence for the player under the education page's figures: what needs them, if anything. (caption, text,
/// warning)
pub fn education_note(world: &World, v: &SchoolView, lack: Option<&Lack>) -> (&'static str, String, bool) {
    let schools: u32 = v.schools.iter().sum();
    if schools == 0 && v.of_age > 0 {
        return (
            "No schools",
            format!(
                "{} of school age and no school: a primary school takes ages {} from the homes near it",
                children_word(v.of_age, Education::Primary),
                ages_text(Education::Primary)
            ),
            true,
        );
    }
    let n = v.today.without_place;
    if n > 0 {
        let text = match lack.and_then(Lack::main) {
            Some((level, why, home)) => format!("{}: {}", without_text(n), advice(world, level, why, home)),
            None => without_text(n),
        };
        return ("Needs a school", text, true);
    }
    if v.open_for_want > 0 {
        return (
            "Work",
            format!(
                "{} skilled and professional jobs are open: they need secondary school or a college",
                format::group(v.open_for_want as u64)
            ),
            false,
        );
    }
    (
        "Today",
        format!(
            "{} pupils have a place · every child of school age has one",
            format::group(v.taken.iter().sum::<u32>() as u64)
        ),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_of_a_town_with_a_school() {
        let mut w = World::new(3);
        citysim_sim::scenarios::prebuilt(&mut w, |w| citysim_sim::scenarios::two_districts(w, true));
        w.economy.money = w.economy.money.max(1_000_000);
        for _ in 0..balance::TICKS_PER_DAY {
            w.step();
        }
        let at = w.buildings.values().find(|b| b.has_homes()).expect("homes").center();
        let placed = citysim_sim::scenarios::place_near(&mut w, Facility::PrimarySchool, at, 800.0);
        assert!(matches!(placed, Ok(true)), "{placed:?}");
        for _ in 0..(balance::TICKS_PER_DAY + balance::TICKS_PER_DAY / 2) {
            w.step();
        }
        let (school, _) = w
            .buildings
            .iter()
            .find(|(_, b)| b.placed.is_some_and(|p| p.facility == Facility::PrimarySchool))
            .expect("the school");
        let s = place_sheet(&w, school).expect("its sheet");
        assert!(s.headline.contains("places taken"), "{}", s.headline);
        assert!(s.sections.iter().any(|x| x.title.starts_with("Pupils")));
        assert!(s.sections.iter().any(|x| x.title == "Schooling in the town"));
        let v = education::school_view(&w);
        assert_eq!(v.schools[0], 1);
        let lack = Lack::of(&w);
        let city = education_sheet(&w, &v, Some(&lack));
        assert_eq!(city.sections.len(), 3);
        let (_, note, _) = education_note(&w, &v, Some(&lack));
        assert!(!note.is_empty());
        // A pupil's panel names their school; every home's line reads.
        if let Some((&c, p)) = w.services.schools.pupils.iter().next() {
            let s = person_sheet(&w, c, &mut Default::default()).expect("pupil");
            let life = s.sections.iter().find(|x| x.title == "Life").expect("life");
            assert!(
                life.items
                    .iter()
                    .any(|i| matches!(i, Item::Link(l) if l.target == Target::Place(p.school)))
            );
        }
        for (id, b) in w.buildings.iter() {
            if b.has_homes() {
                let _ = home_school_line(&w, id);
            }
        }
    }
}

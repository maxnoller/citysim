//! Schools: places, catchments, pupils who go there every school day, and
//! the education they finish with.
//!
//! **Calendar.** One in-game day is a year of age. A primary school takes
//! children of six to ten, a secondary school eleven to seventeen, a college
//! young adults of eighteen to twenty-one (`SCHOOL_AGES`); a pupil finishes
//! after attending `SCHOOL_DAYS` school days there ([3, 4, 3]: about four,
//! five and four years of their life, school days being weekdays), and
//! leaves with that level (`Citizen::education`).
//!
//! **Places and catchment.** Each school has `Spec::places` at its funding.
//! At night, with the household's review (`life::night`), a child of school
//! age without a place gets one at the school of the right level nearest
//! home by road among those with room whose catchment (`SCHOOL_CATCHMENT_S`
//! seconds by road, the reach worked out as the stations' is) takes the
//! home. A pupil past the school's ages leaves it, with the level if
//! finished.
//!
//! **The school day.** Monday to Friday (`school_day`; day 1 is a Monday)
//! lessons begin at `SCHOOL_START_H` (a little later by habit), and a pupil
//! leaves home by the trip they expect before that, as a worker does
//! (`day::expected_school_ticks`): on foot where the walk is short
//! (`day::mode`), else off the map (a school bus or a lift, for public
//! transport to take over), young adults by car if they have one. There they
//! count as at work until `SCHOOL_END_H`, then go home alone. A pupil who has
//! not set off by `SCHOOL_LATE_H` stays home that day.
//!
//! **Jobs ask for education** (`Education::for_tier`, `life::jobs`): skilled
//! work secondary school, professional work a college; the college-educated
//! leave basic jobs to commuters from outside unless out of work for
//! `PICKY_DAYS`. Newcomers bring an education (`NEWCOMER_EDUCATION`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Facility, cover};
use crate::citizens::{CitizenId, Education, LifeStage};
use crate::{BuildingId, World, balance};

/// A pupil's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pupil {
    pub school: BuildingId,
    /// The level it teaches (`Primary`, `Secondary`, `Higher`).
    pub level: Education,
    /// School days attended, and the last.
    pub attended: u16,
    pub last_day: u32,
}

/// A day of schooling.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SchoolDay {
    /// Pupils at school that day, places taken, and those who finished each
    /// level (`Primary`, `Secondary`, `Higher`).
    pub attended: u32,
    pub finished: [u16; 3],
    /// Children of school age with no place for them.
    pub without_place: u32,
}

/// All schooling state (`world.services.schools`; save block 24).
#[derive(Debug, Clone, Default)]
pub struct Schools {
    pub pupils: BTreeMap<CitizenId, Pupil>,
    pub today: SchoolDay,
    pub yesterday: SchoolDay,
    /// Not saved: pupils per school, from `pupils`.
    taken: BTreeMap<BuildingId, u32>,
}

impl PartialEq for Schools {
    fn eq(&self, o: &Self) -> bool {
        self.pupils == o.pupils && self.today == o.today && self.yesterday == o.yesterday
    }
}

impl Schools {
    /// Count the places taken again from the pupils.
    pub(crate) fn recount(&mut self) {
        self.taken.clear();
        for p in self.pupils.values() {
            *self.taken.entry(p.school).or_insert(0) += 1;
        }
    }

    pub(crate) fn forget(&mut self, b: BuildingId) {
        if self.taken.remove(&b).is_some() {
            self.pupils.retain(|_, p| p.school != b);
        }
    }

    fn leave(&mut self, c: CitizenId) -> Option<Pupil> {
        let p = self.pupils.remove(&c)?;
        if let Some(n) = self.taken.get_mut(&p.school) {
            *n = n.saturating_sub(1);
        }
        Some(p)
    }
}

/// The index of a school level (`Primary` 0, `Secondary` 1, `Higher` 2).
fn k(level: Education) -> usize {
    (level.index().max(1) - 1).min(2)
}

/// The school level a citizen of `years` should be at, if any.
pub fn level_for_age(years: u32) -> Option<Education> {
    [Education::Primary, Education::Secondary, Education::Higher]
        .into_iter()
        .find(|&l| (balance::SCHOOL_AGES[k(l)][0]..=balance::SCHOOL_AGES[k(l)][1]).contains(&years))
}

/// Places of school `b` at its funding.
pub fn places(world: &World, b: BuildingId) -> u32 {
    world
        .buildings
        .get(b)
        .and_then(|x| x.placed)
        .map_or(0, |p| libm::roundf(p.spec().places as f32 * p.share()) as u32)
}

/// Places of school `b` taken.
pub fn taken(world: &World, b: BuildingId) -> u32 {
    world.services.schools.taken.get(&b).copied().unwrap_or(0)
}

/// The seconds of a school's catchment.
pub fn catchment_s(f: Facility) -> f32 {
    f.school_level().map_or(0.0, |l| balance::SCHOOL_CATCHMENT_S[k(l)])
}

/// Is home `b` within the catchment of a school of `level` (any, full or
/// not)?
pub fn in_catchment(world: &World, level: Education, home: BuildingId) -> bool {
    let Some(to) = cover::target_point(world, home) else {
        return false;
    };
    world.services.civic.cover.stations.iter().any(|(&id, _)| {
        world
            .buildings
            .get(id)
            .and_then(|b| b.placed)
            .is_some_and(|p| p.facility.school_level() == Some(level))
            && cover::response_from(world, id, to).is_some_and(|t| {
                t <= catchment_s(
                    world.buildings[id]
                        .placed
                        .map_or(Facility::PrimarySchool, |p| p.facility),
                )
            })
    })
}

/// The school of `level` with room nearest `home` within its catchment.
fn school_for(world: &World, level: Education, home: BuildingId) -> Option<BuildingId> {
    // (The schools with room first: without one, no road search.)
    let open: Vec<(BuildingId, Facility)> = world
        .services
        .civic
        .cover
        .stations
        .keys()
        .filter_map(|&id| world.buildings.get(id).and_then(|b| b.placed).map(|p| (id, p.facility)))
        .filter(|&(id, f)| f.school_level() == Some(level) && taken(world, id) < places(world, id))
        .collect();
    if open.is_empty() {
        return None;
    }
    let to = cover::target_point(world, home)?;
    let mut best: Option<(f32, BuildingId)> = None;
    for (id, f) in open {
        let Some(t) = cover::response_from(world, id, to) else {
            continue;
        };
        if t <= catchment_s(f) && best.is_none_or(|b| t < b.0) {
            best = Some((t, id));
        }
    }
    best.map(|b| b.1)
}

/// The night's review of household member `c` (with ageing, `life::night`):
/// a place for a child of school age without one, a pupil who aged out
/// leaves (with the level if finished).
pub(crate) fn review(world: &mut World, c: CitizenId) {
    let Some(cz) = world.citizens.get(c) else { return };
    let years = cz.age_days / balance::DAYS_PER_YEAR;
    let want = level_for_age(years);
    let edu = cz.education;
    let home = world.households.get(cz.household).map(|h| h.home);
    if let Some(p) = world.services.schools.pupils.get(&c).copied()
        && Some(p.level) != want
    {
        // Past this school's ages: finished, or left without.
        world.services.schools.leave(c);
        if p.attended >= balance::SCHOOL_DAYS[k(p.level)] && edu < p.level {
            if let Some(cz) = world.citizens.get_mut(c) {
                cz.education = p.level;
            }
            let t = &mut world.services.schools.today.finished[k(p.level)];
            *t = t.saturating_add(1);
        }
    }
    let Some(level) = want else { return };
    if world.services.schools.pupils.contains_key(&c) || edu >= level {
        return;
    }
    // (A college is for those who finished secondary school.)
    if level == Education::Higher && edu < Education::Secondary {
        return;
    }
    let Some(home) = home else { return };
    match school_for(world, level, home) {
        Some(school) => {
            let s = &mut world.services.schools;
            s.pupils.insert(
                c,
                Pupil {
                    school,
                    level,
                    attended: 0,
                    last_day: 0,
                },
            );
            *s.taken.entry(school).or_insert(0) += 1;
            // A new trip to school: estimated until the first.
            if let Some(cz) = world.citizens.get_mut(c)
                && cz.job.is_none()
            {
                cz.commute_ticks = 0;
            }
        }
        None => {
            if level != Education::Higher {
                let t = &mut world.services.schools.today.without_place;
                *t = t.saturating_add(1);
            }
        }
    }
}

/// What a home has of schools of one level (`reach`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchoolReach {
    /// No school of the level in town.
    NoSchool,
    /// Schools of the level, none whose catchment takes the home in.
    Beyond,
    /// Within the catchment of one or more, all of them full.
    Full,
    /// A school with a free place within reach (the nearest).
    Free(BuildingId),
}

/// Has `home` a school of `level` within reach, and one with room? (A view
/// for the education map and the panels: a pass over the town's schools.)
pub fn reach(world: &World, level: Education, home: BuildingId) -> SchoolReach {
    if let Some(s) = school_for(world, level, home) {
        return SchoolReach::Free(s);
    }
    let any = world.services.civic.cover.stations.keys().any(|&id| {
        world
            .buildings
            .get(id)
            .and_then(|b| b.placed)
            .is_some_and(|p| p.facility.school_level() == Some(level))
    });
    if !any {
        SchoolReach::NoSchool
    } else if in_catchment(world, level, home) {
        SchoolReach::Full
    } else {
        SchoolReach::Beyond
    }
}

/// A citizen who left town or died.
pub(crate) fn gone(world: &mut World, c: CitizenId) {
    world.services.schools.leave(c);
}

/// Is day `d` a school day (Monday to Friday; day 1 is a Monday)?
pub fn school_day(d: u32) -> bool {
    d.saturating_sub(1) % balance::DAYS_PER_WEEK < 5
}

/// The tick lessons begin on day `d` for pupil `c` (each a little later or
/// earlier by habit, as classes start at different times).
fn lessons_begin(world: &World, c: CitizenId, d: u32) -> i64 {
    let seed = world.citizens.get(c).map_or(0, |cz| cz.seed);
    let habit = (crate::people::hash(seed as u64 ^ 0x5C4001) % 1000) as f32 / 1000.0;
    let h = balance::SCHOOL_START_H + habit * balance::SCHOOL_START_SPREAD_H;
    let midnight = world.time.tick as i64 - world.time.tick_of_day as i64
        + (d as i64 - world.time.day as i64) * balance::TICKS_PER_DAY as i64;
    midnight + (h * balance::TICKS_PER_HOUR as f32) as i64
}

/// The tick pupil `c` leaves home to be at school when lessons begin on day
/// `d`: their expected trip and a little slack before.
fn leave_on(world: &World, c: CitizenId, school: BuildingId, d: u32) -> i64 {
    let trip = crate::day::expected_school_ticks(world, c, school) as i64;
    let lead = (balance::COMMUTE_LEAD_H * balance::TICKS_PER_HOUR as f32) as i64;
    lessons_begin(world, c, d) - trip - lead
}

/// The tick pupil `c` leaves home for school next: today's if they still
/// should go today (`None` once done, ill, or past `SCHOOL_LATE_H`), else
/// the next day's if that is a school day (so a pupil sleeps until then).
pub(crate) fn leave_tick(world: &World, c: CitizenId) -> Option<i64> {
    let p = world.services.schools.pupils.get(&c)?;
    let today = world.time.day;
    if school_day(today) && p.last_day != today && world.time.hour() < balance::SCHOOL_LATE_H {
        if super::civic::is_sick(world, c) {
            return None;
        }
        return Some(leave_on(world, c, p.school, today));
    }
    let next = today + 1;
    school_day(next).then(|| leave_on(world, c, p.school, next))
}

/// The school pupil `c` goes to.
pub fn school_of(world: &World, c: CitizenId) -> Option<BuildingId> {
    world.services.schools.pupils.get(&c).map(|p| p.school)
}

/// Pupil `c` arrived at school `b`: a day attended; until when they stay.
pub(crate) fn arrived(world: &mut World, c: CitizenId, b: BuildingId) -> Option<u64> {
    let day = world.time.day;
    let p = world.services.schools.pupils.get_mut(&c)?;
    if p.school != b {
        return None;
    }
    if p.last_day != day {
        p.last_day = day;
        p.attended = p.attended.saturating_add(1);
        let t = &mut world.services.schools.today.attended;
        *t = t.saturating_add(1);
    }
    let end = balance::SCHOOL_END_H + if p.level == Education::Higher { 1.0 } else { 0.0 };
    let now = world.time.tick;
    let midnight = now - world.time.tick_of_day as u64;
    let until = midnight + (end * balance::TICKS_PER_HOUR as f32) as u64;
    Some(until.max(now + balance::TICKS_PER_HOUR as u64 / 2))
}

/// Is `c` at school in `b` now (a child going home from there needs no
/// grown-up)?
pub fn at_school(world: &World, c: CitizenId, b: BuildingId) -> bool {
    school_of(world, c) == Some(b)
}

/// Midnight: the day's record.
pub(crate) fn day_ended(world: &mut World) {
    let s = &mut world.services.schools;
    s.yesterday = s.today;
    s.today = SchoolDay::default();
}

/// The education a newcomer of `years` brings, by their seed (no random
/// draw): adults by `NEWCOMER_EDUCATION`, the young as far as their age
/// took them.
pub(crate) fn newcomer(seed: u32, years: u32) -> Education {
    if years < balance::SCHOOL_AGES[0][1] + 1 {
        return Education::None;
    }
    let cap = if years <= balance::SCHOOL_AGES[1][1] {
        Education::Primary
    } else if years <= balance::SCHOOL_AGES[2][1] {
        Education::Secondary
    } else {
        Education::Higher
    };
    let x = (crate::people::hash(seed as u64 ^ 0xED0C) % 10_000) as f32 / 10_000.0;
    let mut acc = 0.0;
    let mut e = Education::None;
    for (i, &share) in balance::NEWCOMER_EDUCATION.iter().enumerate() {
        acc += share;
        if x < acc {
            e = Education::ALL[i];
            break;
        }
        e = Education::Higher;
    }
    e.min(cap)
}

/// The town's schooling at a glance.
#[derive(Debug, Clone, PartialEq)]
pub struct SchoolView {
    pub today: SchoolDay,
    pub yesterday: SchoolDay,
    /// Places taken and all, per level (`Primary`, `Secondary`, `Higher`).
    pub taken: [u32; 3],
    pub places: [u32; 3],
    pub schools: [u32; 3],
    /// Adults by education (`Education::ALL` order).
    pub adults: [u32; 4],
    /// Children and young people of primary and secondary school age, and
    /// of them in a school; students at a college.
    pub of_age: u32,
    pub pupils: u32,
    pub students: u32,
    /// Job places that ask for more education than the town's job seekers
    /// have, open now (skilled and professional vacancies).
    pub open_for_want: u32,
}

/// The town's schooling (a pass over the citizens: a few times a second at
/// most).
pub fn school_view(world: &World) -> SchoolView {
    let s = &world.services.schools;
    let (mut taken, mut places, mut schools) = ([0u32; 3], [0u32; 3], [0u32; 3]);
    for (id, b) in world.buildings.iter() {
        let Some(l) = b.placed.and_then(|p| p.facility.school_level()) else {
            continue;
        };
        schools[k(l)] += 1;
        places[k(l)] += self::places(world, id);
        taken[k(l)] += self::taken(world, id);
    }
    let (mut adults, mut of_age) = ([0u32; 4], 0u32);
    for c in world.citizens.values() {
        if matches!(c.stage, LifeStage::Adult | LifeStage::Senior) {
            adults[c.education.index()] += 1;
        }
        if level_for_age(c.age_days / balance::DAYS_PER_YEAR).is_some_and(|l| l != Education::Higher) {
            of_age += 1;
        }
    }
    let mut open = 0;
    for b in world.buildings.values() {
        for u in b.uses.work() {
            let tier = crate::people::job_tier(b, u.kind);
            if Education::for_tier(tier) > Education::None {
                open += u.free();
            }
        }
    }
    SchoolView {
        today: s.today,
        yesterday: s.yesterday,
        taken,
        places,
        schools,
        adults,
        of_age,
        pupils: s.pupils.values().filter(|p| p.level != Education::Higher).count() as u32,
        students: s.pupils.values().filter(|p| p.level == Education::Higher).count() as u32,
        open_for_want: open,
    }
}

/// Land within a primary or secondary school's catchment (0..1: one, half
/// for one of the two): the land-value hook (`land::Hooks::schools`).
pub fn schools_at(world: &World, home: BuildingId) -> f32 {
    let n = [Education::Primary, Education::Secondary]
        .into_iter()
        .filter(|&l| in_catchment(world, l, home))
        .count();
    n as f32 * 0.5
}

/// Save block 24's part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct SchoolsSave {
    pub(crate) pupils: Vec<(CitizenId, Pupil)>,
    pub(crate) today: SchoolDay,
    pub(crate) yesterday: SchoolDay,
    /// Every citizen's education (in citizen slot order) when it differs from
    /// what the body holds (the body keeps it; this is for a body written as
    /// an older build would). Empty: the body's.
    pub(crate) education: Vec<(CitizenId, u8)>,
}

impl SchoolsSave {
    pub(crate) fn of(w: &World) -> SchoolsSave {
        let s = &w.services.schools;
        SchoolsSave {
            pupils: s.pupils.iter().map(|(&k, &v)| (k, v)).collect(),
            today: s.today,
            yesterday: s.yesterday,
            education: Vec::new(),
        }
    }

    pub(crate) fn restore(self, w: &mut World) {
        let s = &mut w.services.schools;
        s.pupils = self
            .pupils
            .into_iter()
            .filter(|(c, p)| w.citizens.contains_key(*c) && w.buildings.contains_key(p.school))
            .collect();
        s.today = self.today;
        s.yesterday = self.yesterday;
        s.recount();
        for (c, e) in self.education {
            if let Some(cz) = w.citizens.get_mut(c) {
                cz.education = Education::ALL.get(e as usize).copied().unwrap_or_default();
            }
        }
    }
}

/// A save from before schools: its adults and young people get the
/// education newcomers bring (they could not get one in town).
pub(crate) fn educate_older_save(w: &mut World) {
    for c in w.citizens.values_mut() {
        if c.education == Education::None {
            c.education = newcomer(c.seed, c.age_days / balance::DAYS_PER_YEAR);
        }
    }
}

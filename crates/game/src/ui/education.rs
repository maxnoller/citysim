//! Schools in the interface: the town's figures (`services::education::school_view`, a pass over the citizens, and
//! why the children without a place have none, a pass over their homes' reach; both kept here and refreshed while
//! something shows them), the notice of children without a school place as a toast (after the night has given out
//! the places, at most once a day), and the words for levels, ages, catchments and progress.

use std::collections::BTreeMap;

use bevy::prelude::*;
use citysim_sim::citizens::CitizenId;
use citysim_sim::services::education::{self, SchoolReach, SchoolView};
use citysim_sim::services::{Facility, Group, Service, Spec};
use citysim_sim::{BuildingId, Education, World, balance};

use super::toasts::{Toast, ToastKind};
use super::tools::ToolOptions;
use super::{CityPage, InfoTray, UiState};
use crate::shared::{ActiveTool, GameSet, OverlayMode, SchoolBand, SimWorld};

pub struct EducationPlugin;

impl Plugin for EducationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EducationFigures>()
            .add_systems(Update, (refresh_figures, notice_toasts).in_set(GameSet::Render));
    }
}

/// Seconds between refreshes of the town's figures.
const REFRESH_S: f32 = 0.5;

/// Seconds between passes over the homes of the children without a place (each asks every school whether it reaches
/// the home).
const LACK_S: f32 = 2.0;

/// Seconds between looks at the children without a place.
const CHECK_S: f32 = 2.0;

/// The same news (no more children without a place than last told) is told again after this many days.
const RETELL_DAYS: u32 = 3;

/// The levels a school teaches, in order (`SchoolDay::finished` and `SchoolView`'s arrays follow it).
pub const LEVELS: [Education; 3] = [Education::Primary, Education::Secondary, Education::Higher];

/// The index of a school level in [`LEVELS`].
pub fn level_index(l: Education) -> usize {
    l.index().clamp(1, 3) - 1
}

/// Why a child of school age has no place, from their home (`services::education::reach`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The town has no school of the level.
    NoSchool,
    /// Schools of the level, none whose catchment takes the home.
    Beyond,
    /// Within a catchment, the schools there full.
    Full,
    /// A school near has room: they get the place at night.
    Free,
}

impl Why {
    pub const ALL: [Why; 4] = [Why::NoSchool, Why::Beyond, Why::Full, Why::Free];

    pub fn of(r: SchoolReach) -> Why {
        match r {
            SchoolReach::NoSchool => Why::NoSchool,
            SchoolReach::Beyond => Why::Beyond,
            SchoolReach::Full => Why::Full,
            SchoolReach::Free(_) => Why::Free,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The level citizen `c` should have a school place at and has none (`None`: a pupil, too young or old, the level
/// already finished; college only after secondary school, as the simulation gives the places).
pub fn wants_place(world: &World, c: CitizenId) -> Option<Education> {
    let cz = world.citizens.get(c)?;
    let level = education::level_for_age(cz.age_days / balance::DAYS_PER_YEAR)?;
    if world.services.schools.pupils.contains_key(&c) || cz.education >= level {
        return None;
    }
    if level == Education::Higher && cz.education < Education::Secondary {
        return None;
    }
    Some(level)
}

/// The children and young people without a school place, by level and by why (now, from their homes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lack {
    /// `[level][why]`: how many.
    pub by: [[u32; 4]; 3],
    /// `[level][why]`: the home with the most of them, and how many there.
    pub home: [[Option<(BuildingId, u32)>; 4]; 3],
}

impl Lack {
    /// A pass over the citizens, then one `reach` per home and level.
    pub fn of(world: &World) -> Lack {
        let mut homes: BTreeMap<(BuildingId, usize), u32> = BTreeMap::new();
        for (id, c) in world.citizens.iter() {
            let Some(level) = wants_place(world, id) else { continue };
            let Some(home) = world.households.get(c.household).map(|h| h.home) else {
                continue;
            };
            *homes.entry((home, level_index(level))).or_insert(0) += 1;
        }
        let mut lack = Lack::default();
        for ((home, k), n) in homes {
            let why = Why::of(education::reach(world, LEVELS[k], home)).index();
            lack.by[k][why] += n;
            if lack.home[k][why].is_none_or(|(_, m)| n > m) {
                lack.home[k][why] = Some((home, n));
            }
        }
        lack
    }

    /// Without a place at `level`, for any reason but a place waiting for them tonight.
    pub fn without(&self, level: Education) -> u32 {
        let k = level_index(level);
        self.by[k][..3].iter().sum()
    }

    /// What most of the children (primary and secondary) without a place share: the level, why, and the home with
    /// the most of them. `None`: every one has a place or gets one tonight.
    pub fn main(&self) -> Option<(Education, Why, Option<BuildingId>)> {
        let mut best: Option<(u32, Education, Why, Option<BuildingId>)> = None;
        for k in 0..2 {
            for why in [Why::NoSchool, Why::Beyond, Why::Full] {
                let n = self.by[k][why.index()];
                if n > 0 && best.is_none_or(|b| n > b.0) {
                    best = Some((n, LEVELS[k], why, self.home[k][why.index()].map(|h| h.0)));
                }
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }
}

/// The town's schooling, as last sampled (`None` until something has shown it).
#[derive(Resource, Debug, Default)]
pub struct EducationFigures {
    pub view: Option<SchoolView>,
    pub lack: Option<Lack>,
    /// Bumped at every refresh (texts keyed on it redraw).
    pub version: u64,
    age: f32,
    lack_age: f32,
    generation: u64,
}

/// Is anything on screen that reads the town's figures: the education page, the education map, the drawer?
fn figures_wanted(ui: &UiState, overlay: OverlayMode, tool: ActiveTool, opts: &ToolOptions) -> bool {
    let map = overlay == OverlayMode::Service(Service::Education) && ui.tray == Some(InfoTray::Maps);
    let drawer = matches!(tool, ActiveTool::Place(_)) && opts.service_group == Group::Education;
    ui.window == Some(CityPage::Education) || map || drawer
}

fn refresh_figures(
    time: Res<Time<Real>>,
    sim: Res<SimWorld>,
    ui: Res<UiState>,
    overlay: Res<OverlayMode>,
    tool: Res<ActiveTool>,
    opts: Res<ToolOptions>,
    mut figs: ResMut<EducationFigures>,
) {
    if !figures_wanted(&ui, *overlay, *tool, &opts) {
        // Fresh the moment something shows them again.
        figs.age = f32::INFINITY;
        figs.lack_age = f32::INFINITY;
        return;
    }
    figs.age += time.delta_secs();
    figs.lack_age += time.delta_secs();
    let new_world = figs.generation != sim.generation;
    if figs.age < REFRESH_S && !new_world {
        return;
    }
    figs.age = 0.0;
    figs.generation = sim.generation;
    figs.view = Some(education::school_view(&sim.world));
    if figs.lack_age >= LACK_S || new_world {
        figs.lack_age = 0.0;
        figs.lack = Some(Lack::of(&sim.world));
    }
    figs.version += 1;
}

/// What the toasts have told.
#[derive(Default)]
struct Told {
    generation: Option<u64>,
    /// The day last told, and how many were without a place then.
    day: Option<u32>,
    count: u32,
    age: f32,
}

/// The notice: children of school age without a place (`SchoolDay::without_place`, counted as the night gives out
/// the places), told once the night's review is done, at most once a day: when there are more than last told, or
/// `RETELL_DAYS` after. A new world (a load, the start) is not news: what it brought along is taken as told.
fn notice_toasts(time: Res<Time<Real>>, sim: Res<SimWorld>, mut told: Local<Told>, mut out: MessageWriter<Toast>) {
    let fresh = told.generation != Some(sim.generation);
    told.age += time.delta_secs();
    if told.age < CHECK_S && !fresh {
        return;
    }
    told.age = 0.0;
    let w = &sim.world;
    let n = w.services.schools.today.without_place;
    if fresh {
        *told = Told {
            generation: Some(sim.generation),
            day: Some(w.time.day),
            count: n,
            age: 0.0,
        };
        return;
    }
    // (The places are given out in the first ticks after midnight.)
    if w.time.tick_of_day <= balance::NIGHT_CHUNKS + 1 || told.day == Some(w.time.day) {
        return;
    }
    if n == 0 {
        told.count = 0;
        return;
    }
    let more = n > told.count;
    let again = told.day.is_none_or(|d| w.time.day >= d + RETELL_DAYS);
    if !(more || again) {
        return;
    }
    told.day = Some(w.time.day);
    told.count = n;
    out.write(lack_toast(w, n, &Lack::of(w)));
}

/// The toast of `n` children without a school place: why, from what most of them share, with the home of the most
/// of them to show.
fn lack_toast(w: &World, n: u32, lack: &Lack) -> Toast {
    let main = lack.main();
    let text = match main {
        Some((level, why, home)) => format!("{}: {}", without_text(n), advice(w, level, why, home)),
        None => without_text(n),
    };
    let t = Toast::new(ToastKind::Warning, text);
    match main.and_then(|m| m.2).filter(|h| w.buildings.contains_key(*h)) {
        Some(h) => t.show(h),
        None => t,
    }
}

// ---------------------------------------------------------------- words

/// "1 child has no school place", "142 children have no school place".
pub fn without_text(n: u32) -> String {
    if n == 1 {
        "1 child has no school place".into()
    } else {
        format!("{} children have no school place", super::format::group(n as u64))
    }
}

/// "1 child", "12 children"; at college age, "young people".
pub fn children_word(n: u32, level: Education) -> String {
    let (one, many) = if level == Education::Higher {
        ("young person", "young people")
    } else {
        ("child", "children")
    };
    format!("{} {}", super::format::group(n as u64), if n == 1 { one } else { many })
}

/// What the player can do for the children of `level` without a place for want of `why` ("build a primary school
/// near the Holm home"); the home with the most of them names the place.
pub fn advice(w: &World, level: Education, why: Why, home: Option<BuildingId>) -> String {
    let school = level.name();
    match why {
        Why::NoSchool => format!("the town has no {school} yet"),
        Why::Beyond => match home.filter(|h| w.buildings.contains_key(*h)) {
            Some(h) => format!(
                "build a {school} near {}",
                lower_first(&super::people::building_name(w, h))
            ),
            None => format!("build a {school} nearer their homes"),
        },
        Why::Full => format!("the {} near them are full", plural(level)),
        Why::Free => "a place is free near them: they start after tonight".into(),
    }
}

/// Why one home's children of `level` have no place, in a few words ("no primary school in town").
pub fn why_short(level: Education, why: Why) -> String {
    let school = level.name();
    match why {
        Why::NoSchool => format!("no {school} in town"),
        Why::Beyond => format!("no {school} near"),
        Why::Full => format!("{} near are full", plural(level)),
        Why::Free => "a place is free near: from tomorrow".into(),
    }
}

/// "primary schools", "colleges".
pub fn plural(level: Education) -> String {
    format!("{}s", level.name())
}

/// "The Holm home" in a sentence: "the Holm home" (a name that starts with a family name keeps its capital).
fn lower_first(name: &str) -> String {
    match name.strip_prefix("The ") {
        Some(rest) => format!("the {rest}"),
        None => name.to_string(),
    }
}

/// The school a level is taught at.
pub fn facility_of(level: Education) -> Facility {
    match level {
        Education::Secondary => Facility::SecondarySchool,
        Education::Higher => Facility::College,
        _ => Facility::PrimarySchool,
    }
}

/// The ages of a level ("6 to 10").
pub fn ages_text(level: Education) -> String {
    let [a, b] = balance::SCHOOL_AGES[level_index(level)];
    format!("{a} to {b}")
}

/// The school days a pupil attends to finish a level.
pub fn days_to_finish(level: Education) -> u16 {
    balance::SCHOOL_DAYS[level_index(level)]
}

/// "2 of 3 school days".
pub fn progress_text(attended: u16, level: Education) -> String {
    let need = days_to_finish(level);
    format!("{} of {need} school days", attended.min(need))
}

/// The homes a school takes: "homes within 2 min by road".
pub fn catchment_text(f: Facility) -> String {
    format!(
        "homes within {} by road",
        super::civic::response_text(education::catchment_s(f))
    )
}

/// A home's band on the education map in words: its name in the legend and what it means.
pub fn band_words(b: SchoolBand) -> (&'static str, &'static str) {
    match b {
        SchoolBand::Place => ("Place", "a school with room within reach"),
        SchoolBand::Full => ("Full", "within reach, but the schools are full"),
        SchoolBand::Beyond => ("Too far", "outside every school's catchment"),
        SchoolBand::NoSchool => ("No school", "the town lacks a primary or secondary school"),
    }
}

/// A school's figures in one line for its tooltip ("360 places · ages 6 to 10 · homes within 2 min · 22 staff").
pub fn facility_detail(spec: &Spec) -> Option<String> {
    let level = spec.facility.school_level()?;
    Some(format!(
        "{} places · ages {} · homes within {} · {} staff",
        super::format::group(spec.places as u64),
        ages_text(level),
        super::civic::response_text(education::catchment_s(spec.facility)),
        spec.staff
    ))
}

/// The cursor card's lines for a school being placed: whom it takes, from how far (its places are its "provides"
/// line already).
pub fn place_lines(spec: &Spec) -> Vec<(&'static str, String)> {
    let Some(level) = spec.facility.school_level() else {
        return Vec::new();
    };
    vec![
        (
            "Ages",
            format!("{}, done after {} school days", ages_text(level), days_to_finish(level)),
        ),
        ("Catchment", catchment_text(spec.facility)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_read_well() {
        assert_eq!(level_index(Education::Primary), 0);
        assert_eq!(level_index(Education::Higher), 2);
        assert_eq!(ages_text(Education::Primary), "6 to 10");
        assert_eq!(progress_text(2, Education::Primary), "2 of 3 school days");
        assert_eq!(progress_text(9, Education::Secondary), "4 of 4 school days");
        assert_eq!(without_text(1), "1 child has no school place");
        assert_eq!(without_text(1420), "1,420 children have no school place");
        assert_eq!(children_word(2, Education::Higher), "2 young people");
        assert_eq!(plural(Education::Secondary), "secondary schools");
        assert_eq!(
            why_short(Education::Primary, Why::NoSchool),
            "no primary school in town"
        );
        assert_eq!(lower_first("The Holm home"), "the Holm home");
        assert_eq!(lower_first("Holm House flats"), "Holm House flats");
        assert_eq!(facility_of(Education::Secondary), Facility::SecondarySchool);
        let d = facility_detail(Facility::PrimarySchool.spec()).expect("a school");
        assert!(d.starts_with("360 places · ages 6 to 10 · homes within "), "{d}");
        assert!(facility_detail(Facility::Landfill.spec()).is_none());
        assert_eq!(place_lines(Facility::College.spec()).len(), 2);
    }

    #[test]
    fn a_new_town_lacks_nothing_it_can_tell() {
        let w = World::new(1);
        let lack = Lack::of(&w);
        assert_eq!(lack.main(), None);
        let t = lack_toast(&w, 3, &lack);
        assert_eq!(t.text, "3 children have no school place");
        assert!(t.place.is_none());
    }
}

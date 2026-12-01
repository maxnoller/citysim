//! People as the interface shows them, as plain data that any layout can
//! display: names and portraits from a person's seed (deterministic, made
//! up here, the simulation knows only numbers), and sheets for a person, a
//! building's people, a car and the whole city. Built from
//! `citysim_sim::inspect`; nothing here knows about panels or colours.

use citysim_sim::citizens::{Activity, CitizenId, HappinessPart, JobTier, LifeEvent, LifeStage, TravelMode};
use citysim_sim::households::HouseholdKind;
use citysim_sim::inspect::{self, AGE_BANDS, TripReason};
use citysim_sim::{BuildingId, Place, TripPurpose, Use, Uses, VehicleId, World, balance};

use super::format;
use super::readout::{Line, Tone};

mod build;
mod civic;
mod education;
mod names;
mod transit;
mod waste;
mod words;
pub use build::*;
pub use civic::*;
pub use education::*;
pub use names::*;
pub use transit::*;
pub use waste::*;
pub use words::*;

// ---------------------------------------------------------------- names

// ---------------------------------------------------------------- portraits

// ---------------------------------------------------------------- words

// ---------------------------------------------------------------- sheets

/// Where a link leads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Person(CitizenId),
    Place(BuildingId),
    Vehicle(VehicleId),
    /// Not a view: a step of a placed building's funding, percent.
    Funding(BuildingId, i32),
    /// A public transport line, a stop.
    Line(citysim_sim::LineId),
    Stop(citysim_sim::StopId),
    /// Not views: a step of a line's service, changing its route, removing it, a stop's bay on or off.
    LineSet(citysim_sim::LineId, LineKnob, i32),
    LineEdit(citysim_sim::LineId),
    LineRemove(citysim_sim::LineId),
    StopBay(citysim_sim::StopId),
}

impl Target {
    /// The view an action target belongs to (a step of a line: the line).
    pub fn view(self) -> Target {
        match self {
            Target::LineSet(l, ..) | Target::LineEdit(l) | Target::LineRemove(l) => Target::Line(l),
            Target::StopBay(s) => Target::Stop(s),
            t => t,
        }
    }
}

/// What a link leads to, where the panel draws it apart (an action button's icon).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkKind {
    #[default]
    Other,
    Home,
    Work,
    Driver,
}

/// A clickable line: a label, a value and where it leads.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub label: String,
    pub value: String,
    pub target: Target,
    pub kind: LinkKind,
}

impl Link {
    pub fn new(label: impl Into<String>, value: impl Into<String>, target: Target) -> Link {
        Link {
            label: label.into(),
            value: value.into(),
            target,
            kind: LinkKind::Other,
        }
    }

    /// The same link of a kind.
    pub fn kind(self, kind: LinkKind) -> Link {
        Link { kind, ..self }
    }
}

/// One line of a sheet: plain or a link.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Line(Line),
    Link(Link),
    /// A labelled share `0..=1` (bars).
    Bar {
        label: String,
        value: String,
        share: f32,
    },
    /// A line that moves the camera to where the selected trip goes.
    Jump {
        label: String,
        value: String,
    },
}

/// A section the player can fold away (its title stays as a one-line
/// summary). The panel remembers each one's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FoldKey {
    Life,
    Household,
    Happiness,
    Journal,
    Residents,
    Workers,
    Aboard,
    /// A building's land: its value and what raises and lowers it.
    Land,
    /// A building's fire, police and ambulance cover, crime near it.
    Safety,
    /// A station's vehicles out on calls.
    Runs,
    /// A school's pupils.
    Pupils,
}

impl FoldKey {
    /// Open until the player folds it.
    pub fn open_by_default(self) -> bool {
        matches!(
            self,
            FoldKey::Life
                | FoldKey::Residents
                | FoldKey::Workers
                | FoldKey::Aboard
                | FoldKey::Land
                | FoldKey::Runs
                | FoldKey::Pupils
        )
    }
}

/// A titled group of items.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
    /// Foldable (and remembered under this key).
    pub fold: Option<FoldKey>,
}

impl Section {
    pub fn new(title: impl Into<String>) -> Section {
        Section {
            title: title.into(),
            items: Vec::new(),
            fold: None,
        }
    }
    pub fn folding(title: impl Into<String>, key: FoldKey) -> Section {
        Section {
            fold: Some(key),
            ..Section::new(title)
        }
    }
    pub fn line(&mut self, label: impl Into<String>, value: impl Into<String>, tone: Tone) {
        self.items.push(Item::Line(Line::new(label, value, tone)));
    }
    pub fn link(&mut self, label: impl Into<String>, value: impl Into<String>, target: Target) {
        self.items.push(Item::Link(Link::new(label, value, target)));
    }
    pub fn jump(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.items.push(Item::Jump {
            label: label.into(),
            value: value.into(),
        });
    }
    pub fn bar(&mut self, label: impl Into<String>, value: impl Into<String>, share: f32) {
        self.items.push(Item::Bar {
            label: label.into(),
            value: value.into(),
            share: share.clamp(0.0, 1.0),
        });
    }
}

/// What a sheet is about (the panel picks its icon and actions by it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetKind {
    #[default]
    Person,
    Home,
    Workplace,
    Vehicle,
    Road,
    Junction,
    City,
    Line,
    Stop,
    Bus,
    /// A building the player placed (its catalogue icon).
    Facility(citysim_sim::Facility),
    /// A fire engine, police car or ambulance on a call.
    ServiceVehicle(citysim_sim::Service),
}

/// A trip in progress: what, how long to go, how far along, from and to.
#[derive(Debug, Clone, PartialEq)]
pub struct TripBar {
    pub title: String,
    /// Walking (the bar's icon is a walker, else a car).
    pub on_foot: bool,
    /// Expected time still to go ("0:40", hours:minutes of game time), or
    /// how late they are ("12 min late").
    pub left: String,
    /// Past the expected arrival and still on the way.
    pub late: bool,
    pub progress: f32,
    pub from: String,
    pub to: String,
}

/// What a people view shows: a heading and sections.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    pub kind: SheetKind,
    pub title: String,
    /// The bold line beside the portrait ("Skilled job · Holm Offices").
    pub headline: String,
    pub subtitle: String,
    /// A trip in progress (person, car).
    pub trip: Option<TripBar>,
    /// The part of their happiness that is worst, when it hurts.
    pub mood_reason: Option<String>,
    /// Where the action buttons lead (home, work, the driver).
    pub actions: Vec<Link>,
    /// The face of the person (person sheets).
    pub portrait: Option<Portrait>,
    /// Mood `0..=1` (person sheets).
    pub mood: Option<f32>,
    pub sections: Vec<Section>,
    /// Ground point the camera follows (sim metres).
    pub at: Option<[f32; 2]>,
    /// The car the person is in (to highlight it).
    pub vehicle: Option<VehicleId>,
    /// The building they are in.
    pub inside: Option<BuildingId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_faces_are_stable_and_varied() {
        assert_eq!(first_name(42), first_name(42));
        let names: std::collections::BTreeSet<&str> = (0..200).map(first_name).collect();
        assert!(names.len() > 40, "{}", names.len());
        let fams: std::collections::BTreeSet<&str> = (0..200).map(family_name).collect();
        assert!(fams.len() > 30);
        let a = portrait(7, LifeStage::Adult);
        assert_eq!(a, portrait(7, LifeStage::Adult));
        assert_eq!(portrait(7, LifeStage::Senior).hair, [0.78, 0.78, 0.80]);
    }

    #[test]
    fn absolute_ticks_read_as_the_time_of_day() {
        let mut w = World::new(1);
        for _ in 0..10 {
            w.step();
        }
        // Whatever tick 0 was, "now" reads as the clock the HUD shows.
        assert_eq!(tick_clock(&w, w.time.tick), clock(w.time.tick_of_day as u64));
        let hour = balance::TICKS_PER_HOUR as u64;
        let later = tick_clock(&w, w.time.tick + 2 * hour);
        assert_eq!(
            later,
            clock((w.time.tick_of_day as u64 + 2 * hour) % balance::TICKS_PER_DAY as u64)
        );
    }

    #[test]
    fn clock_and_spans_read_naturally() {
        let hour = balance::TICKS_PER_HOUR as u64;
        assert_eq!(clock(7 * hour + hour / 2), "07:30");
        assert_eq!(span(hour * 2 + hour / 6), "2 h 10 min");
        assert_eq!(span(hour / 4), "15 min");
        // Trips: travel time, as long as they take on screen.
        let sec = citysim_sim::TICKS_PER_SECOND as u64;
        assert_eq!(travel(12 * sec), "15 s");
        assert_eq!(travel(171 * sec), "2 min 50 s");
        assert_eq!(travel(600 * sec), "10 min");
        assert_eq!(travel(3725 * sec), "1 h 2 min");
    }

    #[test]
    fn sheets_of_a_grown_town() {
        let mut w = World::new(3);
        citysim_sim::scenarios::prebuilt(&mut w, |w| citysim_sim::scenarios::two_districts(w, true));
        for _ in 0..(balance::TICKS_PER_DAY * 2) {
            w.step();
        }
        let (id, _) = w.citizens.iter().find(|(_, c)| c.job.is_some()).expect("a worker");
        let s = person_sheet(&w, id, &mut Default::default()).expect("person");
        assert!(!s.title.is_empty() && s.portrait.is_some());
        assert!(s.sections.iter().any(|s| s.title == "Life"));
        assert!(s.at.is_some());
        let home = w.citizens[id].household;
        let home = w.households[home].home;
        let p = place_sheet(&w, home).expect("home");
        assert!(p.sections.len() >= 2);
        let city = city_sheet(&w);
        assert!(city.sections.iter().any(|s| s.title == "Ages"));
        if let Some((v, _)) = w.vehicles.iter().next() {
            assert!(vehicle_sheet(&w, v).is_some());
        }
    }
}

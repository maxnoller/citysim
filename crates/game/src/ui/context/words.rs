//! The words of the cursor cards: why a command is refused, bands of a figure, compass headings, junction controls
//! and rings, units.

use super::*;

/// Player-facing reason for a rejected command (from the sim's own error).
pub fn error_text(e: &CommandError) -> String {
    match e {
        CommandError::OutOfBounds => "That's outside the map".into(),
        CommandError::ZeroLength => "Pick a second point for the road".into(),
        CommandError::NotStraight => "Roads must be straight or at 45 degrees".into(),
        CommandError::BlockedByBuilding(_) => "A building is in the way. Bulldoze it first".into(),
        CommandError::DiagonalCrossing(_) => "Diagonal roads can't cross between cells".into(),
        CommandError::InsufficientFunds { cost, money } => format!(
            "Not enough money: costs {}, you have {}",
            format::money(*cost),
            format::money(*money)
        ),
        CommandError::InvalidRoadKind(_) => "That road type can't be built".into(),
        CommandError::NotAJunction(_) => "Not a junction: point at a crossing of three or more roads".into(),
        CommandError::InvalidTaxRate(_) => format!(
            "Tax rate must be between 0% and {}",
            format::percent(balance::MAX_TAX_RATE)
        ),
        CommandError::TooShort { length, min, .. } => {
            format!("Too short: {length:.0} m here, a road piece needs {min:.0} m")
        }
        CommandError::TooTight { radius, min, .. } => {
            format!("Bend too tight: radius {radius:.0} m, this road needs {min:.0} m")
        }
        CommandError::SharpAngle { degrees, min, .. } => {
            format!("Roads would meet at {degrees:.0}°: at least {min:.0}° needed")
        }
        CommandError::TooClose { .. } => "Too close to another road: keep at least a lot's width".into(),
        CommandError::SelfCrossing { .. } => "The road crosses itself".into(),
        CommandError::BuildingInTheWay { .. } => "A building is in the way. Bulldoze it first".into(),
        CommandError::OffMap { .. } => "That's outside the map".into(),
        CommandError::NoSuchRoad => "There's no road there".into(),
        CommandError::NotANode => {
            "Only two roads join here: nothing to give way or wait for. A roundabout fits (pick a size)".into()
        }
        CommandError::TooManyArms { arms, .. } => format!("{arms} roads can't meet at one junction (6 at most)"),
        CommandError::CannotRestore(p) => match p {
            citysim_sim::RestoreProblem::LandChanged => "the land there has changed since".into(),
            citysim_sim::RestoreProblem::BuiltOn => "another building stands there now".into(),
            citysim_sim::RestoreProblem::Rezoned => "the lot isn't zoned for it any more".into(),
            citysim_sim::RestoreProblem::NoRoad => "no road reaches the lot any more".into(),
        },
        CommandError::Roundabout(p) => ring_problem_text(p),
        CommandError::NotARoadCommand => "Only roads clear their way".into(),
        CommandError::NoSuchReceipt => "There's nothing to refund".into(),
        CommandError::CannotUndo(p) => match p {
            citysim_sim::UndoProblem::RoadsChanged => "the roads have changed since".into(),
            citysim_sim::UndoProblem::LinesChanged => "the lines have changed since".into(),
            citysim_sim::UndoProblem::Nothing => "there's nothing to take back".into(),
        },
        CommandError::CannotPlace(p) => place_problem_text(p),
        CommandError::Transit(p) => line_problem_text(p),
    }
}

/// Why a building can't be placed there.
pub fn place_problem_text(p: &citysim_sim::services::PlaceProblem) -> String {
    use citysim_sim::services::PlaceProblem as P;
    match p {
        P::Locked { needs } => format!("Opens when the town has {} residents", format::group(*needs as u64)),
        P::NoLand { .. } => "No building land here: place it beside a road".into(),
        P::NotFacingRoad { .. } => "Its front must face the road (R turns it)".into(),
        P::InTheWay { .. } => "Buildings are in the way. Bulldoze them first".into(),
        P::AwayFromRiver { .. } => "It must stand by the river, along the west edge".into(),
        P::NotPlaced => "Only buildings you placed have a budget".into(),
        P::BadFunding => "Funding goes from 50% to 150%".into(),
        P::OnSquare { .. } => "A square is laid out here: de-zone it first".into(),
    }
}

/// [`error_text`], knowing the world: a road refused by a building the
/// player placed says so (roads go round those).
pub fn error_text_in(world: &World, e: &CommandError) -> String {
    if let CommandError::BuildingInTheWay { building, .. } = e
        && let Some(p) = world.buildings.get(*building).and_then(|b| b.placed)
    {
        return format!(
            "The {} is in the way: roads go round the buildings you place",
            p.spec().name.to_lowercase()
        );
    }
    error_text(e)
}

/// Traffic band of a direction's `congestion_in`, as the overlay draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Band {
    Free,
    Busy,
    Jammed,
}

impl Band {
    pub fn of(congestion: f32) -> Band {
        if congestion >= CONGESTION_JAM {
            Band::Jammed
        } else if congestion >= CONGESTION_BUSY {
            Band::Busy
        } else {
            Band::Free
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Band::Free => Tone::Good,
            Band::Busy => Tone::Warn,
            Band::Jammed => Tone::Bad,
        }
    }

    pub fn color(self) -> Color {
        t::tone_color(self.tone())
    }

    pub fn word(self) -> &'static str {
        match self {
            Band::Free => "free",
            Band::Busy => "busy",
            Band::Jammed => "jammed",
        }
    }
}

/// "Eastbound" etc. for travel from `from` to `to` (sim metres; -y is north,
/// the top of the screen in the default view).
pub fn heading_name(from: [f32; 2], to: [f32; 2]) -> &'static str {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    if dx == 0.0 && dy == 0.0 {
        return "Either way";
    }
    // Compass bearing: 0 = north (-y), clockwise.
    let bearing = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
    const NAMES: [&str; 8] = [
        "Northbound",
        "Northeast",
        "Eastbound",
        "Southeast",
        "Southbound",
        "Southwest",
        "Westbound",
        "Northwest",
    ];
    NAMES[((bearing + 22.5) / 45.0) as usize % 8]
}

pub fn pct(f: f32) -> String {
    format!("{}%", (f * 100.0).round() as i64)
}

pub fn kmh(mps: f32) -> String {
    format!("{} km/h", (mps * 3.6).round() as i64)
}

/// "Street" / "Avenue" / "Narrow street" / "Pedestrian street".
pub fn road_kind_name(kind: RoadChoice) -> &'static str {
    match kind {
        RoadChoice::Street => "Street",
        RoadChoice::Avenue => "Avenue",
        RoadChoice::Narrow => "Narrow street",
        RoadChoice::Pedestrian => "Pedestrian",
        RoadChoice::Highway => "Highway",
        RoadChoice::Ramp => "Ramp",
    }
}

/// Price of 8 m of road of `kind`.
pub fn road_price(kind: RoadChoice) -> i64 {
    crate::ui::tools::road_kind(kind).cost_per_cell()
}

/// Compass name of a direction in sim space (-y is north).
pub fn compass(d: [f32; 2]) -> &'static str {
    let bearing = d[0].atan2(-d[1]).to_degrees().rem_euclid(360.0);
    const NAMES: [&str; 8] = [
        "north",
        "north-east",
        "east",
        "south-east",
        "south",
        "south-west",
        "west",
        "north-west",
    ];
    NAMES[((bearing + 22.5) / 45.0) as usize % 8]
}

pub(super) fn compass_letter(d: [f32; 2]) -> &'static str {
    match compass(d) {
        "north" => "N",
        "north-east" => "NE",
        "east" => "E",
        "south-east" => "SE",
        "south" => "S",
        "south-west" => "SW",
        "west" => "W",
        _ => "NW",
    }
}

pub fn aspect_tone(a: Aspect) -> Tone {
    match a {
        Aspect::Green => Tone::Good,
        Aspect::Yellow => Tone::Warn,
        Aspect::Red => Tone::Bad,
    }
}

pub(super) fn aspect_word(a: Aspect) -> &'static str {
    match a {
        Aspect::Green => "Green",
        Aspect::Yellow => "Yellow",
        Aspect::Red => "Red",
    }
}

/// "Traffic lights" / "Priority".
pub fn control_name(c: JunctionControl) -> &'static str {
    match c {
        JunctionControl::Signal => "Traffic lights",
        JunctionControl::Priority => "Priority (give way)",
        JunctionControl::Roundabout => "Roundabout",
    }
}

/// "Roundabout, medium".
pub fn ring_name(s: citysim_sim::RoundaboutSize) -> String {
    format!("Roundabout, {}", s.name())
}

/// Why a roundabout does not fit, in the readout's words.
pub fn ring_problem_text(p: &citysim_sim::RingProblem) -> String {
    use citysim_sim::RingProblem as P;
    match p {
        P::TooFewArms => "A road's end: a roundabout needs two roads or more meeting".into(),
        P::TooManyArms => "Too many roads meet here for a roundabout".into(),
        P::Highway => "Where the highway meets: only a grand roundabout".into(),
        P::AvenueOnMini => "Too small for an avenue: pick a bigger size".into(),
        P::ArmsTooClose { degrees, .. } => format!("Roads meet at {degrees:.0}°: too sharp for this size"),
        P::NeighbourTooClose { .. } => "Too close to the next junction for this size".into(),
        P::RoadInTheWay { .. } => "Another road passes through the ring".into(),
        P::OffMap => "Too close to the edge of the map".into(),
        P::AlreadyThatSize => "Already this roundabout".into(),
        P::NotARoundabout => "Not a roundabout".into(),
    }
}

/// The setting a click on the junction tool switches to.
pub fn next_setting(s: JunctionSetting) -> JunctionSetting {
    match s {
        JunctionSetting::Auto => JunctionSetting::Signal,
        JunctionSetting::Signal => JunctionSetting::Priority,
        JunctionSetting::Priority => JunctionSetting::Auto,
    }
}

pub fn setting_name(s: JunctionSetting) -> &'static str {
    match s {
        JunctionSetting::Auto => "Automatic",
        JunctionSetting::Signal => "Traffic lights",
        JunctionSetting::Priority => "Priority",
    }
}

/// Ticks until a building cut off since tick `since` is abandoned: the
/// grace period runs out, then the next hourly reachability check removes it.
pub fn abandon_in_ticks(since: u64, now: u64) -> u64 {
    let due = since + balance::ABANDON_UNREACHABLE_GRACE_TICKS;
    let hour = balance::REACHABILITY_CHECK_INTERVAL_TICKS;
    (due.div_ceil(hour) * hour).saturating_sub(now)
}

/// In-game hours, rounded up ("1 h", "17 h").
pub fn hours_text(ticks: u64) -> String {
    let h = ticks.div_ceil(balance::TICKS_PER_HOUR as u64).max(1);
    format!("{h} h")
}

/// Speed cars crawl below on a jammed road (shared/display.rs: ~12 km/h at
/// `CONGESTION_JAM`).
pub const JAM_CRAWL_MPS: f32 = 12.0 / 3.6;

/// Why a line cannot be drawn as asked, for the cursor card.
pub fn line_problem_text(p: &citysim_sim::transit::LineProblem) -> String {
    use citysim_sim::transit::{LineProblem as P, StopWhy as W};
    match p {
        P::TooFewStops => "Click on the roads: two points at least".into(),
        P::TooManyStops => "Too many stops for one line".into(),
        P::BadStop { why, .. } => match why {
            W::NoRoad => "A stop goes on a street or an avenue".into(),
            W::Highway => "No stops on the highway".into(),
            W::Pedestrian => "Buses keep off pedestrian streets".into(),
            W::Junction => "Too close to the junction: a stop needs room before the stop line".into(),
            W::NoTrack => "A tram line's stops go on track: lay track first (the track tool)".into(),
        },
        P::NoWay { pedestrian: true, .. } => "The only road between these stops is a pedestrian street".into(),
        P::NoWay { .. } => "No road joins these two stops".into(),
        P::NoSuchLine => "That line is gone".into(),
        P::NoSuchStop => "That stop is gone".into(),
        P::BadService => "Out of range".into(),
        P::NoTrack { .. } => "No track joins these two stops".into(),
        P::OtherFleet => "A tram line stays a tram line: draw a bus line anew".into(),
        P::NothingToChange => "The track there is already like that".into(),
    }
}

//! Words for people and their days: life stages, activities, why a trip is made, moods, clock times and durations
//! in game time.

use super::*;

pub fn stage_word(s: LifeStage) -> &'static str {
    match s {
        LifeStage::Child => "child",
        LifeStage::Teen => "teenager",
        LifeStage::Adult => "adult",
        LifeStage::Senior => "senior",
    }
}

pub fn activity_word(a: Activity) -> &'static str {
    match a {
        Activity::Sleeping => "Sleeping",
        Activity::Home => "At home",
        Activity::Working => "Working",
        Activity::Shopping => "Shopping",
        Activity::Leisure => "Out for leisure",
        Activity::Travelling => "On the way",
    }
}

/// Why a trip is made, after a word of going ("Driving out for lunch",
/// "on the way home from work"); `TripReason::text()` is the sentence.
pub fn reason_word(r: TripReason) -> &'static str {
    match r {
        TripReason::ToWork => "to work",
        TripReason::HomeFromWork => "home from work",
        TripReason::MovingIn => "to move in",
        TripReason::MovingOut => "out of town",
        TripReason::Groceries => "to the shops",
        TripReason::ShoppingAfterWork => "to the shops after work",
        TripReason::HomeFromShopping => "home from the shops",
        TripReason::LunchBreak => "to lunch on a break",
        TripReason::BackToWork => "back to work after lunch",
        TripReason::OutForLunch => "out for lunch",
        TripReason::HomeFromLunch => "home from lunch",
        TripReason::NightOut => "for a night out",
        TripReason::HomeFromNightOut => "home from a night out",
        TripReason::Delivery => "with goods",
        TripReason::ServiceRun => "on a call",
    }
}

/// The reason of the trip a citizen is on, if any.
pub(super) fn trip_reason(world: &World, id: CitizenId) -> Option<TripReason> {
    inspect::citizen(world, id).and_then(|v| v.trip).map(|t| t.reason)
}

pub fn purpose_title(p: TripPurpose) -> &'static str {
    match p {
        TripPurpose::ToWork => "To work",
        TripPurpose::ToHome => "Home",
        TripPurpose::MoveIn => "Moving in",
        TripPurpose::MoveOut => "Moving out",
        TripPurpose::Shopping => "Shopping",
        TripPurpose::Goods => "Goods",
        TripPurpose::Leisure => "Leisure",
        TripPurpose::Service => "City service",
    }
}

pub fn kind_word(k: HouseholdKind) -> &'static str {
    match k {
        HouseholdKind::Single => "Single",
        HouseholdKind::Couple => "Couple",
        HouseholdKind::Family => "Family",
        HouseholdKind::Seniors => "Seniors",
    }
}

pub fn tier_word(t: JobTier) -> &'static str {
    match t {
        JobTier::Basic => "basic",
        JobTier::Skilled => "skilled",
        JobTier::Professional => "professional",
    }
}

pub fn part_title(p: HappinessPart) -> &'static str {
    match p {
        HappinessPart::Employment => "Work",
        HappinessPart::Commute => "Commute",
        HappinessPart::Affordability => "Money",
        HappinessPart::Access => "Shops & leisure",
        HappinessPart::Taxes => "Taxes",
        HappinessPart::Finances => "City services",
        HappinessPart::Housing => "Home",
        HappinessPart::Surroundings => "Air & noise",
        HappinessPart::Health => "Health",
    }
}

pub fn mood_word(h: f32) -> &'static str {
    if h >= 0.85 {
        "Very happy"
    } else if h >= 0.7 {
        "Happy"
    } else if h >= balance::UNHAPPY_BELOW {
        "Content"
    } else if h >= 0.45 {
        "Unhappy"
    } else {
        "Miserable"
    }
}

/// "07:30" for a tick of the day.
pub fn clock(tick_of_day: u64) -> String {
    let minutes = tick_of_day * 24 * 60 / balance::TICKS_PER_DAY as u64;
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

/// "2 h 10 min" for a span of ticks (calendar time).
pub fn span(ticks: u64) -> String {
    let day = balance::TICKS_PER_DAY as u64;
    let minutes = (ticks * 24 * 60 + day / 2) / day;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Clock time of an absolute tick (the game's tick 0 is not midnight: a
/// new game starts in the morning).
pub fn tick_clock(world: &World, t: u64) -> String {
    let day = balance::TICKS_PER_DAY as i64;
    let tod = (world.time.tick_of_day as i64 + t as i64 - world.time.tick as i64).rem_euclid(day);
    clock(tod as u64)
}

pub(super) fn journal_words(world: &World, e: LifeEvent) -> String {
    match e {
        LifeEvent::Born => "Was born in the city".into(),
        LifeEvent::MovedIn => "Moved to the city".into(),
        LifeEvent::GotJob(b) => format!("Started work at {}", building_name(world, b)),
        LifeEvent::LostJob => "Lost their job".into(),
        LifeEvent::ChildBorn(c) => format!("{} was born", name(world, c)),
        LifeEvent::BecameTeen => "Became a teenager".into(),
        LifeEvent::BecameAdult => "Grew up".into(),
        LifeEvent::MovedOut => "Moved into a home of their own".into(),
        LifeEvent::Partner(c) => format!("Moved in with {}", name(world, c)),
        LifeEvent::MovedHome => "Moved to a cheaper home".into(),
        LifeEvent::Retired => "Retired".into(),
        LifeEvent::Bereaved(c) => format!("Lost {}", name(world, c)),
    }
}

pub(super) fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// "45 s", "3 min 20 s", "12 min": a trip's travel time, the real time a
/// trip takes on screen at 1x (people and cars move in real time, so this
/// is how long such a walk or drive takes in life; the compressed clock
/// shows only when they leave and arrive). See `docs/simulation.md`, "Time".
pub fn travel(ticks: u64) -> String {
    let s = (ticks + citysim_sim::TICKS_PER_SECOND as u64 / 2) / citysim_sim::TICKS_PER_SECOND as u64;
    if s < 60 {
        return format!("{} s", s.max(1).div_ceil(5) * 5);
    }
    if s < 600 {
        let s = (s + 5) / 10 * 10;
        return match s % 60 {
            0 => format!("{} min", s / 60),
            r => format!("{} min {r} s", s / 60),
        };
    }
    let m = (s + 30) / 60;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// What one use of a building is called in a panel row.
pub fn use_word(u: Use) -> &'static str {
    match u {
        Use::Homes => "Homes",
        Use::Shops => "Shop floor",
        Use::Offices => "Offices",
        Use::Industry => "Workshop",
        Use::Public => "Staff",
    }
}

/// A building's uses as a title, from the street up: "Homes", "Shops",
/// "Shops & flats", "Shops, offices & flats".
pub fn uses_title(u: &Uses) -> String {
    let mixed = u.len() > 1;
    let parts: Vec<&str> = u
        .iter()
        .map(|s| match s.kind {
            Use::Homes if mixed => "flats",
            Use::Homes => "homes",
            Use::Shops => "shops",
            Use::Offices => "offices",
            Use::Industry => "industry",
            Use::Public => "staff",
        })
        .collect();
    let text = match parts.as_slice() {
        [] => "empty".to_string(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} & {last}", rest.join(", ")),
    };
    capitalise(&text)
}

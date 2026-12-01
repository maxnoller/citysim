//! A citizen as the interface shows them: what they are doing, why a trip is made, the rest of their day, where
//! they are, what makes them unhappy.

use super::*;

/// A trip in progress, as the interface shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TripView {
    pub purpose: TripPurpose,
    /// Start and end building (`from` is `None` when coming from outside the
    /// city).
    pub from: Option<BuildingId>,
    pub to: BuildingId,
    pub mode: TravelMode,
    /// The car they are in, if it is on the road (driver or passenger).
    pub vehicle: Option<VehicleId>,
    /// Who drives, for passengers.
    pub driver: Option<CitizenId>,
    pub departed_tick: u64,
    /// Arrival tick of an off-screen trip.
    pub eta_tick: Option<u64>,
    /// Expected arrival (off screen: exact; by car: departure plus the
    /// expected door-to-door time; the car may be late, nobody gets out
    /// before it arrives).
    pub expected_tick: u64,
    /// Why they are going, in more words than `purpose` (a `Leisure` trip
    /// at midday is a lunch, not a night out).
    pub reason: TripReason,
}

/// Why a trip is made: its purpose with where it comes from and the time
/// it set off (`text()` for the interface).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TripReason {
    ToWork,
    HomeFromWork,
    MovingIn,
    MovingOut,
    /// Shopping for the household (from home).
    Groceries,
    /// Shopping on the way home from work.
    ShoppingAfterWork,
    HomeFromShopping,
    /// A worker's lunch break, out of work to a venue nearby ...
    LunchBreak,
    /// ... and back to work.
    BackToWork,
    /// Someone with the day free out for lunch (a midday visit) ...
    OutForLunch,
    HomeFromLunch,
    /// ... and an evening out.
    NightOut,
    HomeFromNightOut,
    /// A truck bringing goods to a shop or taking them out of the city.
    Delivery,
    /// A city service's vehicle on a run.
    ServiceRun,
}

impl TripReason {
    /// Short sentence for the interface ("Out for lunch").
    pub fn text(self) -> &'static str {
        match self {
            TripReason::ToWork => "On the way to work",
            TripReason::HomeFromWork => "Going home from work",
            TripReason::MovingIn => "Moving into town",
            TripReason::MovingOut => "Leaving town",
            TripReason::Groceries => "Shopping for the household",
            TripReason::ShoppingAfterWork => "Shopping on the way home from work",
            TripReason::HomeFromShopping => "Home from the shops",
            TripReason::LunchBreak => "Lunch break",
            TripReason::BackToWork => "Back to work after lunch",
            TripReason::OutForLunch => "Out for lunch",
            TripReason::HomeFromLunch => "Home from lunch",
            TripReason::NightOut => "A night out",
            TripReason::HomeFromNightOut => "Home from a night out",
            TripReason::Delivery => "Delivering goods",
            TripReason::ServiceRun => "On a call",
        }
    }
}

/// The reason of a trip of `purpose` from `from` to `to` (`None`: the
/// highway) that set off at `departed_tick`, made by someone working at
/// `workplace` and living at `home`.
pub(super) fn reason_of(
    world: &World,
    purpose: TripPurpose,
    (from, to): (Option<BuildingId>, Option<BuildingId>),
    departed_tick: u64,
    (home, workplace): (Option<BuildingId>, Option<BuildingId>),
) -> TripReason {
    let t = &world.time;
    let since_midnight = t.tick as i64 - t.tick_of_day as i64;
    let tod = (departed_tick as i64 - since_midnight).rem_euclid(balance::TICKS_PER_DAY as i64);
    let hour = tod as f32 / balance::TICKS_PER_HOUR as f32;
    let at_work = |b: Option<BuildingId>| b.is_some() && b == workplace;
    let to_home = to.is_some() && to == home;
    match purpose {
        TripPurpose::ToWork => TripReason::ToWork,
        TripPurpose::ToHome => TripReason::HomeFromWork,
        TripPurpose::MoveIn => TripReason::MovingIn,
        TripPurpose::MoveOut => TripReason::MovingOut,
        TripPurpose::Goods => TripReason::Delivery,
        TripPurpose::Service => TripReason::ServiceRun,
        TripPurpose::Shopping if to_home => TripReason::HomeFromShopping,
        TripPurpose::Shopping if at_work(from) => TripReason::ShoppingAfterWork,
        TripPurpose::Shopping => TripReason::Groceries,
        TripPurpose::Leisure if at_work(to) => TripReason::BackToWork,
        // Home first: someone off duty may have lunched where they work.
        TripPurpose::Leisure if to_home && crate::day::midday_visit(hour) => TripReason::HomeFromLunch,
        TripPurpose::Leisure if to_home => TripReason::HomeFromNightOut,
        TripPurpose::Leisure if at_work(from) => TripReason::LunchBreak,
        TripPurpose::Leisure if crate::day::midday_visit(hour) => TripReason::OutForLunch,
        TripPurpose::Leisure => TripReason::NightOut,
    }
}

/// Everything about one citizen.
#[derive(Debug, Clone, Copy)]
pub struct CitizenView<'a> {
    pub id: CitizenId,
    pub citizen: &'a Citizen,
    pub household_id: HouseholdId,
    pub household: &'a Household,
    /// Household members, the citizen included.
    pub members: &'a [CitizenId],
    pub home: BuildingId,
    pub workplace: Option<BuildingId>,
    /// Building they are in right now.
    pub inside: Option<BuildingId>,
    pub trip: Option<TripView>,
}

impl CitizenView<'_> {
    pub fn age_years(&self) -> u32 {
        self.citizen.age_years()
    }
    pub fn stage(&self) -> LifeStage {
        self.citizen.stage
    }
    pub fn activity(&self) -> Activity {
        self.citizen.activity
    }
    /// Daily wage, if employed.
    pub fn wage(&self) -> Option<u32> {
        self.citizen.job.map(|j| j.wage)
    }
    /// The household's money (shared by its members), dollars.
    pub fn money(&self) -> i64 {
        self.household.money
    }
    /// Happiness, `0..=1`.
    pub fn happiness(&self) -> f32 {
        self.citizen.happiness.total
    }
}

/// What comes after the current activity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NextStep {
    /// What they will be doing (`Travelling` for setting off on a trip).
    pub activity: Activity,
    /// Why they set off, when `activity` is `Travelling`.
    pub purpose: Option<TripPurpose>,
    /// The same in more words (`TripReason::text()`): a trip home from a
    /// lunch is not a trip home from work.
    pub reason: Option<TripReason>,
    /// Where it happens (or where the trip goes).
    pub place: Option<BuildingId>,
    /// When it starts (tick), if known. For a car trip under way: the
    /// expected arrival (it may be late: the next activity starts when the
    /// car arrives).
    pub at_tick: Option<u64>,
}

/// A citizen's day as the interface shows it: what now, until when, what
/// next. Cheap (a few lookups).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayPlan {
    pub activity: Activity,
    /// Building they are in, or the trip under way.
    pub inside: Option<BuildingId>,
    pub trip: Option<TripView>,
    /// When the current activity is expected to end, if it has a set end
    /// (a shift, a night's sleep, a visit, an off-screen trip; a car trip:
    /// the expected arrival). `None` while at home with nothing planned.
    pub until_tick: Option<u64>,
    pub next: Option<NextStep>,
    /// Their next shift still to come: (leave home, end) ticks.
    pub next_shift: Option<(u64, u64)>,
}

/// What `id` is doing now, until when, and what comes next.
pub fn plan(world: &World, id: CitizenId) -> Option<DayPlan> {
    let v = citizen(world, id)?;
    let c = v.citizen;
    let now = world.time.tick;
    let shift = crate::day::next_shift(world, id).map(|(_, leave, end)| (leave.max(0) as u64, end.max(0) as u64));
    let home = v.home;
    // `made` is the trip's own purpose where `purpose` simplifies it (the
    // way home from the shops is a `ToHome` step of a `Shopping` trip).
    let step = |activity, purpose: Option<TripPurpose>, place: Option<BuildingId>, at_tick: Option<u64>| {
        Some(NextStep {
            activity,
            purpose,
            reason: None,
            place,
            at_tick,
        })
    };
    let trip_step = |made: TripPurpose, purpose: TripPurpose, from: Option<BuildingId>, place, at_tick: Option<u64>| {
        Some(NextStep {
            activity: Activity::Travelling,
            purpose: Some(purpose),
            reason: Some(reason_of(
                world,
                made,
                (from, place),
                at_tick.unwrap_or(now),
                (Some(home), v.workplace),
            )),
            place,
            at_tick,
        })
    };
    let (until, next) = match (c.activity, v.trip) {
        (_, Some(t)) => {
            let at = Some(t.expected_tick);
            let next = match t.purpose {
                // To work, or back to work from a lunch break.
                TripPurpose::ToWork | TripPurpose::Leisure if Some(t.to) == v.workplace => {
                    step(Activity::Working, None, Some(t.to), at)
                }
                TripPurpose::Shopping if t.to != home => step(Activity::Shopping, None, Some(t.to), at),
                TripPurpose::Leisure if t.to != home => step(Activity::Leisure, None, Some(t.to), at),
                _ => step(Activity::Home, None, Some(home), at),
            };
            (at, next)
        }
        // At lunch during a shift: back to work after it.
        (Activity::Leisure, None) if crate::day::on_shift(world, id).is_some() => {
            let until = Some(c.until_tick.max(now));
            (until, step(Activity::Working, None, v.workplace, until))
        }
        // Working: until the shift ends (a lunch break on the way is not
        // planned ahead here; its trip says so when it comes).
        (Activity::Working, None) => {
            let end = crate::day::on_shift(world, id).map_or(c.until_tick, |e| e.max(0) as u64);
            let until = Some(end.max(now));
            (
                until,
                trip_step(TripPurpose::ToHome, TripPurpose::ToHome, v.inside, Some(home), until),
            )
        }
        (Activity::Shopping | Activity::Leisure, None) => {
            let until = Some(c.until_tick.max(now));
            let made = if c.activity == Activity::Shopping {
                TripPurpose::Shopping
            } else {
                TripPurpose::Leisure
            };
            (until, trip_step(made, TripPurpose::ToHome, v.inside, Some(home), until))
        }
        (Activity::Sleeping, None) => {
            let wake = c.until_tick.max(now);
            match shift {
                Some((leave, _)) if leave <= wake => (
                    Some(leave),
                    trip_step(
                        TripPurpose::ToWork,
                        TripPurpose::ToWork,
                        Some(home),
                        v.workplace,
                        Some(leave),
                    ),
                ),
                _ => (Some(wake), step(Activity::Home, None, Some(home), Some(wake))),
            }
        }
        _ => {
            // At home (or turned back): the next shift if any, else bed.
            let (_, bed) = crate::day::wake_bed(world, id);
            let midnight = now - world.time.tick_of_day as u64;
            let bed_t = midnight + (bed * balance::TICKS_PER_HOUR as f32) as u64;
            match shift {
                Some((leave, _)) if leave < bed_t || (bed_t <= now && leave <= now) => (
                    None,
                    trip_step(
                        TripPurpose::ToWork,
                        TripPurpose::ToWork,
                        Some(home),
                        v.workplace,
                        Some(leave.max(now)),
                    ),
                ),
                _ => (None, step(Activity::Sleeping, None, Some(home), Some(bed_t.max(now)))),
            }
        }
    };
    Some(DayPlan {
        activity: c.activity,
        inside: v.inside,
        trip: v.trip,
        until_tick: until,
        next,
        next_shift: shift,
    })
}

/// Where a citizen is, sim metres: the centre of the building they are in,
/// the car they ride, or (off screen) a point on the straight line of their
/// trip by the time elapsed (approximate).
pub fn citizen_pos(world: &World, id: CitizenId) -> Option<[f32; 2]> {
    let v = citizen(world, id)?;
    let centre = |b: Option<BuildingId>| crate::day::pos_of(world, b);
    match v.trip {
        None => v.inside.map(|b| centre(Some(b))),
        Some(t) => {
            if let Some(car) = t.vehicle.and_then(|car| world.vehicles.get(car)) {
                return Some(car.pos);
            }
            let (a, b) = (centre(t.from), centre(Some(t.to)));
            let span = t.expected_tick.saturating_sub(t.departed_tick).max(1) as f32;
            let f = (world.time.tick.saturating_sub(t.departed_tick) as f32 / span).clamp(0.0, 1.0);
            Some([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f])
        }
    }
}

/// One happiness component in words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HappinessReason {
    pub part: HappinessPart,
    /// The component's value, `0..=1` (1 = content).
    pub value: f32,
    /// How much it pulls the total down (weighted shortfall).
    pub loss: f32,
    /// A short sentence about this citizen ("Out of work for 2 days").
    pub text: &'static str,
    /// Good news rather than a complaint.
    pub good: bool,
}

/// Every happiness component of a citizen in words, the biggest complaint
/// first (no allocation).
pub fn happiness_reasons(world: &World, id: CitizenId) -> Option<[HappinessReason; HappinessPart::COUNT]> {
    let c = world.citizens.get(id)?;
    let h = world.households.get(c.household)?;
    let hp = &c.happiness;
    let w = balance::HAPPINESS_WEIGHTS;
    let ok = 0.75;
    let mut out = HappinessPart::ALL.map(|part| {
        let value = hp.part(part);
        let good = value >= ok;
        let text = match part {
            HappinessPart::Employment => match (c.job.is_some(), c.retired, c.in_workforce(), good) {
                (true, _, _, _) => "Has a job",
                (_, true, _, _) => "Retired on a pension",
                (_, _, true, _) => match crate::demand::jobs_view(world).reason {
                    crate::demand::JoblessReason::NoLandZoned => "Out of work: not enough jobs in the city",
                    crate::demand::JoblessReason::NoJobsWithinReach => "Out of work: no jobs within reach",
                    crate::demand::JoblessReason::BuildingsComing => "Out of work until new workplaces open",
                    _ if c.unemployed_days >= 2 => "Out of work for days",
                    _ => "Looking for a job",
                },
                (_, _, false, true) => "The household has an income",
                _ => "Nobody in the household earns",
            },
            HappinessPart::Commute if c.job.is_none() => "No commute",
            HappinessPart::Commute if c.hopeless_commutes > 0 => "Hopeless commute",
            HappinessPart::Commute if good => "Short commute",
            // Slow for the distance: the roads, not where they live.
            HappinessPart::Commute if crate::life::commute_ratio(world, id) >= balance::COMMUTE_RATIO_OK + 0.4 => {
                "Stuck in traffic every day"
            }
            HappinessPart::Commute => "Long commute",
            HappinessPart::Affordability if h.money < 0 => "The household is in debt",
            HappinessPart::Affordability if h.austerity => "Money is tight: essentials only",
            HappinessPart::Affordability if good => "Can afford rent and living",
            HappinessPart::Affordability => "Rent and costs too high",
            HappinessPart::Access if h.goods <= 0.0 => "Ran out of goods at home",
            HappinessPart::Access if good => "Shops and leisure nearby",
            HappinessPart::Access if c.leisure_need >= balance::LEISURE_URGENT_NEED => "Needs a night out",
            HappinessPart::Access => "Few shops or leisure nearby",
            HappinessPart::Taxes if good => "Taxes are fair",
            HappinessPart::Taxes => "Taxes too high",
            HappinessPart::Finances if good => "City services are good",
            HappinessPart::Finances if world.economy.money < 0 => "The city is in debt",
            HappinessPart::Finances => "City services cut",
            HappinessPart::Housing if good => "A home of their own",
            HappinessPart::Housing => "Still living with their parents",
            HappinessPart::Surroundings | HappinessPart::Health => {
                let land = world
                    .buildings
                    .get(h.home)
                    .map(|b| crate::land::parts_at(world, crate::land::spot_of(b)))
                    .unwrap_or_default();
                let noisy = land.noise_pen() >= land.air_pen();
                match (part, good, noisy) {
                    (HappinessPart::Surroundings, true, _) => "Quiet and clean at home",
                    (HappinessPart::Surroundings, false, true) => "A noisy home",
                    (HappinessPart::Surroundings, false, false) => "Bad air at home",
                    (_, true, _) => "In good health",
                    _ if land.air_pen() > 0.0 => "Poor health from the bad air",
                    _ => "Poor health",
                }
            }
        };
        HappinessReason {
            part,
            value,
            loss: (1.0 - value) * w[part.index()],
            text,
            good,
        }
    });
    out.sort_by(|a, b| b.loss.total_cmp(&a.loss));
    Some(out)
}

/// Look up a citizen (`None` if they no longer live in the city).
pub fn citizen(world: &World, id: CitizenId) -> Option<CitizenView<'_>> {
    let c = world.citizens.get(id)?;
    let h = world.households.get(c.household)?;
    let trip = match &c.location {
        Location::In(_) => None,
        Location::Travelling(j) => {
            let vehicle = match j.mode {
                TravelMode::Passenger => j
                    .driver
                    .and_then(|d| world.citizens.get(d))
                    .and_then(|d| d.location.journey())
                    .and_then(|dj| dj.vehicle),
                // A ride's vehicle is the line's, not theirs (`transit::ride_view` names it).
                TravelMode::Transit => None,
                _ => j.vehicle,
            };
            Some(TripView {
                purpose: j.purpose,
                from: j.from,
                to: j.to,
                mode: j.mode,
                vehicle: if j.mode == TravelMode::Transit {
                    None
                } else {
                    vehicle.or(j.vehicle)
                },
                driver: j.driver,
                departed_tick: j.departed_tick,
                eta_tick: j.arrive_tick,
                expected_tick: j.arrive_tick.unwrap_or(j.due_tick),
                reason: reason_of(
                    world,
                    j.purpose,
                    (j.from, Some(j.to)),
                    j.departed_tick,
                    (Some(h.home), c.workplace()),
                ),
            })
        }
    };
    Some(CitizenView {
        id,
        citizen: c,
        household_id: c.household,
        household: h,
        members: &h.citizens,
        home: h.home,
        workplace: c.workplace(),
        inside: c.location.building(),
        trip,
    })
}

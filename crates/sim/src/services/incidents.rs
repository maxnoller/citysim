//! Fires, crime, illness and accidents: drawn as events, answered by the
//! stations, and what an answer in time or too late does.
//!
//! **Drawing** (`draw`, every `INCIDENT_CHECK_TICKS`): each kind owes draws
//! at its rate (fires per building, the rest per resident) times its
//! highest risk; each draw picks one building or citizen at random and keeps
//! it with its risk over that highest (rejection sampling). A few draws a
//! check, never a pass over the buildings.
//!
//! **Risk** (the one place, with `effects`):
//! * a fire: an old building, a tall one, a works, one outside a fire
//!   station's cover, in bad air, in a brown-out;
//! * crime (a break-in at someone's home): cheap land, a household out of
//!   work, dense homes, outside a police station's cover;
//! * illness: age, the air and the ground at home, dirty water, less with
//!   care nearby (`civic::care_at`); accidents: at work, works four times
//!   as often.
//!
//! **Outcomes**: a fire reached within `FIRE_REACH_S` is put out; one not
//! reached in time damages its building, a second burns it out (taken down;
//! its ruin stands until something is built there). A thief is caught when
//! the police are there in time; every break-in leaves crime that lowers the
//! land value around it (`land::Hooks`), more when the thief got away. A
//! patient reached in time is taken to a bed and soon back at work; one who
//! is not stays ill longer and, if old, may die in the night.

use super::civic::{CallState, Incident, IncidentKind, Notice, NoticeKind, Ruin, Sick};
use super::{Service, cover, fleet};
use crate::citizens::{CitizenId, LifeStage, Location};
use crate::{BuildingId, Use, World, balance, land};

/// The highest risk of each kind (`IncidentKind::ALL` order): the product
/// of each factor's most.
const MAX_RISK: [f32; 4] = [
    1.5 * 1.5 * 1.6 * 1.6 * 1.4 * 2.0,
    2.5 * 2.0 * 1.4 * 1.8,
    3.0 * 3.5 * 1.8 * (1.0 + balance::WASTE_ILLNESS),
    4.0,
];

/// How likely a fire is at `b` (1 the least, `MAX_RISK[0]` the most).
pub fn fire_risk(world: &World, id: BuildingId) -> f32 {
    let Some(b) = world.buildings.get(id) else { return 0.0 };
    let days = world.time.tick.saturating_sub(b.created_tick) as f32 / balance::TICKS_PER_DAY as f32;
    let age = 1.0 + 0.5 * (days / 20.0).min(1.0);
    let level = [1.0, 1.25, 1.5][(b.level.clamp(1, 3) - 1) as usize];
    let works = if b.uses.has(Use::Industry) { 1.6 } else { 1.0 };
    let cover = if cover::covered(world, Service::Fire, id) {
        1.0
    } else {
        1.6
    };
    let p = land::parts_at(world, land::spot_of(b));
    let air = 1.0 + 0.4 * p.air_pen();
    let brown = if world.services.lack(id).has(Service::Power) {
        2.0
    } else {
        1.0
    };
    age * level * works * cover * air * brown
}

/// Is anyone of household `h`'s working age out of work?
fn jobless(world: &World, h: crate::HouseholdId) -> bool {
    world.households.get(h).is_some_and(|h| {
        h.citizens.iter().any(|&c| {
            world
                .citizens
                .get(c)
                .is_some_and(|c| c.stage == LifeStage::Adult && c.job.is_none() && !c.homemaker && !c.retired)
        })
    })
}

/// How likely a break-in is at citizen `c`'s home (1 .. `MAX_RISK[1]`).
pub fn crime_risk(world: &World, c: CitizenId) -> f32 {
    let Some(cz) = world.citizens.get(c) else { return 0.0 };
    let Some(home) = world.households.get(cz.household).map(|h| h.home) else {
        return 0.0;
    };
    let Some(b) = world.buildings.get(home) else { return 0.0 };
    let v = land::value_at(world, land::spot_of(b));
    let value = 1.0 + 1.5 * (1.0 - v).clamp(0.0, 1.0);
    let out_of_work = if jobless(world, cz.household) { 2.0 } else { 1.0 };
    let dense = [1.0, 1.2, 1.4][(b.level.clamp(1, 3) - 1) as usize];
    let police = if cover::covered(world, Service::Police, home) {
        1.0
    } else {
        1.8
    };
    value * out_of_work * dense * police
}

/// How likely citizen `c` is to fall ill (1 .. `MAX_RISK[2]`).
pub fn illness_risk(world: &World, c: CitizenId) -> f32 {
    let Some(cz) = world.citizens.get(c) else { return 0.0 };
    let Some(home) = world.households.get(cz.household).map(|h| h.home) else {
        return 0.0;
    };
    let Some(b) = world.buildings.get(home) else { return 0.0 };
    let age = match cz.stage {
        LifeStage::Child => 1.2,
        LifeStage::Teen => 0.8,
        LifeStage::Adult => 1.0,
        LifeStage::Senior => 3.0,
    };
    let spot = land::spot_of(b);
    let p = land::parts_at(world, spot);
    let env = 1.0 + 1.5 * p.air_pen() + 1.0 * p.ground_pen();
    let water = if world.services.lack(home).dirty_water() {
        1.8
    } else {
        1.0
    };
    let care = 1.0 - balance::CARE_ILLNESS_CUT * super::civic::care_at(world, spot);
    let refuse = 1.0 + balance::WASTE_ILLNESS * super::waste::waste_at(world, spot);
    age * env * water * care * refuse
}

/// Does citizen `c` already have an open call or a sickness?
fn busy(world: &World, c: CitizenId) -> bool {
    super::civic::is_sick(world, c) || world.services.civic.incidents.values().any(|i| i.citizen == Some(c))
}

/// Draws owed and made (every check).
pub(crate) fn draw(world: &mut World) {
    let dt = balance::INCIDENT_CHECK_TICKS as f32 / balance::TICKS_PER_DAY as f32;
    let nb = world.buildings.len() as f32;
    let nc = world.citizens.len() as f32;
    let rates = [
        nb * balance::FIRE_PER_BUILDING_DAY,
        nc * balance::CRIME_PER_RESIDENT_DAY,
        nc * balance::ILLNESS_PER_RESIDENT_DAY,
        nc * balance::ACCIDENT_PER_WORKER_DAY,
    ];
    for k in IncidentKind::ALL {
        let i = k.index();
        world.services.civic.owed[i] += rates[i] * MAX_RISK[i] * dt;
        // (At most a handful a check: a huge debt, as after a load of an
        // odd file, is not paid at once.)
        let mut n = 0;
        while world.services.civic.owed[i] >= 1.0 && n < 16 {
            world.services.civic.owed[i] -= 1.0;
            n += 1;
            try_one(world, k);
        }
        world.services.civic.owed[i] = world.services.civic.owed[i].min(16.0);
    }
}

/// One draw of kind `k`.
fn try_one(world: &mut World, k: IncidentKind) {
    match k {
        IncidentKind::Fire => {
            let n = world.buildings.slot_count() as u32;
            if n == 0 {
                return;
            }
            let Some(id) = world.buildings.key_at(world.rng.below(n) as usize) else {
                return;
            };
            let b = &world.buildings[id];
            if b.placed.is_some() || b.uses.is_empty() {
                return;
            }
            let p = fire_risk(world, id) / MAX_RISK[0];
            if world.rng.next_f32() < p && !world.services.civic.incidents.values().any(|i| i.building == id) {
                start(world, k, id, None);
            }
        }
        _ => {
            let n = world.citizens.slot_count() as u32;
            if n == 0 {
                return;
            }
            let Some(c) = world.citizens.key_at(world.rng.below(n) as usize) else {
                return;
            };
            let cz = &world.citizens[c];
            let home = world.households.get(cz.household).map(|h| h.home);
            let (risk, at) = match k {
                IncidentKind::Crime => (crime_risk(world, c), home),
                IncidentKind::Illness => match cz.location {
                    Location::In(b) if Some(b) == home => (illness_risk(world, c), home),
                    _ => (0.0, None),
                },
                _ => match (cz.job, cz.location) {
                    (Some(j), Location::In(b)) if b == j.workplace => {
                        let works = world.buildings.get(b).is_some_and(|x| x.uses.has(Use::Industry));
                        (if works { 4.0 } else { 1.0 }, Some(b))
                    }
                    _ => (0.0, None),
                },
            };
            let Some(at) = at.filter(|&b| world.buildings.contains_key(b)) else {
                return;
            };
            if risk <= 0.0 {
                return;
            }
            let p = risk / MAX_RISK[k.index()];
            if world.rng.next_f32() >= p {
                return;
            }
            match k {
                IncidentKind::Crime => {
                    if !world
                        .services
                        .civic
                        .incidents
                        .values()
                        .any(|i| i.building == at && i.kind == k)
                    {
                        start(world, k, at, None);
                    }
                }
                _ => {
                    if !busy(world, c) {
                        start(world, k, at, Some(c));
                    }
                }
            }
        }
    }
}

/// Raise a call at building `b` by hand (a resident or worker there is the
/// patient): for tests and the scripted demos of the game's dev tools, not
/// for the interface. `None` when no such building (or nobody to be ill).
#[doc(hidden)]
pub fn raise(world: &mut World, kind: IncidentKind, b: BuildingId) -> Option<u32> {
    world.buildings.get(b)?;
    let citizen = match kind {
        IncidentKind::Illness | IncidentKind::Accident => Some(
            world
                .citizens
                .iter()
                .find(|(_, c)| {
                    world.households.get(c.household).is_some_and(|h| h.home == b)
                        || c.job.is_some_and(|j| j.workplace == b)
                })
                .map(|(id, _)| id)?,
        ),
        _ => None,
    };
    crate::services::cover::ensure(world);
    Some(start(world, kind, b, citizen))
}

/// A call comes in.
pub(crate) fn start(world: &mut World, kind: IncidentKind, b: BuildingId, citizen: Option<CitizenId>) -> u32 {
    let at = world.buildings.get(b).map_or([0.0; 2], super::drive_point);
    let now = world.time.tick;
    let c = &mut world.services.civic;
    let id = c.id();
    c.incidents.insert(
        id,
        Incident {
            kind,
            building: b,
            at,
            citizen,
            started: now,
            state: CallState::Waiting,
            run: None,
            late: false,
        },
    );
    c.today.calls[kind.index()] = c.today.calls[kind.index()].saturating_add(1);
    c.version += 1;
    if kind == IncidentKind::Fire {
        c.notice(Notice {
            tick: now,
            kind: NoticeKind::Alarm,
            incident: kind,
            building: b,
            at,
        });
    }
    dispatch(world, id);
    id
}

/// Free vehicles of station `st` (and, for ambulances, a free bed).
fn free(world: &World, st: BuildingId) -> bool {
    let out = super::civic::vehicles_out(world, st);
    if out >= super::civic::vehicles_of(world, st) {
        return false;
    }
    let (taken, all) = super::civic::beds(world, st);
    if all == 0 {
        return true;
    }
    // Beds kept for the patients on their way in.
    let coming = world
        .services
        .civic
        .runs
        .values()
        .filter(|r| r.station == st && r.service == Service::Health)
        .count() as u32;
    taken + coming < all
}

/// Send the best free vehicle to call `id` (`false`: none free, or no
/// station reaches it).
pub(crate) fn dispatch(world: &mut World, id: u32) -> bool {
    let Some(call) = world.services.civic.incidents.get(&id) else {
        return false;
    };
    if call.state != CallState::Waiting {
        return true;
    }
    let s = call.kind.service();
    let target = call.building;
    let Some(to) = cover::target_point(world, target) else {
        return false;
    };
    let mut best: Option<(f32, BuildingId)> = None;
    for (&st, r) in &world.services.civic.cover.stations {
        if r.service != Some(s) || !free(world, st) {
            continue;
        }
        if let Some(t) = cover::response_from(world, st, to)
            && best.is_none_or(|b| t < b.0)
        {
            best = Some((t, st));
        }
    }
    let Some((estimate, st)) = best else {
        return false;
    };
    let slow = world
        .services
        .civic
        .stations
        .get(&st)
        .map_or(balance::COVER_SLOWDOWN_START, |l| l.slowdown);
    let free_s = (estimate - balance::TURNOUT_S) / slow.max(0.1);
    let run = fleet::send(world, st, Some(id), target, estimate, free_s);
    if let Some(c) = world.services.civic.incidents.get_mut(&id) {
        c.state = CallState::Coming;
        c.run = Some(run);
    }
    true
}

/// Calls still waiting: sent to whatever is free now.
pub(crate) fn dispatch_waiting(world: &mut World) {
    let waiting: Vec<u32> = world
        .services
        .civic
        .incidents
        .iter()
        .filter(|(_, i)| i.state == CallState::Waiting)
        .map(|(&k, _)| k)
        .collect();
    for id in waiting {
        dispatch(world, id);
    }
}

/// Is there any station of service `s`?
fn has_station(world: &World, s: Service) -> bool {
    world
        .services
        .civic
        .cover
        .stations
        .values()
        .any(|r| r.service == Some(s))
}

/// A call is over (`answered`: someone was there).
fn close(world: &mut World, id: u32, answered: bool) {
    let Some(i) = world.services.civic.incidents.remove(&id) else {
        return;
    };
    let c = &mut world.services.civic;
    c.version += 1;
    if !answered {
        c.today.unanswered[i.kind.index()] = c.today.unanswered[i.kind.index()].saturating_add(1);
    }
    if let Some(r) = i.run.and_then(|r| c.runs.get_mut(&r)) {
        r.call = None;
    }
}

/// Deadlines: fires nobody reached in time do their damage, thieves get
/// away, patients go untreated; calls nobody can answer are given up.
pub(crate) fn deadlines(world: &mut World) {
    let now = world.time.tick;
    let tps = crate::TICKS_PER_SECOND as f32;
    let ids: Vec<u32> = world.services.civic.incidents.keys().copied().collect();
    for id in ids {
        let Some(i) = world.services.civic.incidents.get(&id).cloned() else {
            continue;
        };
        let age = now.saturating_sub(i.started) as f32 / tps;
        let reached = i.state == CallState::Working;
        match i.kind {
            IncidentKind::Fire => {
                if !reached && !i.late && age > balance::FIRE_REACH_S {
                    if let Some(x) = world.services.civic.incidents.get_mut(&id) {
                        x.late = true;
                    }
                    fire_damage(world, id);
                    continue;
                }
                if !reached && i.run.is_none() && age > balance::FIRE_REACH_S + balance::FIRE_BURN_S {
                    // Burnt itself out.
                    if !has_station(world, Service::Fire) {
                        note(world, &i, NoticeKind::NoStation);
                    }
                    close(world, id, false);
                    continue;
                }
            }
            IncidentKind::Crime => {
                if !reached && age > balance::CRIME_REACH_S {
                    add_crime(world, i.at, false);
                    close(world, id, false);
                    continue;
                }
            }
            IncidentKind::Illness | IncidentKind::Accident => {
                if !reached && age > balance::MEDICAL_REACH_S {
                    if let Some(c) = i.citizen {
                        untreated(world, c, &i);
                    }
                    close(world, id, false);
                    continue;
                }
            }
        }
        if age > balance::CALL_GIVE_UP_S {
            close(world, id, reached);
        }
    }
}

fn note(world: &mut World, i: &Incident, kind: NoticeKind) {
    let tick = world.time.tick;
    world.services.civic.notice(Notice {
        tick,
        kind,
        incident: i.kind,
        building: i.building,
        at: i.at,
    });
}

/// A fire nobody reached in time: the building is damaged, or, damaged
/// before, burnt out. Nothing in the grace period.
fn fire_damage(world: &mut World, id: u32) {
    let Some(i) = world.services.civic.incidents.get(&id).cloned() else {
        return;
    };
    let now = world.time.tick;
    if world.services.civic.in_grace(now) {
        return;
    }
    let b = i.building;
    if world.services.civic.damaged.contains_key(&b) {
        burn_out(world, b);
        note(world, &i, NoticeKind::BurntOut);
    } else {
        let c = &mut world.services.civic;
        c.damaged.insert(b, now);
        c.today.damaged = c.today.damaged.saturating_add(1);
        c.version += 1;
        note(world, &i, NoticeKind::Damaged);
    }
}

/// A building burns out: its people leave it, it is taken down, its ruin
/// stands until something is built there.
pub(crate) fn burn_out(world: &mut World, b: BuildingId) {
    let Some(x) = world.buildings.get(b) else { return };
    let ruin = Ruin {
        footprint: x.footprint,
        facing: x.facing,
        zone_index: crate::Zone::ALL.iter().position(|&z| z == x.zone).unwrap_or(0) as u8,
        form: x.form,
        level: x.level,
        seed: x.seed,
        tick: world.time.tick,
    };
    let c = &mut world.services.civic;
    c.ruins.push(ruin);
    c.today.burnt = c.today.burnt.saturating_add(1);
    c.version += 1;
    crate::growth::remove_buildings(world, &[b]);
}

/// Crime at `at` (caught: less of it stays).
fn add_crime(world: &mut World, at: [f32; 2], caught: bool) {
    if world.services.civic.in_grace(world.time.tick) {
        return;
    }
    let k = |v: f32| libm::floorf(v / balance::CRIME_CELL_M) as i16;
    let w = balance::CRIME_WEIGHT[if caught { 0 } else { 1 }];
    *world.services.civic.crime.entry((k(at[0]), k(at[1]))).or_insert(0.0) += w;
    super::civic::refresh_crime(&mut world.services.civic);
}

/// A patient nobody took in in time.
fn untreated(world: &mut World, c: CitizenId, i: &Incident) {
    let now = world.time.tick;
    let h = |x: f32| (x * balance::TICKS_PER_HOUR as f32) as u64;
    let civic = &mut world.services.civic;
    civic.sick.insert(
        c,
        Sick {
            until: now.saturating_add(h(balance::SICK_UNTREATED_H)),
            bed: None,
            bed_until: 0,
            treated: false,
        },
    );
    civic.today.untreated = civic.today.untreated.saturating_add(1);
    note(world, i, NoticeKind::Untreated);
}

/// A vehicle reached call `id`: the response is recorded and the work
/// begins. Returns how long the crew works there, seconds.
pub(crate) fn reached(world: &mut World, id: u32, run: u32) -> f32 {
    let now = world.time.tick;
    let tps = crate::TICKS_PER_SECOND as f32;
    let Some(i) = world.services.civic.incidents.get(&id).cloned() else {
        return 3.0;
    };
    let Some(r) = world.services.civic.runs.get(&run).cloned() else {
        return 3.0;
    };
    let response = now.saturating_sub(i.started) as f32 / tps;
    let in_time = response <= i.kind.reach_s() && !i.late;
    let drive = now.saturating_sub(r.dispatched) as f32 / tps;
    let c = &mut world.services.civic;
    let log = c.stations.entry(r.station).or_default();
    log.calls += 1;
    log.today = log.today.saturating_add(1);
    log.in_time += u32::from(in_time);
    log.response_s += response;
    let ratio = drive / (r.free_s + balance::TURNOUT_S).max(1.0);
    let [lo, hi] = balance::COVER_SLOWDOWN_RANGE;
    log.slowdown = (log.slowdown + (ratio - log.slowdown) * balance::COVER_SLOWDOWN_WEIGHT).clamp(lo, hi);
    let k = i.kind.index();
    if in_time {
        c.today.in_time[k] = c.today.in_time[k].saturating_add(1);
    }
    if let Some(e) = i.kind.service().emergency_index() {
        c.today.response_s[e] += response;
        c.today.responses[e] = c.today.responses[e].saturating_add(1);
    }
    if let Some(x) = c.incidents.get_mut(&id) {
        x.state = CallState::Working;
        x.late |= !in_time;
    }
    c.version += 1;
    match i.kind {
        IncidentKind::Fire => {
            if in_time {
                note(world, &i, NoticeKind::InTime);
            }
            balance::FIRE_WORK_S
        }
        IncidentKind::Crime => {
            if in_time {
                world.services.civic.today.caught = world.services.civic.today.caught.saturating_add(1);
            }
            add_crime(world, i.at, in_time);
            balance::POLICE_WORK_S
        }
        _ => balance::AMBULANCE_WORK_S,
    }
}

/// The crew's work at call `id` is done: the call is over; an ambulance
/// takes its patient aboard (returned).
pub(crate) fn work_done(world: &mut World, id: u32) -> Option<(CitizenId, bool)> {
    let i = world.services.civic.incidents.get(&id).cloned()?;
    close(world, id, true);
    match i.kind {
        IncidentKind::Illness | IncidentKind::Accident => i.citizen.map(|c| (c, !i.late)),
        _ => None,
    }
}

/// A patient arrives at station `st`: into a bed if one is free, else
/// treated and sent home.
pub(crate) fn admit(world: &mut World, c: CitizenId, st: BuildingId, in_time: bool) {
    if !world.citizens.contains_key(c) {
        return;
    }
    let now = world.time.tick;
    let h = |x: f32| (x * balance::TICKS_PER_HOUR as f32) as u64;
    let (taken, all) = super::civic::beds(world, st);
    let bed = (taken < all).then_some(st);
    let civic = &mut world.services.civic;
    let sick_h = if in_time {
        balance::SICK_TREATED_H
    } else {
        balance::SICK_UNTREATED_H * 0.6
    };
    civic.sick.insert(
        c,
        Sick {
            until: now.saturating_add(h(sick_h)),
            bed,
            bed_until: if bed.is_some() {
                now.saturating_add(h(balance::TREAT_H))
            } else {
                0
            },
            treated: in_time,
        },
    );
    if in_time {
        civic.today.treated = civic.today.treated.saturating_add(1);
    } else {
        civic.today.untreated = civic.today.untreated.saturating_add(1);
    }
}

/// Patients well again leave their beds and the list.
pub(crate) fn beds(world: &mut World) {
    let now = world.time.tick;
    let citizens = &world.citizens;
    world
        .services
        .civic
        .sick
        .retain(|c, s| s.until > now && citizens.contains_key(*c));
}

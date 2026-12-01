//! Putting a demolished building back (the interface's undo).
//!
//! Before the interface sends a command that demolishes buildings it takes
//! a [`BuildingRecord`] of each ([`World::building_record`]): the building as
//! it stood, the cells of its lot, its households with their members, and
//! the people who worked there. Undo sends [`crate::Command::RestoreBuilding`]
//! with the record. The record lives only in the interface's undo list
//! (nothing of it is saved).
//!
//! A restore is refused ([`RestoreProblem`]) when the lot is no longer what
//! it was: the land under it changed shape (the road beside it was redrawn
//! differently), another building stands there, the cells are zoned for
//! something else or not at all, or no road connects it any more. Otherwise
//! the same building (kind, level, footprint, facing, seed, age) comes back
//! under a new id; its households come back with their members (residents of
//! a demolished home left the city, so nobody else has them); members whose
//! old workplace still stands with room get their job back, the rest look
//! for work; former staff who are still in the city and still without a job
//! are taken on again. The demolition cost of the building is refunded.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::citizens::{Activity, Citizen, CitizenId, Location, Shift};
use crate::households::Household;
use crate::people::PlacePeople;
use crate::zoning::CellRef;
use crate::{Building, BuildingId, Footprint, World, balance, geom};

/// How far (metres) a lot cell's centre may be from where it was and still
/// count as the same land.
const SAME_LAND_M: f32 = 0.3;

/// Everything needed to put a building back as it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildingRecord {
    /// The building as it stood (`occupied` is recounted on restore).
    pub building: Building,
    /// Its lot's cells with their centres (sim metres), to find the same
    /// land again if the lattice was made anew.
    pub cells: Vec<(CellRef, [f32; 2])>,
    /// Households living there, with their members.
    pub households: Vec<HouseholdRecord>,
    /// People who worked there.
    pub workers: Vec<WorkerRecord>,
    /// Others inside when it went (shoppers, visitors), as they were.
    pub guests: Vec<(CitizenId, Citizen)>,
    /// Its stock, sales and delivery state (the people lists are made
    /// again as the people come back).
    pub place: Option<PlacePeople>,
}

/// A household of a demolished home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HouseholdRecord {
    pub household: Household,
    pub members: Vec<Citizen>,
}

/// A worker of a demolished workplace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerRecord {
    pub citizen: CitizenId,
    /// The citizen's stable seed (ids are generational, this is a second
    /// check that it is the same person).
    pub seed: u32,
    pub shift: Shift,
    /// The use of the building they worked for.
    pub work: crate::Use,
    /// The worker as they were (job, journal, where they were).
    pub was: Citizen,
}

impl BuildingRecord {
    /// A record of a building with nobody in it.
    pub(crate) fn bare(building: Building) -> BuildingRecord {
        BuildingRecord {
            building,
            cells: Vec::new(),
            households: Vec::new(),
            workers: Vec::new(),
            guests: Vec::new(),
            place: None,
        }
    }

    /// Residents of the building when it was demolished.
    pub fn residents(&self) -> usize {
        self.households.iter().map(|h| h.members.len()).sum()
    }

    /// Where the building stood (sim metres).
    pub fn center(&self) -> [f32; 2] {
        self.building.center()
    }
}

/// Why a building cannot be put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreProblem {
    /// The zoning land under the lot is gone or has another shape.
    LandChanged,
    /// Another building stands on the lot.
    BuiltOn,
    /// The lot is zoned for something else, or not zoned.
    Rezoned,
    /// No road connects the lot to the highway (or none runs in front).
    NoRoad,
}

impl fmt::Display for RestoreProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RestoreProblem::LandChanged => "the land there has changed",
            RestoreProblem::BuiltOn => "another building stands there now",
            RestoreProblem::Rezoned => "the lot is no longer zoned for it",
            RestoreProblem::NoRoad => "no road reaches the lot any more",
        })
    }
}

impl World {
    /// A record of building `id` as it is now, to put it back after it is
    /// demolished (`Command::RestoreBuilding`).
    pub fn building_record(&self, id: BuildingId) -> Option<BuildingRecord> {
        let b = self.buildings.get(id)?;
        let cells = b
            .footprint
            .cells()
            .filter_map(|c| Some((c, self.zoning.cell_center(c)?)))
            .collect();
        let place = self.people.places.get(id);
        let households = place
            .map(|p| p.households.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter_map(|&hid| {
                let h = self.households.get(hid)?;
                Some(HouseholdRecord {
                    household: h.clone(),
                    members: h
                        .citizens
                        .iter()
                        .filter_map(|&c| self.citizens.get(c).cloned())
                        .collect(),
                })
            })
            .collect();
        let workers = place
            .map(|p| p.workers.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter_map(|&cid| {
                let c = self.citizens.get(cid)?;
                Some(WorkerRecord {
                    citizen: cid,
                    seed: c.seed,
                    shift: c.job?.shift,
                    work: c.job?.work,
                    was: c.clone(),
                })
            })
            .collect();
        let staff: Vec<CitizenId> = place.map(|p| p.workers.clone()).unwrap_or_default();
        let guests = place
            .map(|p| p.guests.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter(|c| !staff.contains(c))
            .filter_map(|&c| Some((c, self.citizens.get(c)?.clone())))
            .collect();
        Some(BuildingRecord {
            building: b.clone(),
            cells,
            households,
            workers,
            guests,
            place: place.map(|p| PlacePeople {
                households: Vec::new(),
                workers: Vec::new(),
                staff_present: 0,
                visitors: 0,
                guests: Vec::new(),
                ..p.clone()
            }),
        })
    }
}

/// Money given back by a restore: what demolishing the building cost.
pub(crate) fn refund(rec: &BuildingRecord) -> i64 {
    rec.building.footprint.area() as i64 * balance::BULLDOZE_COST_PER_CELL
}

/// The footprint the building would stand on now, or why it cannot.
pub(crate) fn plan(world: &World, rec: &BuildingRecord) -> Result<Footprint, RestoreProblem> {
    let b = &rec.building;
    let fp = b.footprint;
    if rec.cells.is_empty() || rec.cells.len() != fp.area() as usize {
        return Err(RestoreProblem::LandChanged);
    }
    let same = |c: CellRef, at: [f32; 2]| {
        world
            .zoning
            .cell_center(c)
            .is_some_and(|p| geom::dist(p, at) < SAME_LAND_M)
            && world.zoning.cell(c).is_some()
    };
    let fp = if rec.cells.iter().all(|&(c, at)| same(c, at)) {
        fp
    } else {
        // The lattice was made again (the road was removed and rebuilt):
        // the same land under other cell names.
        let mut now: Vec<CellRef> = Vec::with_capacity(rec.cells.len());
        for &(_, at) in &rec.cells {
            let c = world.zoning.cell_at(at).ok_or(RestoreProblem::LandChanged)?;
            if !same(c, at) {
                return Err(RestoreProblem::LandChanged);
            }
            now.push(c);
        }
        let lattice = now[0].lattice;
        if now.iter().any(|c| c.lattice != lattice) {
            return Err(RestoreProblem::LandChanged);
        }
        let lo = [
            now.iter().map(|c| c.i).min().unwrap_or(0),
            now.iter().map(|c| c.j).min().unwrap_or(0),
        ];
        let hi = [
            now.iter().map(|c| c.i).max().unwrap_or(0),
            now.iter().map(|c| c.j).max().unwrap_or(0),
        ];
        let l = world.zoning.lattice(lattice).ok_or(RestoreProblem::LandChanged)?;
        let nf = crate::lots::placed(world, Footprint::new(lattice, l, lo, hi, b.facing));
        if nf.area() != fp.area() {
            return Err(RestoreProblem::LandChanged);
        }
        nf
    };
    let mut problem = None;
    for c in fp.cells() {
        let Some(x) = world.zoning.cell(c) else {
            return Err(RestoreProblem::LandChanged);
        };
        if x.building.is_some() {
            return Err(RestoreProblem::BuiltOn);
        }
        if !x.usable() {
            problem = problem.or(Some(RestoreProblem::LandChanged));
        } else if x.zone != Some(b.zone) {
            problem = problem.or(Some(RestoreProblem::Rezoned));
        }
    }
    if let Some(p) = problem {
        return Err(p);
    }
    if !crate::lots::has_frontage(world, &fp, b.facing) || !connected(world, &fp) {
        return Err(RestoreProblem::NoRoad);
    }
    Ok(fp)
}

/// Is a cell of `fp` in a block whose road is connected to the highway
/// entry? (Worked out from the roads, not the lazily built index, which a
/// `&World` cannot bring up to date.)
fn connected(world: &World, fp: &Footprint) -> bool {
    let roads = &world.roads;
    let Some(entry) = roads.entry.filter(|&e| roads.nodes.contains_key(e)) else {
        return false;
    };
    let segs: Vec<crate::SegmentId> = world
        .zoning
        .blocks
        .iter()
        .filter(|bl| fp.cells().any(|c| bl.contains(c)))
        .map(|bl| bl.segment)
        .filter(|&s| roads.segments.contains_key(s))
        .collect();
    if segs.is_empty() {
        return false;
    }
    let mut seen = std::collections::BTreeSet::from([entry]);
    let mut stack = vec![entry];
    while let Some(n) = stack.pop() {
        for &s in &roads.nodes[n].segments {
            if segs.contains(&s) {
                return true;
            }
            let Some(seg) = roads.segments.get(s) else { continue };
            let other = if seg.a == n { seg.b } else { seg.a };
            if seen.insert(other) {
                stack.push(other);
            }
        }
    }
    false
}

/// Put the building back on `fp` (from [`plan`]). Returns its new id.
pub(crate) fn execute(world: &mut World, rec: &BuildingRecord, fp: Footprint) -> BuildingId {
    let id = world.buildings.insert(Building {
        footprint: fp,
        uses: empty_uses(&rec.building),
        ..rec.building.clone()
    });
    world.cache.buildings_ix.touch(crate::idmap::key_index(id));
    world.growth.meta.insert(id, Default::default());
    world.versions.buildings += 1;
    crate::lots::place_cells(world, id);
    world.versions.grid += 1;
    let area = crate::changes::footprint_area(&fp);
    crate::changes::note(world, crate::changes::Kind::Buildings, area);
    crate::changes::note(world, crate::changes::Kind::Grid, area);
    crate::errands::stock_up(world, id);
    world.economy.money += refund(rec);
    people_back(world, rec, None, id, false, None);
    id
}

/// The building's uses with nobody in them (recounted as people come back).
fn empty_uses(b: &Building) -> crate::Uses {
    let mut uses = b.uses;
    for u in uses.iter_mut() {
        u.occupied = 0;
    }
    uses
}

/// Put a building an action took down back (its land is back already):
/// under its own id unless another building took it since. Returns the id.
pub(crate) fn put_back(world: &mut World, back: &crate::undo::BuildingBack) -> BuildingId {
    let rec = &back.record;
    let b = Building {
        uses: empty_uses(&rec.building),
        ..rec.building.clone()
    };
    let id = if world.buildings.insert_at(back.id, || b.clone()) {
        back.id
    } else {
        let id = world.buildings.insert(b);
        for c in rec.building.footprint.cells() {
            if let Some(x) = world.zoning.cell_mut(c) {
                x.building = Some(id);
            }
        }
        id
    };
    world.cache.buildings_ix.touch(crate::idmap::key_index(id));
    world.growth.meta.insert(id, back.meta.unwrap_or_default());
    world.versions.buildings += 1;
    let area = crate::changes::footprint_area(&rec.building.footprint);
    crate::changes::note(world, crate::changes::Kind::Buildings, area);
    match &rec.place {
        Some(p) => world.people.places.insert(id, p.clone()),
        None => crate::errands::stock_up(world, id),
    }
    id
}

/// Where a citizen's day puts them now, without a trip: at work on a shift
/// that is on (and the day it started), asleep at night, else at home.
pub(crate) fn day_place(world: &World, id: CitizenId) -> (Activity, Location, u64, Option<u32>) {
    let now = world.time.tick;
    let c = &world.citizens[id];
    let home = world.households.get(c.household).map(|h| h.home);
    if let Some(job) = c.job
        && world.buildings.contains_key(job.workplace)
    {
        let today = world.time.day;
        for d in [today.saturating_sub(1).max(1), today] {
            if !job.shift.works_on(d) {
                continue;
            }
            let (_, start, end) = crate::day::shift_times(world, id, job.shift, d);
            if start <= now as i64 && (now as i64) < end {
                return (Activity::Working, Location::In(job.workplace), end as u64, Some(d));
            }
        }
    }
    let (wake, bed) = crate::day::wake_bed(world, id);
    let h = world.time.hour();
    let a = if h < wake || h >= bed {
        Activity::Sleeping
    } else {
        Activity::Home
    };
    (
        a,
        Location::In(home.unwrap_or(c.location.building().unwrap_or_default())),
        now,
        None,
    )
}

/// Put `id` where `was` (their copy in a record) was (`exact`: no time has
/// passed and that place still stands; `old` is the building's id in the
/// record, `new` its id now), or where their day puts them now.
fn place_back(world: &mut World, id: CitizenId, was: &Citizen, old: Option<BuildingId>, new: BuildingId, exact: bool) {
    // Whatever car trip or ride they were on is over.
    crate::day::drop_car_trip(world, id);
    crate::transit::forget(world, id);
    let here = |b: BuildingId| if Some(b) == old { new } else { b };
    let at = match was.location {
        Location::In(b) if exact && was.activity != Activity::Travelling => Some(here(b)),
        _ => None,
    }
    .filter(|&b| world.buildings.contains_key(b))
    .filter(|&b| was.activity != Activity::Working || world.citizens[id].workplace() == Some(b));
    match at {
        Some(b) => crate::people::set_place(world, id, was.activity, Location::In(b), was.until_tick),
        None => {
            let (a, l, until, worked) = day_place(world, id);
            if let Some(d) = worked {
                world.citizens[id].worked_day = d;
            }
            crate::people::set_place(world, id, a, l, until);
        }
    }
}

/// The citizen's own record comes back (they were out of the city or out
/// of work meanwhile, so nothing else happened to them): journal, job
/// history, commute.
fn own_fields_back(world: &mut World, id: CitizenId, was: &Citizen) {
    crate::people::update(world, id, |c| {
        if let (Some(now), Some(then)) = (c.job.as_mut(), was.job) {
            now.since_day = then.since_day;
        }
        c.journal = was.journal.clone();
        c.unemployed_days = was.unemployed_days;
        c.hopeless_commutes = was.hopeless_commutes;
        c.commute_ticks = was.commute_ticks;
        c.last_commute_s = was.last_commute_s;
        c.worked_day = was.worked_day;
    });
}

/// Is there a free place in use `work` of `b`?
fn has_room(world: &World, b: BuildingId, work: crate::Use) -> bool {
    world
        .buildings
        .get(b)
        .and_then(|w| w.uses.get(work))
        .is_some_and(|s| s.occupied < s.capacity)
}

/// A resident put back by undo wants the job `j` back, and its place has
/// been taken since the action (on day `action_day` or later): the last
/// worker hired there since then gives it back. They move to the best
/// other vacancy in the city (by wage and distance from home, as job
/// matching weighs them), or, with none, look for work again (the place
/// was only free because of the action now taken back). `false` (nothing
/// changes) when nobody was hired there since. `back`: seeds of the people
/// coming back with the building, who are not moved.
fn make_room(world: &mut World, j: crate::citizens::Job, action_day: u32, back: &[u32]) -> bool {
    let Some(p) = world.people.places.get(j.workplace) else {
        return false;
    };
    let newcomer = p.workers.iter().rev().copied().find(|&c| {
        world
            .citizens
            .get(c)
            .and_then(|c| c.job)
            .is_some_and(|k| k.work == j.work && k.since_day >= action_day)
            && world.citizens.get(c).is_some_and(|c| !back.contains(&c.seed))
    });
    let Some(nc) = newcomer else { return false };
    let c = &world.citizens[nc];
    let teen = c.stage == crate::citizens::LifeStage::Teen;
    let Some(home) = world
        .households
        .get(c.household)
        .and_then(|h| world.buildings.get(h.home))
    else {
        return false;
    };
    let home = crate::derived::rect_center(home.footprint);
    let mut best: Option<(f32, BuildingId, crate::Use)> = None;
    for (bid, b) in world.buildings.iter() {
        if bid == j.workplace || b.uses.vacancy().is_none() || !crate::households::connected(world, b.footprint) {
            continue;
        }
        for s in b.uses.work().filter(|s| s.free() > 0) {
            if teen && s.kind != crate::Use::Shops {
                continue;
            }
            let wage = crate::people::wage_of(crate::people::job_tier(b, s.kind), false) as f32;
            let d = geom::dist(home, crate::derived::rect_center(b.footprint));
            let score = wage * (1.0 - (d / balance::JOB_DIST_SCALE_M).min(0.9));
            if best.is_none_or(|x| score > x.0) {
                best = Some((score, bid, s.kind));
            }
        }
    }
    let was_working = world.citizens[nc].activity == Activity::Working;
    crate::people::fire(world, nc, false);
    if let Some((_, to, work)) = best {
        let shift = crate::life::shift_for(world, to, work, teen);
        crate::people::hire(world, nc, to, work, shift);
    }
    if was_working {
        // Off to the new workplace if its shift is on, else home.
        let (a, l, until, worked) = day_place(world, nc);
        if let Some(d) = worked {
            world.citizens[nc].worked_day = d;
        }
        crate::people::set_place(world, nc, a, l, until);
    }
    has_room(world, j.workplace, j.work)
}

/// The households, residents, staff and visitors of a building put back
/// as `id` (`old`: its id in the record). Households and residents keep
/// their ids where nobody took them since; residents get their jobs back
/// where there is room (or, `action_day` given with the seeds of everyone
/// the undo brings back, where a worker hired since the action gives it
/// back: [`make_room`]), former staff
/// who are still jobless theirs; `exact`
/// (no time has passed): everyone where they were, else where their day
/// puts them now (no trip starts).
pub(crate) fn people_back(
    world: &mut World,
    rec: &BuildingRecord,
    old: Option<BuildingId>,
    id: BuildingId,
    exact: bool,
    action_day: Option<(u32, &[u32])>,
) {
    let here = |b: BuildingId| if Some(b) == old { id } else { b };
    for hr in &rec.households {
        let mut h = hr.household.clone();
        let ids: Vec<CitizenId> = if hr.household.citizens.len() == hr.members.len() {
            hr.household.citizens.clone()
        } else {
            Vec::new()
        };
        let old_hid = hr.members.first().map(|m| m.household);
        h.home = id;
        h.citizens.clear();
        h.members = 0;
        h.job = None;
        h.vehicle = None;
        let shopper = h.shopper.take();
        h.state = Default::default();
        let hid = match old_hid {
            Some(k) if world.households.insert_at(k, || h.clone()) => k,
            _ => world.households.insert(h),
        };
        crate::people::place(world, id).households.push(hid);
        world.people.known_households = world.households.len();
        for (k, m) in hr.members.iter().enumerate() {
            if !world.buildings[id].room_for(1) {
                break;
            }
            let c = Citizen {
                household: hid,
                job: None,
                activity: Activity::Home,
                location: Location::In(id),
                until_tick: world.time.tick,
                has_car: false,
                ..m.clone()
            };
            let cid = match ids.get(k) {
                Some(&old_id) if world.citizens.insert_at(old_id, || c.clone()) => old_id,
                _ => world.citizens.insert(c),
            };
            world.people.activity_counts[Activity::Home.index()] += 1;
            world.people.workforce += u32::from(world.citizens[cid].in_workforce());
            world.households[hid].citizens.push(cid);
            world.buildings[id].enter_home(1);
            if let Some(j) = m.job
                && world
                    .buildings
                    .get(j.workplace)
                    .and_then(|w| w.uses.get(j.work))
                    .is_some_and(|s| s.kind.is_work())
                && (has_room(world, j.workplace, j.work)
                    || action_day.is_some_and(|(d, back)| make_room(world, j, d, back)))
            {
                crate::people::hire(world, cid, j.workplace, j.work, j.shift);
            }
            own_fields_back(world, cid, m);
            if world.citizens[cid].job.is_none() {
                crate::people::seek(world, cid);
            }
            place_back(world, cid, m, old, id, exact);
            if exact && shopper == ids.get(k).copied() && world.citizens[cid].activity == Activity::Shopping {
                world.households[hid].shopper = Some(cid);
            }
        }
        let n = world.households[hid].citizens.len();
        world.households[hid].members = n.min(u8::MAX as usize) as u8;
        if n == 0 {
            world.households.remove(hid);
            if let Some(p) = world.people.places.get_mut(id) {
                p.households.retain(|&x| x != hid);
            }
            world.people.known_households = world.households.len();
        } else {
            crate::people::refresh_household(world, hid);
        }
    }
    for w in &rec.workers {
        let free = world.buildings[id]
            .uses
            .get(w.work)
            .is_some_and(|s| s.occupied < s.capacity);
        if free
            && world
                .citizens
                .get(w.citizen)
                .is_some_and(|c| c.seed == w.seed && c.job_seeker())
        {
            crate::people::hire(world, w.citizen, id, w.work, w.shift);
            own_fields_back(world, w.citizen, &w.was);
            // Staff who were inside go back in (the demolition sent them
            // home); after a while, staff idle at home go where their day
            // puts them. Anyone else carries on.
            let idle = world.citizens.get(w.citizen).is_some_and(|c| {
                matches!(c.activity, Activity::Home | Activity::Sleeping)
                    && world.households.get(c.household).map(|h| Location::In(h.home)) == Some(c.location)
            });
            let was_inside = old.is_some() && w.was.location == Location::In(old.unwrap_or_default());
            if idle && (!exact || was_inside) {
                place_back(world, w.citizen, &w.was, old, id, exact);
            }
        }
    }
    if exact {
        for (gid, was) in &rec.guests {
            let Some(c) = world.citizens.get(*gid) else { continue };
            let home = world.households.get(c.household).map(|h| h.home);
            let sent_home =
                c.seed == was.seed && c.activity == Activity::Home && home.map(Location::In) == Some(c.location);
            if sent_home && let Location::In(b) = was.location {
                crate::people::set_place(world, *gid, was.activity, Location::In(here(b)), was.until_tick);
                let hid = world.citizens[*gid].household;
                if was.activity == Activity::Shopping && world.households[hid].shopper.is_none() {
                    world.households[hid].shopper = Some(*gid);
                }
            }
        }
    }
}

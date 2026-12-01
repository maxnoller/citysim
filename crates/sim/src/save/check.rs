//! Checks on a loaded world, so a damaged file is refused with a [`LoadError`] instead of crashing or hanging the
//! game later: every index, count and number the loader and the simulation trust.
//!
//! Two passes. [`structure`] runs on the decoded body before anything uses it (and [`strips`], [`rings`],
//! [`walkers`] on the extension block's parts before they are put in): references between objects, sizes and
//! ranges that loops and tables are built from, numbers that must be finite. [`settled`] runs on the finished world:
//! lots and cells agree, and the people's invariants (`World::check_sim_invariants`) hold, as the simulation keeps
//! them on every step and command.

use std::fmt;

use crate::citizens::Location;
use crate::geom;
use crate::zoning::LatticeId;
use crate::{World, balance};

/// Why a save is refused as damaged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Corruption {
    /// The part of the file that is wrong.
    pub part: SavePart,
    pub kind: Damage,
    /// What exactly, for logs and bug reports (not for decisions).
    pub detail: String,
}

/// Where in a save file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavePart {
    /// The body: the world itself.
    Body,
    /// The extension block of this version.
    Extension(u32),
}

/// What is damaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Damage {
    /// The bytes do not decode: cut off, or not what the format says.
    Unreadable,
    /// The road graph (nodes, segments, their curves and numbers).
    Roads,
    /// Zoning lattices, blocks and cells (strips of curved roads included).
    Zoning,
    /// Buildings and their lots.
    Buildings,
    /// Residents, households and who lives and works where.
    People,
    /// Vehicles, trips and junctions.
    Traffic,
    /// People on foot.
    Walkers,
    /// Roundabouts.
    Roundabouts,
    /// Money, tax and the clock.
    Economy,
    /// Air, noise, ground and land value (extension block 15).
    Fields,
    /// City services and placed buildings (block 16).
    Services,
    /// Public transport: stops, lines, their vehicles and riders (block 18).
    Transit,
}

impl Corruption {
    pub(crate) fn new(part: SavePart, kind: Damage, detail: impl Into<String>) -> Corruption {
        Corruption {
            part,
            kind,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Damage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Damage::Unreadable => "unreadable",
            Damage::Roads => "the roads",
            Damage::Zoning => "the zoning",
            Damage::Buildings => "the buildings",
            Damage::People => "the residents",
            Damage::Traffic => "the traffic",
            Damage::Walkers => "the people on foot",
            Damage::Roundabouts => "the roundabouts",
            Damage::Economy => "the money or the clock",
            Damage::Fields => "the air, noise and land values",
            Damage::Services => "the city services",
            Damage::Transit => "the public transport",
        })
    }
}

impl fmt::Display for Corruption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let part = match self.part {
            SavePart::Body => "the city".to_string(),
            SavePart::Extension(v) => format!("extension block {v}"),
        };
        if self.kind == Damage::Unreadable {
            write!(f, "{part} is unreadable ({})", self.detail)
        } else {
            write!(f, "{} in {part} ({})", self.kind, self.detail)
        }
    }
}

/// How far outside the map a position may lie (roads end on the map; lots
/// and strips reach a little beyond).
const MARGIN_M: f32 = 512.0;
/// The largest lattice coordinate a cell, block or lot may have.
const CELL_LIMIT: i32 = 1 << 14;
/// The most cells a block may span along its road, and rows deep.
const BLOCK_COLUMNS: i32 = 2048;
/// The most cells a lot may span either way.
const LOT_CELLS: i32 = 16;

fn near_map(map: crate::MapSize, p: [f32; 2]) -> bool {
    let m = map.size_m();
    p.iter()
        .all(|x| x.is_finite() && (-MARGIN_M..=m + MARGIN_M).contains(x))
}

fn unit(d: [f32; 2]) -> bool {
    d.iter().all(|x| x.is_finite()) && (geom::dot(d, d) - 1.0).abs() < 0.01
}

fn unit_or_zero(d: [f32; 2]) -> bool {
    d.iter().all(|x| x.is_finite()) && geom::dot(d, d) < 1.01
}

fn cell_ok(i: i32, j: i32) -> bool {
    i.abs() <= CELL_LIMIT && j.abs() <= CELL_LIMIT
}

/// The decoded body, before anything is built from it.
pub(crate) fn structure(w: &World, version: u32) -> Result<(), Corruption> {
    let bad = |kind: Damage, detail: String| Err(Corruption::new(SavePart::Body, kind, detail));
    // Roads.
    for (n, node) in w.roads.nodes.iter() {
        if !near_map(w.map, node.pos) {
            return bad(Damage::Roads, format!("{n:?} lies off the map"));
        }
    }
    for (s, seg) in w.roads.segments.iter() {
        let positive = |x: f32| x.is_finite() && x > 0.0;
        if !positive(seg.length)
            || !positive(seg.speed_limit)
            || seg.speed_limit > 60.0
            || !seg.capacity.into_iter().all(positive)
        {
            return bad(
                Damage::Roads,
                format!("{s:?} has a bad length, speed limit or capacity"),
            );
        }
        if !seg.load.iter().all(|x| x.is_finite() && *x >= 0.0) {
            return bad(Damage::Roads, format!("{s:?} has a bad load"));
        }
        if !seg.curve.p.iter().all(|&p| near_map(w.map, p)) || seg.length > 4.0 * w.map.size_m() {
            return bad(Damage::Roads, format!("{s:?} has a curve off the map"));
        }
    }
    if let Err(e) = w.roads.validate() {
        return bad(Damage::Roads, e);
    }
    // Zoning.
    let z = &w.zoning;
    if z.lattice(LatticeId::WORLD).is_none() {
        return bad(Damage::Zoning, "no world lattice".into());
    }
    if z.lattices.len() > u16::MAX as usize {
        return bad(Damage::Zoning, "too many lattices".into());
    }
    for (id, l) in z.lattices() {
        if !near_map(w.map, l.origin) || !unit(l.u) {
            return bad(Damage::Zoning, format!("{id:?} has a bad origin or direction"));
        }
        if let Some((&(i, j), _)) = l.cells.iter().find(|((i, j), _)| !cell_ok(*i, *j)) {
            return bad(Damage::Zoning, format!("{id:?} has a cell at ({i}, {j})"));
        }
    }
    for b in &z.blocks {
        if z.lattice(b.lattice).is_none() || !w.roads.segments.contains_key(b.segment) {
            return bad(Damage::Zoning, "a zone block points nowhere".into());
        }
        let (cols, rows) = (b.max[0] - b.min[0], b.max[1] - b.min[1]);
        if !cell_ok(b.min[0], b.min[1])
            || !cell_ok(b.max[0], b.max[1])
            || !(0..BLOCK_COLUMNS).contains(&cols)
            || !(0..BLOCK_COLUMNS).contains(&rows)
        {
            return bad(
                Damage::Zoning,
                format!("a block of {:?} spans {:?}..{:?}", b.segment, b.min, b.max),
            );
        }
    }
    for (c, x) in z.cells() {
        if x.building.is_some_and(|b| !w.buildings.contains_key(b)) {
            return bad(Damage::Zoning, format!("{c:?} holds a missing building"));
        }
    }
    // Buildings.
    for (id, b) in w.buildings.iter() {
        let fp = &b.footprint;
        if z.lattice(fp.lattice).is_none() {
            return bad(Damage::Buildings, format!("{id:?} stands on a missing lattice"));
        }
        let (cols, rows) = (fp.max[0] - fp.min[0], fp.max[1] - fp.min[1]);
        if !cell_ok(fp.min[0], fp.min[1])
            || !cell_ok(fp.max[0], fp.max[1])
            || !(0..LOT_CELLS).contains(&cols)
            || !(0..LOT_CELLS).contains(&rows)
            || fp.size.iter().any(|&s| s == 0 || s as i32 > LOT_CELLS)
        {
            return bad(
                Damage::Buildings,
                format!("{id:?} has a lot of {:?}..{:?}", fp.min, fp.max),
            );
        }
        if !near_map(w.map, fp.center) || !fp.rotation.is_finite() {
            return bad(Damage::Buildings, format!("{id:?} stands off the map"));
        }
        let max_level = balance::MAX_LEVEL[crate::derived::zone_index(b.zone)];
        if !(1..=max_level).contains(&b.level) {
            return bad(Damage::Buildings, format!("{id:?} has level {}", b.level));
        }
        if version >= 5 && b.uses.iter().any(|u| u.occupied > u.capacity) {
            return bad(Damage::Buildings, format!("{id:?} holds more than it can"));
        }
        // From version 6 on a lot holds its cells (older lots are converted
        // after they are read).
        if version >= 6 && fp.cells().any(|c| z.cell(c).and_then(|x| x.building) != Some(id)) {
            return bad(Damage::Buildings, format!("{id:?} does not hold its lot"));
        }
    }
    // People.
    if version >= 5 {
        people(w)?;
    }
    for (hid, h) in w.households.iter() {
        if version < 5 && !h.citizens.is_empty() {
            return bad(Damage::People, format!("{hid:?} has citizens in an old save"));
        }
        if h.vehicle.is_some_and(|v| !w.vehicles.contains_key(v)) {
            return bad(Damage::People, format!("{hid:?} has a missing car"));
        }
        if !h.last_commute_s.is_finite() {
            return bad(Damage::People, format!("{hid:?} has bad numbers"));
        }
    }
    // Traffic.
    traffic(w)?;
    // Money and the clock.
    let tax = w.economy.tax_rate;
    if !(tax.is_finite() && (0.0..=balance::MAX_TAX_RATE).contains(&tax)) {
        return bad(Damage::Economy, format!("tax rate {tax}"));
    }
    let t = &w.time;
    if t.tick_of_day >= balance::TICKS_PER_DAY {
        return bad(Damage::Economy, format!("time of day {}", t.tick_of_day));
    }
    Ok(())
}

/// References between citizens, households and buildings (saves from
/// version 5 on).
fn people(w: &World) -> Result<(), Corruption> {
    let bad = |detail: String| Err(Corruption::new(SavePart::Body, Damage::People, detail));
    let building = |b: crate::BuildingId| w.buildings.contains_key(b);
    for (id, c) in w.citizens.iter() {
        let Some(h) = w.households.get(c.household) else {
            return bad(format!("{id:?} has no household"));
        };
        if !h.citizens.contains(&id) {
            return bad(format!("{id:?} not in its household"));
        }
        if c.job.is_some_and(|j| !building(j.workplace)) {
            return bad(format!("{id:?} works nowhere"));
        }
        if !c.leisure_need.is_finite() || !c.happiness.total.is_finite() || !c.last_commute_s.is_finite() {
            return bad(format!("{id:?} has bad numbers"));
        }
        match &c.location {
            Location::In(b) if !building(*b) => return bad(format!("{id:?} is in a missing building")),
            // (Where they come from or go may have gone since: looked up.)
            Location::Travelling(j)
                if j.vehicle.is_some_and(|v| !w.vehicles.contains_key(v))
                    || j.driver.is_some_and(|d| !w.citizens.contains_key(d)) =>
            {
                return bad(format!("{id:?} rides a missing car"));
            }
            _ => {}
        }
    }
    for (hid, h) in w.households.iter() {
        if !building(h.home) {
            return bad(format!("{hid:?} has no home"));
        }
        if h.job.is_some_and(|b| !building(b)) {
            return bad(format!("{hid:?} works nowhere"));
        }
        for &c in &h.citizens {
            if w.citizens.get(c).is_none_or(|c| c.household != hid) {
                return bad(format!("{hid:?} lists a stranger"));
            }
        }
        if h.members as usize != h.citizens.len() && !h.citizens.is_empty() {
            return bad(format!("{hid:?} counts its members wrong"));
        }
        if !h.goods.is_finite() {
            return bad(format!("{hid:?} has bad goods"));
        }
    }
    let p = &w.people;
    for (b, pl) in p.places.iter() {
        if !pl.stock.is_finite() || !pl.sold_today.is_finite() || !pl.sold_yesterday.is_finite() {
            return bad("bad stock".into());
        }
        if !building(b) {
            continue;
        }
        if pl.households.iter().any(|&h| !w.households.contains_key(h))
            || pl
                .workers
                .iter()
                .chain(&pl.guests)
                .any(|&c| !w.citizens.contains_key(c))
        {
            return bad(format!("{b:?} lists someone missing"));
        }
        if pl
            .households
            .iter()
            .any(|&h| w.households.get(h).is_some_and(|h| h.home != b))
        {
            return bad(format!("{b:?} lists a household living elsewhere"));
        }
    }
    // Every household is listed by its home (what removing a building
    // relies on).
    for (hid, h) in w.households.iter() {
        if !p.places.get(h.home).is_some_and(|pl| pl.households.contains(&hid)) {
            return bad(format!("{hid:?} is not listed by its home"));
        }
    }
    // Who lives and who is inside where, as the buildings' lists say (the
    // upgrades of older formats remove buildings by these lists).
    for (hid, h) in w.households.iter() {
        if !p.places.get(h.home).is_some_and(|pl| pl.households.contains(&hid)) {
            return bad(format!("{hid:?} not listed by its home"));
        }
    }
    let mut guests: std::collections::BTreeMap<crate::BuildingId, Vec<crate::CitizenId>> = Default::default();
    for (id, c) in w.citizens.iter() {
        if let Location::In(b) = c.location
            && w.households.get(c.household).is_some_and(|h| h.home != b)
        {
            guests.entry(b).or_default().push(id);
        }
    }
    for (b, pl) in p.places.iter() {
        if !building(b) {
            continue;
        }
        if pl
            .households
            .iter()
            .any(|&h| w.households.get(h).is_some_and(|h| h.home != b))
        {
            return bad(format!("{b:?} lists a household living elsewhere"));
        }
        let mut have = pl.guests.clone();
        have.sort_unstable();
        if have != guests.remove(&b).unwrap_or_default() {
            return bad(format!("{b:?} lists its guests wrong"));
        }
    }
    if !guests.is_empty() {
        return bad("people inside a building that lists nobody".into());
    }
    // (The job-seeker queue is not bounded here: it holds the ids of people
    // who have since left, and some more than once, until the night makes
    // it again; the job search skips them. A whole-map bulldoze leaves it
    // far longer than the citizens left.)
    // (Both may hold buildings and households that have gone since they
    // were queued, each once: bounded by the slots, not by who is left.)
    if p.restock.len() > 4 * w.buildings.slot_count() + 64 || p.night.len() > 4 * w.households.slot_count() + 64 {
        return bad("absurd queues".into());
    }
    Ok(())
}

/// Vehicles, trips and the junctions' tables.
fn traffic(w: &World) -> Result<(), Corruption> {
    let bad = |detail: String| Err(Corruption::new(SavePart::Body, Damage::Traffic, detail));
    for (id, v) in w.vehicles.iter() {
        let on = v.segment.and_then(|s| w.roads.segments.get(s));
        let Some(seg) = on else {
            return bad(format!("{id:?} is on no road"));
        };
        if !near_map(w.map, v.pos)
            || !v.heading.is_finite()
            || !(0.0..=60.0).contains(&v.speed)
            || !(-8.0..=8.0).contains(&v.lane_shift)
            || !(-0.01..=seg.length + 0.01).contains(&v.progress)
        {
            return bad(format!("{id:?} has bad numbers"));
        }
        // (A road edit leaves the routes over it as they were and marks the
        // trip for a new one: `traffic::sync_network`.)
        let replans = w.traffic.trips.get(id).is_some_and(|t| t.needs_route);
        if v.lane > 8 || (!replans && v.route.iter().any(|&s| !w.roads.segments.contains_key(s))) {
            return bad(format!("{id:?} has a bad lane or route"));
        }
        // (`Vehicle::destination` is not checked: a road edit that keeps a
        // car's route whole may still take away the node it names, and no
        // rule reads it.)
        if let Some(m) = &v.junction {
            let state = w.traffic.junction_states.get(m.node);
            let fits = state.is_some_and(|j| (m.movement as usize) < j.movements.len());
            if !fits
                || !w.roads.segments.contains_key(m.from)
                || !w.roads.segments.contains_key(m.to)
                || !m.distance.is_finite()
                || !m.length.is_finite()
            {
                return bad(format!("{id:?} is in a junction that does not hold it"));
            }
        }
    }
    for (n, j) in w.traffic.junction_states.iter() {
        let Some(node) = w.roads.nodes.get(n) else {
            continue;
        };
        let arms = j.arms.len();
        if arms != node.segments.len() || j.arms.iter().zip(&node.segments).any(|(a, &s)| a.segment != s) {
            // Stale geometry is rebuilt on load.
            continue;
        }
        let arm_ok = |a: u8| (a as usize) < arms;
        if j.queue.len() != arms
            || j.conflicts.len() != j.movements.len()
            || j.movements.len() > 128
            || j.movements.iter().any(|m| {
                !arm_ok(m.from_arm)
                    || !arm_ok(m.to_arm)
                    || !(0.0..=1000.0).contains(&m.length)
                    || !m.curve.p.iter().all(|&p| near_map(w.map, p))
            })
            || j.arms
                .iter()
                .any(|a| !(0.0..=1000.0).contains(&a.setback) || !unit(a.dir) || a.opposite.is_some_and(|o| !arm_ok(o)))
        {
            return bad(format!("{n:?} has bad junction tables"));
        }
        if let Some(plan) = &j.plan {
            let phases = plan.phases.len();
            if phases == 0
                || phases > 32
                || !arm_ok(plan.main)
                || plan.phases.iter().any(|p| p.arms.iter().any(|&a| !arm_ok(a)))
                || j.signal.phase as usize >= phases
                || j.signal.next as usize >= phases
            {
                return bad(format!("{n:?} has a bad signal plan"));
            }
        }
    }
    let place_ok = |p: &crate::traffic::Place| match p {
        crate::traffic::Place::Entry => true,
        crate::traffic::Place::At(p) => near_map(w.map, *p),
    };
    for (v, t) in w.traffic.trips.iter() {
        let access_ok = t.dest.is_none_or(|a| {
            w.roads
                .segments
                .get(a.segment)
                .is_some_and(|s| (0.0..=s.length).contains(&a.from_a))
        });
        if !place_ok(&t.to) || !place_ok(&t.from) || !access_ok || !t.cargo.is_finite() {
            return bad(format!("the trip of {v:?} goes nowhere"));
        }
        // (Its people and buildings may have gone since: they are looked up.)
    }
    for d in &w.traffic.pending {
        if !place_ok(&d.from) || !place_ok(&d.to) {
            return bad("a waiting departure goes nowhere".into());
        }
    }
    // (The re-plan queue may hold cars that have gone since, each once.)
    if w.traffic.pending.len() > 16 * w.citizens.len() + 4096
        || w.traffic.replan.len() > 4 * w.vehicles.slot_count() + 64
    {
        return bad("absurd queues".into());
    }
    Ok(())
}

/// The strips of extension block 4 (`(lattice, strip)`), before they are
/// put in: each needs at least one column, finite frames on the map with
/// unit normals, and a lattice to belong to.
/// Block grids of extension block 18: lattices that exist and have a strip
/// in the same block; band links between such lattices, with a sane count
/// of rows.
pub(crate) fn grids(
    w: &World,
    strips: &[(u16, crate::zoning::Strip)],
    faces: &[u16],
    links: &[(u16, crate::zoning::BandLink)],
    part: SavePart,
) -> Result<(), Corruption> {
    let bad = |d: String| Err(Corruption::new(part, Damage::Zoning, d));
    if faces.len() > w.zoning.lattices.len() || links.len() > faces.len() {
        return bad("more block grids than lattices".into());
    }
    let has_strip = |id: u16| strips.iter().any(|(k, _)| *k == id);
    for &id in faces {
        if id == 0 || w.zoning.lattices.get(id as usize).is_none_or(|l| l.is_none()) || !has_strip(id) {
            return bad(format!("block grid {id} is no bent lattice"));
        }
    }
    for (id, l) in links {
        let grid = |x: u16| faces.contains(&x);
        if !grid(*id) || l.prev.is_some_and(|p| !grid(p.0)) || l.next.is_some_and(|n| !grid(n.0)) {
            return bad(format!("band link of {id} joins what is no block grid"));
        }
        if !(1..=CELL_LIMIT).contains(&l.rows) {
            return bad(format!("band link of {id} has {} rows", l.rows));
        }
    }
    Ok(())
}

pub(crate) fn strips(w: &World, strips: &[(u16, crate::zoning::Strip)], part: SavePart) -> Result<(), Corruption> {
    for (id, st) in strips {
        let bad = |d: &str| {
            Err(Corruption::new(
                part,
                Damage::Zoning,
                format!("strip of lattice {id}: {d}"),
            ))
        };
        if w.zoning.lattices.get(*id as usize).is_none_or(|l| l.is_none()) {
            return bad("no such lattice");
        }
        if st.frames.len() < 2 || st.frames.len() > BLOCK_COLUMNS as usize {
            return bad("too few or too many frames");
        }
        if st.i0.abs() > CELL_LIMIT {
            return bad("first column out of range");
        }
        // (A block grid's rows are stretched: its directions are not unit.)
        let direction = |d: [f32; 2]| d.iter().all(|x| x.is_finite()) && (0.01..100.0).contains(&geom::dot(d, d));
        if st.frames.iter().any(|(p, d)| !near_map(w.map, *p) || !direction(*d)) {
            return bad("a frame off the map or not a direction");
        }
        if st.frames.windows(2).any(|f| geom::dist(f[0].0, f[1].0) < 0.01) {
            return bad("a column of no width");
        }
        if !near_map(w.map, st.lo) || !near_map(w.map, st.hi) {
            return bad("bounds off the map");
        }
    }
    Ok(())
}

/// The fields of extension block 15: the grid for this map, every piece
/// whole, numbers that are numbers.
/// Block 18's roads with the old reserve: each a road of the save, once.
pub(crate) fn legacy_reserve(w: &World, ids: &[crate::SegmentId], part: SavePart) -> Result<(), Corruption> {
    let mut seen = std::collections::BTreeSet::new();
    for &s in ids {
        if !w.roads.segments.contains_key(s) || !seen.insert(s) {
            return Err(Corruption::new(
                part,
                Damage::Roads,
                format!("a road with the old reserve {s:?} is not one"),
            ));
        }
    }
    Ok(())
}

pub(crate) fn fields(w: &World, f: &crate::fields::Fields, part: SavePart) -> Result<(), Corruption> {
    if let Some(why) = f.damage(w.map) {
        return Err(Corruption::new(part, Damage::Fields, why));
    }
    Ok(())
}

/// The roundabouts of extension block 7.
pub(crate) fn rings(
    w: &World,
    rings: &[(crate::NodeId, crate::roundabout::RoundaboutSize)],
    part: SavePart,
) -> Result<(), Corruption> {
    for &(n, _) in rings {
        // (A ring fits where two roads join, #135.)
        if w.roads.nodes.get(n).is_none_or(|x| x.segments.len() < 2) || w.traffic.junction_states.get(n).is_none() {
            return Err(Corruption::new(part, Damage::Roundabouts, format!("a ring at {n:?}")));
        }
    }
    if rings.len() > w.roads.nodes.len() {
        return Err(Corruption::new(part, Damage::Roundabouts, "more rings than junctions"));
    }
    Ok(())
}

/// The services of extension block 16: placed buildings exist, numbers are
/// finite and in range, lists no longer than the world they describe.
pub(crate) fn services(w: &World, s: &crate::services::ServicesSave, part: SavePart) -> Result<(), Corruption> {
    let bad = |d: String| Err(Corruption::new(part, Damage::Services, d));
    let n = w.buildings.len();
    if s.placed.len() > n || s.supply.len() > n || s.stored.len() > n || s.output.len() > n {
        return bad("more service records than buildings".into());
    }
    // (The networks are the last sharing-out's: roads bulldozed since leave
    // their slots behind.)
    if s.networks.len() > 3 * (w.roads.nodes.slot_count() + 1) || s.river.len() > n.max(w.buildings.slot_count()) {
        return bad("more networks than roads".into());
    }
    for &(id, _, funding) in &s.placed {
        if !w.buildings.contains_key(id) {
            return bad(format!("placed {id:?} is missing"));
        }
        if !(crate::services::FUNDING_MIN..=crate::services::FUNDING_MAX).contains(&funding) {
            return bad(format!("{id:?} funded at {funding} %"));
        }
    }
    let ok = |x: f32| x.is_finite() && (0.0..1.0e7).contains(&x);
    let okd = |x: f64| x.is_finite() && (0.0..1.0e12).contains(&x);
    if s.stored.iter().any(|v| !ok(v.1))
        || s.output.iter().any(|v| !ok(v.1.available) || !ok(v.1.used))
        || s.unmet.iter().any(|&u| !(0.0..=1.0).contains(&u))
        || s.river.iter().any(|r| !ok(r.1) || !r.0.iter().all(|v| v.is_finite()))
        || !okd(s.today.fuel)
        || !okd(s.today.export)
        || s.today.import.iter().any(|&v| !okd(v))
    {
        return bad("a service figure out of range".into());
    }
    for x in &s.networks {
        let all = [
            x.supply, x.demand, x.served, x.import, x.export, x.stored, x.store, x.dirty,
        ];
        if !all.iter().all(|&v| ok(v)) {
            return bad("a network figure out of range".into());
        }
    }
    Ok(())
}

/// Fire, police and health of extension block 21: references to buildings
/// and citizens that exist (calls at buildings gone since are dropped by
/// the step; runs' stations and targets are looked up), numbers in range,
/// no more records than the town could hold.
pub(crate) fn civic(w: &World, c: &crate::services::civic::CivicSave, part: SavePart) -> Result<(), Corruption> {
    let bad = |d: String| Err(Corruption::new(part, Damage::Services, d));
    let nb = w.buildings.slot_count() + 1;
    let nc = w.citizens.slot_count() + 1;
    if c.incidents.len() > 4 * nb || c.runs.len() > 64 * nb || c.sick.len() > nc || c.damaged.len() > nb {
        return bad("more fire, police and health records than the town holds".into());
    }
    if c.ruins.len() > 4 * nb || c.crime.len() > 1_000_000 || c.stations.len() > nb {
        return bad("more ruins or crime than the town holds".into());
    }
    let ok = |x: f32| x.is_finite() && (0.0..1.0e7).contains(&x);
    let now = w.time.tick;
    for (_, i) in &c.incidents {
        if !w.buildings.contains_key(i.building) || !i.at.iter().all(|v| v.is_finite()) || i.started > now {
            return bad(format!("a call at {:?} out of range", i.building));
        }
    }
    for (_, r) in &c.runs {
        if !ok(r.estimate_s) || !ok(r.free_s) || r.dispatched > now || r.requested > now {
            return bad("a run's figures out of range".into());
        }
        if !r.service.is_emergency() {
            return bad(format!("a run of {:?}", r.service));
        }
        let far = now.saturating_add(400 * crate::balance::TICKS_PER_DAY as u64);
        if let crate::services::RunStage::Working { until } | crate::services::RunStage::Away { until, .. } = r.stage
            && until > far
        {
            return bad("a run that never ends".into());
        }
        if let Some(v) = r.vehicle
            && !w.vehicles.contains_key(v)
        {
            return bad(format!("a run's vehicle {v:?} is missing"));
        }
    }
    for (_, l) in &c.stations {
        let [lo, hi] = crate::balance::COVER_SLOWDOWN_RANGE;
        if !ok(l.response_s) || !(lo..=hi).contains(&l.slowdown) || l.in_time > l.calls {
            return bad("a station's record out of range".into());
        }
    }
    if c.crime.iter().any(|(_, v)| !ok(*v))
        || c.owed.iter().any(|v| !(0.0..=64.0).contains(v))
        || c.today
            .response_s
            .iter()
            .chain(&c.yesterday.response_s)
            .any(|&v| !ok(v))
    {
        return bad("crime or a day's figures out of range".into());
    }
    for r in &c.ruins {
        if !r.footprint.center.iter().all(|v| v.is_finite()) || r.footprint.size.contains(&0) {
            return bad("a ruin out of range".into());
        }
    }
    Ok(())
}

/// Refuse of extension block 21: sane counts, numbers in range, the
/// rounds' depots and vehicles there.
pub(crate) fn waste(w: &World, x: &crate::services::waste::WasteSave, part: SavePart) -> Result<(), Corruption> {
    let bad = |d: String| Err(Corruption::new(part, Damage::Services, d));
    let nb = w.buildings.slot_count() + 1;
    if x.seg_last.len() > w.roads.segments.slot_count() + 4096 || x.rounds.len() > 64 * nb || x.grid.len() > 1_000_000 {
        return bad("more refuse records than the town holds".into());
    }
    let now = w.time.tick;
    let ok = |v: f32| v.is_finite() && (0.0..1.0e9).contains(&v);
    if x.seg_last.iter().any(|&(_, t)| t > now) || x.epoch > now {
        return bad("a street emptied in the future".into());
    }
    for (_, r) in &x.rounds {
        if !ok(r.load) || r.started > now || r.requested > now || !r.at.iter().all(|v| v.is_finite()) {
            return bad("a round's figures out of range".into());
        }
        if r.stops.len() > 64 {
            return bad("a round of too many stops".into());
        }
        if let Some(v) = r.vehicle
            && !w.vehicles.contains_key(v)
        {
            return bad(format!("a round's lorry {v:?} is missing"));
        }
    }
    if x.filled.iter().chain(&x.bunker).chain(&x.taken).any(|(_, v)| !ok(*v)) || x.grid.iter().any(|(_, v)| !ok(*v)) {
        return bad("a tip's or the grid's figures out of range".into());
    }
    let day = [x.today, x.yesterday];
    if day.iter().any(|d| {
        ![d.collected, d.buried, d.burnt, d.recycled, d.exported, d.export_cost]
            .iter()
            .all(|&v| ok(v))
    }) {
        return bad("a day's refuse out of range".into());
    }
    Ok(())
}

/// Schools of extension block 24: sane counts and levels.
pub(crate) fn schools(
    w: &World,
    x: &crate::services::education::SchoolsSave,
    part: SavePart,
) -> Result<(), Corruption> {
    let bad = |d: String| Err(Corruption::new(part, Damage::Services, d));
    let nc = w.citizens.slot_count() + 1;
    if x.pupils.len() > nc || x.education.len() > nc {
        return bad("more pupils than citizens".into());
    }
    if x.pupils
        .iter()
        .any(|(_, p)| p.level == crate::Education::None || p.last_day > w.time.day)
    {
        return bad("a pupil out of range".into());
    }
    if x.education
        .iter()
        .any(|&(_, e)| e as usize >= crate::Education::ALL.len())
    {
        return bad("an education out of range".into());
    }
    Ok(())
}

/// The walkers of extension block 6 (or 7).
pub(crate) fn walkers(
    w: &World,
    walkers: &[(crate::CitizenId, crate::walk::Walker)],
    part: SavePart,
) -> Result<(), Corruption> {
    for (c, wk) in walkers {
        let bad = |d: &str| Err(Corruption::new(part, Damage::Walkers, format!("{c:?}: {d}")));
        // (Its people may have left since: they are looked up.)
        let pts = &wk.route.pts;
        let numbers = [
            wk.along,
            wk.speed,
            wk.offset,
            wk.heading,
            wk.walked_m,
            wk.leg_start_m,
            wk.leg_len,
            wk.route.len,
        ];
        if !(0.0..=10.0).contains(&wk.speed)
            || pts.len() < 2
            || pts.len() > 1 << 16
            || pts.iter().any(|&p| !near_map(w.map, p))
            || !near_map(w.map, wk.pos)
            || !near_map(w.map, wk.leg_a)
            || !unit_or_zero(wk.leg_d)
            || numbers.iter().any(|x| !x.is_finite())
        {
            return bad("a bad route or position");
        }
        if wk.route.marks.iter().any(|&(i, _)| i as usize >= pts.len()) {
            return bad("a crossing beyond its route");
        }
        if wk.party.len() > 16 {
            return bad("an absurd party");
        }
    }
    // A walker whose citizen has gone (left town, the house bulldozed) is
    // dropped when it next looks (`walk::tick`, every 16 ticks): there may
    // be more walkers than residents for a moment, never more than there
    // have been citizens' slots.
    if walkers.len() > 2 * w.citizens.slot_count() + 64 {
        return Err(Corruption::new(part, Damage::Walkers, "more walkers than residents"));
    }
    Ok(())
}

/// The finished world holds together the way the simulation keeps it on
/// every step and command: lots and their cells point at each other, and
/// the people's invariants (`World::check_sim_invariants`: homes, jobs,
/// places, counters, cars) hold.
pub(crate) fn settled(w: &World) -> Result<(), Corruption> {
    let z = &w.zoning;
    for (c, cell) in z.cells() {
        if let Some(b) = cell.building
            && w.buildings.get(b).is_none_or(|bb| !bb.footprint.contains(c))
        {
            return Err(Corruption::new(
                SavePart::Body,
                Damage::Zoning,
                format!("{c:?} holds {b:?}, which does not stand there"),
            ));
        }
    }
    for (id, b) in w.buildings.iter() {
        if b.footprint
            .cells()
            .any(|c| z.cell(c).and_then(|x| x.building) != Some(id))
        {
            return Err(Corruption::new(
                SavePart::Body,
                Damage::Buildings,
                format!("{id:?} does not hold its lot"),
            ));
        }
    }
    if let Err(e) = w.check_sim_invariants() {
        return Err(Corruption::new(SavePart::Body, Damage::People, e));
    }
    Ok(())
}

/// The walkers' pending re-route areas of extension block 10: finite boxes
/// near the map, no more of them than a long stretch of edits leaves.
pub(crate) fn redo(
    w: &World,
    redo: &Option<Vec<([f32; 2], [f32; 2])>>,
    walkers: &[(crate::CitizenId, crate::walk::Walker)],
    part: SavePart,
) -> Result<(), Corruption> {
    let Some(boxes) = redo else { return Ok(()) };
    let bad = |d: &str| Err(Corruption::new(part, Damage::Walkers, format!("re-route areas: {d}")));
    if boxes.len() > 4096 + walkers.len() {
        return bad("too many");
    }
    if boxes
        .iter()
        .any(|(lo, hi)| !near_map(w.map, *lo) || !near_map(w.map, *hi))
    {
        return bad("off the map");
    }
    Ok(())
}

/// Public transport as block 18 holds it, before it is put in: every stop on a road, every line's stops and plan
/// consistent, its numbers in range, every line vehicle a vehicle, every rider a citizen on the way, every queue and
/// load naming riders.
pub(crate) fn transit(
    w: &World,
    t: &crate::transit::Transit,
    rides: &[(crate::CitizenId, Option<u64>, Option<crate::VehicleId>)],
    part: SavePart,
) -> Result<(), Corruption> {
    let bad = |d: String| Err(Corruption::new(part, Damage::Transit, d));
    let near = |p: [f32; 2]| {
        p.iter()
            .all(|v| v.is_finite() && (-1000.0..=w.map.size_m() + 1000.0).contains(v))
    };
    if t.stops.len() > crate::balance::MAX_STOPS * 2 || t.lines.len() > 4096 {
        return bad(format!("{} stops, {} lines", t.stops.len(), t.lines.len()));
    }
    for (id, s) in t.stops.iter() {
        let Some(seg) = w.roads.segments.get(s.segment) else {
            return bad(format!("stop {id:?} on a road that is not there"));
        };
        if !near(s.pos) || !s.from_a.is_finite() || s.from_a < -1.0 || s.from_a > seg.length + 1.0 {
            return bad(format!("stop {id:?} at {:?} / {}", s.pos, s.from_a));
        }
        if s.queue.len() > 100_000 {
            return bad(format!("stop {id:?}: {} waiting", s.queue.len()));
        }
        for q in &s.queue {
            if !t
                .riders
                .get(q.who)
                .is_some_and(|r| r.stage == crate::transit::RideStage::Waiting && r.at == Some(id))
            {
                return bad(format!("stop {id:?}: {:?} waits but is not a rider waiting", q.who));
            }
        }
    }
    for (id, l) in t.lines.iter() {
        let p = &l.plan;
        if l.vehicles > crate::balance::MAX_LINE_VEHICLES
            || l.fare > crate::balance::MAX_FARE_CENTS
            || l.colour >= crate::transit::LINE_COLOURS
            || l.points.len() > crate::balance::MAX_LINE_STOPS * 2
        {
            return bad(format!("line {id:?}: out of range"));
        }
        if p.legs.len() != p.calls.len() || p.at_s.len() != p.calls.len() || !p.cycle_s.is_finite() || p.cycle_s < 0.0 {
            return bad(format!(
                "line {id:?}: plan of {} calls, {} legs",
                p.calls.len(),
                p.legs.len()
            ));
        }
        if p.cut.iter().any(|&c| c as usize >= p.legs.len().max(1)) {
            return bad(format!("line {id:?}: cut leg out of range"));
        }
        for pt in &l.points {
            match *pt {
                crate::transit::LinePoint::Stop(s) if !t.stops.contains_key(s) => {
                    return bad(format!("line {id:?} calls at a stop that is not there"));
                }
                crate::transit::LinePoint::Via(v) if !near(v) => return bad(format!("line {id:?}: via {v:?}")),
                _ => {}
            }
        }
        // (A cut line keeps the plan it had, calls at stops lost with their
        // road included, until it can be planned again.)
        for c in &p.calls {
            if !t.stops.contains_key(c.stop) && p.cut.is_empty() {
                return bad(format!("line {id:?}: a call at a stop that is not there"));
            }
        }
        for (k, leg) in p.legs.iter().enumerate() {
            if !p.cut.contains(&(k as u16)) && leg.route.iter().any(|s| !w.roads.segments.contains_key(*s)) {
                return bad(format!("line {id:?}: leg {k} over a road that is not there"));
            }
            if !leg.length.is_finite() || !leg.run_s.is_finite() || leg.route.len() > w.roads.segments.len() + 1 {
                return bad(format!("line {id:?}: leg {k}"));
            }
        }
        if p.at_s.iter().any(|x| !x.is_finite()) {
            return bad(format!("line {id:?}: timetable"));
        }
    }
    for (v, b) in t.buses.iter() {
        if !w.vehicles.contains_key(v) || !w.traffic.trips.get(v).is_some() {
            return bad(format!("line vehicle {v:?} is not on the road"));
        }
        match t.lines.get(b.line) {
            Some(l) if (b.call as usize) < l.plan.calls.len().max(1) => {}
            None if b.state == crate::transit::BusState::ToDepot => {}
            _ => return bad(format!("line vehicle {v:?}: line or call")),
        }
        for a in &b.aboard {
            if !t
                .riders
                .get(a.who)
                .is_some_and(|r| r.stage == crate::transit::RideStage::Riding(v))
            {
                return bad(format!("line vehicle {v:?}: {:?} aboard is not riding it", a.who));
            }
        }
    }
    for (c, r) in t.riders.iter() {
        // (The destination may be gone, demolished under way: on arrival they go home, as from any journey.)
        if !w.citizens.contains_key(c) {
            return bad(format!("rider {c:?}: no such citizen"));
        }
        if r.legs.is_empty() || r.legs.len() > 2 || r.leg as usize >= r.legs.len() {
            return bad(format!("rider {c:?}: legs"));
        }
        for l in &r.legs {
            let Some(line) = t.lines.get(l.line) else {
                return bad(format!("rider {c:?}: a line that is not there"));
            };
            if l.board as usize >= line.plan.calls.len() || l.alight as usize >= line.plan.calls.len() {
                return bad(format!("rider {c:?}: a call that is not there"));
            }
        }
        if let crate::transit::RideStage::Riding(v) = r.stage
            && !t.buses.get(v).is_some_and(|b| b.aboard.iter().any(|a| a.who == c))
        {
            return bad(format!("rider {c:?}: not aboard {v:?}"));
        }
    }
    for &(c, _, v) in rides {
        if !w.citizens.contains_key(c) || v.is_some_and(|v| !w.vehicles.contains_key(v)) {
            return bad(format!("ride of {c:?}"));
        }
    }
    Ok(())
}

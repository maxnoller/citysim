//! Taking an action back exactly (the interface's undo).
//!
//! An [`EditRecord`] is what one action (the commands of one click: a road, a grid, a demolition, zoning, a
//! junction setting or ring) changed, taken from the world before it and the world after it
//! ([`EditRecord::new`]): the road graph's slots (nodes and segments with their ids, curves, serials, and the
//! ids to come), the junctions' settings and rings, every zoning cell, block and lattice that changed, the
//! buildings it took down (with their households, residents and staff, as [`BuildingRecord`]s), lots it
//! shortened, and what it cost. [`crate::Command::Undo`] puts all of it back:
//!
//! * The roads come back exactly: the same ids, curves and serials, the halves of a split road one piece again,
//!   and the same ids handed out next. Refused ([`UndoProblem::RoadsChanged`]) when the roads are no longer as
//!   the action left them (a later action not taken back first).
//! * Junction settings and rings come back as they were.
//! * The land comes back cell by cell as it was. A building that has grown since on land the action made or
//!   changed is taken down (as the bulldozer would): the land goes back to what it was. A zoning action's
//!   cells that have been built on since keep their building and zone.
//! * Buildings come back with their ids (a new id only if another building took the id since), their lots,
//!   stock and bookkeeping; their households and residents with their ids where nobody took them since;
//!   residents get their jobs back where there is room, staff their jobs. If no time has passed since the
//!   action (a paused game), everyone is where and as they were (activity, journal, job history); otherwise
//!   residents are placed where their day puts them at this hour (at work on shift, asleep at night, at home)
//!   without starting any trip. Cars and people on foot a removed road cut off finished their trip off
//!   screen: undo does not bring them back.
//! * The money comes back exactly: everything the action cost is refunded, and the undo itself costs nothing.
//!
//! Records live in the interface's undo list only (nothing of them is saved).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::idmap::Changes;
use crate::junction::JunctionSetting;
use crate::restore::BuildingRecord;
use crate::roads::{NodeId, RoadNode, RoadSegment, SegmentId};
use crate::roundabout::RoundaboutSize;
use crate::zoning::{Block, CellRef, LatticeId, Strip, ZoneCell};
use crate::{BuildingId, BuildingMeta, Footprint, World};

/// Why an action cannot be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoProblem {
    /// The roads are no longer as the action left them.
    RoadsChanged,
    /// The lines and stops are no longer as the action left them.
    LinesChanged,
    /// The record holds no change.
    Nothing,
}

impl fmt::Display for UndoProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UndoProblem::RoadsChanged => "the roads have changed since",
            UndoProblem::LinesChanged => "the lines have changed since",
            UndoProblem::Nothing => "nothing to take back",
        })
    }
}

/// A junction's settings before the action.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct JunctionBack {
    node: NodeId,
    setting: JunctionSetting,
    ring: Option<RoundaboutSize>,
    busy: bool,
}

/// A building the action took down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BuildingBack {
    pub(crate) id: BuildingId,
    pub(crate) meta: Option<BuildingMeta>,
    pub(crate) record: BuildingRecord,
}

/// A lattice's geometry (without its cells).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Head {
    origin: [f32; 2],
    u: [f32; 2],
    strip: Option<Strip>,
}

/// A cell before and after: `((i, j), before, after)`.
type CellChange = ((i32, i32), Option<ZoneCell>, Option<ZoneCell>);
/// The centre line and serial a segment's blocks were made for.
type BuiltFor = (crate::Curve, u64);

/// What changed in one lattice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LatticeChange {
    id: u16,
    head: [Option<Head>; 2],
    /// `((i, j), before, after)`.
    cells: Vec<CellChange>,
}

/// What changed in the zoning.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
struct ZoningChanges {
    lattices: Vec<LatticeChange>,
    lattice_count: [usize; 2],
    /// Blocks of each segment whose blocks changed: before, after.
    blocks: Vec<(SegmentId, Vec<Block>, Vec<Block>)>,
    built_for: Vec<(SegmentId, Option<BuiltFor>, Option<BuiltFor>)>,
    face_lattices: [std::collections::BTreeSet<LatticeId>; 2],
    band_links: [BTreeMap<LatticeId, crate::zoning::BandLink>; 2],
}

impl ZoningChanges {
    fn is_empty(&self) -> bool {
        self.lattices.is_empty()
            && self.blocks.is_empty()
            && self.built_for.is_empty()
            && self.lattice_count[0] == self.lattice_count[1]
    }
}

/// What one action changed, to take it back exactly (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditRecord {
    /// When the action was made.
    tick: u64,
    day: u32,
    nodes: Changes<RoadNode>,
    segments: Changes<RoadSegment>,
    next_serial: [u64; 2],
    junctions: Vec<JunctionBack>,
    zoning: ZoningChanges,
    buildings: Vec<BuildingBack>,
    /// Lots the action changed (shortened): before, after.
    lots: Vec<(BuildingId, Footprint, Footprint)>,
    /// Buildings the action placed (`Command::Place`), in the order made.
    added: Vec<(BuildingId, crate::Building)>,
    /// What the action cost.
    cost: i64,
    /// Receipts the action's road payments left (redeemed by the undo).
    receipts: Vec<(u64, i64)>,
    /// Stops and lines the action changed (`transit`).
    transit: Option<Box<crate::transit::TransitBack>>,
}

fn same_segment(a: &RoadSegment, b: &RoadSegment) -> bool {
    // Loads are traffic, not the road.
    a.a == b.a
        && a.b == b.b
        && a.kind == b.kind
        && a.curve == b.curve
        && a.serial == b.serial
        && a.length == b.length
        && a.speed_limit == b.speed_limit
        && a.capacity == b.capacity
}

fn same_building(a: &crate::Building, b: &crate::Building) -> bool {
    // Who is inside is not the building.
    let empty = |x: &crate::Building| {
        let mut x = x.clone();
        for u in x.uses.iter_mut() {
            u.occupied = 0;
        }
        x
    };
    empty(a) == empty(b)
}

fn head(l: &crate::Lattice) -> Head {
    Head {
        origin: l.origin,
        u: l.u,
        strip: l.strip.clone(),
    }
}

impl EditRecord {
    /// What changed from `before` to `after` (the world, or its
    /// `command_scratch`, before the action's commands and after them;
    /// nothing else may have happened in between). `people`: the world the
    /// commands go to, as it is before them, for the households, residents
    /// and staff of the buildings taken down (the scratch copy has none).
    pub fn new(before: &World, after: &World, people: &World) -> EditRecord {
        let nodes = crate::IdMap::changes(&before.roads.nodes, &after.roads.nodes, |a, b| a == b);
        let segments = crate::IdMap::changes(&before.roads.segments, &after.roads.segments, same_segment);
        let touched: std::collections::BTreeSet<NodeId> = nodes.entries::<NodeId>().map(|(k, _, _, _)| k).collect();
        let mut junctions = Vec::new();
        for (n, jb) in before.traffic.junction_states.iter() {
            if !before.roads.nodes.contains_key(n) {
                continue;
            }
            let now = after.traffic.junction_states.get(n);
            let same = now.is_some_and(|j| (j.setting, j.ring, j.busy) == (jb.setting, jb.ring, jb.busy));
            if !same || touched.contains(&n) {
                junctions.push(JunctionBack {
                    node: n,
                    setting: jb.setting,
                    ring: jb.ring,
                    busy: jb.busy,
                });
            }
        }
        let mut buildings = Vec::new();
        let mut lots = Vec::new();
        let mut added = Vec::new();
        let changed = crate::IdMap::changes(&before.buildings, &after.buildings, same_building);
        for (id, b, a, id_after) in changed.entries::<BuildingId>() {
            // One action may take a building down and place another under
            // its slot: the one went, the other came.
            if let (Some(b), Some(a)) = (b, a)
                && id != id_after
            {
                let record = people
                    .building_record(id)
                    .or_else(|| before.building_record(id))
                    .unwrap_or_else(|| BuildingRecord::bare(b.clone()));
                buildings.push(BuildingBack {
                    id,
                    meta: before.growth.meta.get(id).cloned(),
                    record,
                });
                if a.placed.is_some() {
                    added.push((id_after, a.clone()));
                }
                continue;
            }
            match (b, a) {
                (Some(b), None) => {
                    let record = people
                        .building_record(id)
                        .or_else(|| before.building_record(id))
                        .unwrap_or_else(|| BuildingRecord::bare(b.clone()));
                    buildings.push(BuildingBack {
                        id,
                        meta: before.growth.meta.get(id).cloned(),
                        record,
                    });
                }
                (Some(b), Some(a)) if b.footprint != a.footprint => lots.push((id, b.footprint, a.footprint)),
                (None, Some(a)) if a.placed.is_some() => added.push((id, a.clone())),
                _ => {}
            }
        }
        EditRecord {
            tick: before.time.tick,
            day: before.time.day,
            nodes,
            segments,
            next_serial: [before.roads.next_serial, after.roads.next_serial],
            junctions,
            zoning: zoning_changes(&before.zoning, &after.zoning),
            buildings,
            lots,
            added,
            cost: before.economy.money - after.economy.money,
            receipts: after.economy.receipts.issued_since(&before.economy.receipts),
            transit: crate::transit::back_of(&before.transit, &after.transit).map(Box::new),
        }
    }

    /// Nothing to take back.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
            && self.segments.is_empty()
            && self.junctions.is_empty()
            && self.zoning.is_empty()
            && self.buildings.is_empty()
            && self.lots.is_empty()
            && self.added.is_empty()
            && self.transit.is_none()
            && self.cost == 0
    }

    /// The buildings the action took down, as they were.
    pub fn buildings(&self) -> impl Iterator<Item = &BuildingRecord> + '_ {
        self.buildings.iter().map(|b| &b.record)
    }

    /// What the action cost (the undo gives it back).
    pub fn cost(&self) -> i64 {
        self.cost
    }

    /// Did the action change roads (or a junction)?
    pub fn changes_roads(&self) -> bool {
        !self.nodes.is_empty() || !self.segments.is_empty() || !self.junctions.is_empty()
    }

    /// Does the record change land (roads, junctions, buildings), not just zones?
    fn land(&self) -> bool {
        self.changes_roads() || !self.buildings.is_empty() || !self.lots.is_empty() || !self.added.is_empty()
    }

    /// The buildings the action placed.
    pub fn placed(&self) -> impl Iterator<Item = BuildingId> + '_ {
        self.added.iter().map(|a| a.0)
    }
}

fn zoning_changes(b: &crate::Zoning, a: &crate::Zoning) -> ZoningChanges {
    let mut lattices = Vec::new();
    for k in 0..b.lattices.len().max(a.lattices.len()) {
        let lb = b.lattices.get(k).and_then(|l| l.as_ref());
        let la = a.lattices.get(k).and_then(|l| l.as_ref());
        if lb == la {
            continue;
        }
        let empty = BTreeMap::new();
        let cb = lb.map_or(&empty, |l| &l.cells);
        let ca = la.map_or(&empty, |l| &l.cells);
        let mut cells = Vec::new();
        for (&ij, &x) in cb {
            if ca.get(&ij) != Some(&x) {
                cells.push((ij, Some(x), ca.get(&ij).copied()));
            }
        }
        for (&ij, &x) in ca {
            if !cb.contains_key(&ij) {
                cells.push((ij, None, Some(x)));
            }
        }
        lattices.push(LatticeChange {
            id: k as u16,
            head: [lb.map(head), la.map(head)],
            cells,
        });
    }
    let group = |blocks: &[Block]| {
        let mut m: BTreeMap<SegmentId, Vec<Block>> = BTreeMap::new();
        for bl in blocks {
            m.entry(bl.segment).or_default().push(bl.clone());
        }
        m
    };
    let (gb, ga) = (group(&b.blocks), group(&a.blocks));
    let mut blocks = Vec::new();
    for s in gb
        .keys()
        .chain(ga.keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
    {
        let (x, y) = (
            gb.get(&s).cloned().unwrap_or_default(),
            ga.get(&s).cloned().unwrap_or_default(),
        );
        if x != y {
            blocks.push((s, x, y));
        }
    }
    let mut built_for = Vec::new();
    for s in b
        .built_for
        .keys()
        .chain(a.built_for.keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
    {
        let (x, y) = (b.built_for.get(&s).copied(), a.built_for.get(&s).copied());
        if x != y {
            built_for.push((s, x, y));
        }
    }
    ZoningChanges {
        lattices,
        lattice_count: [b.lattices.len(), a.lattices.len()],
        blocks,
        built_for,
        face_lattices: [b.face_lattices.clone(), a.face_lattices.clone()],
        band_links: [b.band_links.clone(), a.band_links.clone()],
    }
}

/// A checked undo: the buildings grown since on the action's land that go,
/// and a zoning action's cells built on since that stay.
pub(crate) struct UndoPlan {
    pub(crate) doomed: Vec<BuildingId>,
    pub(crate) keep: std::collections::BTreeSet<CellRef>,
}

/// Can `rec` be taken back now, and what goes with it?
pub(crate) fn plan(world: &World, rec: &EditRecord) -> Result<UndoPlan, UndoProblem> {
    if rec.is_empty() {
        return Err(UndoProblem::Nothing);
    }
    if !world.roads.nodes.holds(&rec.nodes, |a, b| a == b, false)
        || !world.roads.segments.holds(&rec.segments, same_segment, false)
        || (rec.changes_roads() && world.roads.next_serial != rec.next_serial[1])
    {
        return Err(UndoProblem::RoadsChanged);
    }
    if rec.transit.as_ref().is_some_and(|t| !crate::transit::holds(world, t)) {
        return Err(UndoProblem::LinesChanged);
    }
    let mut doomed = Vec::new();
    let mut keep = std::collections::BTreeSet::new();
    let land = rec.land();
    for lc in &rec.zoning.lattices {
        let l = world.zoning.lattices.get(lc.id as usize).and_then(|l| l.as_ref());
        for &((i, j), _, after) in &lc.cells {
            let now = l.and_then(|l| l.cells.get(&(i, j)).copied());
            if now == after {
                continue;
            }
            match now.and_then(|x| x.building) {
                Some(b) if after.and_then(|x| x.building) != Some(b) => {
                    if land {
                        doomed.push(b);
                    } else {
                        keep.insert(CellRef::new(LatticeId(lc.id), i, j));
                    }
                }
                _ => {}
            }
        }
    }
    doomed.sort();
    doomed.dedup();
    doomed.retain(|&b| world.buildings.contains_key(b));
    Ok(UndoPlan { doomed, keep })
}

/// Take `rec` back (checked by [`plan`]).
pub(crate) fn execute(world: &mut World, rec: &EditRecord, p: &UndoPlan) {
    let exact = world.time.tick == rec.tick;
    let same_day = world.time.day == rec.day;
    let hired_today = world.people.events_today.hired;
    crate::growth::remove_buildings(world, &p.doomed);
    // Roads. (The roads and nodes the record's slots hold now, which
    // putting back replaces: part of what the undo changes.)
    let mut replaced = crate::derived::RoadChange::default();
    for (k, _, _, _) in rec.segments.entries::<SegmentId>() {
        if let Some(cur) = world.roads.segments.key_at(crate::idmap::key_index(k))
            && cur != k
        {
            let seg = &world.roads.segments[cur];
            replaced.segments.insert(cur);
            replaced.nodes.extend([seg.a, seg.b]);
            replaced.boxes.push(seg.curve.bounds());
        }
    }
    for (k, _, _, _) in rec.nodes.entries::<NodeId>() {
        if let Some(cur) = world.roads.nodes.key_at(crate::idmap::key_index(k))
            && cur != k
        {
            replaced.nodes.insert(cur);
            let p = world.roads.nodes[cur].pos;
            replaced.boxes.push((p, p));
        }
    }
    if rec.changes_roads() || !rec.nodes.is_empty() || !rec.segments.is_empty() {
        world.roads.nodes.put_back(&rec.nodes);
        world.roads.segments.put_back(&rec.segments);
        // (Arc tables are not kept in a record that went through serde.)
        for (k, _, _, _) in rec.segments.entries::<SegmentId>() {
            if let Some(seg) = world.roads.segments.get_mut(k) {
                seg.refresh_table();
            }
        }
        world.roads.next_serial = rec.next_serial[0];
        world.versions.roads += 1;
    }
    // Junctions and rings, before the land: a ring set or taken away (or
    // one the roads put back leave no room for) works its land out anew,
    // and the land then goes back as it was. The land around those rings is
    // held first: cells the action did not change (so are not in the
    // record) go back to what they were too, as working the land out again
    // need not end where the edits that made it did.
    let (held, ring_quads) = land_near_rings(world, rec);
    if !rec.junctions.is_empty() {
        crate::traffic::sync_junctions(world);
        for jb in &rec.junctions {
            if !world.roads.nodes.contains_key(jb.node) {
                continue;
            }
            let ring = world.traffic.junction_states.get(jb.node).map(|j| j.ring);
            if ring.is_some_and(|r| r != jb.ring) {
                crate::roundabout::set(world, jb.node, jb.ring);
            }
            if let Some(j) = world.traffic.junction_states.get_mut(jb.node) {
                // How busy it is was judged at midnight: after another
                // midnight that judgement stands.
                if same_day {
                    j.busy = jb.busy;
                }
                crate::junction::set_setting(j, jb.setting);
            }
        }
        world.traffic.control_version += 1;
    }
    // Land.
    put_back_zoning(world, &rec.zoning, &p.keep);
    if !ring_quads.is_empty() {
        hold_land(world, &rec.zoning, &p.keep, held, &ring_quads);
    }
    if !rec.nodes.is_empty() || !rec.segments.is_empty() || !world.cache.ring_changes.is_empty() {
        // The land is back as it was, so the zoning is not made again;
        // what changed is noted here instead (cars and walkers near it
        // find their way again).
        let from = world.zoning.roads_version;
        world.zoning.roads_version = world.versions.roads;
        let segs = rec.zoning.blocks.iter().map(|b| b.0).collect();
        world.cache.block_log.push((from, world.zoning.roads_version, segs));
        note_road_change(world, rec, replaced);
    } else if !rec.zoning.blocks.is_empty() {
        // (Blocks put back without a road edit: counted again.)
        world.cache.forget_zoning();
    }
    world.zoning.zones_version += 1;
    world.versions.grid += 1;
    // Buildings the action placed go again, last first, under the ids they
    // had never been given (their staff, hired since, lose their jobs).
    let mut gone_staffed = Vec::new();
    for (id, b) in rec.added.iter().rev() {
        if world
            .buildings
            .get(*id)
            .is_some_and(|x| x.placed == b.placed && x.footprint == b.footprint)
        {
            world.cache.buildings_ix.touch(crate::idmap::key_index(*id));
            let gone = world.buildings.take_back(*id).or_else(|| world.buildings.remove(*id));
            world.growth.meta.remove(*id);
            world.services.forget(*id);
            if let Some(g) = gone {
                if g.uses.workers() > 0 {
                    gone_staffed.push(*id);
                }
                world.versions.buildings += 1;
                crate::changes::note(
                    world,
                    crate::changes::Kind::Buildings,
                    crate::changes::footprint_area(&g.footprint),
                );
            }
        }
    }
    crate::households::buildings_removed(world, &gone_staffed);
    for &(id, before, _) in &rec.lots {
        if let Some(b) = world.buildings.get_mut(id) {
            let now = std::mem::replace(&mut b.footprint, before);
            world.versions.buildings += 1;
            world.cache.buildings_ix.touch(crate::idmap::key_index(id));
            for fp in [now, before] {
                crate::changes::note(
                    world,
                    crate::changes::Kind::Buildings,
                    crate::changes::footprint_area(&fp),
                );
            }
        }
    }
    // Buildings and their people.
    // (Everyone coming back, by seed: none of them gives a job up to another.)
    let coming: Vec<u32> = rec
        .buildings
        .iter()
        .flat_map(|b| {
            b.record
                .households
                .iter()
                .flat_map(|h| h.members.iter().map(|m| m.seed))
        })
        .collect();
    for back in &rec.buildings {
        let id = crate::restore::put_back(world, back);
        crate::restore::people_back(world, &back.record, Some(back.id), id, exact, Some((rec.day, &coming)));
    }
    // A cell put back holds a building that has gone since (abandoned), or
    // another building took its id: the cell is free. Then, after a while,
    // the cells around are worked out again (what stands next to what).
    let mut boxes = Vec::new();
    for lc in &rec.zoning.lattices {
        for &((i, j), before, _) in &lc.cells {
            let c = CellRef::new(LatticeId(lc.id), i, j);
            if p.keep.contains(&c) || before.is_none() {
                continue;
            }
            let held = world.zoning.cell(c).and_then(|x| x.building);
            if let Some(b) = held
                && world.buildings.get(b).is_none_or(|bb| !bb.footprint.contains(c))
                && let Some(x) = world.zoning.cell_mut(c)
            {
                x.building = None;
            }
            if !exact && let Some(p) = world.zoning.cell_center(c) {
                boxes.push((p, p));
            }
        }
    }
    if !boxes.is_empty() {
        let doomed = crate::blocks::refresh_boxes(world, &boxes);
        crate::growth::remove_buildings(world, &doomed);
    }
    // Stops and lines (after the roads: they are found on the roads put back).
    if let Some(t) = &rec.transit {
        crate::transit::put_back(world, t);
    }
    // Money, and the day's counts of what did not happen after all.
    world.economy.money += rec.cost;
    for &(t, a) in &rec.receipts {
        world.economy.receipts.redeem(t, a);
    }
    if world.time.day == rec.day {
        let e = &mut world.people.events_today;
        e.hired = hired_today;
        for back in &rec.buildings {
            let r = &back.record;
            let homes = r.households.iter().filter(|h| !h.members.is_empty()).count() as u32;
            e.households_left = e.households_left.saturating_sub(homes);
            e.citizens_left = e.citizens_left.saturating_sub(r.residents() as u32);
            e.lost_jobs = e.lost_jobs.saturating_sub(r.workers.len() as u32);
        }
    }
}

/// What taking `rec` back changed in the roads, as a road edit notes it
/// (`derived::RoadChange` for the cars, `Walking::redo` for the walkers):
/// every segment and node it put back or took away, both their shapes.
fn note_road_change(world: &mut World, rec: &EditRecord, replaced: crate::derived::RoadChange) {
    let mut ch = crate::derived::RoadChange {
        version: world.versions.roads,
        ..replaced
    };
    for (k, b, a, _) in rec.segments.entries::<SegmentId>() {
        for seg in [b, a].into_iter().flatten() {
            ch.boxes.push(seg.curve.bounds());
            ch.nodes.extend([seg.a, seg.b]);
        }
        ch.segments.insert(k);
    }
    for (k, b, a, _) in rec.nodes.entries::<NodeId>() {
        ch.nodes.insert(k);
        for n in [b, a].into_iter().flatten() {
            ch.boxes.push((n.pos, n.pos));
        }
    }
    for (n, b) in std::mem::take(&mut world.cache.ring_changes) {
        ch.nodes.insert(n);
        ch.boxes.push(b);
    }
    if let Some(redo) = &mut world.walking.redo {
        redo.extend(ch.boxes.iter().copied());
    }
    // (In the change log too: the land is not made again, so `blocks::sync`
    // does not note it.)
    crate::changes::note_all(world, crate::changes::Kind::Roads, &ch.boxes);
    world.cache.road_change = Some(ch);
}

/// The cells around the rings of the junctions an undo may rebuild (those
/// in the record, at the ends of its roads, and rings whose node the roads
/// put back took away), as they are, and the squares they were taken in.
#[allow(clippy::type_complexity)]
fn land_near_rings(world: &World, rec: &EditRecord) -> (Vec<(CellRef, Option<ZoneCell>)>, Vec<[[f32; 2]; 4]>) {
    let mut nodes: BTreeMap<NodeId, Option<RoundaboutSize>> = BTreeMap::new();
    for jb in &rec.junctions {
        nodes.insert(jb.node, jb.ring);
    }
    for (k, _, _, _) in rec.nodes.entries::<NodeId>() {
        nodes.entry(k).or_insert(None);
    }
    for (_, b, a, _) in rec.segments.entries::<SegmentId>() {
        for seg in [b, a].into_iter().flatten() {
            nodes.entry(seg.a).or_insert(None);
            nodes.entry(seg.b).or_insert(None);
        }
    }
    let mut rings: Vec<([f32; 2], f32)> = Vec::new();
    for (n, before) in nodes {
        let Some(node) = world.roads.nodes.get(n) else {
            continue;
        };
        let now = world.traffic.junction_states.get(n).and_then(|j| j.ring);
        if let Some(r) = [now, before]
            .iter()
            .flatten()
            .map(|s| s.dims().reserve_r())
            .reduce(f32::max)
        {
            rings.push((node.pos, r));
        }
    }
    // (Their land is given back where the ring stood.)
    for (n, j) in world.traffic.junction_states.iter() {
        if let Some(size) = j.ring
            && !world.roads.nodes.contains_key(n)
            && let Some(g) = &j.ring_geom.0
        {
            rings.push((g.center, size.dims().reserve_r()));
        }
    }
    let mut held = Vec::new();
    let mut quads = Vec::new();
    for (p, r) in rings {
        let r = r + crate::blocks::REFRESH_REACH_M;
        let quad = [
            [p[0] - r, p[1] - r],
            [p[0] + r, p[1] - r],
            [p[0] + r, p[1] + r],
            [p[0] - r, p[1] + r],
        ];
        for c in crate::zoning::cells_in_quad(world, &quad) {
            held.push((c, world.zoning.cell(c).copied()));
        }
        quads.push(quad);
    }
    (held, quads)
}

/// Cells around the rings an undo set again that the record does not hold:
/// back to what they were before (`held`); cells made there since go again.
fn hold_land(
    world: &mut World,
    z: &ZoningChanges,
    keep: &std::collections::BTreeSet<CellRef>,
    held: Vec<(CellRef, Option<ZoneCell>)>,
    quads: &[[[f32; 2]; 4]],
) {
    world.zoning.index.0.clear();
    let recorded: std::collections::BTreeSet<CellRef> = z
        .lattices
        .iter()
        .flat_map(|lc| {
            lc.cells
                .iter()
                .map(|&((i, j), _, _)| CellRef::new(LatticeId(lc.id), i, j))
        })
        .collect();
    let free = |c: &CellRef| !recorded.contains(c) && !keep.contains(c);
    let mut was: BTreeMap<CellRef, Option<ZoneCell>> = held.into_iter().filter(|(c, _)| free(c)).collect();
    // Cells there now that were not before.
    for q in quads {
        for c in crate::zoning::cells_in_quad(world, q) {
            if free(&c) {
                was.entry(c).or_insert(None);
            }
        }
    }
    for (c, x) in was {
        let Some(l) = world.zoning.lattice_mut(c.lattice) else {
            continue;
        };
        match x {
            Some(mut x) => {
                // (A building the ring took down stays down.)
                if x.building.is_some_and(|b| !world.buildings.contains_key(b)) {
                    x.building = None;
                }
                l.cells.insert((c.i, c.j), x);
            }
            None => {
                l.cells.remove(&(c.i, c.j));
            }
        }
    }
}

fn put_back_zoning(world: &mut World, z: &ZoningChanges, keep: &std::collections::BTreeSet<CellRef>) {
    // (Lattices and cells come back as they were: the lattices' index is
    // made again.)
    world.zoning.index.0.clear();
    let zo = &mut world.zoning;
    if zo.lattices.len() < z.lattice_count[0] {
        zo.lattices.resize_with(z.lattice_count[0], || None);
    }
    for lc in &z.lattices {
        let k = lc.id as usize;
        if k >= zo.lattices.len() {
            zo.lattices.resize_with(k + 1, || None);
        }
        match &lc.head[0] {
            None => {
                // A lattice the action made: gone again (unless something
                // still stands on it).
                let busy = zo.lattices[k].as_ref().is_some_and(|l| {
                    l.cells
                        .iter()
                        .any(|(&(i, j), _)| keep.contains(&CellRef::new(LatticeId(lc.id), i, j)))
                });
                if !busy {
                    zo.lattices[k] = None;
                    continue;
                }
            }
            Some(h) => {
                let l = zo.lattices[k].get_or_insert_with(|| crate::Lattice::new(h.origin, h.u));
                l.origin = h.origin;
                l.u = h.u;
                l.strip = h.strip.clone();
            }
        }
        let Some(l) = zo.lattices[k].as_mut() else { continue };
        for &((i, j), before, _) in &lc.cells {
            if keep.contains(&CellRef::new(LatticeId(lc.id), i, j)) {
                continue;
            }
            match before {
                Some(x) => {
                    l.cells.insert((i, j), x);
                }
                None => {
                    l.cells.remove(&(i, j));
                }
            }
        }
    }
    while zo.lattices.len() > z.lattice_count[0].max(1) && zo.lattices.last().is_some_and(|l| l.is_none()) {
        zo.lattices.pop();
    }
    if !z.blocks.is_empty() {
        let mut groups: BTreeMap<SegmentId, Vec<Block>> = BTreeMap::new();
        for bl in std::mem::take(&mut zo.blocks) {
            groups.entry(bl.segment).or_default().push(bl);
        }
        for (s, before, _) in &z.blocks {
            if before.is_empty() {
                groups.remove(s);
            } else {
                groups.insert(*s, before.clone());
            }
        }
        zo.blocks = groups.into_values().flatten().collect();
    }
    for (s, before, _) in &z.built_for {
        match before {
            Some(v) => {
                zo.built_for.insert(*s, *v);
            }
            None => {
                zo.built_for.remove(s);
            }
        }
    }
    if z.face_lattices[0] != z.face_lattices[1] || z.band_links[0] != z.band_links[1] {
        zo.face_lattices = z.face_lattices[0].clone();
        zo.band_links = z.band_links[0].clone();
    }
}

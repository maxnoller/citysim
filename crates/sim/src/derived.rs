//! Data derived from the serialised state, rebuilt lazily when the state it
//! depends on changes (keyed by `world.versions`). Never serialised and
//! ignored by `World`'s `PartialEq`: everything here is a pure function of
//! the real state, so a loaded world rebuilds exactly the same thing and
//! the simulation stays deterministic across save/load.
//!
//! Note: code that mutates `world.roads` directly (instead of through
//! `World::apply`) must call `World::roads_edited` afterwards.

use std::collections::BTreeMap;
use std::fmt;

use crate::geom::Cell;
use crate::idmap::key_index;
use crate::path::PathScratch;
use crate::roads::{NodeId, RoadNetwork, SegmentId};
use crate::zoning::{CellRef, Zone, Zoning};
use crate::{CELL_SIZE, MapSize, balance};

/// A point on the road network: `from_a` metres along `segment` from its
/// `a` node.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Access {
    pub segment: SegmentId,
    pub from_a: f32,
}

type RoadsKey = (u64, usize, usize);

/// What a junction keeps of one of its segments: id, ends, kind, centre line.
type SegmentSig = (SegmentId, NodeId, NodeId, crate::RoadKind, crate::Curve);

/// An axis-aligned box `(lo, hi)`, metres.
pub(crate) type Box2 = ([f32; 2], [f32; 2]);

/// What one road edit changed: the segments made, changed (curve, kind) or
/// removed, the nodes at the ends of those that exist and of changed
/// rings, and the boxes of their old and new centre lines and rings.
#[derive(Debug, Clone, Default)]
pub(crate) struct RoadChange {
    /// `versions.roads` after the edit.
    pub(crate) version: u64,
    pub(crate) segments: std::collections::BTreeSet<SegmentId>,
    pub(crate) nodes: std::collections::BTreeSet<NodeId>,
    pub(crate) boxes: Vec<Box2>,
}

impl RoadChange {
    /// Does a box come within `m` of a changed piece?
    pub(crate) fn near(&self, lo: [f32; 2], hi: [f32; 2], m: f32) -> bool {
        self.boxes
            .iter()
            .any(|(blo, bhi)| lo[0] <= bhi[0] + m && hi[0] >= blo[0] - m && lo[1] <= bhi[1] + m && hi[1] >= blo[1] - m)
    }
}

/// Cells whose zone or usability is about to change (call just before
/// `zoning.zones_version` moves): growth's candidates look at these only,
/// while they have heard of every change since they were made.
pub(crate) fn note_zone_cells(world: &mut crate::World, cells: impl IntoIterator<Item = CellRef>) {
    let v = world.zoning.zones_version;
    let c = &mut world.cache;
    if c.cand_sync == Some(v) {
        c.cand_dirty.extend(cells);
        c.cand_sync = Some(v + 1);
    }
}

/// Points of green or public land for the fields (`fields::sources`).
pub(crate) type Statics = std::sync::Arc<Vec<crate::fields::Static>>;
/// The cells of squares (`walk::squares_now`).
pub(crate) type SquareCells = std::sync::Arc<Vec<crate::zoning::CellRef>>;

#[derive(Clone, Default)]
pub(crate) struct Derived {
    roads_key: Option<RoadsKey>,
    /// `(zoning.roads_version, roads key)` the connected-cell sets were
    /// built for.
    zoning_key: Option<(u64, RoadsKey)>,
    /// Cells of blocks whose road is connected to the entry, and their
    /// front rows (kept segment by segment: `connected`).
    pub(crate) conn: crate::connected::ConnectedLand,
    /// What changed the zone blocks since: `(zoning.roads_version before,
    /// after, segments whose blocks were made again)` (`blocks::sync`, undo).
    /// The connected land follows it where it chains on from
    /// `zoning_key`; otherwise it is counted again in full.
    pub(crate) block_log: Vec<(u64, u64, Vec<SegmentId>)>,
    /// Segments whose `a` node, kind or connection to the entry changed
    /// since the connected land last looked (`ensure_roads`).
    roads_dirty: Vec<SegmentId>,
    /// The map these indices are made for (the world's size).
    pub(crate) map: MapSize,
    /// Cell -> segments passing through it, in slot order: only cells with
    /// a road have a list (a road edit moves only the changed segments).
    pub(crate) cell_segs: std::collections::HashMap<u32, Vec<SegmentId>>,
    /// The cells each segment slot's 2 m samples fall in (sorted, without
    /// repeats), for the segment and curve they were taken from: a road
    /// edit samples only the segments it changed.
    pub(crate) seg_cells: Vec<Option<(SegmentId, crate::Curve, Vec<u32>)>>,
    /// By node slot: in the same connected piece of road as the entry.
    node_connected: Vec<bool>,
    /// By segment slot: its `a` node.
    seg_a: Vec<Option<NodeId>>,
    /// By segment slot: its kind.
    seg_kind: Vec<Option<crate::RoadKind>>,
    cand_key: Option<(u64, (u64, RoadsKey))>,
    /// Cells whose zone or usability changed since the candidates were made
    /// (`note_zone_cells`), while that record is in step: `cand_sync` is the
    /// `zoning.zones_version` it accounts for (another version: a change it
    /// did not hear of, and the lists are made afresh).
    pub(crate) cand_dirty: Vec<CellRef>,
    /// By segment slot: its id, ends, kind and centre line; by node slot:
    /// its id and place (as `ensure_roads` last saw them).
    seg_sig: Vec<Option<SegmentSig>>,
    node_sig: Vec<Option<(NodeId, [f32; 2])>>,
    /// Nodes whose junction may need building again since
    /// `traffic::sync_junctions` last looked (`None`: unknown, every one).
    pub(crate) junction_dirty: Option<Vec<NodeId>>,
    /// The roads with blocks by where their blocks lie (`blocks::BlockIx`).
    pub(crate) block_ix: crate::blocks::BlockIx,
    pub(crate) cand_sync: Option<u64>,
    /// Zoned front cells with road access to the entry, per zone (built or
    /// not: growth skips occupied ones when it picks).
    candidates: [Vec<CellRef>; 6],
    road_cells_key: Option<RoadsKey>,
    road_cells: u32,
    avenue_key: Option<RoadsKey>,
    avenue_cells: u32,
    pub path: PathScratch,
    /// Buildings by tile (`spatial::buildings`; cleared wherever a building
    /// is added, removed or changes its footprint).
    pub(crate) buildings_ix: crate::spatial::BuildingIndex,
    /// Segments with cars on them at the last `update_loads` (each once), and
    /// the road version it ran on; junctions with queues then, and their
    /// version; how many segments were jammed.
    pub(crate) loaded: Vec<SegmentId>,
    /// By segment slot: listed in `loaded`.
    pub(crate) loaded_mark: Vec<bool>,
    pub(crate) loaded_for: Option<u64>,
    pub(crate) queued: Vec<NodeId>,
    pub(crate) queued_for: Option<u64>,
    pub(crate) jammed: Option<(u64, u32)>,
    /// The buildings' counts and capacities (`stats::update`), and the
    /// buildings version they were counted at.
    pub(crate) building_sums: Option<(u64, crate::stats::BuildingSums)>,
    /// Road access of places (`traffic::resolve_cached`) at a roads version.
    pub(crate) access_memo: (u64, std::collections::HashMap<(u32, u32), Option<Access>>),
    /// Cells let go by buildings so far (`lots::claim`; counted here, not
    /// saved: only compared with itself).
    pub(crate) cells_freed: u64,
    /// Per zone: `cells_freed` when growth last went through the whole
    /// candidate list and found no free cell (forgotten with the list and
    /// on every edit).
    pub(crate) none_free: [Option<u64>; 6],
    /// What the last road edit changed (`blocks::sync`), for the cars to
    /// re-plan and the walkers to find their way again only near it.
    pub(crate) road_change: Option<RoadChange>,
    /// Junctions made into roundabouts (or back) since the last
    /// `blocks::sync`: node and the box of land the ring took or gave back.
    pub(crate) ring_changes: Vec<(NodeId, Box2)>,
    /// What changed where, for renderers (`changes`).
    pub(crate) changes: crate::changes::ChangeLog,
    /// What road edits touched, for state kept up to date where they did
    /// (`changes::touched_since`).
    pub(crate) touched: crate::changes::TouchLog,
    /// The fields' squares (for `zoning.zones_version`) and and
    /// pedestrian streets (for the roads and blocks): `fields::sources`.
    pub(crate) land_squares: Option<(u64, Statics)>,
    pub(crate) land_streets: Option<((u64, u64), Statics)>,
    /// The cells of squares for the walking network (`walk::squares_now`),
    /// for `(zoning.zones_version, zoning.roads_version)`.
    pub(crate) walk_squares: Option<((u64, u64), SquareCells)>,

    /// Stop lines per segment slot (`drive::build_setbacks`), for
    /// `traffic.junctions_version` `setbacks_key`.
    pub setbacks: Vec<[f32; 2]>,
    pub setbacks_key: Option<u64>,
    /// Turn pocket lengths per segment slot, `[travel a -> b (at b), b -> a
    /// (at a)]`, metres (0: none), built with `setbacks`
    /// (`junction::pocket_lengths`, short of tram islands:
    /// `transit::island_pockets`), for `(junctions_version,
    /// transit.version)` `pockets_key`.
    pub pockets: Vec<[f32; 2]>,
    pub pockets_key: Option<(u64, u64)>,
    /// Expected junction wait per segment slot and direction, for routing
    /// (`drive::build_route_delays`), for `(junctions_version,
    /// control_version)` `route_delay_key`.
    pub route_delay: Vec<[f32; 2]>,
    pub route_delay_key: Option<(u64, u64)>,
    /// Extra routing cost of each turn at a junction, by node slot: `deg x
    /// deg` seconds indexed by the positions of the segment arrived by and
    /// the one left by in `node.segments` (`drive::build_route_turns`),
    /// built with `route_delay`.
    pub route_turns: Vec<Vec<f32>>,
    /// The routing heuristic's bound for the roads, built with
    /// `route_delay`.
    pub(crate) route_bound: crate::path::Bound,
    /// What the route bound is made of (`path::Speeds`).
    pub(crate) route_speeds: crate::path::Speeds,
    /// Where the driving tables are in what road edits touched.
    pub(crate) tables_touch: crate::changes::TouchCursor,
    places_key: Option<(u64, usize)>,
    /// Buildings with homes, with a shop floor and that make goods, in slot
    /// order (the pools destinations are drawn from), for
    /// `versions.buildings`.
    pub homes: Vec<crate::BuildingId>,
    pub shops: Vec<crate::BuildingId>,
    pub factories: Vec<crate::BuildingId>,
    access_key: Option<(u64, usize)>,
    /// `Citizen::until_tick` by citizen slot (a compact copy for the
    /// decision buckets); rebuilt when `until_ok` is false.
    pub until: Vec<u64>,
    pub until_ok: bool,
    /// Distance (m) from each access tile to the nearest shop / leisure
    /// venue (`ACCESS_TILE` cells per tile side).
    access_shop: Vec<f32>,
    access_venue: Vec<f32>,
    /// Scratch for departures: segment slots this tick's departures start
    /// on (all false between ticks).
    pub depart_marks: Vec<bool>,
    /// The cars on lanes in last tick's lane order (`drive::Queues::of`
    /// starts from it: the sort then finds the order nearly made), and a
    /// mark per vehicle slot while it is built.
    pub car_order: Vec<crate::VehicleId>,
    pub car_marks: Vec<bool>,
    /// The driving step's per-lane tables, kept from tick to tick.
    pub(crate) lane_tables: crate::drive::LaneTables,
    /// Shops on a square or a pedestrian street (`day::choose`): per shop its
    /// shape and the answer, for the zones, roads and buildings versions.
    pub(crate) plazas: Plazas,
    /// The movement each vehicle (by slot) last left a junction box by:
    /// while its tail is still in the box its body follows that path
    /// (`drive::body_pose`, #28). A view: not saved, after a load the tail
    /// is straight along the lane until the next box.
    pub left_box: Vec<Option<(crate::VehicleId, NodeId, u16)>>,
    /// Debug counters: front cars at the stop line refused entry, by reason
    /// `[conflict in box, no room beyond, signal, yielding]`.
    pub denials: [u64; 4],
    /// Debug counters: junction entries by turn `[straight, right, left, u-turn]`.
    pub turns: [u64; 4],
    /// Car ticks held for people on zebras (diagnostics): entering at a
    /// signal, entering at a priority junction, in a box before the exit
    /// zebra, before a mid-block zebra (people on it), before a mid-block
    /// zebra (no room beyond).
    pub walk_holds: [u64; 8],
    /// Crossings a car stood waiting for this tick (front cars refused at
    /// their line), for `walk::tick`.
    pub walk_waits: Vec<u32>,
    /// Cars after this tick's driving, for `walk`: (segment slot, car) of
    /// cars on lanes, sorted; (node slot, car) of cars in boxes, sorted.
    pub walk_lanes: Vec<(u32, crate::VehicleId)>,
    pub walk_boxed: Vec<(u32, crate::VehicleId)>,
    /// Debug: denials per node slot, by reason (as `denials`).
    pub node_denials: Vec<[u32; 4]>,
    /// Debug: cars that gave up, `(tick, segment, forward, metres before the
    /// stop line, lane)`.
    pub gave_up: Vec<(u64, SegmentId, bool, f32, u8)>,
    /// Debug: last stop-line refusal reason per vehicle slot (255: none),
    /// and the reasons of the cars that gave up.
    pub last_denial: Vec<u8>,
    pub gave_up_reasons: [u32; 5],
    /// What each junction's state was last built from
    /// (`traffic::sync_junctions` rebuilds only those whose roads changed).
    pub junction_inputs: crate::side::SideTable<NodeId, crate::junction::JunctionInputs>,
    /// Roundabouts a road edit shrank or turned back into ordinary
    /// junctions, since `World::apply` last took them (its outcome lists
    /// them).
    pub ring_resizes: Vec<crate::command::RoundaboutChange>,
}

impl PartialEq for Derived {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl fmt::Debug for Derived {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Derived { .. }")
    }
}

fn cell_index(map: MapSize, c: Cell) -> Option<usize> {
    c.in_map(map).then(|| (c.y * map.cells() + c.x) as usize)
}

pub(crate) fn zone_index(z: Zone) -> usize {
    match z {
        Zone::Residential => 0,
        Zone::Commercial => 1,
        Zone::Industrial => 2,
        Zone::Mixed => 3,
        Zone::Houses => 4,
        Zone::Square => 5,
    }
}

impl Derived {
    fn roads_key(roads: &RoadNetwork, version: u64) -> RoadsKey {
        (version, roads.nodes.slot_count(), roads.segments.len())
    }

    /// Is node `n` on the same connected piece of road as the highway entry
    /// (as of the last `ensure_roads`)?
    pub(crate) fn node_reached(&self, n: NodeId) -> bool {
        self.node_connected.get(key_index(n)).copied().unwrap_or(false)
    }

    /// Rebuild the road index and connectivity if the road graph changed.
    pub fn ensure_roads(&mut self, roads: &RoadNetwork, version: u64) {
        let key = Self::roads_key(roads, version);
        if self.roads_key == Some(key) {
            return;
        }
        let first = self.roads_key.is_none();
        self.roads_key = Some(key);
        let map = self.map;
        // The nodes whose junction inputs may have changed: the ends (before
        // and after) of every segment slot whose ends, kind or curve
        // changed, and every node slot that changed (`None`: unknown, all).
        if first {
            self.junction_dirty = None;
        }
        {
            let n = roads.segments.slot_count();
            self.seg_sig.resize(n.max(self.seg_sig.len()), None);
            for k in 0..self.seg_sig.len() {
                let now = roads.segments.key_at(k).and_then(|s| {
                    let seg = roads.segments.get(s)?;
                    Some((s, seg.a, seg.b, seg.kind, seg.curve))
                });
                if self.seg_sig[k] != now {
                    if let Some(d) = &mut self.junction_dirty {
                        for x in [&self.seg_sig[k], &now].into_iter().flatten() {
                            d.extend([x.1, x.2]);
                        }
                    }
                    self.seg_sig[k] = now;
                }
            }
            let n = roads.nodes.slot_count();
            self.node_sig.resize(n.max(self.node_sig.len()), None);
            for k in 0..self.node_sig.len() {
                let now = roads
                    .nodes
                    .key_at(k)
                    .and_then(|id| Some((id, roads.nodes.get(id)?.pos)));
                if self.node_sig[k] != now {
                    if let Some(d) = &mut self.junction_dirty {
                        d.extend([&self.node_sig[k], &now].into_iter().flatten().map(|x| x.0));
                    }
                    self.node_sig[k] = now;
                }
            }
        }

        // Connectivity from the entry (BFS over nodes).
        let was_connected = std::mem::take(&mut self.node_connected);
        self.node_connected.clear();
        self.node_connected.resize(roads.nodes.slot_count(), false);
        if let Some(e) = roads.entry.filter(|&e| roads.nodes.contains_key(e)) {
            let mut stack: Vec<NodeId> = vec![e];
            self.node_connected[key_index(e)] = true;
            while let Some(n) = stack.pop() {
                for &s in &roads.nodes[n].segments {
                    let m = roads.segments[s].other(n);
                    if !self.node_connected[key_index(m)] {
                        self.node_connected[key_index(m)] = true;
                        stack.push(m);
                    }
                }
            }
        }

        // Cell index: sample each segment every 2 m (again only where its
        // curve changed); a changed segment leaves its old cells' lists and
        // joins its new ones at its slot's place.
        self.seg_cells.resize(roads.segments.slot_count(), None);
        for (k, cached) in self.seg_cells.iter_mut().enumerate() {
            let live = roads.segments.key_at(k).and_then(|s| Some((s, roads.segments.get(s)?)));
            if let (Some((id, seg)), Some((was, curve, _))) = (live, &*cached)
                && *was == id
                && *curve == seg.curve
            {
                continue;
            }
            if let Some((was, _, cells)) = cached.take() {
                for i in cells {
                    if let Some(v) = self.cell_segs.get_mut(&i) {
                        v.retain(|&x| x != was);
                        if v.is_empty() {
                            self.cell_segs.remove(&i);
                        }
                    }
                }
            }
            if let Some((id, seg)) = live {
                let steps = (seg.length / 2.0).ceil().max(1.0) as usize;
                let mut cells: Vec<u32> = (0..=steps)
                    .filter_map(|k| {
                        let p = seg.pose(seg.length * k as f32 / steps as f32, 0.0).pos;
                        cell_index(map, Cell::from_pos(p)).map(|i| i as u32)
                    })
                    .collect();
                cells.sort_unstable();
                cells.dedup();
                for &i in &cells {
                    let v = self.cell_segs.entry(i).or_default();
                    let at = v.partition_point(|&x| key_index(x) < k);
                    v.insert(at, id);
                }
                *cached = Some((id, seg.curve, cells));
            }
        }

        // What each segment slot's connected land depends on: noted where it
        // changed (`ensure_zoning` looks at those segments again).
        let was = |a: Option<NodeId>| a.is_some_and(|n| was_connected.get(key_index(n)).copied().unwrap_or(false));
        let n = roads.segments.slot_count();
        let old_a = std::mem::take(&mut self.seg_a);
        let old_kind = std::mem::take(&mut self.seg_kind);
        self.seg_a.resize(n, None);
        self.seg_kind.resize(n, None);
        for (s, seg) in roads.segments.iter() {
            self.seg_a[key_index(s)] = Some(seg.a);
            self.seg_kind[key_index(s)] = Some(seg.kind);
        }
        for k in 0..n.max(old_a.len()) {
            let (a0, a1) = (old_a.get(k).copied().flatten(), self.seg_a.get(k).copied().flatten());
            let (k0, k1) = (
                old_kind.get(k).copied().flatten(),
                self.seg_kind.get(k).copied().flatten(),
            );
            if a0 != a1 || k0 != k1 || was(a0) != a1.is_some_and(|x| self.node_connected(x)) {
                // (A segment gone: its blocks went too, which the block log
                // says.)
                if let Some(s) = roads.segments.key_at(k) {
                    self.roads_dirty.push(s);
                }
            }
        }
    }

    /// The nodes at `p` (`geom::same_pos`), in order, through the cell
    /// index (`None` near or off the map's edge: not indexed there).
    /// Requires `ensure_roads`.
    pub(crate) fn nodes_at(&self, roads: &RoadNetwork, p: [f32; 2]) -> Option<Vec<NodeId>> {
        let c = Cell::from_pos(p);
        // (A cell on the map: its neighbours' coordinates are in range.)
        cell_index(self.map, c)?;
        let mut out = Vec::new();
        for y in c.y - 1..=c.y + 1 {
            for x in c.x - 1..=c.x + 1 {
                let cell = Cell::new(x, y);
                cell_index(self.map, cell)?;
                for &s in self.segments_in(cell) {
                    let Some(seg) = roads.segments.get(s) else { continue };
                    for n in [seg.a, seg.b] {
                        if roads.nodes.get(n).is_some_and(|x| crate::geom::same_pos(x.pos, p)) {
                            out.push(n);
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// Segments passing through cell `c`. Requires `ensure_roads`.
    pub fn segments_in(&self, c: Cell) -> &[SegmentId] {
        match cell_index(self.map, c) {
            Some(i) => self.cell_segs.get(&(i as u32)).map_or(&[], Vec::as_slice),
            None => &[],
        }
    }

    pub fn node_connected(&self, n: NodeId) -> bool {
        self.node_connected.get(key_index(n)).copied().unwrap_or(false)
    }

    /// Nearest point on the road network to `pos` within
    /// `balance::ACCESS_SEARCH_CELLS`, preferring roads connected to the
    /// entry. Requires `ensure_roads`.
    pub fn access_near(&self, roads: &RoadNetwork, pos: [f32; 2]) -> Option<Access> {
        // Nothing to find far off the map (a damaged save's positions).
        let m = self.map.size_m() * 2.0;
        if !pos.iter().all(|v| v.is_finite() && (-m..=m).contains(v)) {
            return None;
        }
        let c = Cell::from_pos(pos);
        let r = balance::ACCESS_SEARCH_CELLS;
        // A segment is listed in every cell it passes: each one once (the
        // nearest point on a curve is the costly part), marked by slot. The
        // ranking below is a total order, so the order of the search does not
        // matter.
        let mut seen = vec![0u64; roads.segments.slot_count().div_ceil(64)];
        let reach = (r as f32 + 0.5) * CELL_SIZE;
        let mut best: Option<(u8, f32, usize, Access)> = None;
        for y in c.y - r..=c.y + r {
            for x in c.x - r..=c.x + r {
                for &s in self.segments_in(Cell::new(x, y)) {
                    let k = key_index(s);
                    if k / 64 >= seen.len() {
                        seen.resize(k / 64 + 1, 0);
                    }
                    if seen[k / 64] & (1 << (k % 64)) != 0 {
                        continue;
                    }
                    seen[k / 64] |= 1 << (k % 64);
                    let Some(seg) = roads.segments.get(s) else { continue };
                    // Too far by its bounding box: skip the exact search.
                    let (lo, hi) = seg.curve.bounds();
                    if pos[0] < lo[0] - reach
                        || pos[0] > hi[0] + reach
                        || pos[1] < lo[1] - reach
                        || pos[1] > hi[1] + reach
                    {
                        continue;
                    }
                    let (from_a, d, _) = seg.nearest(pos);
                    if d > reach {
                        continue;
                    }
                    // Rank: connected first, then nearer, then lower slot.
                    let rank = (u8::from(!self.node_connected(seg.a)), d, k);
                    let better = match &best {
                        None => true,
                        Some((bc, bd, bi, _)) => (rank.0, rank.1, rank.2) < (*bc, *bd, *bi),
                    };
                    if better {
                        best = Some((rank.0, d, rank.2, Access { segment: s, from_a }));
                    }
                }
            }
        }
        best.map(|b| b.3)
    }

    /// Rebuild the connected-cell sets if the blocks or the road
    /// connectivity changed. Requires `ensure_roads`.
    /// Forget the zoning lists (the blocks were made again without a road
    /// edit: an older save's zoning renewed on load).
    pub(crate) fn forget_zoning(&mut self) {
        self.block_ix.forget();
        self.zoning_key = None;
        self.cand_key = None;
        self.none_free = [None; 6];
    }

    pub fn ensure_zoning(&mut self, zoning: &Zoning) {
        let key = (zoning.roads_version, self.roads_key.unwrap_or_default());
        if self.zoning_key == Some(key) {
            return;
        }
        // The block changes since, if they chain on from what is counted.
        let mut dirty: Option<Vec<SegmentId>> = None;
        if let Some((mut v, _)) = self.zoning_key {
            let mut segs = std::mem::take(&mut self.roads_dirty);
            let mut ok = true;
            for (from, to, s) in &self.block_log {
                if *from != v {
                    ok = false;
                    break;
                }
                segs.extend(s.iter().copied());
                v = *to;
            }
            if ok && v == zoning.roads_version {
                segs.sort_unstable();
                segs.dedup();
                dirty = Some(segs);
            }
        }
        self.block_log.clear();
        self.roads_dirty.clear();
        self.zoning_key = Some(key);
        // (Counted for another map: everything again.)
        let dirty = dirty.filter(|_| self.conn.map() == self.map);
        match dirty {
            Some(segs) => {
                for s in segs {
                    let now = self.contribution(zoning, s);
                    self.conn.set(s, now);
                }
            }
            None => {
                self.conn.clear(self.map);
                let mut by_seg: BTreeMap<SegmentId, Vec<crate::zoning::Block>> = BTreeMap::new();
                for b in &zoning.blocks {
                    by_seg.entry(b.segment).or_default().push(b.clone());
                }
                for (s, blocks) in by_seg {
                    let now = self.node_connected_seg(s).then(|| crate::connected::Contribution {
                        kind: self.seg_kind.get(key_index(s)).copied().flatten(),
                        blocks,
                    });
                    self.conn.set(s, now);
                }
            }
        }
    }

    /// What segment `s` counts in now: its blocks (the zoning keeps them in
    /// segment order), if it is connected.
    fn contribution(&self, zoning: &Zoning, s: SegmentId) -> Option<crate::connected::Contribution> {
        if !self.node_connected_seg(s) {
            return None;
        }
        let lo = zoning.blocks.partition_point(|b| b.segment < s);
        let hi = lo + zoning.blocks[lo..].iter().take_while(|b| b.segment == s).count();
        Some(crate::connected::Contribution {
            kind: self.seg_kind.get(key_index(s)).copied().flatten(),
            blocks: zoning.blocks[lo..hi].to_vec(),
        })
    }

    /// The connected land counted again from nothing, against what is kept
    /// (tests: `World::check_derived`).
    pub(crate) fn check_zoning(&self, zoning: &Zoning) -> Result<(), String> {
        if self.zoning_key.is_none_or(|k| k.0 != zoning.roads_version) {
            return Ok(());
        }
        if !zoning.blocks.is_sorted_by_key(|b| b.segment) {
            return Err("zone blocks are not in segment order".into());
        }
        let mut fresh = self.clone();
        fresh.zoning_key = None;
        fresh.ensure_zoning(zoning);
        self.conn.same_as(&fresh.conn)
    }

    fn node_connected_seg(&self, s: SegmentId) -> bool {
        self.seg_a
            .get(key_index(s))
            .copied()
            .flatten()
            .is_some_and(|n| self.node_connected(n))
    }

    /// Is cell `c` in a block whose road is connected to the entry?
    /// Requires `ensure_zoning`.
    pub fn cell_connected(&self, c: CellRef) -> bool {
        self.conn.cell(c)
    }

    /// Is `c` in the front row of such a block on side `f`?
    pub fn front_connected(&self, c: CellRef, f: crate::Facing) -> bool {
        self.conn.front(c, f as u8).is_some()
    }

    /// Does the connected road in front of `c` on side `f` let zone `z`
    /// grow (`RoadKind::grows`)?
    pub fn front_grows(&self, c: CellRef, f: crate::Facing, z: Zone) -> bool {
        self.conn.front(c, f as u8).is_some_and(|m| m & 1 << zone_index(z) != 0)
    }

    /// Growth candidates for zone `z`: usable front cells of zone `z` of
    /// blocks whose road is connected to the entry, free or not (rebuilt
    /// only when zones, blocks or connectivity change). Requires
    /// `ensure_zoning`.
    pub fn candidates(&mut self, zoning: &Zoning, z: Zone) -> &[CellRef] {
        let key = (zoning.zones_version, self.zoning_key.unwrap_or_default());
        if self.cand_key != Some(key) {
            let _p = crate::prof::span("growth.candidates");
            let local = self.cand_key.is_some() && self.cand_sync == Some(zoning.zones_version) && !self.conn.all_dirty;
            self.cand_key = Some(key);
            self.none_free = [None; 6];
            let mut dirty = std::mem::take(&mut self.cand_dirty);
            dirty.append(&mut self.conn.dirty);
            self.conn.all_dirty = false;
            self.cand_sync = Some(zoning.zones_version);
            if local {
                // Only the cells that changed: each in the list of its zone if
                // it is a candidate now, out of every list if not (the lists
                // stay in cell order, as made afresh).
                dirty.sort_unstable();
                dirty.dedup();
                for c in dirty {
                    let now = self.conn.front_zones(c).and_then(|zones| {
                        let x = zoning.cell(c)?;
                        let zone = x.zone.filter(|&z| x.usable() && zones & 1 << zone_index(z) != 0)?;
                        Some(zone_index(zone))
                    });
                    for (zi, v) in self.candidates.iter_mut().enumerate() {
                        match (v.binary_search(&c), now == Some(zi)) {
                            (Ok(at), false) => {
                                v.remove(at);
                            }
                            (Err(at), true) => v.insert(at, c),
                            _ => {}
                        }
                    }
                }
                return &self.candidates[zone_index(z)];
            }
            for v in &mut self.candidates {
                v.clear();
            }
            // A cell fronting several roads counts once, if any of them lets
            // its zone grow.
            let mut fronts = self.conn.fronts().peekable();
            while let Some((c, _, mut zones)) = fronts.next() {
                while let Some(&(d, _, m)) = fronts.peek() {
                    if d != c {
                        break;
                    }
                    zones |= m;
                    fronts.next();
                }
                if let Some(x) = zoning.cell(c)
                    && x.usable()
                    && let Some(zone) = x.zone
                    && zones & 1 << zone_index(zone) != 0
                {
                    self.candidates[zone_index(zone)].push(c);
                }
            }
        }
        &self.candidates[zone_index(z)]
    }

    /// The candidate lists as kept against lists made afresh (tests).
    pub(crate) fn check_candidates(&self, zoning: &Zoning) -> Result<(), String> {
        let key = (zoning.zones_version, self.zoning_key.unwrap_or_default());
        if self.cand_key != Some(key) {
            return Ok(());
        }
        let mut fresh = self.clone();
        fresh.cand_key = None;
        for z in Zone::ALL {
            if fresh.candidates(zoning, z) != self.candidates_built(z) {
                return Err(format!("growth candidates of {z:?} differ from lists made afresh"));
            }
        }
        Ok(())
    }

    /// The candidate list of zone `z` as last built by [`Self::candidates`].
    pub fn candidates_built(&self, z: Zone) -> &[CellRef] {
        &self.candidates[zone_index(z)]
    }

    /// Cell-to-cell pieces of avenue (cached per road version).
    pub fn avenue_cells(&mut self, roads: &RoadNetwork, version: u64) -> u32 {
        let key = Self::roads_key(roads, version);
        if self.avenue_key != Some(key) {
            self.avenue_key = Some(key);
            let m: f64 = roads
                .segments
                .values()
                .filter(|s| s.kind == crate::RoadKind::Avenue)
                .map(|s| s.length as f64)
                .sum();
            self.avenue_cells = (m / CELL_SIZE as f64).round() as u32;
        }
        self.avenue_cells
    }

    /// Lists of homes, shops and factories (cached per buildings version).
    pub fn ensure_places(&mut self, buildings: &crate::IdMap<crate::BuildingId, crate::Building>, version: u64) {
        let key = (version, buildings.len());
        if self.places_key == Some(key) {
            return;
        }
        self.places_key = Some(key);
        self.homes.clear();
        self.shops.clear();
        self.factories.clear();
        for (id, b) in buildings.iter() {
            if b.has_homes() {
                self.homes.push(id);
            }
            if b.has_customers() {
                self.shops.push(id);
            }
            if b.makes_goods() {
                self.factories.push(id);
            }
        }
    }

    /// Distance fields to the nearest shop and leisure venue (any
    /// commercial building; venues of level 1 count as farther), on tiles of
    /// `ACCESS_TILE` cells, by a two-pass chamfer transform (cached per
    /// buildings version).
    pub fn ensure_access(&mut self, buildings: &crate::IdMap<crate::BuildingId, crate::Building>, version: u64) {
        let key = (version, buildings.len());
        if self.access_key == Some(key) {
            return;
        }
        self.access_key = Some(key);
        let tiles = access_tiles(self.map);
        let n = tiles * tiles;
        let tile_m = (ACCESS_TILE as f32) * CELL_SIZE;
        const FAR: f32 = 1.0e7;
        self.access_shop.clear();
        self.access_shop.resize(n, FAR);
        self.access_venue.clear();
        self.access_venue.resize(n, FAR);
        for b in buildings.values() {
            if !b.has_customers() {
                continue;
            }
            let c = Cell::from_pos(rect_center(b.footprint));
            let (tx, ty) = (c.x / ACCESS_TILE, c.y / ACCESS_TILE);
            if !(0..tiles as i32).contains(&tx) || !(0..tiles as i32).contains(&ty) {
                continue;
            }
            let i = ty as usize * tiles + tx as usize;
            self.access_shop[i] = 0.0;
            let venue = if b.level >= 2 {
                0.0
            } else {
                balance::ACCESS_SMALL_VENUE_M
            };
            self.access_venue[i] = self.access_venue[i].min(venue);
        }
        for f in [&mut self.access_shop, &mut self.access_venue] {
            chamfer(f, tiles, tile_m);
        }
    }

    /// Distances (m) from a footprint to the nearest shop and venue.
    /// Requires `ensure_access`; far away when unknown.
    pub fn access_at(&self, r: Option<crate::Footprint>) -> (f32, f32) {
        let Some(r) = r else { return (1.0e7, 1.0e7) };
        let c = Cell::from_pos(r.center);
        let (tx, ty) = (c.x / ACCESS_TILE, c.y / ACCESS_TILE);
        let tiles = access_tiles(self.map);
        if !(0..tiles as i32).contains(&tx) || !(0..tiles as i32).contains(&ty) {
            return (1.0e7, 1.0e7);
        }
        let i = ty as usize * tiles + tx as usize;
        (
            self.access_shop.get(i).copied().unwrap_or(1.0e7),
            self.access_venue.get(i).copied().unwrap_or(1.0e7),
        )
    }

    /// Road length in cells (metres / `CELL_SIZE`, rounded; cached per
    /// road version).
    pub fn road_cells(&mut self, roads: &RoadNetwork, version: u64) -> u32 {
        let key = Self::roads_key(roads, version);
        if self.road_cells_key != Some(key) {
            self.road_cells_key = Some(key);
            let m: f64 = roads.segments.values().map(|s| s.length as f64).sum();
            self.road_cells = (m / CELL_SIZE as f64).round() as u32;
        }
        self.road_cells
    }
}

/// Cells per side of an access tile.
const ACCESS_TILE: i32 = 4;
/// Access tiles per side of a map.
fn access_tiles(map: MapSize) -> usize {
    (map.cells() / ACCESS_TILE) as usize
}

/// Two-pass chamfer distance transform (3-4 weights scaled to metres) over
/// a square grid of `n` tiles of `tile_m` metres, in place.
fn chamfer(f: &mut [f32], n: usize, tile_m: f32) {
    let (a, d) = (tile_m, tile_m * std::f32::consts::SQRT_2);
    let ix = |x: usize, y: usize| y * n + x;
    for y in 0..n {
        for x in 0..n {
            let mut v = f[ix(x, y)];
            if x > 0 {
                v = v.min(f[ix(x - 1, y)] + a);
            }
            if y > 0 {
                v = v.min(f[ix(x, y - 1)] + a);
                if x > 0 {
                    v = v.min(f[ix(x - 1, y - 1)] + d);
                }
                if x + 1 < n {
                    v = v.min(f[ix(x + 1, y - 1)] + d);
                }
            }
            f[ix(x, y)] = v;
        }
    }
    for y in (0..n).rev() {
        for x in (0..n).rev() {
            let mut v = f[ix(x, y)];
            if x + 1 < n {
                v = v.min(f[ix(x + 1, y)] + a);
            }
            if y + 1 < n {
                v = v.min(f[ix(x, y + 1)] + a);
                if x + 1 < n {
                    v = v.min(f[ix(x + 1, y + 1)] + d);
                }
                if x > 0 {
                    v = v.min(f[ix(x - 1, y + 1)] + d);
                }
            }
            f[ix(x, y)] = v;
        }
    }
}

/// Centre of a footprint in sim metres.
pub fn rect_center(f: crate::Footprint) -> [f32; 2] {
    f.center
}

/// Point of an access on the road, metres.
pub fn access_pos(roads: &RoadNetwork, a: Access) -> Option<[f32; 2]> {
    let seg = roads.segments.get(a.segment)?;
    Some(seg.pose(a.from_a.clamp(0.0, seg.length), 0.0).pos)
}

/// `Derived::plazas`.
#[derive(Clone, Default)]
pub(crate) struct Plazas {
    pub(crate) key: Option<((u64, u64), u64)>,
    pub(crate) table: crate::side::SideTable<crate::BuildingId, ([u32; 5], bool)>,
}

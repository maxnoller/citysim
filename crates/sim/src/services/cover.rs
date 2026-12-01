//! How far each station's vehicles reach in time: fire, police and
//! ambulances (`Reach::Response`).
//!
//! A station's reach is the road travel time from its drive to every junction
//! within `COVER_SEARCH_S`: each road at its speed limit times
//! `SIREN_SPEED_FACTOR`, `COVER_NODE_S` a junction passed. What a vehicle
//! really takes through traffic is measured on every run (`fleet`) and kept
//! per station as its slowdown (`StationLog::slowdown`, saved); a response
//! estimate is the free-flow time times it, plus `TURNOUT_S`. So a jammed
//! town's stations cover less: response time is measured, not assumed.
//!
//! Derived, never saved: the free-flow reach is a function of the roads and
//! the station alone. It is worked out when a station is placed, and again
//! for the stations whose reach a road edit touched (the change log's areas;
//! all of them when the log cannot say, as after a load: the same answer).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::{Facility, Service};
use crate::changes::{ChangeCursor, Dirty};
use crate::idmap::key_index;
use crate::roads::{NodeId, SegmentId};
use crate::{BuildingId, World, balance};

/// One station's reach.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct StationReach {
    pub(crate) service: Option<Service>,
    /// Its drive's road point: segment and metres from its `a` end.
    pub(crate) link: Option<(SegmentId, f32)>,
    /// Free-flow seconds to each junction reached, sorted by node.
    pub(crate) nodes: Vec<(NodeId, f32)>,
    /// The same by node slot (infinite where not reached): the lookup the
    /// rules make for every building they ask about.
    pub(crate) by_slot: Vec<f32>,
    /// The box of everything reached (a road edit outside it cannot change
    /// the reach).
    pub(crate) lo: [f32; 2],
    pub(crate) hi: [f32; 2],
    /// Which computation made it (`Cover::computed` then): what depends on
    /// it sees whether it was worked out again.
    pub(crate) stamp: u64,
}

impl StationReach {
    fn secs_to_node(&self, n: NodeId) -> Option<f32> {
        // (A slot reused by a new node since is never reached: the edit
        // that took the old one away touched the reach and redid it.)
        self.by_slot.get(key_index(n)).copied().filter(|t| t.is_finite())
    }
}

/// Every station's reach (`world.services.civic.cover`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Cover {
    built: bool,
    roads_version: u64,
    buildings_version: u64,
    cursor: ChangeCursor,
    /// The stations it was worked out for.
    placed: Vec<(BuildingId, Facility)>,
    pub(crate) stations: BTreeMap<BuildingId, StationReach>,
    /// Reaches worked out (tests: a road edit redoes only what it touched).
    computed: u64,
    /// Where the roads changed since the school grid last looked, or
    /// everywhere (`roads_all`).
    road_areas: Vec<crate::changes::Area>,
    roads_all: bool,
}

/// How many station reaches were worked out so far (tests).
#[doc(hidden)]
pub fn computations(world: &World) -> u64 {
    world.services.civic.cover.computed
}

/// Seconds a vehicle takes along `seg` with its lights on (free flow).
fn road_s(world: &World, seg: SegmentId) -> f32 {
    world.roads.segments.get(seg).map_or(f32::INFINITY, |s| {
        s.length / (s.speed_limit.max(2.0) * balance::SIREN_SPEED_FACTOR)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Secs(f32);
impl Eq for Secs {}
impl PartialOrd for Secs {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Secs {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

/// Work out one station's reach from its building's drive.
fn reach_of(world: &World, id: BuildingId, service: Service) -> StationReach {
    let mut r = StationReach {
        service: Some(service),
        ..Default::default()
    };
    let Some(b) = world.buildings.get(id) else { return r };
    let p = super::drive_point(b);
    r.lo = p;
    r.hi = p;
    let Some(a) = world.cache.access_near(&world.roads, p) else {
        return r;
    };
    let Some(seg) = world.roads.segments.get(a.segment) else {
        return r;
    };
    r.link = Some((a.segment, a.from_a));
    let per_m = road_s(world, a.segment) / seg.length.max(0.1);
    let mut best: BTreeMap<NodeId, f32> = BTreeMap::new();
    let mut heap = BinaryHeap::new();
    for (n, m) in [(seg.a, a.from_a), (seg.b, seg.length - a.from_a)] {
        let t = m.max(0.0) * per_m;
        if best.get(&n).is_none_or(|&x| t < x) {
            best.insert(n, t);
            heap.push(Reverse((Secs(t), key_index(n), n)));
        }
    }
    let grow = |lo: &mut [f32; 2], hi: &mut [f32; 2], q: [f32; 2]| {
        lo[0] = lo[0].min(q[0]);
        lo[1] = lo[1].min(q[1]);
        hi[0] = hi[0].max(q[0]);
        hi[1] = hi[1].max(q[1]);
    };
    while let Some(Reverse((Secs(t), _, n))) = heap.pop() {
        if best.get(&n).is_some_and(|&x| t > x) {
            continue;
        }
        let Some(node) = world.roads.nodes.get(n) else { continue };
        grow(&mut r.lo, &mut r.hi, node.pos);
        if t > balance::COVER_SEARCH_S {
            continue;
        }
        for &s in &node.segments {
            let Some(sg) = world.roads.segments.get(s) else {
                continue;
            };
            let o = if sg.a == n { sg.b } else { sg.a };
            if let Some(on) = world.roads.nodes.get(o) {
                grow(&mut r.lo, &mut r.hi, on.pos);
            }
            let nt = t + road_s(world, s) + balance::COVER_NODE_S;
            if best.get(&o).is_none_or(|&x| nt < x) {
                best.insert(o, nt);
                heap.push(Reverse((Secs(nt), key_index(o), o)));
            }
        }
    }
    r.nodes = best.into_iter().collect();
    r.by_slot = vec![f32::INFINITY; world.roads.nodes.slot_count()];
    for &(n, t) in &r.nodes {
        r.by_slot[key_index(n)] = t;
    }
    r
}

/// The stations among the placed buildings.
fn station_list(world: &World) -> Vec<(BuildingId, Facility)> {
    world
        .buildings
        .iter()
        .filter_map(|(id, b)| b.placed.map(|p| (id, p.facility)))
        .filter(|(_, f)| f.emergency().is_some() || f.is_depot() || f.school_level().is_some())
        .collect()
}

fn overlaps(r: &StationReach, a: &crate::changes::Area) -> bool {
    const PAD: f32 = 16.0;
    !(a.1[0] < r.lo[0] - PAD || a.0[0] > r.hi[0] + PAD || a.1[1] < r.lo[1] - PAD || a.0[1] > r.hi[1] + PAD)
}

/// Every station's reach up to date for these roads and stations.
pub(crate) fn ensure(world: &mut World) {
    let rv = world.versions.roads;
    let bv = world.versions.buildings;
    let c = &world.services.civic.cover;
    if c.built && c.roads_version == rv && c.buildings_version == bv {
        return;
    }
    let list = station_list(world);
    if c.built && c.roads_version == rv && c.placed == list {
        world.services.civic.cover.buildings_version = bv;
        return;
    }
    let _p = crate::prof::span("services.cover");
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    let mut cover = std::mem::take(&mut world.services.civic.cover);
    let mut redo: Vec<BuildingId> = Vec::new();
    if !cover.built || cover.roads_version != rv {
        let [roads, _, _] = world.changes_since(&mut cover.cursor);
        match (cover.built, roads) {
            (true, Dirty::Clean) => {}
            (true, Dirty::Areas(areas)) => {
                for (&id, r) in &cover.stations {
                    if areas.iter().any(|a| overlaps(r, a)) {
                        redo.push(id);
                    }
                }
                // (The school grid redoes the cells round them.)
                cover.road_areas.extend(areas);
            }
            _ => {
                redo.extend(cover.stations.keys().copied());
                cover.roads_all = true;
            }
        }
    }
    cover.stations.retain(|id, _| list.iter().any(|x| x.0 == *id));
    for &(id, f) in &list {
        if !cover.stations.contains_key(&id) || redo.contains(&id) {
            let s = f.emergency().unwrap_or(if f.is_depot() {
                Service::Waste
            } else {
                Service::Education
            });
            cover.computed += 1;
            let mut r = reach_of(world, id, s);
            r.stamp = cover.computed;
            cover.stations.insert(id, r);
        }
    }
    cover.built = true;
    cover.roads_version = rv;
    cover.buildings_version = bv;
    cover.placed = list;
    world.services.civic.cover = cover;
}

/// Free-flow seconds from a station to road point `(segment, from_a)`.
fn secs_to(world: &World, r: &StationReach, to: (SegmentId, f32)) -> Option<f32> {
    let seg = world.roads.segments.get(to.0)?;
    let per_m = road_s(world, to.0) / seg.length.max(0.1);
    let mut best = f32::INFINITY;
    if let Some((s, m)) = r.link
        && s == to.0
    {
        best = (m - to.1).abs() * per_m;
    }
    for (n, m) in [(seg.a, to.1), (seg.b, seg.length - to.1)] {
        if let Some(t) = r.secs_to_node(n) {
            best = best.min(t + balance::COVER_NODE_S + m.max(0.0) * per_m);
        }
    }
    best.is_finite().then_some(best)
}

/// The road point vehicles stop at for building `b`.
pub(crate) fn target_point(world: &World, b: BuildingId) -> Option<(SegmentId, f32)> {
    let bb = world.buildings.get(b)?;
    let at = super::drive_point(bb);
    // (The networks' road connections, when they are worked out for these
    // roads: the same answer as the search, without it.)
    if let Some(l) = world.services.net.fresh_link(world.versions.roads, b, at) {
        return Some(l);
    }
    let a = world.cache.access_near(&world.roads, at)?;
    Some((a.segment, a.from_a))
}

/// Estimated response from station `st` to road point `to`, seconds
/// (free flow times its measured slowdown, plus the turnout).
pub(crate) fn response_from(world: &World, st: BuildingId, to: (SegmentId, f32)) -> Option<f32> {
    let r = world.services.civic.cover.stations.get(&st)?;
    let t = secs_to(world, r, to)?;
    let slow = world
        .services
        .civic
        .stations
        .get(&st)
        .map_or(balance::COVER_SLOWDOWN_START, |l| l.slowdown);
    Some(t * slow + balance::TURNOUT_S)
}

/// The best estimated response of service `s` to road point `to`, and the
/// station it comes from (any station, busy or not). Call [`ensure`] first.
pub(crate) fn best_response(world: &World, s: Service, to: (SegmentId, f32)) -> Option<(f32, BuildingId)> {
    let mut best: Option<(f32, BuildingId)> = None;
    for (&id, r) in &world.services.civic.cover.stations {
        if r.service != Some(s) {
            continue;
        }
        if let Some(t) = response_from(world, id, to)
            && best.is_none_or(|b| t < b.0)
        {
            best = Some((t, id));
        }
    }
    best
}

/// The reach in seconds that counts as covered for service `s`.
pub fn cover_s(s: Service) -> f32 {
    match s.reach() {
        super::Reach::Response(t) => t,
        _ => 0.0,
    }
}

/// Estimated response of service `s` to building `b`, seconds (`None`:
/// no station reaches it). Reads the reach as last worked out (the step
/// keeps it up to date).
pub fn response_to(world: &World, s: Service, b: BuildingId) -> Option<f32> {
    let to = target_point(world, b)?;
    best_response(world, s, to).map(|x| x.0)
}

/// Is building `b` within the cover of service `s` (a station reaches it in
/// time)?
pub fn covered(world: &World, s: Service, b: BuildingId) -> bool {
    response_to(world, s, b).is_some_and(|t| t <= cover_s(s))
}

/// For the maps: the estimated response of service `s` at each end of road
/// `segment` (`None` where no station reaches).
pub fn segment_response(world: &World, s: Service, segment: SegmentId) -> [Option<f32>; 2] {
    let Some(seg) = world.roads.segments.get(segment) else {
        return [None, None];
    };
    [(segment, 0.0), (segment, seg.length)].map(|p| best_response(world, s, p).map(|x| x.0))
}

/// The stations of service `s` and how many junctions each reaches within
/// its cover: for tests and the facility panel.
pub fn reach_count(world: &World, b: BuildingId) -> u32 {
    let Some(r) = world.services.civic.cover.stations.get(&b) else {
        return 0;
    };
    let Some(s) = r.service else { return 0 };
    let slow = world
        .services
        .civic
        .stations
        .get(&b)
        .map_or(balance::COVER_SLOWDOWN_START, |l| l.slowdown);
    r.nodes
        .iter()
        .filter(|x| x.1 * slow + balance::TURNOUT_S <= cover_s(s))
        .count() as u32
}

/// The land-value grid of school catchments: per 64 m cell, 0.5 for each of
/// a primary and a secondary school whose catchment takes the cell's
/// nearest road point (`land::Hooks::schools`). Worked out again only when
/// the roads or the schools change (a pure function of them).
#[derive(Debug, Clone, Default)]
pub(crate) struct SchoolGrid {
    key: Option<Vec<(BuildingId, u64)>>,
    pub(crate) cells: Vec<f32>,
}

/// Cells per side of the school grid.
fn school_side() -> i32 {
    libm::ceilf(crate::MAP_SIZE_M / balance::CRIME_CELL_M) as i32 + 1
}

/// The school grid up to date (after `ensure`).
pub(crate) fn ensure_school_grid(world: &mut World) {
    // (Keyed on the schools and their reaches: a road edit that touched no
    // school's reach leaves the grid as it is.)
    let key: Vec<(BuildingId, u64)> = world
        .services
        .civic
        .cover
        .stations
        .iter()
        .filter(|(_, r)| r.service == Some(Service::Education))
        .map(|(&id, r)| (id, r.stamp))
        .collect();
    let areas = std::mem::take(&mut world.services.civic.cover.road_areas);
    let all_roads = std::mem::take(&mut world.services.civic.cover.roads_all);
    let n = school_side();
    let same = world.services.civic.school_grid.key.as_ref() == Some(&key);
    if same && !all_roads && (areas.is_empty() || key.is_empty()) {
        return;
    }
    // Same schools, same reaches: only the cells near where the roads
    // changed (a cell's nearest road may have changed) are worked out again.
    let only: Option<Vec<crate::changes::Area>> = (same && !all_roads).then_some(areas);
    let mut cells = if only.is_some() {
        std::mem::take(&mut world.services.civic.school_grid.cells)
    } else {
        Vec::new()
    };
    if !key.is_empty() {
        if cells.len() != (n * n) as usize {
            cells = vec![0.0f32; (n * n) as usize];
        }
        // (A cell's nearest road is found within the access search: pad by
        // it and a cell.)
        let pad = (crate::balance::ACCESS_SEARCH_CELLS as f32 + 1.0) * crate::CELL_SIZE + balance::CRIME_CELL_M;
        let touched = |x: i32, y: i32| {
            only.as_ref().is_none_or(|areas| {
                let (lo, hi) = (
                    [x as f32 * balance::CRIME_CELL_M, y as f32 * balance::CRIME_CELL_M],
                    [
                        (x + 1) as f32 * balance::CRIME_CELL_M,
                        (y + 1) as f32 * balance::CRIME_CELL_M,
                    ],
                );
                areas.iter().any(|a| {
                    !(a.1[0] + pad < lo[0] || a.0[0] - pad > hi[0] || a.1[1] + pad < lo[1] || a.0[1] - pad > hi[1])
                })
            })
        };
        for y in 0..n {
            for x in 0..n {
                if !touched(x, y) {
                    continue;
                }
                cells[(y * n + x) as usize] = 0.0;
                let p = [
                    (x as f32 + 0.5) * balance::CRIME_CELL_M,
                    (y as f32 + 0.5) * balance::CRIME_CELL_M,
                ];
                let Some(a) = world.cache.access_near(&world.roads, p) else {
                    continue;
                };
                let mut v = 0.0f32;
                for level in [crate::Education::Primary, crate::Education::Secondary] {
                    let near = key.iter().any(|&(id, _)| {
                        world
                            .buildings
                            .get(id)
                            .and_then(|b| b.placed)
                            .is_some_and(|p| p.facility.school_level() == Some(level))
                            && response_from(world, id, (a.segment, a.from_a)).is_some_and(|t| {
                                t <= super::education::catchment_s(
                                    world.buildings[id]
                                        .placed
                                        .map_or(Facility::PrimarySchool, |p| p.facility),
                                )
                            })
                    });
                    if near {
                        v += 0.5;
                    }
                }
                cells[(y * n + x) as usize] = v;
            }
        }
    }
    let g = &mut world.services.civic.school_grid;
    g.key = Some(key);
    g.cells = cells;
}

/// Schools' catchments at `pos` (0..1): the land-value hook.
pub fn schools_at(world: &World, pos: [f32; 2]) -> f32 {
    let g = &world.services.civic.school_grid.cells;
    if g.is_empty() {
        return 0.0;
    }
    let n = school_side();
    let k = |v: f32| libm::floorf(v / balance::CRIME_CELL_M) as i32;
    let (x, y) = (k(pos[0]), k(pos[1]));
    if !(0..n).contains(&x) || !(0..n).contains(&y) {
        return 0.0;
    }
    g[(y * n + x) as usize]
}

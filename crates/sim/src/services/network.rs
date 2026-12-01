//! Networks along the roads and sharing supply out on them.
//!
//! Every road carries power, water and sewage: the networks of a service are
//! the groups of roads joined to each other (components of the road graph).
//! A building is on the network of the road its drive meets (its road
//! connection, `drive_point`). Providers pool what they make; consumers are
//! served nearest first by road distance from the providers (and the city's
//! connection at the highway), so in a shortage the buildings furthest from
//! supply go without first.
//!
//! Derived, never saved: components, road connections, distances and the
//! consumers' order are worked out again only when the roads, the placed
//! buildings or (for the consumers) the buildings change. The sharing-out
//! itself runs every `ROUND_TICKS`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::{Lack, NetworkStat, Output, Service, effects};
use crate::idmap::key_index;
use crate::roads::{NodeId, SegmentId};
use crate::{BuildingId, Facility, World, balance};

/// A building's road connection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Link {
    pub(crate) segment: SegmentId,
    pub(crate) from_a: f32,
    pub(crate) comp: u32,
    /// The building's drive point it was found from (a building that widens
    /// moves it: found again, as a reload would).
    pub(crate) at: [f32; 2],
}

/// No network.
const NONE: u32 = u32::MAX;

#[derive(Debug, Clone, Default)]
pub(crate) struct Net {
    pub(crate) built: bool,
    roads_version: u64,
    buildings_version: u64,
    /// The placed buildings the providers were found among.
    placed: Vec<(BuildingId, Facility)>,
    /// Component of each node, by slot.
    pub(crate) node_comp: Vec<u32>,
    entry_comp: u32,
    /// Road connection of each building (by slot).
    pub(crate) links: crate::side::SideTable<BuildingId, Link>,
    /// Per networked service: road distance of each node (by slot) from the
    /// nearest provider.
    pub(crate) dist: [Vec<f32>; 3],
    /// Per networked service: its consumers by network, nearest first.
    pub(crate) order: [Vec<(u32, f32, BuildingId)>; 3],
    /// Per networked service: placed providers and their network.
    pub(crate) providers: [Vec<(BuildingId, u32)>; 3],
    /// Where the networks are in the change log (an edit redoes the links,
    /// distances and consumers near what it changed).
    cursor: crate::changes::ChangeCursor,
    /// Each node's connection to the entry (`Derived::node_connected`) the
    /// links were found with, by slot.
    conn: Vec<bool>,
    /// The links by bucket of their drive point, and by segment.
    link_at: BTreeMap<(i32, i32), Vec<BuildingId>>,
    seg_links: BTreeMap<SegmentId, Vec<BuildingId>>,
}

/// Side of the buckets of [`Net::link_at`], metres.
const LINK_BUCKET_M: f32 = 32.0;

fn link_bucket(p: [f32; 2]) -> (i32, i32) {
    (
        libm::floorf(p[0] / LINK_BUCKET_M) as i32,
        libm::floorf(p[1] / LINK_BUCKET_M) as i32,
    )
}

/// Order of consumers: by network, then road distance, then id.
fn order_cmp(a: &(u32, f32, BuildingId), b: &(u32, f32, BuildingId)) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2))
}

impl Net {
    /// Is `b`'s road connection on a network that has a provider of `s` (or
    /// the highway connection)?
    pub(crate) fn reaches(&self, b: BuildingId, s: Service) -> bool {
        let Some(l) = self.links.get(b) else {
            return false;
        };
        let k = s.index();
        k < 3 && (self.providers[k].iter().any(|p| p.1 == l.comp) || l.comp == self.entry_comp)
    }

    /// The network road `s` is on.
    pub(crate) fn segment_network(&self, world: &World, s: SegmentId) -> Option<u32> {
        let seg = world.roads.segments.get(s)?;
        self.node_comp.get(key_index(seg.a)).copied().filter(|&c| c != NONE)
    }

    /// `b`'s road connection, when worked out for these roads and where
    /// its drive is now (else `None`: find it).
    pub(crate) fn fresh_link(&self, roads_version: u64, b: BuildingId, at: [f32; 2]) -> Option<(SegmentId, f32)> {
        if !self.built || self.roads_version != roads_version {
            return None;
        }
        self.links.get(b).filter(|l| l.at == at).map(|l| (l.segment, l.from_a))
    }

    /// Does `b` have a road connection?
    pub(crate) fn linked(&self, b: BuildingId) -> bool {
        self.links.get(b).is_some()
    }
}

/// The placed buildings, for the signature that keys providers.
fn placed_list(world: &World) -> Vec<(BuildingId, Facility)> {
    world
        .buildings
        .iter()
        .filter_map(|(id, b)| b.placed.map(|p| (id, p.facility)))
        .collect()
}

/// Components of the road graph, by node slot (numbered in slot order).
fn components(world: &World) -> Vec<u32> {
    let n = world.roads.nodes.slot_count();
    let mut comp = vec![NONE; n];
    let mut next = 0u32;
    let mut stack = Vec::new();
    for (id, _) in world.roads.nodes.iter() {
        if comp[key_index(id)] != NONE {
            continue;
        }
        comp[key_index(id)] = next;
        stack.push(id);
        while let Some(x) = stack.pop() {
            for &s in &world.roads.nodes[x].segments {
                let Some(seg) = world.roads.segments.get(s) else {
                    continue;
                };
                let o = if seg.a == x { seg.b } else { seg.a };
                if world.roads.nodes.contains_key(o) && comp[key_index(o)] == NONE {
                    comp[key_index(o)] = next;
                    stack.push(o);
                }
            }
        }
        next += 1;
    }
    comp
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Far(f32);
impl Eq for Far {}
impl PartialOrd for Far {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Far {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

/// Road distance of every node (by slot) from the nearest of `sources`
/// (node, metres already gone).
fn distances(world: &World, sources: &[(NodeId, f32)]) -> Vec<f32> {
    let mut dist = vec![f32::INFINITY; world.roads.nodes.slot_count()];
    let mut heap = BinaryHeap::new();
    for &(n, d) in sources {
        let k = key_index(n);
        if k < dist.len() && d < dist[k] {
            dist[k] = d;
            heap.push(Reverse((Far(d), k, n)));
        }
    }
    while let Some(Reverse((Far(d), k, n))) = heap.pop() {
        if d > dist[k] {
            continue;
        }
        let Some(node) = world.roads.nodes.get(n) else {
            continue;
        };
        for &s in &node.segments {
            let Some(seg) = world.roads.segments.get(s) else {
                continue;
            };
            let o = if seg.a == n { seg.b } else { seg.a };
            let ko = key_index(o);
            let nd = d + seg.length;
            if ko < dist.len() && nd < dist[ko] {
                dist[ko] = nd;
                heap.push(Reverse((Far(nd), ko, o)));
            }
        }
    }
    dist
}

/// The two ends of a road point: (node, metres to it).
fn ends(world: &World, segment: SegmentId, from_a: f32) -> Option<[(NodeId, f32); 2]> {
    let seg = world.roads.segments.get(segment)?;
    Some([(seg.a, from_a.max(0.0)), (seg.b, (seg.length - from_a).max(0.0))])
}

/// Road distance from the nearest of `from` (road points) to road point
/// `to`, if they are joined.
pub(crate) fn road_distance(world: &World, from: &[(SegmentId, f32)], to: (SegmentId, f32)) -> Option<f32> {
    let mut sources = Vec::new();
    let mut best = f32::INFINITY;
    for &(s, m) in from {
        if s == to.0 {
            best = best.min((m - to.1).abs());
        }
        sources.extend(ends(world, s, m).into_iter().flatten());
    }
    let dist = distances(world, &sources);
    for (n, d) in ends(world, to.0, to.1).into_iter().flatten() {
        best = best.min(dist.get(key_index(n)).copied().unwrap_or(f32::INFINITY) + d);
    }
    best.is_finite().then_some(best)
}

/// Networks, road connections, distances and consumers up to date: made
/// afresh the first time (a new or loaded world, or when the change log
/// cannot say what changed), after that redone only near what changed
/// (`local`), with the same result ([`check`] compares).
pub(crate) fn ensure(world: &mut World) {
    let rv = world.versions.roads;
    let bv = world.versions.buildings;
    let net = &world.services.net;
    if net.built && net.roads_version == rv && net.buildings_version == bv {
        return;
    }
    let _p = crate::prof::span("services.net");
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    let mut net = std::mem::take(&mut world.services.net);
    let dirty = world.changes_since(&mut net.cursor);
    let done = net.built && local(world, &mut net, &dirty);
    if !done {
        let cursor = net.cursor;
        net = full(world);
        net.cursor = cursor;
    }
    net.built = true;
    net.roads_version = rv;
    net.buildings_version = bv;
    world.services.net = net;
}

/// Is `p` in any of `areas` grown by `m`?
fn in_areas(areas: &[crate::changes::Area], p: [f32; 2], m: f32) -> bool {
    areas
        .iter()
        .any(|(lo, hi)| p[0] >= lo[0] - m && p[0] <= hi[0] + m && p[1] >= lo[1] - m && p[1] <= hi[1] + m)
}

/// The road connection of building `id` as found afresh.
fn find_link(world: &World, comp: &[u32], id: BuildingId) -> Option<Link> {
    let b = world.buildings.get(id)?;
    let p = super::drive_point(b);
    let a = world.cache.access_near(&world.roads, p)?;
    let seg = world.roads.segments.get(a.segment)?;
    Some(Link {
        segment: a.segment,
        from_a: a.from_a,
        comp: comp.get(key_index(seg.a)).copied().unwrap_or(NONE),
        at: p,
    })
}

impl Net {
    fn add_link(&mut self, id: BuildingId, l: Link) {
        let v = self.link_at.entry(link_bucket(l.at)).or_default();
        if let Err(i) = v.binary_search(&id) {
            v.insert(i, id);
        }
        let v = self.seg_links.entry(l.segment).or_default();
        if let Err(i) = v.binary_search(&id) {
            v.insert(i, id);
        }
        self.links.insert(id, l);
    }

    fn drop_link(&mut self, id: BuildingId) {
        let Some(l) = self.links.remove(id) else { return };
        let k = link_bucket(l.at);
        if let Some(v) = self.link_at.get_mut(&k) {
            v.retain(|&x| x != id);
            if v.is_empty() {
                self.link_at.remove(&k);
            }
        }
        if let Some(v) = self.seg_links.get_mut(&l.segment) {
            v.retain(|&x| x != id);
            if v.is_empty() {
                self.seg_links.remove(&l.segment);
            }
        }
    }

    /// Consumer `id`'s place in the order of service `k`, as found afresh
    /// (`None`: it does not consume it).
    fn key_of(&self, world: &World, k: usize, id: BuildingId) -> Option<(u32, f32, BuildingId)> {
        let b = world.buildings.get(id)?;
        if !effects::consumes(b, Service::NETWORKED[k]) {
            return None;
        }
        Some(match self.links.get(id) {
            Some(l) => {
                let d = ends(world, l.segment, l.from_a)
                    .into_iter()
                    .flatten()
                    .map(|(n, m)| self.dist[k].get(key_index(n)).copied().unwrap_or(f32::INFINITY) + m)
                    .fold(f32::INFINITY, f32::min);
                (l.comp, d, id)
            }
            None => (NONE, f32::INFINITY, id),
        })
    }

    /// The providers and distances of every networked service.
    fn providers_and_distances(&mut self, world: &World) {
        for s in Service::NETWORKED {
            let k = s.index();
            let mut sources: Vec<(NodeId, f32)> = Vec::new();
            self.providers[k].clear();
            for &(id, f) in &self.placed {
                if f.spec().provides.is_some_and(|p| p.0 == s)
                    && let Some(l) = self.links.get(id)
                {
                    self.providers[k].push((id, l.comp));
                    sources.extend(ends(world, l.segment, l.from_a).into_iter().flatten());
                }
            }
            if effects::import_capacity(s) > 0.0
                && let Some(e) = world.roads.entry
            {
                sources.push((e, 0.0));
            }
            self.dist[k] = distances(world, &sources);
        }
    }
}

/// Everything made afresh.
fn full(world: &World) -> Net {
    let mut net = Net {
        node_comp: components(world),
        conn: (0..world.roads.nodes.slot_count())
            .map(|i| {
                world
                    .roads
                    .nodes
                    .key_at(i)
                    .is_some_and(|n| world.cache.node_connected(n))
            })
            .collect(),
        ..Default::default()
    };
    net.entry_comp = world
        .roads
        .entry
        .and_then(|e| net.node_comp.get(key_index(e)).copied())
        .unwrap_or(NONE);
    for id in world.buildings.keys() {
        if let Some(l) = find_link(world, &net.node_comp, id) {
            net.add_link(id, l);
        }
    }
    net.placed = placed_list(world);
    net.providers_and_distances(world);
    for s in Service::NETWORKED {
        let k = s.index();
        let mut order: Vec<(u32, f32, BuildingId)> = world
            .buildings
            .keys()
            .filter_map(|id| net.key_of(world, k, id))
            .collect();
        order.sort_by(order_cmp);
        net.order[k] = order;
    }
    net
}

/// Bring `net` up to date where the roads and buildings changed (`dirty`,
/// from the change log). `false` when it cannot (the log cannot say, the
/// road graph's networks were split or joined): then it is made afresh.
fn local(world: &World, net: &mut Net, dirty: &[crate::changes::Dirty; 3]) -> bool {
    use crate::changes::{Dirty, Kind};
    let none: Vec<crate::changes::Area> = Vec::new();
    let areas_of = |k: Kind| match &dirty[k as usize] {
        Dirty::Clean => Some(&none),
        Dirty::Areas(a) => Some(a),
        Dirty::All => None,
    };
    let (Some(road_areas), Some(building_areas)) = (areas_of(Kind::Roads), areas_of(Kind::Buildings)) else {
        return false;
    };
    let roads_changed = net.roads_version != world.versions.roads;
    let reach = (balance::ACCESS_SEARCH_CELLS as f32 + 1.5) * crate::CELL_SIZE;
    // Boxes where links may differ: near changed roads (their old and new
    // centre lines), near roads whose connection to the entry flipped, and
    // where buildings changed.
    let mut boxes: Vec<crate::changes::Area> = Vec::new();
    let mut flipped = 0usize;
    if roads_changed {
        let comp = components(world);
        // Networks split or joined (existing nodes change network): the
        // consumers' order changes far from the edit; made afresh.
        for (i, &c) in comp.iter().enumerate() {
            if c != NONE && net.node_comp.get(i).is_some_and(|&o| o != NONE && o != c) {
                return false;
            }
        }
        net.node_comp = comp;
        net.entry_comp = world
            .roads
            .entry
            .and_then(|e| net.node_comp.get(key_index(e)).copied())
            .unwrap_or(NONE);
        let conn: Vec<bool> = (0..world.roads.nodes.slot_count())
            .map(|i| {
                world
                    .roads
                    .nodes
                    .key_at(i)
                    .is_some_and(|n| world.cache.node_connected(n))
            })
            .collect();
        for (i, &c) in conn.iter().enumerate() {
            if net.conn.get(i).copied().unwrap_or(false) != c
                && let Some(n) = world.roads.nodes.key_at(i)
            {
                flipped += 1;
                for &s in &world.roads.nodes[n].segments {
                    if let Some(seg) = world.roads.segments.get(s) {
                        boxes.push(seg.curve.bounds());
                    }
                }
            }
        }
        net.conn = conn;
        boxes.extend(road_areas.iter().copied());
    }
    if flipped > 64 {
        return false;
    }
    let road_boxes = boxes.len();
    boxes.extend(building_areas.iter().copied());
    // The buildings to look at again: those in the boxes (grown by the
    // search's reach where roads changed), and those whose link is there.
    let mut look: Vec<BuildingId> = Vec::new();
    let mut slots = Vec::new();
    for (i, &(lo, hi)) in boxes.iter().enumerate() {
        let m = if i < road_boxes { reach } else { 1.0 };
        let (lo, hi) = ([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]);
        crate::spatial::buildings_near(world, lo, hi, &mut slots);
        look.extend(slots.iter().filter_map(|&k| world.buildings.key_at(k as usize)));
        let (blo, bhi) = (link_bucket(lo), link_bucket(hi));
        for (&(_, y), v) in net.link_at.range((blo.0, i32::MIN)..=(bhi.0, i32::MAX)) {
            if y >= blo.1 && y <= bhi.1 {
                look.extend(v.iter().copied());
            }
        }
    }
    look.retain(|&id| {
        let p = world.buildings.get(id).map(super::drive_point);
        let at = net.links.get(id).map(|l| l.at);
        let near = |p: [f32; 2]| {
            boxes
                .iter()
                .enumerate()
                .any(|(i, a)| in_areas(std::slice::from_ref(a), p, if i < road_boxes { reach } else { 1.0 }))
        };
        p.is_none_or(near) || at.is_some_and(near) || (p.is_none() && at.is_some())
    });
    look.sort();
    look.dedup();
    if look.len() > world.buildings.len() / 4 + 64 {
        return false;
    }
    // Links again.
    let mut keyed: Vec<BuildingId> = look.clone();
    for &id in &look {
        net.drop_link(id);
        if let Some(l) = find_link(world, &net.node_comp, id) {
            net.add_link(id, l);
        }
    }
    // Providers and distances, when the roads or the placed buildings
    // changed; the consumers on roads whose ends' distance changed are
    // keyed again.
    let placed = placed_list(world);
    let mut rekey_all = false;
    if roads_changed || placed != net.placed {
        net.placed = placed;
        let old = std::mem::take(&mut net.dist);
        net.providers_and_distances(world);
        for k in 0..3 {
            let mut moved = 0usize;
            for (i, &d) in net.dist[k].iter().enumerate() {
                let o = old[k].get(i).copied().unwrap_or(f32::INFINITY);
                if o.to_bits() == d.to_bits() {
                    continue;
                }
                moved += 1;
                if moved > world.roads.nodes.len() / 4 + 64 {
                    // (Distances moved over much of the map: every consumer
                    // keyed again, the links kept.)
                    rekey_all = true;
                    break;
                }
                if let Some(n) = world.roads.nodes.key_at(i) {
                    for s in &world.roads.nodes[n].segments {
                        if let Some(v) = net.seg_links.get(s) {
                            keyed.extend(v.iter().copied());
                        }
                    }
                }
            }
        }
    }
    keyed.sort();
    keyed.dedup();
    // The consumers' order: each looked-at consumer out, then in at its new
    // place.
    for k in 0..3 {
        if rekey_all {
            let mut order: Vec<(u32, f32, BuildingId)> = world
                .buildings
                .keys()
                .filter_map(|id| net.key_of(world, k, id))
                .collect();
            order.sort_by(order_cmp);
            net.order[k] = order;
            continue;
        }
        let mut order = std::mem::take(&mut net.order[k]);
        let mut ins: Vec<(u32, f32, BuildingId)> = Vec::new();
        for &id in &keyed {
            ins.extend(net.key_of(world, k, id));
        }
        // Out: the looked-at consumers (their old key is not kept) and
        // those whose building went.
        let ids: std::collections::BTreeSet<BuildingId> = keyed.iter().copied().collect();
        let mut marked = vec![false; world.buildings.slot_count()];
        for id in &ids {
            if let Some(m) = marked.get_mut(key_index(*id)) {
                *m = true;
            }
        }
        order.retain(|o| {
            world.buildings.contains_key(o.2)
                && !(marked.get(key_index(o.2)).copied().unwrap_or(false) && ids.contains(&o.2))
        });
        ins.sort_by(order_cmp);
        if !ins.is_empty() {
            let mut merged = Vec::with_capacity(order.len() + ins.len());
            let mut ins = ins.into_iter().peekable();
            for o in order {
                while let Some(e) = ins.next_if(|e| order_cmp(e, &o) == std::cmp::Ordering::Less) {
                    merged.push(e);
                }
                merged.push(o);
            }
            merged.extend(ins);
            order = merged;
        }
        net.order[k] = order;
    }
    true
}

/// The networks as kept against the networks made afresh (tests).
/// Networks not up to date are brought up to date on a copy, by the local
/// update when it can (the road index must be up to date: after a step).
pub(crate) fn check(world: &World) -> Result<(), String> {
    let mut kept = world.services.net.clone();
    if !kept.built {
        return Ok(());
    }
    if kept.roads_version != world.versions.roads || kept.buildings_version != world.versions.buildings {
        let dirty = world.changes_since(&mut kept.cursor);
        if !local(world, &mut kept, &dirty) {
            return Ok(());
        }
    }
    let net = &kept;
    let f = full(world);
    let n = world.roads.nodes.slot_count();
    for i in 0..n {
        if world.roads.nodes.key_at(i).is_none() {
            continue;
        }
        let (a, b) = (net.node_comp.get(i).copied(), f.node_comp.get(i).copied());
        if a != b {
            return Err(format!("services: node slot {i} network {a:?} kept, {b:?} afresh"));
        }
        for k in 0..3 {
            let (a, b) = (net.dist[k].get(i).copied(), f.dist[k].get(i).copied());
            if a.map(f32::to_bits) != b.map(f32::to_bits) {
                return Err(format!("services: node slot {i} distance {a:?} kept, {b:?} afresh"));
            }
        }
    }
    if net.entry_comp != f.entry_comp || net.placed != f.placed || net.providers != f.providers {
        return Err("services: entry network, placed buildings or providers differ".into());
    }
    if net.links != f.links {
        let diff = f
            .links
            .iter()
            .find(|&(k, v)| net.links.get(k) != Some(v))
            .map(|(k, v)| format!("{k:?}: kept {:?}, afresh {v:?}", net.links.get(k)))
            .or_else(|| {
                net.links
                    .iter()
                    .map(|(k, _)| k)
                    .find(|&k| f.links.get(k).is_none())
                    .map(|k| format!("{k:?} kept, none afresh"))
            });
        return Err(format!("services: links differ ({})", diff.unwrap_or_default()));
    }
    for k in 0..3 {
        let same = net.order[k].len() == f.order[k].len()
            && net.order[k]
                .iter()
                .zip(&f.order[k])
                .all(|(a, b)| a.0 == b.0 && a.1.to_bits() == b.1.to_bits() && a.2 == b.2);
        if !same {
            return Err(format!("services: the consumers' order of service {k} differs"));
        }
    }
    Ok(())
}

/// One provider's share of a network's supply.
struct Source {
    id: Option<BuildingId>,
    available: f32,
    /// Dollars per unit-hour it costs to use (fuel, import).
    cost: f32,
    /// Used in this order, then by cost: the town's own works, its outfalls
    /// (untreated, so only for what the works cannot take), the highway.
    rank: u8,
    dirty: bool,
}

/// Share supply out on every network of every networked service.
pub(crate) fn round(world: &mut World) {
    ensure(world);
    let _p = crate::prof::span("services.round");
    let hour = world.time.hour();
    let dt_h = super::ROUND_TICKS as f32 / balance::TICKS_PER_HOUR as f32;
    let net = std::mem::take(&mut world.services.net);
    let mut lack: BTreeMap<BuildingId, Lack> = BTreeMap::new();
    // Water each building got this round, by slot (the buildings do not
    // change during a round).
    let mut got_water: Vec<Option<f32>> = vec![None; world.buildings.slot_count()];
    let mut output: BTreeMap<BuildingId, Output> = BTreeMap::new();
    let mut networks = Vec::new();
    let mut river = Vec::new();
    let mut unmet = [0.0f32; 3];
    let mut stored = std::mem::take(&mut world.services.stored);
    stored.retain(|&id, _| {
        world
            .buildings
            .get(id)
            .and_then(|b| b.placed)
            .is_some_and(|p| p.spec().store > 0.0)
    });
    let upstream = world.services.river.clone();
    for s in Service::NETWORKED {
        let k = s.index();
        // What each provider can give now.
        let mut by_comp: BTreeMap<u32, Vec<Source>> = BTreeMap::new();
        for &(id, comp) in &net.providers[k] {
            let b = &world.buildings[id];
            let available = effects::available(world, id, b, s, hour, lack.get(&id).copied().unwrap_or_default());
            let spec = b.placed.map(|p| p.spec());
            let dirty = s == Service::Water
                && spec.is_some_and(|sp| sp.site == super::Site::River)
                && upstream.iter().any(|&(p, m)| m > 0.0 && p[1] < b.center()[1]);
            output.insert(id, Output { available, used: 0.0 });
            by_comp.entry(comp).or_default().push(Source {
                id: Some(id),
                available,
                cost: spec.map_or(0.0, |sp| sp.fuel_per_unit),
                rank: u8::from(b.placed.is_some_and(|p| p.facility == Facility::Outfall)),
                dirty,
            });
        }
        let import = effects::import_capacity(s);
        if import > 0.0 && net.entry_comp != NONE {
            by_comp.entry(net.entry_comp).or_default().push(Source {
                id: None,
                available: import,
                cost: effects::import_price(s),
                rank: 2,
                dirty: false,
            });
        }
        // Towers on each network.
        let mut towers: BTreeMap<u32, Vec<BuildingId>> = BTreeMap::new();
        if s == Service::Water {
            for &(id, comp) in &net.providers[k] {
                if world.buildings[id].placed.is_some_and(|p| p.spec().store > 0.0) {
                    towers.entry(comp).or_default().push(id);
                    stored.entry(id).or_insert(0.0);
                }
            }
        }
        let order = &net.order[k];
        let mut total_demand = 0.0f32;
        let mut total_served = 0.0f32;
        let mut i = 0;
        // Networks with consumers, and those with providers only.
        let mut comps: Vec<u32> = order.iter().map(|o| o.0).collect();
        comps.extend(by_comp.keys().copied());
        comps.sort();
        comps.dedup();
        for comp in comps {
            let mut sources = by_comp.remove(&comp).unwrap_or_default();
            let supply: f32 = sources.iter().map(|x| x.available).sum();
            let tower_ids = towers.get(&comp).cloned().unwrap_or_default();
            let store: f32 = tower_ids
                .iter()
                .map(|id| world.buildings[*id].placed.map_or(0.0, |p| p.spec().store))
                .sum();
            let in_towers: f32 = tower_ids.iter().map(|id| stored.get(id).copied().unwrap_or(0.0)).sum();
            let draw_max = (in_towers / dt_h).min(balance::TOWER_RATE_M3H * tower_ids.len() as f32);
            let mut left = if comp == NONE { 0.0 } else { supply + draw_max };
            let mut stat = NetworkStat {
                service: Some(s),
                network: comp,
                supply,
                providers: sources.iter().filter(|x| x.id.is_some()).count() as u32,
                connected: comp == net.entry_comp && comp != NONE,
                stored: in_towers,
                store,
                ..Default::default()
            };
            let mut out = false;
            while i < order.len() && order[i].0 == comp {
                let id = order[i].2;
                i += 1;
                let b = &world.buildings[id];
                let want = match s {
                    Service::Sewage => {
                        got_water[key_index(id)].unwrap_or(0.0) * balance::SEWAGE_SHARE
                            + effects::need(world, b, s, hour)
                    }
                    _ => effects::need(world, b, s, hour),
                };
                if want <= 0.0 {
                    continue;
                }
                stat.consumers += 1;
                stat.demand += want;
                if !out && left + 1e-4 >= want {
                    left -= want;
                    stat.served += want;
                    if s == Service::Water {
                        got_water[key_index(id)] = Some(want);
                    }
                } else {
                    // Once one goes without, everyone further does too.
                    out = true;
                    stat.short += 1;
                    lack.entry(id).or_default().set(s, true);
                }
            }
            // Who makes what was used: the cheapest first.
            sources.sort_by(|a, b| {
                a.rank
                    .cmp(&b.rank)
                    .then(a.cost.total_cmp(&b.cost))
                    .then(a.id.cmp(&b.id))
            });
            let mut need = stat.served.min(supply);
            let mut dirty_used = 0.0;
            for src in &sources {
                let used = need.min(src.available);
                need -= used;
                if let Some(id) = src.id {
                    if let Some(o) = output.get_mut(&id) {
                        o.used = used;
                    }
                    world.services.today.fuel += (used * src.cost * dt_h) as f64;
                    if s == Service::Sewage
                        && world.buildings[id]
                            .placed
                            .is_some_and(|p| p.facility == Facility::Outfall)
                        && used > 0.0
                    {
                        river.push((world.buildings[id].center(), used));
                    }
                } else {
                    stat.import = used;
                    world.services.today.import[k] += (used * src.cost * dt_h) as f64;
                }
                if src.dirty {
                    dirty_used += used;
                }
            }
            // Towers: drawn on in a shortfall, filled from what is spare.
            if !tower_ids.is_empty() {
                let flow = if stat.served > supply {
                    -(stat.served - supply)
                } else {
                    (supply - stat.served).min(balance::TOWER_RATE_M3H * tower_ids.len() as f32)
                };
                let mut change = flow * dt_h;
                for id in &tower_ids {
                    let cap = world.buildings[*id].placed.map_or(0.0, |p| p.spec().store);
                    let v = stored.entry(*id).or_insert(0.0);
                    let nv = (*v + change).clamp(0.0, cap);
                    change -= nv - *v;
                    *v = nv;
                }
                stat.stored = tower_ids.iter().map(|id| stored.get(id).copied().unwrap_or(0.0)).sum();
            }
            // Power to spare goes out through the highway, from what is
            // cheaper to make than it sells for.
            if s == Service::Power && stat.connected {
                let spare: f32 = sources
                    .iter()
                    .filter(|x| x.id.is_some() && x.cost < balance::POWER_EXPORT_PRICE)
                    .map(|x| x.available)
                    .sum::<f32>()
                    - sources
                        .iter()
                        .filter(|x| x.id.is_some() && x.cost < balance::POWER_EXPORT_PRICE)
                        .map(|x| x.id.and_then(|id| output.get(&id)).map_or(0.0, |o| o.used))
                        .sum::<f32>();
                let export = spare.clamp(0.0, balance::POWER_EXPORT_MAX);
                stat.export = export;
                world.services.today.export += (export * balance::POWER_EXPORT_PRICE * dt_h) as f64;
            }
            if s == Service::Water && stat.served > 0.0 && dirty_used > 0.0 {
                stat.dirty = dirty_used / stat.served.max(1e-3);
                for o in order.iter().filter(|o| o.0 == comp) {
                    if got_water[key_index(o.2)].is_some() {
                        lack.entry(o.2).or_default().0 |= Lack::DIRTY_WATER;
                    }
                }
            }
            total_demand += stat.demand;
            total_served += stat.served;
            if stat.consumers > 0 || stat.providers > 0 || stat.import > 0.0 {
                networks.push(stat);
            }
        }
        unmet[k] = if total_demand > 0.0 {
            ((total_demand - total_served) / total_demand).clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    // Every consumer's record: what it lacks, and for how many rounds today.
    let s = &mut world.services;
    let mut consumes = vec![false; world.buildings.slot_count()];
    for o in net.order.iter().flatten() {
        consumes[key_index(o.2)] = true;
    }
    let is_consumer = |id: BuildingId| world.buildings.contains_key(id) && consumes[key_index(id)];
    s.supply.retain_keys(is_consumer);
    for id in world.buildings.keys().filter(|&id| is_consumer(id)) {
        let l = lack.get(&id).copied().unwrap_or_default();
        let r = s.supply.entry(id);
        r.lack = l;
        for sv in Service::NETWORKED {
            if l.has(sv) {
                r.short_rounds[sv.index()] = r.short_rounds[sv.index()].saturating_add(1);
            }
        }
    }
    s.stored = stored;
    s.output = output;
    s.networks = networks;
    s.unmet = unmet;
    s.river = river;
    s.rounds_today = s.rounds_today.saturating_add(1);
    s.version += 1;
    s.net = net;
}

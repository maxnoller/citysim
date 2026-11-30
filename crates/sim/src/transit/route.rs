//! The way a line's vehicle drives between two points of the roads, each in a given direction: the quickest by the
//! speed limits (a line's route is its timetable, not today's traffic), keeping off roads its fleet may not use,
//! turning back only where nothing else works.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::Fleet;
use crate::idmap::key_index;
use crate::roads::{NodeId, RoadNetwork, SegmentId};

/// Seconds a turn back onto the road just driven costs the search (only taken where nothing else works: at a dead
/// end, at the end of a line run there and back).
const TURN_BACK_S: f32 = 90.0;

/// A point on the roads with a direction of travel: `progress` metres from the node it is entered by (from `a`
/// when `forward`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct At {
    pub segment: SegmentId,
    pub forward: bool,
    pub progress: f32,
}

impl At {
    /// The point `from_a` metres from `a`, travelling `forward`.
    pub(crate) fn on(roads: &RoadNetwork, segment: SegmentId, from_a: f32, forward: bool) -> Option<At> {
        let seg = roads.segments.get(segment)?;
        Some(At {
            segment,
            forward,
            progress: if forward { from_a } else { seg.length - from_a },
        })
    }
}

/// A route found: the segments after the start's own (the last is the end's), metres and timetable seconds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Way {
    pub route: Vec<SegmentId>,
    pub length: f32,
    pub secs: f32,
}

/// The quickest way from `from` to `to` for `fleet` (see the module docs): a tram's on track only.
pub(crate) fn way_between(world: &crate::World, from: At, to: At, fleet: Fleet) -> Option<Way> {
    let tracks = &world.transit.tracks;
    search(&world.roads, from, to, &|s, k| fleet.may_use(tracks, s, k))
}

/// ... on any road but the highway's stub end (to tell the player a pedestrian street is in the way).
pub(crate) fn way_between_any(roads: &RoadNetwork, from: At, to: At) -> Option<Way> {
    search(roads, from, to, &|_, _| true)
}

/// ... on the pieces `may` allows.
pub(crate) fn way_on(
    roads: &RoadNetwork,
    from: At,
    to: At,
    may: &dyn Fn(SegmentId, crate::RoadKind) -> bool,
) -> Option<Way> {
    search(roads, from, to, may)
}

fn search(roads: &RoadNetwork, from: At, to: At, may: &dyn Fn(SegmentId, crate::RoadKind) -> bool) -> Option<Way> {
    let fs = roads.segments.get(from.segment)?;
    let ts = roads.segments.get(to.segment)?;
    if !may(from.segment, fs.kind) || !may(to.segment, ts.kind) {
        return None;
    }
    let speed = |s: &crate::RoadSegment| s.speed_limit.max(1.0);
    if from.segment == to.segment && from.forward == to.forward && to.progress >= from.progress {
        let d = to.progress - from.progress;
        return Some(Way {
            route: Vec::new(),
            length: d,
            secs: d / speed(fs),
        });
    }
    let n = roads.nodes.slot_count();
    let mut g = vec![f32::INFINITY; n];
    let mut dist = vec![0.0f32; n];
    let mut prev: Vec<Option<(SegmentId, NodeId)>> = vec![None; n];
    let mut done = vec![false; n];
    let mut heap: BinaryHeap<Reverse<(u32, u32, NodeId)>> = BinaryHeap::new();
    let start = if from.forward { fs.b } else { fs.a };
    let rest = (fs.length - from.progress).max(0.0);
    let si = key_index(start);
    g[si] = rest / speed(fs);
    dist[si] = rest;
    heap.push(Reverse((g[si].to_bits(), si as u32, start)));
    // The end is reached by entering its segment at this node.
    let entry = if to.forward { ts.a } else { ts.b };
    let mut best: Option<(f32, NodeId)> = None;
    while let Some(Reverse((bits, slot, u))) = heap.pop() {
        let ui = slot as usize;
        if done[ui] {
            continue;
        }
        let gu = f32::from_bits(bits);
        if best.is_some_and(|(b, _)| gu >= b) {
            break;
        }
        done[ui] = true;
        let came_by = prev[ui].map(|p| p.0).unwrap_or(from.segment);
        let Some(node) = roads.nodes.get(u) else { continue };
        if u == entry {
            let back = if came_by == to.segment { TURN_BACK_S } else { 0.0 };
            let t = gu + back + to.progress / speed(ts);
            if best.is_none_or(|(b, _)| t < b) {
                best = Some((t, u));
            }
        }
        for &s in &node.segments {
            let Some(seg) = roads.segments.get(s) else { continue };
            if !may(s, seg.kind) || s == to.segment && u == entry {
                continue;
            }
            let v = if seg.a == u { seg.b } else { seg.a };
            let vi = key_index(v);
            let back = if s == came_by { TURN_BACK_S } else { 0.0 };
            let c = gu + back + seg.length / speed(seg);
            if c < g[vi] {
                g[vi] = c;
                dist[vi] = dist[ui] + seg.length;
                prev[vi] = Some((s, u));
                heap.push(Reverse((c.to_bits(), vi as u32, v)));
            }
        }
    }
    let (secs, last) = best?;
    let mut route = vec![to.segment];
    let mut node = last;
    let mut guard = 0;
    while let Some((s, p)) = prev[key_index(node)] {
        route.push(s);
        node = p;
        guard += 1;
        if guard > roads.segments.len() + 1 {
            return None;
        }
    }
    route.reverse();
    let length = dist[key_index(last)] + to.progress;
    Some(Way { route, length, secs })
}

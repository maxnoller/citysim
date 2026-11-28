//! Walks along the road graph for the frontage tools: a stretch of road between junctions, and the cells fronting
//! it.

use super::*;

/// One piece of a walk along the roads: part of a segment, travelled
/// forwards (`a` to `b`) or backwards, between two distances from its `a`
/// end (`from_m` where the walk enters, `to_m` where it leaves).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoadPiece {
    pub segment: SegmentId,
    pub forward: bool,
    pub from_m: f32,
    pub to_m: f32,
}

/// The shortest walk along the roads from a point on one segment (`from`
/// = segment and metres from its `a` end) to a point on another, through
/// any junctions; `None` when they are not connected within `max_m`.
pub fn road_walk(world: &World, from: (SegmentId, f32), to: (SegmentId, f32), max_m: f32) -> Option<Vec<RoadPiece>> {
    let roads = &world.roads;
    let s0 = roads.segments.get(from.0)?;
    let s1 = roads.segments.get(to.0)?;
    if from.0 == to.0 {
        return Some(vec![RoadPiece {
            segment: from.0,
            forward: to.1 >= from.1,
            from_m: from.1,
            to_m: to.1,
        }]);
    }
    // Dijkstra over nodes, seeded from both ends of the first segment.
    let mut dist: BTreeMap<NodeId, (f32, Option<(SegmentId, NodeId)>)> = BTreeMap::new();
    let mut open: Vec<(f32, NodeId)> = Vec::new();
    for (n, d) in [(s0.a, from.1), (s0.b, s0.length - from.1)] {
        if dist.get(&n).is_none_or(|x| d < x.0) {
            dist.insert(n, (d, None));
            open.push((d, n));
        }
    }
    let targets = [(s1.a, to.1), (s1.b, s1.length - to.1)];
    let mut done: BTreeSet<NodeId> = BTreeSet::new();
    let mut best: Option<(f32, NodeId)> = None;
    while let Some(k) = (0..open.len()).min_by(|&x, &y| open[x].0.total_cmp(&open[y].0).then(open[x].1.cmp(&open[y].1)))
    {
        let (d, n) = open.swap_remove(k);
        if !done.insert(n) || d > max_m || best.is_some_and(|b| d >= b.0) {
            continue;
        }
        for &(t, extra) in &targets {
            if t == n && best.is_none_or(|b| d + extra < b.0) {
                best = Some((d + extra, n));
            }
        }
        let Some(node) = roads.nodes.get(n) else { continue };
        for &s in &node.segments {
            if s == from.0 || s == to.0 {
                continue;
            }
            let Some(seg) = roads.segments.get(s) else { continue };
            let m = if seg.a == n { seg.b } else { seg.a };
            let nd = d + seg.length;
            if dist.get(&m).is_none_or(|x| nd < x.0) {
                dist.insert(m, (nd, Some((s, n))));
                open.push((nd, m));
            }
        }
    }
    let (_, end) = best?;
    // Walk back from the node where the last segment is entered.
    let mut mids: Vec<(SegmentId, NodeId)> = Vec::new();
    let mut n = end;
    while let Some(&(_, Some((s, prev)))) = dist.get(&n) {
        mids.push((s, prev));
        n = prev;
    }
    mids.reverse();
    let start = n;
    let mut out = Vec::new();
    out.push(RoadPiece {
        segment: from.0,
        forward: start == s0.b,
        from_m: from.1,
        to_m: if start == s0.b { s0.length } else { 0.0 },
    });
    for (s, enter) in mids {
        let seg = &roads.segments[s];
        let fwd = seg.a == enter;
        out.push(RoadPiece {
            segment: s,
            forward: fwd,
            from_m: if fwd { 0.0 } else { seg.length },
            to_m: if fwd { seg.length } else { 0.0 },
        });
    }
    let fwd = end == s1.a;
    out.push(RoadPiece {
        segment: to.0,
        forward: fwd,
        from_m: if fwd { 0.0 } else { s1.length },
        to_m: to.1,
    });
    Some(out)
}

/// The stretch of road around `segment` between two junctions, dead ends
/// or corners sharper than 45 degrees (through every smooth node where
/// just two segments meet), as a walk in `segment`'s direction.
pub fn stretch_walk(world: &World, segment: SegmentId) -> Vec<RoadPiece> {
    let roads = &world.roads;
    let Some(seg) = roads.segments.get(segment) else {
        return Vec::new();
    };
    // (segment, same direction as `segment`?), in order.
    let mut stretch: Vec<(SegmentId, bool)> = vec![(segment, true)];
    for forward in [true, false] {
        let mut end = if forward { seg.b } else { seg.a };
        loop {
            let node = &roads.nodes[end];
            if node.segments.len() != 2 {
                break;
            }
            let Some(&n) = node.segments.iter().find(|&&x| stretch.iter().all(|&(y, _)| y != x)) else {
                break;
            };
            // Through bends, not round a corner sharper than 45 degrees.
            let Some(&prev) = node.segments.iter().find(|&&x| x != n) else {
                break;
            };
            let (din, dout) = (roads.segments[prev].dir_from(end), roads.segments[n].dir_from(end));
            if geom::dot(din, dout) > -libm::cosf(45f32.to_radians()) {
                break;
            }
            let ns = &roads.segments[n];
            let (rel, next) = match (forward, ns.a == end) {
                (true, true) => (true, ns.b),
                (true, false) => (false, ns.a),
                (false, true) => (false, ns.b),
                (false, false) => (true, ns.a),
            };
            if forward {
                stretch.push((n, rel));
            } else {
                stretch.insert(0, (n, rel));
            }
            end = next;
        }
    }
    stretch
        .into_iter()
        .map(|(s, fwd)| {
            let len = roads.segments[s].length;
            RoadPiece {
                segment: s,
                forward: fwd,
                from_m: if fwd { 0.0 } else { len },
                to_m: if fwd { len } else { 0.0 },
            }
        })
        .collect()
}

/// Cells along a walk on one side of it (`side` seen in the direction of
/// travel), up to `depth` cells from the road (1 = the front row): the
/// cells of the blocks of each piece's segment on that side whose middle
/// lies beside the travelled part (half a cell of slack at each end).
/// Usable cells only, without duplicates, in the order travelled.
pub fn frontage_walk(world: &World, walk: &[RoadPiece], side: Side, depth: u8) -> Vec<CellRef> {
    let mut out: Vec<CellRef> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let flip = |s: Side| if s == Side::Left { Side::Right } else { Side::Left };
    for p in walk {
        let Some(seg) = world.roads.segments.get(p.segment) else {
            continue;
        };
        let want = if p.forward { side } else { flip(side) };
        let (lo, hi) = (
            p.from_m.min(p.to_m) - CELL_SIZE * 0.5,
            p.from_m.max(p.to_m) + CELL_SIZE * 0.5,
        );
        let table = seg.curve.arc_table();
        let mut cells: Vec<(f32, CellRef)> = Vec::new();
        for b in world.zoning.blocks_of(p.segment).filter(|b| b.side == want) {
            for c in b.cells() {
                if b.depth_of(c) >= depth as i32 || !world.zoning.cell(c).is_some_and(|x| x.usable()) {
                    continue;
                }
                let Some(ctr) = world.zoning.cell_center(c) else {
                    continue;
                };
                let d = seg.curve.nearest_with(&table, ctr).0;
                if (lo..=hi).contains(&d) {
                    cells.push((if p.forward { d } else { -d }, c));
                }
            }
        }
        cells.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        for (_, c) in cells {
            if seen.insert(c) {
                out.push(c);
            }
        }
    }
    out
}

/// Cells of the blocks on one side of a road, along the stretch between
/// the two junctions, dead ends or sharp corners around `segment` (through
/// bends and smooth joins of pieces, see [`stretch_walk`]), up to `depth`
/// cells from the
/// road (1 = the front row). `side` is seen travelling along `segment`
/// from `a` to `b`. Usable cells only, without duplicates, ordered along
/// the road.
pub fn frontage(world: &World, segment: SegmentId, side: Side, depth: u8) -> Vec<CellRef> {
    frontage_walk(world, &stretch_walk(world, segment), side, depth)
}

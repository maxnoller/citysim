//! Generating zone blocks from the road network and resolving their cells
//! (see `zoning` for the model).
//!
//! [`sync`] runs after every road edit: blocks of new, changed or removed
//! segments are regenerated, then the cells in the boxes around them are
//! recomputed. A cell's state is a pure function of the blocks, roads and
//! buildings around it, so recomputing any region gives the same result as
//! recomputing the whole map.

use std::collections::{BTreeMap, BTreeSet};

use crate::curve::{self, Curve, right_of, unit};
use crate::faces::{self, Half, Plan};
use crate::roads::{RoadNetwork, SegmentId};
use crate::zoning::{Block, Blocked, CellRef, Lattice, LatticeId, Side, Strip, Zoning, facing_bit};
use crate::{BuildingId, CELL_SIZE, Facing, World, balance, geom};

mod grids;
mod index;
mod polys;
mod resolve;
mod shape;
mod straight;
mod strip;
pub(crate) use grids::*;
pub(crate) use index::BlockIx;
use index::*;
pub(crate) use polys::*;
pub(crate) use resolve::*;
pub(crate) use shape::*;
pub(crate) use straight::*;
use strip::*;

/// Side length of the tiles of the spatial indices, metres.
const TILE: f32 = 32.0;
/// How far beyond a box [`resolve::refresh_boxes`] may work cells out
/// again (its margin, then whole tiles).
pub(crate) const REFRESH_REACH_M: f32 = 2.0 * crate::CELL_SIZE + TILE;
/// Tiles kept beyond each map edge (blocks of roads along the edge reach
/// off the map).
const BORDER: i64 = 3;
/// Cells are shrunk by this much per side before overlap tests (touching
/// or rounding-level overlaps do not count).
const SHRINK: f32 = 0.5;
/// Road reserve test: a cell is under a road when its square, shrunk by
/// this much per side, comes closer than the reserve to the centre line.
const ROAD_SHRINK: f32 = 0.75;

/// Note what this road edit changed (`derived::RoadChange`) for traffic,
/// and add its boxes to the walkers' list of places to find their way
/// again (`walk::Walking::redo`).
fn record_change(world: &mut World, changed: &BTreeSet<SegmentId>) {
    let mut ch = crate::derived::RoadChange {
        version: world.versions.roads,
        ..Default::default()
    };
    for &s in changed {
        if let Some((c, _)) = world.zoning.built_for.get(&s) {
            ch.boxes.push(c.bounds());
        }
        if let Some(seg) = world.roads.segments.get(s) {
            ch.boxes.push(seg.curve.bounds());
            ch.nodes.extend([seg.a, seg.b]);
        }
        ch.segments.insert(s);
    }
    for (n, b) in std::mem::take(&mut world.cache.ring_changes) {
        ch.nodes.insert(n);
        ch.boxes.push(b);
    }
    if let Some(redo) = &mut world.walking.redo {
        redo.extend(ch.boxes.iter().copied());
    }
    crate::changes::note_all(world, crate::changes::Kind::Roads, &ch.boxes);
    world.cache.road_change = Some(ch);
}

/// Regenerate blocks for changed segments and recompute the cells around
/// them. Returns buildings whose cells a road now covers (to demolish).
pub(crate) fn sync(world: &mut World) -> Vec<BuildingId> {
    if world.zoning.roads_version == world.versions.roads {
        return Vec::new();
    }
    let from = world.zoning.roads_version;
    world.zoning.roads_version = world.versions.roads;
    let _p = crate::prof::span("blocks.sync");
    let roads: &RoadNetwork = &world.roads;
    // Segments whose blocks must change.
    let mut changed: BTreeSet<SegmentId> = BTreeSet::new();
    for (&s, sig) in &world.zoning.built_for {
        match roads.segments.get(s) {
            Some(seg) if seg.curve == sig.0 && seg.serial == sig.1 => {}
            _ => {
                changed.insert(s);
            }
        }
    }
    for (s, _) in roads.segments.iter() {
        if !world.zoning.built_for.contains_key(&s) {
            changed.insert(s);
        }
    }
    record_change(world, &changed);
    if changed.is_empty() {
        let to = world.zoning.roads_version;
        world.cache.block_log.push((from, to, Vec::new()));
        return Vec::new();
    }
    let depth = balance::BLOCK_DEPTH.min(balance::MAX_BLOCK_DEPTH) as i32;
    let mut boxes: Vec<([f32; 2], [f32; 2])> = Vec::new();
    // The roads the edit itself changed (the closure below adds the roads of
    // the grids around them, whose blocks mostly come out as they were).
    let edited: BTreeSet<SegmentId> = changed.clone();
    // Blocks of land enclosed by straight roads share one grid: their
    // roads are redone together.
    // (The road cell index and the blocks' index, as the blocks are before
    // the edit.)
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    world.cache.block_ix.ensure_at(&world.zoning, world.map, from);
    let roads: &RoadNetwork = &world.roads;
    let fp = {
        let _p = crate::prof::span("blocks.faces");
        close_over_faces(&world.zoning, roads, &world.cache, &mut changed, depth)
    };
    let _place = crate::prof::span("blocks.place");
    // Old blocks and old road reserves go (kept aside: a road whose blocks
    // come out as they were changes no cell, and its land is not worked out
    // again).
    let z = &mut world.zoning;
    let mut keep = Vec::with_capacity(z.blocks.len());
    let mut old: BTreeMap<SegmentId, Vec<Block>> = BTreeMap::new();
    for b in std::mem::take(&mut z.blocks) {
        if changed.contains(&b.segment) {
            old.entry(b.segment).or_default().push(b);
        } else {
            keep.push(b);
        }
    }
    z.blocks = keep;
    let mut old_curve: BTreeMap<SegmentId, Curve> = BTreeMap::new();
    for s in &changed {
        if let Some((c, _)) = z.built_for.remove(s) {
            old_curve.insert(*s, c);
        }
    }
    let first_new = z.blocks.len();
    // (The face grids are as before: none is made or dropped yet.)
    let mut grid_ix = world.cache.block_ix.take_grids().expect("the blocks' index is in step");
    // New blocks: straight roads first (a curve continuing one lines its
    // first column up with the straight road's block).
    let mut order: Vec<SegmentId> = changed.iter().copied().collect();
    order.sort_by_key(|&s| (roads.segments.get(s).is_some_and(|x| !x.curve.is_straight()), s));
    for s in order {
        let Some(seg) = roads.segments.get(s) else { continue };
        // Sides on a block's grid.
        let mut gridded = [false; 2];
        for (k, side) in [Side::Right, Side::Left].into_iter().enumerate() {
            let Some(plan) = fp.plan_of(faces::half(s, side)) else {
                continue;
            };
            gridded[k] = true;
            for (n, &(t, sd, band, (min, max, front))) in plan.blocks.iter().enumerate() {
                if t != s || sd != side {
                    continue;
                }
                let lattice = face_lattice(z, &mut grid_ix, &plan.bands[band]);
                let b = Block {
                    segment: s,
                    side,
                    lattice,
                    min,
                    max,
                    front,
                    priority: (seg.serial, n as u32),
                };
                z.blocks.push(b);
            }
        }
        if seg.curve.is_straight() {
            for d in drafts(&seg.curve, depth, seg.reserve()) {
                if gridded[usize::from(d.side == Side::Left)] {
                    continue;
                }
                let (lattice, min, max, front) = place(z, &d);
                let b = Block {
                    segment: s,
                    side: d.side,
                    lattice,
                    min,
                    max,
                    front,
                    priority: (seg.serial, d.sub),
                };
                z.blocks.push(b);
            }
        } else {
            for (k, side) in [Side::Right, Side::Left].into_iter().enumerate() {
                if gridded[k] {
                    continue;
                }
                let (lattice, rects) = place_strip(z, roads, s, side, depth);
                for (k, (min, max, front)) in rects.into_iter().enumerate() {
                    let b = Block {
                        segment: s,
                        side,
                        lattice,
                        min,
                        max,
                        front,
                        priority: (seg.serial, k as u32),
                    };
                    z.blocks.push(b);
                }
            }
        }
        z.built_for.insert(s, (seg.curve, seg.serial));
    }
    let mut links_before = BTreeMap::new();
    for (_, plan) in fp.plans.values() {
        if let Some(plan) = plan {
            link_bands(z, &grid_ix, plan, &mut links_before);
        }
    }
    // What changed: the edited roads, and every road whose blocks came out
    // other than they were; with the land of grids whose bands now join
    // otherwise.
    let mut new_of: BTreeMap<SegmentId, Vec<Block>> = BTreeMap::new();
    for b in &z.blocks[first_new..] {
        new_of.entry(b.segment).or_default().push(b.clone());
    }
    for v in old.values_mut().chain(new_of.values_mut()) {
        v.sort_by(|a, b| a.side.cmp(&b.side).then(a.priority.cmp(&b.priority)));
    }
    let mut redone: Vec<SegmentId> = Vec::new();
    for &s in &changed {
        let (was, now) = (old.get(&s), new_of.get(&s));
        if !edited.contains(&s) && was == now {
            continue;
        }
        redone.push(s);
        for b in was.into_iter().flatten().chain(now.into_iter().flatten()) {
            boxes.push(block_bounds(z, b));
        }
        if let Some(c) = old_curve.get(&s) {
            boxes.push(c.bounds());
        }
        if let Some(seg) = roads.segments.get(s) {
            boxes.push(seg.curve.bounds());
        }
    }
    let relinked: BTreeSet<LatticeId> = links_before
        .iter()
        .filter(|(l, k)| z.band_links.get(l) != k.as_ref())
        .map(|(l, _)| *l)
        .collect();
    if !relinked.is_empty() {
        for b in &z.blocks {
            if relinked.contains(&b.lattice) {
                boxes.push(block_bounds(z, b));
            }
        }
    }
    z.blocks.sort_by(|a, b| {
        a.segment
            .cmp(&b.segment)
            .then(a.side.cmp(&b.side))
            .then(a.priority.cmp(&b.priority))
    });
    let to = z.roads_version;
    world.cache.block_log.push((from, to, redone));
    world
        .cache
        .block_ix
        .update(&world.zoning, world.map, from, &changed, Some(grid_ix));
    let m = 2.0 * CELL_SIZE;
    let boxes: Vec<([f32; 2], [f32; 2])> = boxes
        .into_iter()
        .map(|(lo, hi)| ([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]))
        .collect();
    drop(_place);
    let _p = crate::prof::span("blocks.resolve");
    let doomed = resolve(world, &boxes);
    let gone = gc_lattices(&mut world.zoning);
    world.cache.block_ix.grids_gone(&gone);
    world.versions.grid += 1;
    crate::changes::note_all(world, crate::changes::Kind::Grid, &boxes);
    doomed
}

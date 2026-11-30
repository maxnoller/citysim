//! Squares in the walking network (#90): people walk across a square, corner
//! to corner and to the doors round it, instead of round its edge; a
//! pedestrian street in front of a square joins it without a kerb. And the
//! people the interface shows on a square at midday (`people_on_squares`).

use super::*;
use crate::zoning::CellRef;
use crate::{Facing, Zone};

/// The cells of squares a walk may cross, sorted: zoned `Square`, covered by
/// a block, not under a road. What the walking network was made for.
pub(crate) fn square_cells(world: &World) -> Vec<CellRef> {
    let mut v: Vec<CellRef> = world
        .zoning
        .cells()
        .filter(|(_, x)| x.zone == Some(Zone::Square) && x.covered && x.blocked != Some(crate::zoning::Blocked::Road))
        .map(|(c, _)| c)
        .collect();
    v.sort_unstable();
    v
}

/// The cells of squares, kept until the zones or the blocks change (one pass
/// over the cells when they do, as the fields' own list of squares).
pub(crate) fn squares_now(world: &mut World) -> std::sync::Arc<Vec<CellRef>> {
    let key = (world.zoning.zones_version, world.zoning.roads_version);
    if let Some((k, v)) = &world.cache.walk_squares
        && *k == key
    {
        return v.clone();
    }
    let _p = crate::prof::span("walk.squares");
    let v = std::sync::Arc::new(square_cells(world));
    world.cache.walk_squares = Some((key, v.clone()));
    v
}

/// Squares: groups of square cells next to each other, on one lattice or
/// across lattices (a square painted over the strips of curved streets, or
/// the blocks of two streets with open land between): centres within
/// `JOIN_M`.
fn regions(world: &World, cells: &[CellRef]) -> Vec<Vec<CellRef>> {
    let centres: Vec<[f32; 2]> = cells
        .iter()
        .map(|&c| world.zoning.cell_center(c).unwrap_or([f32::MAX, f32::MAX]))
        .collect();
    let mut parent: Vec<usize> = (0..cells.len()).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    // Sorted by x: only those within reach along x are compared.
    let mut by_x: Vec<usize> = (0..cells.len()).collect();
    by_x.sort_by(|&a, &b| centres[a][0].total_cmp(&centres[b][0]).then(a.cmp(&b)));
    for (n, &a) in by_x.iter().enumerate() {
        for &b in &by_x[n + 1..] {
            if centres[b][0] - centres[a][0] > JOIN_M {
                break;
            }
            if geom::dist(centres[a], centres[b]) <= JOIN_M {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                if ra != rb {
                    parent[ra.max(rb)] = ra.min(rb);
                }
            }
        }
    }
    let mut by: BTreeMap<usize, Vec<CellRef>> = BTreeMap::new();
    for (k, &c) in cells.iter().enumerate() {
        let r = root(&mut parent, k);
        by.entry(r).or_default().push(c);
    }
    by.into_values().collect()
}

/// Is `p` on a cell of the square or within `SEAM_M` of one (the seams
/// between the cells of two lattices)?
fn near_quad(q: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    const SEAM_M: f32 = 1.0;
    in_quad(q, p)
        || (0..4).any(|k| {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            let ab = geom::sub(b, a);
            let l2 = geom::dot(ab, ab).max(1e-9);
            let t = (geom::dot(geom::sub(p, a), ab) / l2).clamp(0.0, 1.0);
            geom::dist(p, [a[0] + ab[0] * t, a[1] + ab[1] * t]) <= SEAM_M
        })
}

/// Is `p` inside the convex quadrilateral `q` (either winding)?
fn in_quad(q: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    let mut sign = 0.0f32;
    for k in 0..4 {
        let c = geom::cross(geom::sub(q[(k + 1) % 4], q[k]), geom::sub(p, q[k]));
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

/// Cells of squares this near each other are one square, metres.
const JOIN_M: f32 = 30.0;

/// Most entries a square gets (its paths go between every two).
const MAX_ENTRIES: usize = 40;
/// Entries closer than this along one pavement are one.
const ENTRY_GAP_M: f32 = 3.0;

/// Where a walk enters a square from a pavement: the pavement edge and the
/// metres along it, the point there, the point just inside the square, and
/// for a pedestrian street in front the point on its far pavement.
struct Entry {
    edge: u32,
    along: f32,
    inner: [f32; 2],
    across: Option<(u32, f32)>,
}

/// Paths across every square: from the pavement in front of each front-row
/// cell (one every cell, about 8 m) a step onto the square, and between
/// every two such steps a straight path where it stays on the square; from
/// the far pavement of a pedestrian street in front, straight across onto
/// it. Pavement edges are split where the paths join them. True when
/// anything was added (the pavement index is then made again).
pub(super) fn square_walks(world: &World, net: &mut WalkNet, cells: &[CellRef]) -> bool {
    let z = &world.zoning;
    let mut any = false;
    for region in regions(world, cells) {
        let quads: Vec<[[f32; 2]; 4]> = region.iter().filter_map(|&c| z.cell_corners(c)).collect();
        // The roads near it (a path never crosses a carriageway).
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for q in &quads {
            for p in q {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        let m = JOIN_M;
        let near_roads: Vec<&crate::roads::RoadSegment> = world
            .roads
            .segments
            .values()
            .filter(|seg| {
                let (a, b) = seg.curve.bounds();
                a[0] <= hi[0] + m && b[0] >= lo[0] - m && a[1] <= hi[1] + m && b[1] >= lo[1] - m
            })
            .collect();
        // On the square, or on open land beside it: no road, no building,
        // no zone of another kind.
        let on_square = |p: [f32; 2]| {
            if quads.iter().any(|q| near_quad(q, p)) {
                return true;
            }
            if near_roads
                .iter()
                .any(|seg| seg.nearest(p).1 < seg.kind.half_width_m() + pavement_m(seg.kind) * 0.5)
            {
                return false;
            }
            z.cell_at(p)
                .and_then(|c| z.cell(c))
                .is_none_or(|x| x.building.is_none() && x.zone.is_none_or(|k| k == Zone::Square))
        };
        let mut entries: Vec<Entry> = Vec::new();
        for &c in &region {
            let Some(x) = z.cell(c) else { continue };
            if x.fronts == 0 {
                continue;
            }
            let Some(l) = z.lattice(c.lattice) else { continue };
            for f in Facing::ALL {
                if !x.fronts_on(f) {
                    continue;
                }
                let (di, dj) = f.offset();
                let (ci, cj) = (c.i as f32 + 0.5, c.j as f32 + 0.5);
                let edge_pt = l.world_at(ci + 0.5 * di as f32, cj + 0.5 * dj as f32);
                let inner = l.world_at(ci + 0.3 * di as f32, cj + 0.3 * dj as f32);
                let Some((edge, along, at)) = net.snap(edge_pt, 7.0) else {
                    continue;
                };
                let across = pedestrian_across(world, net, c, f, at);
                entries.push(Entry {
                    edge,
                    along,
                    inner,
                    across,
                });
            }
        }
        entries.sort_by(|a, b| (a.edge, a.along).partial_cmp(&(b.edge, b.along)).expect("finite"));
        entries.dedup_by(|b, a| a.edge == b.edge && (b.along - a.along).abs() < ENTRY_GAP_M);
        if entries.len() > MAX_ENTRIES {
            // Every so many, evenly.
            let n = entries.len();
            let mut k = 0;
            entries.retain(|_| {
                let keep = k == 0 || k * MAX_ENTRIES / n != (k - 1) * MAX_ENTRIES / n;
                k += 1;
                keep
            });
        }
        if entries.len() < 2 {
            continue;
        }
        // The pavement points the paths join, the pedestrian streets' far
        // ones too.
        let mut splits: Vec<(u32, f32)> = entries.iter().map(|e| (e.edge, e.along)).collect();
        splits.extend(entries.iter().filter_map(|e| e.across));
        let ids = split_edges(net, &splits);
        let mut inner_ids = Vec::with_capacity(entries.len());
        let mut across_k = entries.len();
        for (k, e) in entries.iter().enumerate() {
            let p = ids[k];
            let q = net.add_point(e.inner);
            net.add_edge(p, q, EdgeKind::Square, vec![net.points[p as usize], e.inner]);
            if e.across.is_some() {
                let r = ids[across_k];
                across_k += 1;
                if r != p {
                    net.add_edge(
                        r,
                        q,
                        EdgeKind::Square,
                        vec![net.points[r as usize], net.points[p as usize], e.inner],
                    );
                }
            }
            inner_ids.push(q);
        }
        for a in 0..entries.len() {
            for b in a + 1..entries.len() {
                // (Along one stretch of pavement the pavement serves.)
                if entries[a].edge == entries[b].edge {
                    continue;
                }
                let (p, q) = (entries[a].inner, entries[b].inner);
                let d = geom::dist(p, q);
                if d < 1.0 {
                    continue;
                }
                let n = (d / 2.0).ceil() as usize;
                let inside = (1..n).all(|k| {
                    let t = k as f32 / n as f32;
                    on_square([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t])
                });
                if inside {
                    net.add_edge(inner_ids[a], inner_ids[b], EdgeKind::Square, vec![p, q]);
                }
            }
        }
        any = true;
    }
    any
}

/// A cell of a square in front of a pedestrian street: the point on the
/// street's far pavement straight across from `at` (people step across the
/// street onto the square; there is no kerb to keep to).
fn pedestrian_across(world: &World, net: &WalkNet, c: CellRef, f: Facing, at: [f32; 2]) -> Option<(u32, f32)> {
    let b = world.zoning.blocks.iter().find(|b| b.front == f && b.in_front_row(c))?;
    let seg = world.roads.segments.get(b.segment)?;
    if seg.kind != RoadKind::Pedestrian {
        return None;
    }
    let (_, _, q) = seg.nearest(at);
    let far = [2.0 * q[0] - at[0], 2.0 * q[1] - at[1]];
    let (e, along, _) = net.snap(far, 1.5)?;
    Some((e, along))
}

/// Split pavement edges at `(edge, metres along)`: the point at each, in the
/// order asked (an end of the edge where the split falls within 0.3 m of
/// it).
fn split_edges(net: &mut WalkNet, at: &[(u32, f32)]) -> Vec<u32> {
    let mut out = vec![u32::MAX; at.len()];
    let mut by: BTreeMap<u32, Vec<(usize, f32)>> = BTreeMap::new();
    for (k, &(e, d)) in at.iter().enumerate() {
        by.entry(e).or_default().push((k, d));
    }
    for (e, mut list) in by {
        list.sort_by(|a, b| a.1.total_cmp(&b.1));
        let edge = net.edges[e as usize].clone();
        // The cuts: (metres, point), the ends included.
        let mut cuts: Vec<(f32, u32)> = vec![(0.0, edge.a)];
        for &(k, d) in &list {
            let id = if d <= 0.3 {
                edge.a
            } else if d >= edge.len - 0.3 {
                edge.b
            } else {
                match cuts.last() {
                    Some(&(last, id)) if d - last < 0.3 => id,
                    _ => {
                        let id = net.add_point(poly_at(&edge.pts, d));
                        cuts.push((d, id));
                        id
                    }
                }
            };
            out[k] = id;
        }
        cuts.push((edge.len, edge.b));
        if cuts.len() <= 2 {
            continue;
        }
        // The first piece takes the edge's place, the rest are added.
        for w in 0..cuts.len() - 1 {
            let ((d0, p0), (d1, p1)) = (cuts[w], cuts[w + 1]);
            let mut pts = poly_slice(&edge.pts, d0, d1);
            pts[0] = net.points[p0 as usize];
            *pts.last_mut().expect("two points") = net.points[p1 as usize];
            if w == 0 {
                let len = poly_len(&pts);
                let mut bb = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
                for q in &pts {
                    bb = [bb[0].min(q[0]), bb[1].min(q[1]), bb[2].max(q[0]), bb[3].max(q[1])];
                }
                net.bounds[e as usize] = bb;
                let ed = &mut net.edges[e as usize];
                ed.b = p1;
                ed.len = len;
                ed.pts = pts;
            } else {
                net.add_edge(p0, p1, edge.kind, pts);
            }
        }
    }
    out
}

/// Someone out on a square: a visitor of a café, restaurant or shop by it,
/// sitting or standing on one of its cells while they are there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnSquare {
    pub citizen: crate::CitizenId,
    /// The building they are visiting.
    pub building: BuildingId,
    /// The square's cell they are on.
    pub cell: CellRef,
    /// Seated (on a bench, at a café table) rather than standing.
    pub sitting: bool,
    /// A stable number for where on the cell and which way they face.
    pub seed: u32,
}

/// The hours around midday when people go out onto the squares, and the
/// share of a square-side building's visitors out on it then.
const OUT_FROM_H: f32 = 10.5;
const OUT_UNTIL_H: f32 = 16.5;
const OUT_SHARE: u32 = 70;
/// Residents at home by a square go out on it this share as often as
/// visitors, per cent.
const RESIDENT_SHARE: u32 = 45;
/// Visitors of a building whose front is this near a square go out onto it,
/// metres.
const OUT_REACH_M: f32 = 40.0;
/// Workers by a square take their lunch out on it between these hours, this
/// share of them, per cent.
const LUNCH_FROM_H: f32 = 11.75;
const LUNCH_UNTIL_H: f32 = 13.75;
const LUNCH_SHARE: u32 = 40;

/// Who is out on the squares now (a view for the interface: the visitors
/// of buildings by a square spend part of their stay out on it around
/// midday, their staff their lunch hour, their residents at home some of
/// the day, the same people for the whole visit, sitting more often
/// than standing, on the cells nearest the building). The rules count them
/// inside the building they visit.
pub fn people_on_squares(world: &World) -> Vec<OnSquare> {
    let h = world.time.hour();
    if !(OUT_FROM_H..OUT_UNTIL_H).contains(&h) {
        return Vec::new();
    }
    let squares = &world.walking.net.squares;
    if squares.is_empty() {
        return Vec::new();
    }
    // Fewer at the ends of the window.
    let share = if (11.5..15.5).contains(&h) {
        OUT_SHARE
    } else {
        OUT_SHARE / 2
    };
    let centres: Vec<(CellRef, [f32; 2])> = squares
        .iter()
        .filter_map(|&c| Some((c, world.zoning.cell_center(c)?)))
        .collect();
    let mut out = Vec::new();
    for (b, place) in world.people.places.iter() {
        if place.guests.is_empty() && place.households.is_empty() {
            continue;
        }
        let Some(bld) = world.buildings.get(b) else { continue };
        let f = bld.front_dir();
        let (_, d) = bld.size();
        let c = bld.center();
        let half = d as f32 * crate::CELL_SIZE * 0.5;
        let front = [c[0] + f[0] * half, c[1] + f[1] * half];
        let mut near: Vec<(f32, CellRef)> = centres
            .iter()
            .map(|&(cell, p)| (geom::dist(p, front), cell))
            .filter(|x| x.0 <= OUT_REACH_M)
            .collect();
        if near.is_empty() {
            continue;
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.truncate(20);
        // Visitors, and residents at home (the retired, children, those
        // with the day off), fewer of those.
        let home = place
            .households
            .iter()
            .filter_map(|&h| world.households.get(h))
            .flat_map(|h| h.citizens.iter().copied());
        let guests = place.guests.iter().copied();
        let lunch = (LUNCH_FROM_H..LUNCH_UNTIL_H).contains(&h);
        for (id, visitor) in guests.map(|g| (g, true)).chain(home.map(|r| (r, false))) {
            let Some(cz) = world.citizens.get(id) else { continue };
            let pick = match cz.activity {
                crate::Activity::Leisure | crate::Activity::Shopping if visitor => share,
                crate::Activity::Working if visitor && lunch => LUNCH_SHARE,
                crate::Activity::Home if !visitor && cz.location == crate::citizens::Location::In(b) => {
                    share * RESIDENT_SHARE / 100
                }
                _ => continue,
            };
            // The same for the whole visit (or stay in, or shift): by person
            // and the tick they leave.
            let seed = mix(cz.seed as u64 ^ cz.until_tick.rotate_left(17)) as u32;
            if seed % 100 >= pick {
                continue;
            }
            out.push(OnSquare {
                citizen: id,
                building: b,
                cell: near[(seed / 100) as usize % near.len()].1,
                sitting: !(seed / 1000).is_multiple_of(3),
                seed,
            });
        }
    }
    out
}

/// A well-mixed number from `x` (splitmix64).
fn mix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

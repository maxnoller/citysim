//! Regression tests for defects found by review and fuzzing. Each test
//! failed before its fix.

mod common;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use citysim_sim::*;
use common::*;

/// A square mesh of streets every `step` cells over `x0..=x1`, `y0..=y1`,
/// joined to the highway stub.
fn mesh(w: &mut World, x0: i32, x1: i32, y0: i32, y1: i32, step: usize) {
    let money = w.economy.money;
    w.economy.money = i64::MAX / 4;
    for x in (x0..=x1).step_by(step) {
        road(w, (x, y0), (x, y1));
    }
    for y in (y0..=y1).step_by(step) {
        road(w, (x0, y), (x1, y));
    }
    road(w, (11, 128), (x0, 128));
    w.economy.money = money;
}

/// Every road edit makes all cars reconsider their routes. Those re-plans
/// used to get the whole per-tick path budget first, so while a player kept
/// editing roads in a busy city no waiting trip ever got a car: departures
/// piled up and were all cancelled (counting as hopeless commutes).
#[test]
fn road_edits_do_not_starve_departures() {
    // The same busy mesh with and without the edits: the departures still
    // waiting at the end may only be those whose kerb is full (the control
    // run has them too), not ones starved of route searches.
    let edited = waiting_after(true);
    let control = waiting_after(false);
    assert!(
        edited <= control + 3,
        "{edited} trips still waiting for a car after 12 s of edits ({control} without)"
    );
    assert!(control < 20, "{control} trips waiting without edits");
}

/// Departures still waiting after 12 s on a busy mesh, with a road edit
/// every other tick or without.
fn waiting_after(edits: bool) -> usize {
    let mut w = World::new(3);
    mesh(&mut w, 12, 87, 98, 158, 3);
    let mut r = Rng::new(5);
    let mut far = || {
        let x = 12 + 3 * r.below(26) as i32;
        let y = 98 + 3 * r.below(21) as i32;
        c(x, y).center()
    };
    for _ in 0..300 {
        let (a, b) = (far(), far());
        traffic::debug_request(&mut w, a, b);
    }
    for _ in 0..60 {
        w.step();
    }
    assert!(w.vehicles.len() > 150, "cars on the road: {}", w.vehicles.len());
    for _ in 0..100 {
        let (a, b) = (far(), far());
        traffic::debug_request(&mut w, a, b);
    }
    // The player keeps editing a spur far away: every other tick a road
    // edit (build, then bulldoze it again).
    for t in 0..240 {
        if edits && t % 2 == 0 {
            road(&mut w, (200, 20), (200, 21));
        } else if edits {
            w.apply(Command::Bulldoze {
                min: c(200, 20),
                max: c(200, 21),
            })
            .unwrap();
        }
        w.step();
    }
    w.traffic.pending.len()
}

/// `avg_commute_s` only moves when a car commute finishes. When a city
/// with long commutes emptied out, the stale average stayed forever: with
/// no households nobody could commute to correct it, residential demand was
/// pinned at the bottom and a freshly built town never grew again.
#[test]
fn stale_commute_average_does_not_freeze_an_empty_city() {
    let mut w = World::new(9);
    w.economy.money = 100_000;
    // Homes and jobs at opposite ends of a very long loop.
    road(&mut w, (11, 128), (250, 128));
    road(&mut w, (250, 128), (250, 140));
    road(&mut w, (250, 140), (12, 140));
    zone(&mut w, (12, 126), (40, 127), Zone::Residential);
    zone(&mut w, (12, 141), (40, 142), Zone::Commercial);
    zone(&mut w, (12, 138), (40, 139), Zone::Industrial);
    while w.traffic.avg_commute_s < 200.0 {
        assert!(w.time.tick < 5 * DAY, "commutes never got long");
        w.step();
    }
    // Wipe the town and build a compact one next to the highway.
    w.economy.money = 50_000;
    w.apply(Command::Bulldoze {
        min: c(0, 0),
        max: c(255, 255),
    })
    .unwrap();
    w.apply(Command::SetZone {
        min: c(0, 0),
        max: c(255, 255),
        zone: None,
    })
    .unwrap();
    for _ in 0..HOUR {
        w.step();
    }
    assert_eq!(w.households.len(), 0);
    road(&mut w, (11, 128), (40, 128));
    road(&mut w, (11, 133), (40, 133));
    road(&mut w, (20, 120), (20, 136));
    zone(&mut w, (12, 120), (40, 127), Zone::Residential);
    zone(&mut w, (12, 129), (40, 130), Zone::Commercial);
    zone(&mut w, (12, 131), (40, 136), Zone::Industrial);
    let end = w.time.tick + DAY;
    while w.time.tick < end {
        w.step();
    }
    assert!(
        w.households.len() > 20 && w.buildings.len() > 10,
        "the new town never grew: {} households, {} buildings, avg commute {}",
        w.households.len(),
        w.buildings.len(),
        w.traffic.avg_commute_s
    );
}

/// What a bulldoze must leave: every piece without an end in the
/// rectangle, plus all highway pieces.
fn expected_after_bulldoze(before: &BTreeSet<(Cell, Cell, bool)>, rect: CellRect) -> BTreeSet<(Cell, Cell, bool)> {
    before
        .iter()
        .copied()
        .filter(|&(a, b, hw)| hw || !(rect.contains(a) || rect.contains(b)))
        .collect()
}

/// Bulldoze planning looked up every road piece with a scan over all
/// segments, per road cell and direction, and execution did the same per
/// piece. On a dense map a full-map drag took seconds per preview (the UI
/// previews every frame) and seconds to apply.
#[test]
fn bulldoze_preview_and_apply_scale_on_a_dense_map() {
    let mut w = World::new(4);
    mesh(&mut w, 12, 250, 4, 250, 6);
    // Diagonals through the mesh as well.
    w.economy.money = i64::MAX / 4;
    for k in (0..200).step_by(12) {
        let _ = w.apply(Command::BuildRoad {
            from: c(12 + k, 4),
            to: c(12 + k + 40, 44),
            kind: citysim_sim::RoadKind::Street,
        });
    }
    check_roads(&w);
    let before = pieces(&w);
    assert!(w.roads.segments.len() > 1500, "{}", w.roads.segments.len());
    let all = Command::Bulldoze {
        min: c(0, 0),
        max: c(255, 255),
    };
    let t = Instant::now();
    let p = w.preview(&all).unwrap();
    let preview_time = t.elapsed();
    assert!(p.cells.len() > 10_000, "{}", p.cells.len());

    // Partial bulldoze first: exact result, then the rest.
    let rect = CellRect::from_corners(c(30, 30), c(130, 140));
    let t = Instant::now();
    w.apply(Command::Bulldoze {
        min: rect.min,
        max: rect.max,
    })
    .unwrap();
    let partial_time = t.elapsed();
    check_roads(&w);
    assert_eq!(pieces(&w), expected_after_bulldoze(&before, rect));

    let t = Instant::now();
    w.apply(all).unwrap();
    let apply_time = t.elapsed();
    w.check_invariants().unwrap();
    assert_eq!(w.roads.segments.len(), 1, "only the highway is left");
    let limit = Duration::from_millis(400);
    assert!(
        preview_time < limit && partial_time < limit && apply_time < limit,
        "preview {preview_time:?}, partial apply {partial_time:?}, apply {apply_time:?}"
    );
}

/// Roads not lying on cell centres are never built by commands, but the
/// graph allows them: bulldozing one still removes exactly the pieces in
/// the rectangle (slow path).
#[test]
fn bulldoze_handles_a_segment_off_the_cell_centres() {
    let mut w = World::new(6);
    let y = 60;
    let a = w.roads.add_node([20.0 * CELL_SIZE + 1.0, (y as f32 + 0.5) * CELL_SIZE]);
    let b = w.roads.add_node([31.0 * CELL_SIZE - 1.0, (y as f32 + 0.5) * CELL_SIZE]);
    w.roads.add_segment(a, b, RoadKind::Street);
    w.versions.roads += 1;
    w.step();
    w.check_invariants().unwrap();
    let out = w
        .apply(Command::Bulldoze {
            min: c(24, y - 3),
            max: c(26, y + 3),
        })
        .unwrap();
    assert_eq!(out.cells, vec![c(24, y), c(25, y), c(26, y)]);
    w.check_invariants().unwrap();
    for x in 20..=30 {
        assert_eq!(w.grid_view().is_road(c(x, y)), !(24..=26).contains(&x), "{x}");
    }
    assert_eq!(w.roads.segments.len(), 3, "highway and the two remaining ends");
}

/// A ring road with one link to the highway and some trips on it.
fn ring_with_trips() -> World {
    let mut w = World::new(8);
    road(&mut w, (11, 128), (40, 128));
    for (a, b) in [
        ((40, 120), (60, 120)),
        ((60, 120), (60, 136)),
        ((60, 136), (40, 136)),
        ((40, 136), (40, 120)),
    ] {
        road(&mut w, a, b);
    }
    for k in 0..20 {
        let from = c(41 + k % 18, 120).center();
        let to = c(41 + (k * 7) % 18, 136).center();
        traffic::debug_request(&mut w, from, to);
    }
    w
}

/// A segment with a negative speed limit (only from a corrupt save, or a
/// front end writing the public field) gives negative edge costs: the
/// search's back-pointers formed a cycle and rebuilding the route pushed
/// segments forever until the process ran out of memory.
#[test]
fn negative_edge_costs_do_not_hang_the_path_search() {
    let mut w = ring_with_trips();
    for seg in w.roads.segments.values_mut() {
        if seg.kind == RoadKind::Street {
            seg.speed_limit = -seg.speed_limit;
        }
    }
    for _ in 0..200 {
        w.step();
    }
    w.check_sim_invariants().unwrap();
}

/// Saves that decode but carry damage the sim cannot survive (bad road
/// graph or numbers, wrong grid size) are rejected on load instead of
/// crashing or hanging the game later.
#[test]
fn load_rejects_inconsistent_saves() {
    let mut w = ring_with_trips();
    for _ in 0..100 {
        w.step();
    }
    assert!(World::load(&w.save()).is_ok());
    let corrupt = |f: &dyn Fn(&mut World)| {
        let mut bad = w.clone();
        f(&mut bad);
        matches!(World::load(&bad.save()), Err(LoadError::Corrupt(_)))
    };
    let street = w
        .roads
        .segments
        .iter()
        .find(|(_, s)| s.kind == RoadKind::Street)
        .unwrap()
        .0;
    assert!(corrupt(&|b| b.roads.segments[street].speed_limit = -1.0));
    assert!(corrupt(&|b| b.roads.segments[street].speed_limit = f32::NAN));
    assert!(corrupt(&|b| b.roads.segments[street].capacity = [f32::INFINITY; 2]));
    assert!(corrupt(&|b| b.roads.segments[street].length *= 2.0));
    assert!(corrupt(&|b| b.zoning.lattices.clear()));
    assert!(corrupt(&|b| b.zoning.blocks[0].lattice = citysim_sim::LatticeId(999)));
    assert!(corrupt(&|b| {
        let n = b.roads.add_node([3.0, 3.0]);
        b.roads.segments[street].b = n;
    }));
    assert!(corrupt(&|b| b.economy.tax_rate = f32::NAN));
    assert!(corrupt(&|b| {
        let n = b.roads.segments[street].a;
        b.roads.nodes[n].pos = [f32::NAN, 0.0];
    }));
}

/// Changing a road's kind (the upgrade tool, avenue to street) rebuilds
/// the junctions at its ends with other turns; the cars inside those boxes
/// must be put on the new turns. They were skipped (a kind change leaves
/// the road's blocks, which note the edit for traffic, as they were): a car
/// kept a turn the junction no longer had and the next step panicked.
#[test]
fn a_change_of_kind_re_anchors_the_cars_in_its_junctions() {
    let mut w = common::world();
    common::build(&mut w, (11, 128), (60, 128), RoadKind::Avenue).unwrap();
    common::build(&mut w, (35, 110), (35, 146), RoadKind::Avenue).unwrap();
    common::zone(&mut w, (12, 129), (34, 140), Zone::Residential);
    common::zone(&mut w, (36, 116), (59, 127), Zone::Commercial);
    common::zone(&mut w, (36, 129), (59, 140), Zone::Industrial);
    let node = w.roads.node_at(common::c(35, 128).center()).unwrap();
    let mut changed = 0;
    for _ in 0..3 * common::DAY {
        w.step();
        // A car in the crossing of avenues on one of its last turns: a
        // street arm leaves the junction fewer.
        let full = w.traffic.junction_states.get(node).map_or(0, |j| j.movements.len());
        let high = w
            .vehicles
            .values()
            .filter_map(|v| v.junction.filter(|j| j.node == node).map(|j| j.movement as usize))
            .max();
        if high.is_none_or(|m| m + 8 < full) {
            continue;
        }
        let arms = w.roads.nodes[node].segments.clone();
        let Some(&s) = arms.iter().find(|&&s| w.roads.segments[s].kind == RoadKind::Avenue) else {
            break;
        };
        let len = w.roads.segments[s].length;
        w.apply(Command::SetRoadKind {
            segment: s,
            from_m: 0.0,
            to_m: len,
            kind: RoadKind::Street,
        })
        .unwrap();
        w.check_sim_invariants().unwrap();
        for v in w.vehicles.values() {
            if let Some(j) = v.junction {
                let n = w.traffic.junction_states.get(j.node).map_or(0, |s| s.movements.len());
                assert!((j.movement as usize) < n, "a car keeps a turn the junction lost");
            }
        }
        World::load(&w.save()).expect("the world after the change saves and loads");
        for _ in 0..20 {
            w.step();
        }
        // Back to an avenue for the next try.
        let len = w.roads.segments.get(s).map_or(0.0, |x| x.length);
        if len > 0.0 {
            let _ = w.apply(Command::SetRoadKind {
                segment: s,
                from_m: 0.0,
                to_m: len,
                kind: RoadKind::Avenue,
            });
        }
        changed += 1;
        if changed == 6 {
            break;
        }
    }
    assert!(changed > 0, "no car on a late turn in the junction's box");
}

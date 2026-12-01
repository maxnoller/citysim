//! Checks and helpers shared by the integration tests.
#![allow(dead_code)]

use std::collections::BTreeSet;

use citysim_sim::*;

pub mod actions;

pub const DAY: u64 = balance::TICKS_PER_DAY as u64;
pub const HOUR: u64 = balance::TICKS_PER_HOUR as u64;

/// `f` over `items` on one thread each, results in the order of `items`:
/// for tests that grow several independent cities (same worlds, same
/// assertions; the test takes as long as its slowest city).
pub fn par_map<I: Send, T: Send>(items: impl IntoIterator<Item = I>, f: impl Fn(I) -> T + Sync) -> Vec<T> {
    let f = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = items.into_iter().map(|i| s.spawn(move || f(i))).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

pub fn c(x: i32, y: i32) -> Cell {
    Cell::new(x, y)
}

/// A new world with money that never runs out (seed 5).
pub fn world() -> World {
    let mut w = World::new(5);
    w.economy.money = i64::MAX / 4;
    w
}

/// Build a street between two cells (must succeed).
pub fn road(w: &mut World, a: (i32, i32), b: (i32, i32)) {
    w.apply(Command::BuildRoad {
        from: c(a.0, a.1),
        to: c(b.0, b.1),
        kind: citysim_sim::RoadKind::Street,
    })
    .unwrap();
}

/// Zone the cell rectangle between two corners (must succeed).
pub fn zone(w: &mut World, a: (i32, i32), b: (i32, i32), z: Zone) {
    w.apply(Command::SetZone {
        min: c(a.0, a.1),
        max: c(b.0, b.1),
        zone: Some(z),
    })
    .unwrap();
}

/// The two-district grid town, grown for a day and a half (everyone
/// housed, shops and works staffed).
pub fn town() -> World {
    let mut w = World::new(5);
    scenarios::prebuilt(&mut w, |w| scenarios::two_districts(w, true));
    while w.time.tick < DAY + 6 * HOUR {
        w.step();
    }
    w
}

/// Build a road of `kind` between two cells.
pub fn build(w: &mut World, a: (i32, i32), b: (i32, i32), kind: RoadKind) -> Result<Outcome, CommandError> {
    w.apply(Command::BuildRoad {
        from: c(a.0, a.1),
        to: c(b.0, b.1),
        kind,
    })
}

// ------------------------------------------------------------- checks ----

/// Consistency checks beyond `check_sim_invariants`, cheap enough to run
/// after every command. `after_step`: the world was just stepped (segment
/// loads and junction tables are fresh).
pub fn check_consistency(w: &World, after_step: bool) {
    if let Err(e) = w.check_sim_invariants() {
        panic!("sim invariants at tick {}: {e}", w.time.tick);
    }
    if after_step && let Err(e) = w.check_derived() {
        panic!("derived state at tick {}: {e}", w.time.tick);
    }
    let tick = w.time.tick;
    // Every vehicle has a trip, its pose matches its segment and progress.
    for (vid, v) in w.vehicles.iter() {
        let trip = w.traffic.trips.get(vid);
        assert!(trip.is_some(), "tick {tick}: {vid:?} has no trip");
        let t = trip.unwrap();
        if t.needs_route {
            assert!(t.queued, "tick {tick}: {vid:?} needs a route but is not queued");
        }
        if t.queued {
            assert!(
                w.traffic.replan.contains(&vid),
                "tick {tick}: {vid:?} marked queued but not in the queue"
            );
        }
        let s = v.segment.unwrap();
        let seg = &w.roads.segments[s];
        if let Some(jm) = v.junction {
            let j = w.traffic.junction_states.get(jm.node).expect("box junction exists");
            let m = &j.movements[jm.movement as usize];
            assert!(
                jm.distance >= 0.0 && jm.distance <= m.length + 0.01,
                "tick {tick}: {vid:?} {jm:?}"
            );
            assert_eq!(jm.from, s, "tick {tick}: {vid:?} box from");
            assert_eq!(v.route.first(), Some(&jm.to), "tick {tick}: {vid:?} box to");
            continue;
        }
        let pa = w.roads.nodes[seg.a].pos;
        let pb = w.roads.nodes[seg.b].pos;
        let (from, to) = if v.forward { (pa, pb) } else { (pb, pa) };
        let f = (v.progress / seg.length).clamp(0.0, 1.0);
        let want = [from[0] + (to[0] - from[0]) * f, from[1] + (to[1] - from[1]) * f];
        let d = ((want[0] - v.pos[0]).powi(2) + (want[1] - v.pos[1]).powi(2)).sqrt();
        assert!(d < 0.05, "tick {tick}: {vid:?} pose off by {d} m");
        assert!(
            v.speed.is_finite() && v.speed >= 0.0,
            "tick {tick}: {vid:?} speed {}",
            v.speed
        );
        assert!(v.heading.is_finite());
    }
    // Households: a car on the road is driven by a member; no more cars
    // out (on the road, waiting to start or parked) than it owns.
    for (hid, h) in w.households.iter() {
        assert!(h.members >= 1, "tick {tick}: {hid:?} is empty");
        if let Some(v) = h.vehicle {
            let driver = w.traffic.trips.get(v).and_then(|t| t.citizen);
            assert!(
                driver.is_some_and(|d| h.citizens.contains(&d)),
                "tick {tick}: {hid:?} car {v:?} not driven by a member"
            );
        }
        let waiting = w.traffic.pending.iter().filter(|d| d.household == Some(hid)).count();
        let cars_out = h.citizens.iter().filter(|&&c| w.citizens[c].has_car).count();
        assert!(
            cars_out <= h.cars as usize,
            "tick {tick}: {hid:?} {cars_out} cars out of {}",
            h.cars
        );
        assert!(
            waiting <= h.cars as usize + 1,
            "tick {tick}: {hid:?} has {waiting} departures for {} cars",
            h.cars
        );
    }
    // Every citizen is in exactly one place: inside an existing building,
    // or on a trip (in a car on the road, waiting for it, or off screen).
    for (cid, c) in w.citizens.iter() {
        match &c.location {
            Location::In(b) => assert!(
                w.buildings.contains_key(*b),
                "tick {tick}: {cid:?} in a missing building"
            ),
            Location::Travelling(j) => {
                let on_road = j.vehicle.is_some_and(|v| w.vehicles.contains_key(v));
                let waiting = w.traffic.pending.iter().any(|d| d.citizen == Some(cid));
                let off_screen = j.arrive_tick.is_some();
                let riding = j.mode == TravelMode::Passenger || citysim_sim::walk::walker_of(w, cid).is_some();
                assert!(
                    on_road || waiting || off_screen || riding,
                    "tick {tick}: {cid:?} travelling nowhere: {j:?}"
                );
                assert!(
                    !(on_road && off_screen),
                    "tick {tick}: {cid:?} both on the road and off screen"
                );
            }
        }
    }
    // Buildings: footprint cells point back and stay zoned for the kind.
    for (bid, b) in w.buildings.iter() {
        assert!(
            b.level >= 1 && b.uses.iter().all(|u| u.capacity > 0),
            "tick {tick}: {bid:?} {b:?}"
        );
        for cell in b.footprint.cells() {
            let cd = w.zoning.cell(cell).expect("footprint cell exists");
            assert_eq!(cd.building, Some(bid), "tick {tick}: {cell:?}");
            // (A building the player placed stands on whatever land it was placed on.)
            if !b.is_placed() {
                assert_eq!(cd.zone, Some(b.zone), "tick {tick}: {cell:?} zone under {bid:?}");
            }
        }
    }
    // Every building cell belongs to a live building.
    let building_cells: usize = w.buildings.values().map(|b| (b.size().0 * b.size().1) as usize).sum();
    let marked = w.zoning.cells().filter(|(_, cd)| cd.building.is_some()).count();
    assert_eq!(building_cells, marked, "tick {tick}: stray building cells");
    // Stats match the state.
    let s = &w.stats;
    assert_eq!(s.households as usize, w.households.len());
    assert_eq!(s.buildings as usize, w.buildings.len());
    assert_eq!(s.vehicles_on_road as usize, w.vehicles.len());
    let pop: u32 = w.households.values().map(|h| h.members as u32).sum();
    assert_eq!(s.population, pop);
    assert_eq!(s.population as usize, w.citizens.len());
    let wf = w.citizens.values().filter(|c| c.in_workforce()).count();
    assert_eq!(s.workforce as usize, wf);
    assert_eq!(s.employed + s.unemployed, s.workforce);
    let metres: f64 = w.roads.segments.values().map(|s| s.length as f64).sum();
    assert_eq!(
        s.road_cells,
        (metres / CELL_SIZE as f64).round() as u32,
        "tick {tick}: cached road cell count stale"
    );
    for x in [
        w.demand.residential,
        w.demand.commercial,
        w.demand.industrial,
        w.growth.attractiveness,
    ] {
        assert!(x.is_finite() && (-1.0..=1.0).contains(&x), "tick {tick}: demand {x}");
    }
    assert!(w.traffic.avg_commute_s.is_finite() && w.traffic.avg_commute_s >= 0.0);
    // The highway stub is always there.
    let entry = w.roads.entry.expect("entry");
    assert!(w.roads.nodes.contains_key(entry));
    for x in 0..balance::HIGHWAY_STUB_CELLS {
        assert!(w.grid_view().is_road(c(x, 128)), "tick {tick}: highway cell {x} lost");
    }
    if after_step {
        for (n, node) in w.roads.nodes.iter() {
            let j = w.traffic.junction_states.get(n).expect("junction state for every node");
            assert_eq!(
                j.arms.iter().map(|a| a.segment).collect::<Vec<_>>(),
                node.segments,
                "tick {tick}: stale junction arms at {n:?}"
            );
        }
        let mut load: std::collections::BTreeMap<(SegmentId, usize), f32> = Default::default();
        for v in w.vehicles.values() {
            *load
                .entry((v.segment.unwrap(), RoadSegment::dir(v.forward)))
                .or_default() += 1.0;
        }
        for (s, seg) in w.roads.segments.iter() {
            for (d, &have) in seg.load.iter().enumerate() {
                let want = load.get(&(s, d)).copied().unwrap_or(0.0);
                assert_eq!(have, want, "tick {tick}: {s:?} load[{d}]");
            }
        }
    }
}

/// Every save fixture in `tests/data`: the oldest format and every later
/// one the repository holds a real file of, each written by the build of
/// its time (`v3_town` by the first release, format 3; `grid_town_v4` by
/// the last build of format 4; `curves_v6` format 6; `hand_blocks_v7`
/// format 7 with block 4, from before block grids; `hand_town_v7_b9`, `_b13`
/// and `_b17` the same hand-drawn town, square blocks drawn street by street,
/// with blocks 9, 13 and 17).
pub const FIXTURES: [&str; 7] = [
    "v3_town",
    "grid_town_v4",
    "curves_v6",
    "hand_blocks_v7",
    "hand_town_v7_b9",
    "hand_town_v7_b13",
    "hand_town_v7_b17",
];

/// The bytes of fixture `name`.
pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}.citysave", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
}

/// Which top-level parts of two worlds differ (for failure messages).
pub fn diff(a: &World, b: &World) -> String {
    let mut out = Vec::new();
    macro_rules! cmp {
        ($($f:ident),*) => {$(
            if a.$f != b.$f {
                out.push(stringify!($f));
            }
        )*};
    }
    cmp!(
        seed, rng, time, roads, zoning, buildings, households, vehicles, economy, demand, stats, versions, traffic,
        growth, citizens, people, walking, parking, services
    );
    if a.people.stats != b.people.stats {
        out.push("people.stats");
    }
    if a.people.places != b.people.places {
        out.push("people.places");
    }
    let mut out: Vec<String> = out.into_iter().map(String::from).collect();
    if a.zoning != b.zoning {
        out.push(format!("zoning: {:?}", a.zoning.differences(&b.zoning)));
    }
    if a.traffic != b.traffic {
        let (x, y) = (&a.traffic, &b.traffic);
        if x.trips != y.trips {
            let first = x.trips.iter().find(|(k, t)| y.trips.get(*k) != Some(t));
            out.push(format!(
                "traffic.trips: {first:?} / {:?}",
                first.and_then(|(k, _)| y.trips.get(k))
            ));
        }
        if x.junction_states != y.junction_states {
            let first = x
                .junction_states
                .iter()
                .find(|(k, j)| y.junction_states.get(*k) != Some(j));
            match first {
                Some((n, j)) => {
                    let o = y.junction_states.get(n);
                    out.push(format!(
                        "traffic.junction_states {n:?}: {}",
                        o.map_or("missing".to_string(), |o| junction_difference(j, o))
                    ));
                }
                None => out.push("traffic.junction_states: extra in the second".into()),
            }
        }
        if (x.pending != y.pending, x.replan != y.replan) != (false, false) {
            out.push("traffic.pending or replan".into());
        }
        if (x.junctions_version, x.roads_version, x.control_version)
            != (y.junctions_version, y.roads_version, y.control_version)
        {
            out.push("traffic versions".into());
        }
    }
    format!("differ: {out:?}")
}

/// Which fields of two junction states differ.
fn junction_difference(a: &junction::JunctionState, b: &junction::JunctionState) -> String {
    let (x, y) = (format!("{a:?}"), format!("{b:?}"));
    let k = x.bytes().zip(y.bytes()).take_while(|(p, q)| p == q).count();
    let from = k.saturating_sub(120);
    format!(
        "ring {:?} / {:?}, setting {:?} / {:?}: ...{} / ...{}",
        a.ring,
        b.ring,
        a.setting,
        b.setting,
        &x[from..(k + 80).min(x.len())],
        &y[from..(k + 80).min(y.len())]
    )
}

/// Heavier structural checks (road graph, grid vs graph).
pub fn check_full(w: &World) {
    if let Err(e) = w.check_invariants() {
        panic!("invariants at tick {}: {e}", w.time.tick);
    }
}

/// Unit road pieces `(p, q, highway)` with `p < q`. A segment ending
/// between two cell centres (where crossing diagonals meet) counts as the
/// whole piece it is part of.
pub fn pieces(w: &World) -> BTreeSet<(Cell, Cell, bool)> {
    let mut out = BTreeSet::new();
    for (s, seg) in w.roads.segments.iter() {
        let (pa, pb) = w.roads.segment_ends(s);
        let d = [pb[0] - pa[0], pb[1] - pa[1]];
        let step = d[0].abs().max(d[1].abs());
        let u = [d[0] / step, d[1] / step];
        let (sx, sy) = (u[0].round() as i32, u[1].round() as i32);
        // Cell centres on the line from the one at or before `pa` to the
        // one at or after `pb`.
        let first = |p: [f32; 2], back: bool| {
            let c = Cell::from_pos(p);
            if (c.center()[0] - p[0]).abs() < 1e-3 && (c.center()[1] - p[1]).abs() < 1e-3 {
                return c;
            }
            // Half way along a piece: the centre half a piece back / ahead.
            let k = if back { -0.5 } else { 0.5 };
            Cell::from_pos([
                p[0] + k * u[0] * CELL_SIZE + 1e-3 * u[0],
                p[1] + k * u[1] * CELL_SIZE + 1e-3 * u[1],
            ])
        };
        let (ca, cb) = (first(pa, true), first(pb, false));
        let _ = (sx, sy);
        let line = ca.straight_line_to(cb).expect("straight");
        for p in line.windows(2) {
            let (a, b) = if p[0] <= p[1] { (p[0], p[1]) } else { (p[1], p[0]) };
            out.insert((a, b, seg.kind == RoadKind::Highway));
        }
    }
    out
}

/// A bulldoze removed exactly the street pieces with an end in the
/// rectangle and the buildings overlapping it, reported exactly the cells it
/// cleared, and left grid road cells matching the remaining pieces.
pub fn check_bulldoze(before: &World, after: &World, rect: CellRect, cells: &[Cell]) {
    let Some(rect) = rect.clamp_to(before.map) else { return };
    let old = pieces(before);
    let want: BTreeSet<_> = old
        .iter()
        .copied()
        .filter(|&(a, b, hw)| hw || !(rect.contains(a) || rect.contains(b)))
        .collect();
    let got = pieces(after);
    assert!(
        got == want,
        "bulldoze {rect:?} left the wrong pieces: extra {:?}, missing {:?}",
        got.difference(&want).collect::<Vec<_>>(),
        want.difference(&got).collect::<Vec<_>>()
    );
    let mut reported: BTreeSet<Cell> = old
        .difference(&want)
        .flat_map(|&(a, b, _)| [a, b])
        .filter(|&x| rect.contains(x))
        .collect();
    // (As `command::plan::quad_of_rect` makes it.)
    let rect_quad = {
        let (x0, y0) = (rect.min.x as f32 * CELL_SIZE, rect.min.y as f32 * CELL_SIZE);
        let (x1, y1) = ((rect.max.x + 1) as f32 * CELL_SIZE, (rect.max.y + 1) as f32 * CELL_SIZE);
        [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    };
    for b in before.buildings.values() {
        // A building on the world lattice reports its cells, one on another
        // lattice the cell under its centre.
        if b.footprint.lattice == citysim_sim::LatticeId::WORLD {
            if !b.footprint.rect().intersects(&rect) {
                continue;
            }
            reported.extend(b.footprint.rect().cells());
        } else {
            let lot = before.zoning.lot_quad(&b.footprint).unwrap_or_else(|| b.corners());
            if !convex_quads_overlap(&lot, &rect_quad) {
                continue;
            }
            reported.insert(Cell::from_pos(b.center()));
        }
        assert!(!after.buildings.values().any(|a| a == b), "{b:?} survived");
    }
    assert_eq!(cells, reported.into_iter().collect::<Vec<_>>().as_slice());
    after.roads.validate().unwrap();
    let covered: BTreeSet<Cell> = got.iter().flat_map(|&(a, b, _)| [a, b]).collect();
    let view = after.grid_view();
    // Roads a row wide (an older town's): exactly their cells; wider ones
    // reach into the rows beside them too.
    let one_row = after.roads.segments.values().all(|s| s.reserve() == Reserve::LEGACY);
    for i in 0..MAP_CELLS * MAP_CELLS {
        let cell = c(i % MAP_CELLS, i / MAP_CELLS);
        if one_row || covered.contains(&cell) {
            assert_eq!(view.is_road(cell), covered.contains(&cell), "{cell:?} after {rect:?}");
        }
    }
}

/// Two convex quads overlap by more than touching, as the bulldozer
/// decides (`command::plan::quads_overlap`): `a` shrunk by 5 cm towards its
/// centre, then separating axes.
fn convex_quads_overlap(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> bool {
    let c = [
        (a[0][0] + a[1][0] + a[2][0] + a[3][0]) * 0.25,
        (a[0][1] + a[1][1] + a[2][1] + a[3][1]) * 0.25,
    ];
    let a: [[f32; 2]; 4] = a.map(|p| {
        let d = [c[0] - p[0], c[1] - p[1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
        [p[0] + d[0] / l * 0.05, p[1] + d[1] / l * 0.05]
    });
    for q in [&a, b] {
        for i in 0..4 {
            let (p, r) = (q[i], q[(i + 1) % 4]);
            let n = [p[1] - r[1], r[0] - p[0]];
            let proj = |x: &[[f32; 2]; 4]| {
                x.iter()
                    .map(|v| v[0] * n[0] + v[1] * n[1])
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), d| (lo.min(d), hi.max(d)))
            };
            let ((a0, a1), (b0, b1)) = (proj(&a), proj(b));
            if a1 < b0 || b1 < a0 {
                return false;
            }
        }
    }
    true
}

/// Road graph valid and the grid's road cells exactly the cells roads pass
/// (`check_invariants` checks this too, but slowly on a dense map).
pub fn check_roads(w: &World) {
    w.roads.validate().unwrap();
    let covered: BTreeSet<Cell> = pieces(w).into_iter().flat_map(|(a, b, _)| [a, b]).collect();
    let view = w.grid_view();
    // Roads a row wide (an older town's): exactly their cells; wider ones
    // reach into the rows beside them too.
    let one_row = w.roads.segments.values().all(|s| s.reserve() == Reserve::LEGACY);
    for i in 0..MAP_CELLS * MAP_CELLS {
        let cell = c(i % MAP_CELLS, i / MAP_CELLS);
        if one_row || covered.contains(&cell) {
            assert_eq!(view.is_road(cell), covered.contains(&cell), "{cell:?}");
        }
    }
}

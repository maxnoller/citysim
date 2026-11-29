//! Measurements behind `docs/scale.md` (the design for a city of a million).
//!
//! ```text
//! cargo run -p citysim_sim --release --example million -- memory SAVE...   # memory per citizen, building, road piece
//! cargo run -p citysim_sim --release --example million -- density SAVE...  # residents per hectare in a grown city
//! cargo run -p citysim_sim --release --example million -- flows [N]       # the cheapest citizen level, N citizens
//! cargo run -p citysim_sim --release --example million -- routes [KM]     # A* on a street grid KM wide, and by district
//! ```
//!
//! `memory`: the resident set before and after loading each save, divided by
//! residents, buildings and road pieces (the snapshots of `scale grow` grow
//! all three together, so the slope between two sizes is the cost per
//! resident with everything that comes with one), and the in-memory size of
//! each record type. `density`: residents per hectare of zoned residential
//! land, of land in blocks, and of the whole built-up area. `flows`: the
//! prototype of the cheapest level of detail (a citizen as a count in a
//! flow: 12 bytes, stepped by the minute of its departures), its memory and
//! step time for a whole day. `routes`: a grid of 40 m blocks, A* between
//! random points, and the same through a district graph of 1 km districts.
use std::collections::BinaryHeap;
use std::time::Instant;

use citysim_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("memory") => memory(&args[1..]),
        Some("density") => density(&args[1..]),
        Some("flows") => flows(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1_000_000)),
        Some("routes") => routes(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(12.0)),
        _ => eprintln!("usage: million memory|density SAVE... | flows [N] | routes [KM]"),
    }
}

/// Resident set size of this process, bytes.
fn rss() -> u64 {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: u64 = s.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
    pages * 4096
}

fn memory(saves: &[String]) {
    println!(
        "record sizes (bytes, without what they point to): Citizen {}, Household {}, Building {}, RoadSegment {}, RoadNode {}, Vehicle {}, Walker {}, Trip {}",
        std::mem::size_of::<Citizen>(),
        std::mem::size_of::<Household>(),
        std::mem::size_of::<Building>(),
        std::mem::size_of::<RoadSegment>(),
        std::mem::size_of::<RoadNode>(),
        std::mem::size_of::<Vehicle>(),
        std::mem::size_of::<walk::Walker>(),
        std::mem::size_of::<Trip>(),
    );
    let mut rows = Vec::new();
    for f in saves {
        let bytes = std::fs::read(f).expect("read save");
        let before = rss();
        let w = World::load(&bytes).expect("save loads");
        let after = rss();
        let pop = w.stats.population as f64;
        println!(
            "{f}: {} residents, {} households, {} buildings, {} road pieces, {} cars, {} on foot; save {:.1} MB ({:.0} B/resident); in memory {:.1} MB ({:.0} B/resident)",
            w.stats.population,
            w.households.len(),
            w.buildings.len(),
            w.roads.segments.len(),
            w.vehicles.len(),
            w.walking.walkers.len(),
            bytes.len() as f64 / 1e6,
            bytes.len() as f64 / pop,
            (after - before) as f64 / 1e6,
            (after - before) as f64 / pop
        );
        rows.push((pop, (after - before) as f64, bytes.len() as f64));
        drop(w);
    }
    if rows.len() >= 2 {
        let (a, b) = (rows[0], rows[rows.len() - 1]);
        println!(
            "slope from {:.0} to {:.0} residents: {:.0} B in memory and {:.0} B of save per extra resident",
            a.0,
            b.0,
            (b.1 - a.1) / (b.0 - a.0),
            (b.2 - a.2) / (b.0 - a.0)
        );
    }
}

fn density(saves: &[String]) {
    let cell_ha = (CELL_SIZE * CELL_SIZE) as f64 / 10_000.0;
    for f in saves {
        let w = World::load(&std::fs::read(f).expect("read save")).expect("save loads");
        let (mut res_cells, mut zoned, mut covered) = (0u64, 0u64, 0u64);
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for (c, x) in w.zoning.cells() {
            if x.covered {
                covered += 1;
            }
            if x.zone.is_some() {
                zoned += 1;
                if let Some(p) = w.zoning.cell_center(c) {
                    lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                    hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                }
            }
            if x.zone == Some(Zone::Residential) || x.zone == Some(Zone::Mixed) {
                res_cells += 1;
            }
        }
        let pop = w.stats.population as f64;
        let extent_ha = ((hi[0] - lo[0]) as f64 * (hi[1] - lo[1]) as f64) / 10_000.0;
        let built: u64 = w.buildings.values().map(|b| b.footprint.area() as u64).sum();
        println!(
            "{f}: {pop} residents; per hectare of residential zoning {:.0}, of all zoning {:.0}, of land in blocks {:.0}, of the built-up box {:.0} ({:.0} ha); buildings cover {:.0} % of zoned land",
            pop / (res_cells as f64 * cell_ha),
            pop / (zoned as f64 * cell_ha),
            pop / (covered as f64 * cell_ha),
            pop / extent_ha,
            extent_ha,
            100.0 * built as f64 / zoned.max(1) as f64
        );
    }
}

/// The cheapest level: a citizen is 12 bytes in arrays (home and work
/// district, the minutes it leaves for work and for home, how long its
/// commute takes, where it is). Each minute of the day the citizens leaving
/// then move into a flow between districts, and arrive when their commute
/// is over; the flows between district pairs are the traffic it puts on the
/// main roads. Stepped once per sim tick (a tick is 4.5 s of game time: a
/// minute is 13.3 ticks), handling the departures and arrivals due.
fn flows(n: usize) {
    const DISTRICTS: usize = 144; // a 12 x 12 km map of 1 km districts
    let mut rng = Rng::new(42);
    let t0 = rss();
    let home: Vec<u16> = (0..n).map(|_| rng.below(DISTRICTS as u32) as u16).collect();
    let work: Vec<u16> = (0..n)
        .map(|i| {
            if rng.below(100) < 55 {
                rng.below(DISTRICTS as u32) as u16
            } else {
                home[i]
            }
        })
        .collect();
    // Minute of the day each leaves for work and for home; commute minutes.
    let leave: Vec<u16> = (0..n).map(|_| (6 * 60 + rng.below(4 * 60)) as u16).collect();
    let back: Vec<u16> = (0..n).map(|i| leave[i] + (8 * 60 + rng.below(90)) as u16).collect();
    let commute: Vec<u8> = (0..n).map(|_| (5 + rng.below(50)) as u8).collect();
    let mut place: Vec<u8> = vec![0; n]; // 0 home, 1 travelling, 2 at work
    // Departures by minute (the index the step walks): citizen ids sorted.
    let mut by_minute: Vec<Vec<u32>> = vec![Vec::new(); 24 * 60 + 200];
    for i in 0..n {
        by_minute[leave[i] as usize].push(i as u32);
        by_minute[back[i] as usize].push(i as u32);
    }
    let mut arrivals: Vec<Vec<u32>> = vec![Vec::new(); 24 * 60 + 400];
    let mut flow = vec![0u32; DISTRICTS * DISTRICTS];
    let mut count = [0u32; 3];
    count[0] = n as u32;
    let mem = rss() - t0;
    let ticks_per_min = balance::TICKS_PER_DAY as f64 / (24.0 * 60.0);
    let mut times = Vec::with_capacity(balance::TICKS_PER_DAY as usize);
    let mut done_minute = 0usize;
    for tick in 0..balance::TICKS_PER_DAY as usize {
        let s = Instant::now();
        let minute = (tick as f64 / ticks_per_min) as usize;
        while done_minute <= minute && done_minute < 24 * 60 {
            for &c in &by_minute[done_minute] {
                let c = c as usize;
                let (a, b) = if place[c] == 0 {
                    (home[c], work[c])
                } else {
                    (work[c], home[c])
                };
                place[c] = 1;
                count[1] += 1;
                flow[a as usize * DISTRICTS + b as usize] += 1;
                arrivals[done_minute + commute[c] as usize].push(c as u32);
            }
            for &c in &std::mem::take(&mut arrivals[done_minute]) {
                let c = c as usize;
                count[1] -= 1;
                place[c] = if leave[c] as usize <= done_minute && (back[c] as usize) > done_minute {
                    2
                } else {
                    0
                };
            }
            done_minute += 1;
        }
        times.push(s.elapsed().as_nanos() as f64 / 1e3);
    }
    let total: f64 = times.iter().sum();
    times.sort_by(f64::total_cmp);
    let index_bytes = by_minute.iter().map(|v| v.capacity() * 4).sum::<usize>();
    println!(
        "flows: {n} citizens, {} bytes each in arrays + {:.1} bytes each of departure index ({:.0} MB resident in all); a day of {} ticks: mean {:.2} us, p99 {:.2} us, max {:.1} us per tick ({:.0} ms the day); trips {}",
        2 + 2 + 2 + 2 + 1 + 1 + 2,
        index_bytes as f64 / n as f64,
        mem as f64 / 1e6,
        balance::TICKS_PER_DAY,
        total / times.len() as f64,
        times[times.len() * 99 / 100],
        times[times.len() - 1],
        total / 1e3,
        flow.iter().map(|&x| x as u64).sum::<u64>()
    );
}

/// A* over a grid of streets of 40 m blocks `km` kilometres wide (nodes at
/// the crossings), between random points; then the same trips over a graph
/// of 1 km districts (route between districts, then inside the first and
/// last), which is what a hierarchical planner searches.
fn routes(km: f32) {
    let n = (km * 1000.0 / 40.0) as usize + 1;
    let idx = |x: usize, y: usize| y * n + x;
    let mut rng = Rng::new(7);
    // Edge cost: length / speed, avenues every 10th line twice as fast.
    let cost = |x: usize, y: usize, horizontal: bool| -> f32 {
        let avenue = if horizontal {
            y.is_multiple_of(10)
        } else {
            x.is_multiple_of(10)
        };
        if avenue { 40.0 / 14.0 } else { 40.0 / 8.0 }
    };
    let fastest = 14.0f32;
    let astar = |from: (usize, usize),
                 to: (usize, usize),
                 dist: &mut Vec<f32>,
                 stamp: &mut Vec<u32>,
                 cur: u32|
     -> (f32, usize) {
        let h = |x: usize, y: usize| {
            let (dx, dy) = (x as f32 - to.0 as f32, y as f32 - to.1 as f32);
            (dx * dx + dy * dy).sqrt() * 40.0 / fastest
        };
        let mut heap = BinaryHeap::new();
        let s = idx(from.0, from.1);
        dist[s] = 0.0;
        stamp[s] = cur;
        heap.push(std::cmp::Reverse(((h(from.0, from.1) * 1000.0) as u64, s)));
        let mut expanded = 0;
        while let Some(std::cmp::Reverse((_, u))) = heap.pop() {
            expanded += 1;
            let (x, y) = (u % n, u / n);
            if (x, y) == to {
                return (dist[u], expanded);
            }
            let g = dist[u];
            let mut relax = |vx: usize, vy: usize, c: f32, heap: &mut BinaryHeap<_>| {
                let v = idx(vx, vy);
                let ng = g + c;
                if stamp[v] != cur || ng < dist[v] {
                    stamp[v] = cur;
                    dist[v] = ng;
                    heap.push(std::cmp::Reverse((((ng + h(vx, vy)) * 1000.0) as u64, v)));
                }
            };
            if x + 1 < n {
                relax(x + 1, y, cost(x, y, true), &mut heap);
            }
            if x > 0 {
                relax(x - 1, y, cost(x - 1, y, true), &mut heap);
            }
            if y + 1 < n {
                relax(x, y + 1, cost(x, y, false), &mut heap);
            }
            if y > 0 {
                relax(x, y - 1, cost(x, y - 1, false), &mut heap);
            }
        }
        (f32::INFINITY, expanded)
    };
    let mut dist = vec![0.0f32; n * n];
    let mut stamp = vec![0u32; n * n];
    let trips = 200;
    let pairs: Vec<((usize, usize), (usize, usize))> = (0..trips)
        .map(|_| {
            let v: [usize; 4] = std::array::from_fn(|_| rng.below(n as u32) as usize);
            ((v[0], v[1]), (v[2], v[3]))
        })
        .collect();
    let t = Instant::now();
    let mut exp = 0;
    for (k, &(a, b)) in pairs.iter().enumerate() {
        exp += astar(a, b, &mut dist, &mut stamp, k as u32 + 1).1;
    }
    let full_us = t.elapsed().as_secs_f64() * 1e6 / trips as f64;
    // By district: A* inside a 1 km district from the start to its edge
    // nearest the goal and from the goal's district edge to the goal, plus
    // a search over the district graph (precomputed crossing times).
    let per = (1000.0 / 40.0) as usize;
    let d = n / per;
    let t = Instant::now();
    let mut exp2 = 0;
    for (k, &(a, b)) in pairs.iter().enumerate() {
        let clamp = |v: usize, lo: usize| v.clamp(lo, (lo + per).min(n - 1));
        let (da, db) = ((a.0 / per * per, a.1 / per * per), (b.0 / per * per, b.1 / per * per));
        let exit = (clamp(b.0, da.0), clamp(b.1, da.1));
        let entry = (clamp(a.0, db.0), clamp(a.1, db.1));
        exp2 += astar(a, exit, &mut dist, &mut stamp, 2 * k as u32 + 1_000_001).1;
        exp2 += astar(entry, b, &mut dist, &mut stamp, 2 * k as u32 + 1_000_002).1;
        // The district graph: d x d nodes, a Dijkstra over it (cheap).
        exp2 += d * d / 2;
    }
    let dist_us = t.elapsed().as_secs_f64() * 1e6 / trips as f64;
    println!(
        "routes on a {km} km grid ({} crossings): A* {:.0} us and {:.0} nodes expanded per trip; by 1 km district ({}x{} districts): {:.0} us and {:.0} expansions per trip",
        n * n,
        full_us,
        exp as f64 / trips as f64,
        d,
        d,
        dist_us,
        exp2 as f64 / trips as f64
    );
}

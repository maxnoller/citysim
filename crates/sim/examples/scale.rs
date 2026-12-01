//! The scale yardstick: what a tick, one road edit, one preview and a load
//! cost, phase by phase, as the city grows.
//!
//! ```text
//! cargo run -p citysim_sim --release --example scale -- grow [max_pop]
//! cargo run -p citysim_sim --release --example scale -- measure [SAVE...]
//! uv run --with matplotlib --with numpy python crates/sim/examples/plot_scale.py \
//!     target/scale/measure.csv out.png [title] [before.csv]
//! ```
//!
//! `grow` builds the benchmark city: `GridPlayer::dense_map`, the
//! hierarchy layout's blocks over the whole map (23 x 48 blocks of 10 x 5
//! cells, every piece of land zoned), laid out nearest the highway first
//! three blocks of a zone type at a time whenever that type has fewer than
//! 300 free cells, power, water and sewers kept as the scripted player keeps
//! them (`scenarios::keep_services`), and grown with demand held high and growth at four times
//! its normal pace (a benchmark shortcut written to public fields, as in
//! `bench`). When the population passes 20,000, 50,000, 100,000, 150,000,
//! ... nothing more is forced or built (the city stays near its size) and it
//! writes two snapshots: the last tick before the next midnight
//! (`city-<k>-night.citysave`) and the next 06:00 (`city-<k>.citysave`),
//! into `target/scale` (`CITYSIM_SCALE_DIR`). It stops when every block is
//! built and the population grew by less than 1 % in three days, at `max_pop`,
//! or after 80 days, writing a last pair of snapshots.
//! `CITYSIM_SCALE_MAP=cells` lays it out on a larger map (1,024 for 8 km:
//! `GridPlayer::dense_map_on`, the same blocks over the whole map, the
//! highway at the middle of its west edge; snapshots then go on past
//! 500,000 to 750,000, 1,000,000 and 1,500,000, and it stops after 80 days
//! a 256 cells of map side). It grows as many standard maps' worth at once:
//! blocks laid out as much faster as the map is wider, as many more rounds
//! of growth events as it has more area (`scenarios::grow_more`), and
//! newcomers as fast as there are homes.
//! `CITYSIM_SCALE_SECONDS=s` stops it at the first whole hour after `s`
//! seconds with a checkpoint (`grow.checkpoint`) the next `grow` carries on
//! from (the run is deterministic: stopping changes nothing).
//!
//! `measure` takes the morning snapshots (all of `CITYSIM_SCALE_DIR` by
//! default) and, for each, with `citysim_sim::prof` spans on:
//! * **load**: `World::load` of the file, best of 3, by phase;
//! * **tick**: the mean step from 06:00 to 08:00 (the morning rush, 1,600
//!   steps), by phase, and the 99th percentile;
//! * **midnight**: the step at midnight a day after the `-night` snapshot
//!   (the first step after a load also rebuilds the parking occupancy of
//!   every car), best of 3 on clones, by phase;
//! * **edit**: road edits spread over the city: three streets removed and
//!   two built across grown blocks (buildings in their way cleared), after a
//!   warm-up edit (a third street built, reported as `first_edit`: the first
//!   edit after a load also fills caches the load leaves empty). Each on a
//!   clone: `World::apply` by phase, plus what
//!   the next step costs beyond the same step without the edit (the lazily
//!   rebuilt state: walking network, junctions, re-anchored cars), median;
//! * **preview**: `World::preview` of the same commands, best of 3 each,
//!   median; **preview_long**: a 100-cell street through grown blocks.
//!
//! It prints a table and writes `measure.csv` (`city,population,
//! citizens,buildings,segments,nodes,vehicles,walkers,metric,phase,us`;
//! `phase` `total` is the whole thing).
use std::collections::BTreeMap;
use std::time::Instant;

use citysim_sim::scenarios::{self, GridPlayer};
use citysim_sim::*;

const THRESHOLDS: [u32; 12] = [
    20_000, 50_000, 100_000, 150_000, 200_000, 300_000, 356_000, 400_000, 500_000, 750_000, 1_000_000, 1_500_000,
];

/// The map `grow` lays the city out on: `CITYSIM_SCALE_MAP=cells` (256,
/// the standard map, by default; 1,024 for 8 km).
fn map_size() -> MapSize {
    std::env::var("CITYSIM_SCALE_MAP")
        .ok()
        .and_then(|s| s.parse().ok())
        .and_then(MapSize::new)
        .unwrap_or(MapSize::STANDARD)
}

fn dir() -> String {
    std::env::var("CITYSIM_SCALE_DIR").unwrap_or_else(|_| "target/scale".into())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("grow") => grow(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(u32::MAX)),
        Some("measure") => measure(&args[1..]),
        // For a profiler: the sample edits of one save, each applied to 5
        // clones (with the next step).
        Some("edits") => {
            let w = World::load(&std::fs::read(&args[1]).expect("read save")).expect("save loads");
            for (what, cmd) in sample_edits(&w) {
                for _ in 0..5 {
                    let mut c = w.clone();
                    let t = Instant::now();
                    let ok = c.apply(cmd.clone()).is_ok();
                    c.step();
                    println!("{what}: {ok} {:.0} us", t.elapsed().as_nanos() as f64 / 1e3);
                }
            }
        }
        // For a profiler: the long street previewed 300 times.
        Some("previews") => {
            let w = World::load(&std::fs::read(&args[1]).expect("read save")).expect("save loads");
            let t = Instant::now();
            for _ in 0..300 {
                let _ = w.preview(&long_street());
            }
            println!("{:.0} us each", t.elapsed().as_nanos() as f64 / 300e3);
        }
        // For a profiler: one save, its next step on 20 clones.
        Some("steps") => {
            let w = World::load(&std::fs::read(&args[1]).expect("read save")).expect("save loads");
            for _ in 0..20 {
                let (_, t) = best_step(&w);
                println!("{t:.0} us");
            }
        }
        Some("commands") => commands(&args[1..]),
        _ => eprintln!("usage: scale grow [max_pop] | scale measure [SAVE...] | scale commands SAVE..."),
    }
}

fn free_cells(w: &World) -> [u32; 3] {
    let mut n = [0; 3];
    for (_, c) in w.zoning.cells() {
        if c.free()
            && let Some(z) = c.zone
        {
            // By the demand each zone answers (houses and the town centre
            // are homes; nothing grows on a square).
            let k = match z {
                Zone::Residential | Zone::Houses | Zone::Mixed => 0,
                Zone::Commercial => 1,
                Zone::Industrial => 2,
                Zone::Square => continue,
            };
            n[k] += 1;
        }
    }
    n
}

/// Where a stopped `grow` carries on from.
#[derive(serde::Serialize, serde::Deserialize)]
struct Checkpoint {
    world: Vec<u8>,
    player: GridPlayer,
    next: usize,
    pending: Option<u32>,
    night_saved: bool,
    /// The population at the last three midnights, oldest first.
    day_pops: [u32; 3],
    done: bool,
}

fn grow(max_pop: u32) {
    let out = dir();
    std::fs::create_dir_all(&out).expect("output dir");
    let checkpoint = format!("{out}/grow.checkpoint");
    // `CITYSIM_SCALE_SECONDS=s`: stop at the first whole hour after `s`
    // seconds, leaving a checkpoint the next `grow` carries on from.
    let limit: f64 = std::env::var("CITYSIM_SCALE_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(f64::INFINITY);
    let (mut w, mut p, mut next, mut pending, mut night_saved, mut day_pops, mut done) =
        match std::fs::read(&checkpoint)
            .ok()
            .and_then(|b| postcard::from_bytes::<Checkpoint>(&b).ok())
        {
            Some(c) => {
                println!("carrying on from {checkpoint}");
                let w = World::load(&c.world).expect("checkpoint loads");
                (w, c.player, c.next, c.pending, c.night_saved, c.day_pops, c.done)
            }
            None => {
                let map = map_size();
                let mut w = World::new_on(7, map);
                let mut p = GridPlayer::dense_map_on(map);
                scenarios::prebuilt(&mut w, |w| {
                    p.build_ahead(w, [3, 3, 3]);
                });
                (w, p, 0usize, None, false, [0u32; 3], false)
            }
        };
    let t0 = Instant::now();
    loop {
        // Held (nothing forced, nothing built) from a threshold to its
        // snapshot, so the snapshot is near the threshold's size.
        let hold = done || pending.is_some();
        let tick_of_day = w.time.tick_of_day;
        // Power, water and sewage as the scripted players keep them (held
        // or not: a town without them empties).
        // (Every six hours on a larger map: once the land by the highway is
        // full, each look for a site goes over the whole city.)
        let services_every = if w.map == MapSize::STANDARD { 1 } else { 6 } * balance::TICKS_PER_HOUR;
        if tick_of_day.is_multiple_of(services_every) {
            w.economy.money = w.economy.money.max(10_000_000);
            scenarios::keep_services(&mut w, 0);
        }
        if tick_of_day.is_multiple_of(balance::TICKS_PER_HOUR) && !hold {
            let free = free_cells(&w);
            // (A map k times as wide is laid out k times as fast: the
            // standard map's pace, 3 blocks while under 300 free cells.)
            let k = (w.map.cells() / MapSize::STANDARD.cells()).max(1) as u32;
            let want = free.map(|f| if f < 300 * k { 3 * k as usize } else { 0 });
            if want.iter().any(|&n| n > 0) {
                w.economy.money = w.economy.money.max(10_000_000);
                p.build_ahead(&mut w, want);
            }
            // Power, water and sewers as the player keeps them (a building
            // without them never levels up).
            w.economy.money = w.economy.money.max(10_000_000);
            scenarios::keep_services(&mut w, 0);
        }
        if !hold {
            w.demand = Demand {
                residential: 1.0,
                commercial: 1.0,
                industrial: 1.0,
            };
            w.growth.attractiveness = 1.0;
            w.economy.money = w.economy.money.max(1_000_000);
            if w.time.tick.is_multiple_of(10) {
                for a in &mut w.growth.acc {
                    *a = a.max(1.0);
                }
            }
        }
        w.step();
        // A larger map grows as many standard maps' worth at once: as many
        // more rounds of growth events, and newcomers as fast as there are
        // homes (benchmark shortcuts; the standard map's run is as before).
        let area = (w.map.cells() / MapSize::STANDARD.cells()).pow(2);
        if !hold && area > 1 {
            w.growth.move_in_acc = w.growth.move_in_acc.max(3.0);
            if w.time.tick.is_multiple_of(10) {
                for _ in 1..area {
                    for a in &mut w.growth.acc {
                        *a = a.max(1.0);
                    }
                    scenarios::grow_more(&mut w);
                }
            }
        }
        let pop = w.stats.population;
        if !hold && next < THRESHOLDS.len() && pop >= THRESHOLDS[next] {
            pending = Some(THRESHOLDS[next]);
            night_saved = false;
            next += 1;
        }
        if w.time.tick_of_day == 0 {
            let left = p.blocks_left();
            println!(
                "day {:>3}: pop {pop:>7}, {} buildings, {} segments, {} cars, {} on foot, blocks left {left:?} ({:.0} s)",
                w.time.day,
                w.buildings.len(),
                w.roads.segments.len(),
                w.vehicles.len(),
                w.walking.walkers.len(),
                t0.elapsed().as_secs_f64()
            );
            let all_built = left.iter().all(|&n| n == 0);
            // (Over three days: an upgrade wave comes and goes.)
            let stalled = all_built && day_pops[0] > 0 && (pop as f64) < day_pops[0] as f64 * 1.01;
            // (80 days on the standard map, longer on a larger one.)
            let days = 80 * (w.map.cells() / MapSize::STANDARD.cells()).max(1) as u32;
            if !hold && (stalled || pop >= max_pop || w.time.day >= days) {
                pending = Some(pop);
                night_saved = false;
                done = true;
            }
            day_pops = [day_pops[1], day_pops[2], pop];
        }
        if let Some(k) = pending {
            if !night_saved && w.time.tick_of_day == balance::TICKS_PER_DAY - 1 {
                let f = format!("{out}/city-{k}-night.citysave");
                std::fs::write(&f, w.save()).expect("write snapshot");
                night_saved = true;
            } else if night_saved && w.time.tick_of_day == 6 * balance::TICKS_PER_HOUR {
                let f = format!("{out}/city-{k}.citysave");
                std::fs::write(&f, w.save()).expect("write snapshot");
                println!("  snapshot {f}: pop {}", w.stats.population);
                pending = None;
                if done {
                    let _ = std::fs::remove_file(&checkpoint);
                    break;
                }
            }
        }
        // Stopped at the first whole hour after the time allowed (a day of a
        // city of a million takes minutes).
        if w.time.tick_of_day.is_multiple_of(balance::TICKS_PER_HOUR) && t0.elapsed().as_secs_f64() > limit {
            let c = Checkpoint {
                world: w.save(),
                player: p.clone(),
                next,
                pending,
                night_saved,
                day_pops,
                done,
            };
            std::fs::write(&checkpoint, postcard::to_stdvec(&c).expect("checkpoint encodes"))
                .expect("write checkpoint");
            println!(
                "stopped after {:.0} s at day {} {:02}:00, pop {}; run grow again to carry on",
                t0.elapsed().as_secs_f64(),
                w.time.day,
                w.time.tick_of_day / balance::TICKS_PER_HOUR,
                w.stats.population
            );
            return;
        }
    }
}

type Phases = BTreeMap<&'static str, f64>;

/// Run `f` with the profiler on; its spans in microseconds.
fn profiled<T>(f: impl FnOnce() -> T) -> (T, Phases, f64) {
    prof::take();
    prof::enable(true);
    let t = Instant::now();
    let r = f();
    let total = t.elapsed().as_nanos() as f64 / 1e3;
    prof::enable(false);
    let spans = prof::take()
        .into_iter()
        .map(|(k, _, ns)| (k, ns as f64 / 1e3))
        .collect();
    (r, spans, total)
}

/// The run with the lowest total of `n`.
/// The fastest of 3 steps of fresh clones of `w` (the clone not timed).
fn best_step(w: &World) -> (Phases, f64) {
    let mut best: Option<(Phases, f64)> = None;
    for _ in 0..3 {
        let mut c = w.clone();
        let (_, phases, total) = profiled(|| c.step());
        if best.as_ref().is_none_or(|b| total < b.1) {
            best = Some((phases, total));
        }
    }
    best.expect("3 runs")
}

fn best_of<T>(n: usize, mut f: impl FnMut() -> T) -> (T, Phases, f64) {
    let mut best: Option<(T, Phases, f64)> = None;
    for _ in 0..n {
        let r = profiled(&mut f);
        if best.as_ref().is_none_or(|b| r.2 < b.2) {
            best = Some(r);
        }
    }
    best.expect("n > 0")
}

fn median_phases(runs: &[(Phases, f64)]) -> (Phases, f64) {
    let mut totals: Vec<f64> = runs.iter().map(|r| r.1).collect();
    totals.sort_by(f64::total_cmp);
    let mut keys: Vec<&'static str> = runs.iter().flat_map(|r| r.0.keys().copied()).collect();
    keys.sort();
    keys.dedup();
    let mut out = Phases::new();
    for k in keys {
        let mut v: Vec<f64> = runs.iter().map(|r| r.0.get(k).copied().unwrap_or(0.0)).collect();
        v.sort_by(f64::total_cmp);
        out.insert(k, v[v.len() / 2]);
    }
    (out, totals[totals.len() / 2])
}

/// Six edits spread over the city: three streets built across grown blocks
/// and three streets removed.
fn sample_edits(w: &World) -> Vec<(&'static str, Command)> {
    let at = |p: [f32; 2]| Cell::from_pos(p);
    // Vertical streets of one block's height (5 cells) with a block to
    // their east, in slot order.
    let mut verticals: Vec<(SegmentId, Cell, Cell)> = Vec::new();
    for (s, seg) in w.roads.segments.iter() {
        if seg.kind != RoadKind::Street || !seg.curve.is_straight() {
            continue;
        }
        let (a, b) = (at(w.roads.nodes[seg.a].pos), at(w.roads.nodes[seg.b].pos));
        let (lo, hi) = if a.y < b.y { (a, b) } else { (b, a) };
        if lo.x == hi.x && hi.y - lo.y == 5 {
            verticals.push((s, lo, hi));
        }
    }
    let mut out = Vec::new();
    let n = verticals.len();
    if n < 8 {
        return out;
    }
    for k in 0..3 {
        let (s, _, _) = verticals[n * (2 * k + 1) / 7];
        let len = w.roads.segments[s].length;
        out.push((
            "remove street",
            Command::RemoveRoad {
                segment: s,
                from_m: 0.0,
                to_m: len,
            },
        ));
    }
    for k in 0..3 {
        let (_, lo, hi) = verticals[n * (2 * k + 2) / 7];
        out.push((
            "build street",
            Command::Clearing(Box::new(Command::BuildRoad {
                from: Cell::new(lo.x + 5, lo.y),
                to: Cell::new(hi.x + 5, hi.y),
                kind: RoadKind::Street,
            })),
        ));
    }
    out
}

/// A 100-cell street through grown blocks (buildings in its way cleared).
fn long_street() -> Command {
    Command::Clearing(Box::new(Command::BuildRoad {
        from: Cell::new(40, 130),
        to: Cell::new(140, 130),
        kind: RoadKind::Street,
    }))
}

struct Row {
    metric: &'static str,
    phases: Phases,
    total: f64,
}

fn measure_one(path: &str) -> (Vec<Row>, World) {
    let mut rows = Vec::new();
    let bytes = std::fs::read(path).expect("read snapshot");
    let (w, phases, total) = best_of(3, || World::load(&bytes).expect("snapshot loads"));
    rows.push(Row {
        metric: "load",
        phases,
        total,
    });
    let fresh = w.clone();
    let mut start = w;
    // Edits and previews on the morning world, after one warm-up edit (the
    // first edit after a load also fills caches a load leaves empty; that
    // one is reported apart as `first_edit`).
    let mut edits = sample_edits(&start);
    if let Some((_, cmd)) = edits.pop() {
        let (r, phases, total) = profiled(|| start.apply(cmd));
        if r.is_ok() {
            rows.push(Row {
                metric: "first_edit",
                phases,
                total,
            });
        }
        start.step();
    }
    // A long street through grown blocks (100 cells, buildings in its way
    // cleared), previewed only: what the road tool checks as it is drawn.
    let long = long_street();
    let (ok, phases, total) = best_of(3, || start.preview(&long).is_ok());
    if ok {
        rows.push(Row {
            metric: "preview_long",
            phases,
            total,
        });
    } else {
        eprintln!("  long street: preview refused");
    }
    let mut edit_runs = Vec::new();
    let mut preview_runs = Vec::new();
    for (what, cmd) in &edits {
        let (ok, phases, total) = best_of(3, || start.preview(cmd).is_ok());
        if !ok {
            eprintln!("  {what}: preview refused, skipped");
            continue;
        }
        preview_runs.push((phases, total));
        let mut a = start.clone();
        let (r, mut phases, apply_us) = profiled(|| a.apply(cmd.clone()));
        if r.is_err() {
            eprintln!("  {what}: refused, skipped");
            continue;
        }
        // The next step against the same step without the edit (best of 3).
        let (next_phases, next_us) = best_step(&a);
        let (_, plain_us) = best_step(&start);
        let extra = (next_us - plain_us).max(0.0);
        for (k, v) in next_phases {
            if k.starts_with("roads.") || k.starts_with("blocks.") {
                *phases.entry(k).or_default() += v;
            }
        }
        phases.insert("edit.next_step", extra);
        edit_runs.push((phases, apply_us + extra));
    }
    if !edit_runs.is_empty() {
        let (phases, total) = median_phases(&edit_runs);
        rows.push(Row {
            metric: "edit",
            phases,
            total,
        });
        let (phases, total) = median_phases(&preview_runs);
        rows.push(Row {
            metric: "preview",
            phases,
            total,
        });
    }
    // The morning rush: 06:00 to 08:00, from the snapshot as loaded.
    let mut w = fresh;
    let steps = 2 * balance::TICKS_PER_HOUR as usize;
    let mut sums = Phases::new();
    let mut times = Vec::with_capacity(steps);
    for _ in 0..steps {
        let (_, phases, total) = profiled(|| w.step());
        for (k, v) in phases {
            *sums.entry(k).or_default() += v;
        }
        times.push(total);
    }
    let mean = times.iter().sum::<f64>() / steps as f64;
    times.sort_by(f64::total_cmp);
    rows.push(Row {
        metric: "tick",
        phases: sums.into_iter().map(|(k, v)| (k, v / steps as f64)).collect(),
        total: mean,
    });
    rows.push(Row {
        metric: "tick_p99",
        phases: Phases::new(),
        total: times[steps * 99 / 100],
    });
    let night = path.replace(".citysave", "-night.citysave");
    if let Ok(bytes) = std::fs::read(&night) {
        let mut n = World::load(&bytes).expect("night snapshot loads");
        // A day on: the first step after a load also rebuilds what the load
        // leaves to it (the parking occupancy of every car), which is not the
        // midnight's work.
        n.step();
        while n.time.tick_of_day != balance::TICKS_PER_DAY - 1 {
            n.step();
        }
        let (phases, total) = best_step(&n);
        rows.push(Row {
            metric: "midnight",
            phases,
            total,
        });
    }
    (rows, w)
}

fn measure(args: &[String]) {
    let out = dir();
    let mut files: Vec<String> = if args.is_empty() {
        let mut v: Vec<(u32, String)> = std::fs::read_dir(&out)
            .expect("snapshot dir")
            .filter_map(|e| e.ok())
            .map(|e| e.path().to_string_lossy().into_owned())
            .filter(|p| p.ends_with(".citysave") && !p.ends_with("-night.citysave"))
            .filter_map(|p| {
                let k = p.rsplit('-').next()?.trim_end_matches(".citysave").parse().ok()?;
                Some((k, p))
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, p)| p).collect()
    } else {
        args.to_vec()
    };
    files.dedup();
    let mut csv = String::from("city,population,citizens,buildings,segments,nodes,vehicles,walkers,metric,phase,us\n");
    for f in &files {
        let name = std::path::Path::new(f)
            .file_stem()
            .map_or(f.clone(), |s| s.to_string_lossy().into_owned());
        let (rows, w) = measure_one(f);
        let pop = w.stats.population;
        println!(
            "\n{name}: pop {pop}, {} buildings, {} segments, {} nodes, {} cars, {} on foot",
            w.buildings.len(),
            w.roads.segments.len(),
            w.roads.nodes.len(),
            w.vehicles.len(),
            w.walking.walkers.len()
        );
        for r in &rows {
            println!(
                "  {:<9} {:>10.1} us{}",
                r.metric,
                r.total,
                if r.metric == "tick" {
                    format!(" ({:.2} ns per citizen)", r.total * 1e3 / pop.max(1) as f64)
                } else {
                    String::new()
                }
            );
            let mut ph: Vec<_> = r.phases.iter().collect();
            ph.sort_by(|a, b| b.1.total_cmp(a.1));
            for (k, v) in ph.iter().take(14) {
                println!("      {k:<24} {v:>10.1}");
            }
            let head = format!(
                "{name},{pop},{},{},{},{},{},{}",
                w.citizens.len(),
                w.buildings.len(),
                w.roads.segments.len(),
                w.roads.nodes.len(),
                w.vehicles.len(),
                w.walking.walkers.len()
            );
            csv.push_str(&format!("{head},{},total,{:.2}\n", r.metric, r.total));
            for (k, v) in &r.phases {
                csv.push_str(&format!("{head},{},{k},{v:.2}\n", r.metric));
            }
        }
    }
    std::fs::create_dir_all(&out).expect("output dir");
    let path = format!("{out}/measure.csv");
    std::fs::write(&path, csv).expect("write csv");
    println!("\nwrote {path}");
}

// ------------------------------------------------------------ commands ----

/// A 160 m street out of the city from one of its outermost dead ends (or
/// nodes), as the game's benchmark builds one.
fn out_street(w: &World, centre: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
    let mut nodes: Vec<(f32, [f32; 2], usize)> = w
        .roads
        .nodes
        .iter()
        .filter(|(id, _)| Some(*id) != w.roads.entry)
        .map(|(_, n)| (geom::dist(n.pos, centre), n.pos, n.segments.len()))
        .collect();
    nodes.sort_by(|a, b| (a.2 != 1).cmp(&(b.2 != 1)).then(b.0.total_cmp(&a.0)));
    for (_, p, _) in nodes.iter().take(400) {
        let d = geom::sub(*p, centre);
        let l = geom::dist(d, [0.0, 0.0]).max(1e-3);
        let out = [d[0] / l, d[1] / l];
        for turn in [0.0f32, 0.5, -0.5, 1.0, -1.0, 1.57, -1.57] {
            let (s, c) = (turn.sin(), turn.cos());
            let dir = [out[0] * c - out[1] * s, out[0] * s + out[1] * c];
            let b = [p[0] + dir[0] * 160.0, p[1] + dir[1] * 160.0];
            let cmd = Command::BuildCurve {
                curve: Curve::straight(*p, b),
                kind: RoadKind::Street,
            };
            if w.preview(&cmd).is_ok() {
                return Some((*p, b));
            }
        }
    }
    None
}

/// The streets of a grid of `n` x `n` blocks of 40 m in free land beside
/// the city (east, north, south, west, a few cells further out each time),
/// every one of which can be built one after another.
fn grid_beside(w: &World, centre: [f32; 2], n: u32) -> Option<Vec<Command>> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for x in w.roads.nodes.values() {
        lo = [lo[0].min(x.pos[0]), lo[1].min(x.pos[1])];
        hi = [hi[0].max(x.pos[0]), hi[1].max(x.pos[1])];
    }
    let wd = n as f32 * 40.0;
    let sides: [([f32; 2], [f32; 2], [f32; 2]); 4] = [
        ([hi[0], centre[1] - wd * 0.5], [0.0, 1.0], [1.0, 0.0]),
        ([centre[0] - wd * 0.5, lo[1]], [1.0, 0.0], [0.0, -1.0]),
        ([centre[0] - wd * 0.5, hi[1]], [1.0, 0.0], [0.0, 1.0]),
        ([lo[0], centre[1] - wd * 0.5], [0.0, 1.0], [-1.0, 0.0]),
    ];
    let snap = |v: f32| (v / CELL_SIZE).round() * CELL_SIZE;
    for (a, u, v) in sides {
        for step in [1.0f32, 2.0, 4.0, 8.0] {
            let a = [
                snap(a[0] + v[0] * step * CELL_SIZE),
                snap(a[1] + v[1] * step * CELL_SIZE),
            ];
            let at = |i: f32, j: f32| [a[0] + (u[0] * i + v[0] * j) * 40.0, a[1] + (u[1] * i + v[1] * j) * 40.0];
            let mut cmds = Vec::new();
            for j in 0..=n {
                cmds.push(Command::BuildCurve {
                    curve: Curve::straight(at(0.0, j as f32), at(n as f32, j as f32)),
                    kind: RoadKind::Street,
                });
            }
            for i in 0..=n {
                cmds.push(Command::BuildCurve {
                    curve: Curve::straight(at(i as f32, 0.0), at(i as f32, n as f32)),
                    kind: RoadKind::Street,
                });
            }
            let mut s = w.command_scratch();
            s.economy.money = s.economy.money.max(100_000_000);
            if cmds.iter().all(|c| s.apply(c.clone()).is_ok()) {
                return Some(cmds);
            }
        }
    }
    None
}

/// Apply `cmd` with the profiler on: (ok, phases, us).
fn timed_apply(w: &mut World, cmd: Command) -> (bool, Phases, f64) {
    profiled(|| w.apply(cmd).is_ok())
}

/// What the commands of issue #127 cost on each save: a load, one street
/// built and bulldozed, a 10 x 10 grid of streets committed at once (each
/// command), a district bulldozed (220 x 160 m round the city's middle)
/// and its undo; each on a fresh clone, with the next step's extra.
/// Prints phases; writes `commands.csv` beside the snapshots.
fn commands(files: &[String]) {
    let mut csv = String::from("city,population,command,phase,us\n");
    for f in files {
        let name = std::path::Path::new(f)
            .file_stem()
            .map_or(f.clone(), |s| s.to_string_lossy().into_owned());
        let bytes = std::fs::read(f).expect("read save");
        let (w, load_phases, load_us) = best_of(3, || World::load(&bytes).expect("save loads"));
        let mut w = w;
        w.economy.money = w.economy.money.max(100_000_000);
        // (The first edit after a load fills what the load leaves empty.)
        w.step();
        let pop = w.stats.population;
        println!(
            "\n{name}: pop {pop}, {} buildings, {} segments",
            w.buildings.len(),
            w.roads.segments.len()
        );
        let mut rows: Vec<(String, Phases, f64)> = vec![("load".into(), load_phases, load_us)];
        let n = w.buildings.len().max(1) as f32;
        let centre = w
            .buildings
            .values()
            .fold([0.0f32; 2], |a, b| [a[0] + b.center()[0] / n, a[1] + b.center()[1] / n]);
        // One street, built then bulldozed.
        if let Some((a, b)) = out_street(&w, centre) {
            let build = Command::BuildCurve {
                curve: Curve::straight(a, b),
                kind: RoadKind::Street,
            };
            let mut runs = Vec::new();
            for _ in 0..3 {
                let mut c = w.clone();
                let (ok, ph, us) = timed_apply(&mut c, build.clone());
                if ok {
                    runs.push((ph, us));
                }
            }
            if !runs.is_empty() {
                let (ph, us) = median_phases(&runs);
                rows.push(("street_build".into(), ph, us));
            }
            let mut built = w.clone();
            if built.apply(build).is_ok() {
                built.step();
                let d = geom::sub(b, a);
                let l = geom::dist(d, [0.0, 0.0]);
                let (dx, dy) = (d[0] / l, d[1] / l);
                let (nx, ny) = (-dy * 2.5, dx * 2.5);
                let (p, q) = ([a[0] + dx * 6.0, a[1] + dy * 6.0], [b[0] + dx * 2.0, b[1] + dy * 2.0]);
                let quad = [
                    [p[0] - nx, p[1] - ny],
                    [q[0] - nx, q[1] - ny],
                    [q[0] + nx, q[1] + ny],
                    [p[0] + nx, p[1] + ny],
                ];
                let mut runs = Vec::new();
                for _ in 0..3 {
                    let mut c = built.clone();
                    let (ok, ph, us) = timed_apply(&mut c, Command::BulldozeArea { quad });
                    if ok {
                        runs.push((ph, us));
                    }
                }
                if !runs.is_empty() {
                    let (ph, us) = median_phases(&runs);
                    rows.push(("street_bulldoze".into(), ph, us));
                }
            }
        } else {
            eprintln!("  no street out of the city");
        }
        // The grid, committed at once.
        if let Some(cmds) = grid_beside(&w, centre, 10) {
            let mut c = w.clone();
            let mut sum = Phases::new();
            let mut total = 0.0;
            let mut worst: f64 = 0.0;
            for cmd in cmds.iter() {
                let (ok, ph, us) = timed_apply(&mut c, cmd.clone());
                if !ok {
                    eprintln!("  grid command refused");
                }
                for (k, v) in ph {
                    *sum.entry(k).or_default() += v;
                }
                total += us;
                worst = worst.max(us);
            }
            println!("  grid: {} commands, {total:.0} us, worst {worst:.0} us", cmds.len());
            rows.push(("grid_100".into(), sum, total));
            rows.push(("grid_worst".into(), Phases::new(), worst));
            let t = Instant::now();
            c.step();
            rows.push((
                "grid_next_step".into(),
                Phases::new(),
                t.elapsed().as_nanos() as f64 / 1e3,
            ));
        } else {
            eprintln!("  no site for the grid");
        }
        // A district bulldozed, and its undo (the record as the interface
        // takes it, from copies before and after).
        let (lo, hi) = (
            [centre[0] - 110.0, centre[1] - 80.0],
            [centre[0] + 110.0, centre[1] + 80.0],
        );
        let quad = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        let cmd = Command::BulldozeArea { quad };
        let mut runs = Vec::new();
        let mut undo_runs = Vec::new();
        for _ in 0..3 {
            let before = w.command_scratch();
            let mut after = before.clone();
            if after.apply(cmd.clone()).is_err() {
                break;
            }
            let mut c = w.clone();
            let rec = EditRecord::new(&before, &after, &c);
            let (ok, ph, us) = timed_apply(&mut c, cmd.clone());
            if !ok {
                break;
            }
            runs.push((ph, us));
            let (ok, ph, us) = timed_apply(&mut c, Command::Undo(Box::new(rec)));
            if ok {
                undo_runs.push((ph, us));
            } else {
                eprintln!("  undo refused");
            }
        }
        if !runs.is_empty() {
            let (ph, us) = median_phases(&runs);
            rows.push(("district".into(), ph, us));
        }
        if !undo_runs.is_empty() {
            let (ph, us) = median_phases(&undo_runs);
            rows.push(("district_undo".into(), ph, us));
        }
        for (what, ph, us) in &rows {
            println!("  {what:<16} {us:>10.1} us");
            let mut v: Vec<_> = ph.iter().collect();
            v.sort_by(|a, b| b.1.total_cmp(a.1));
            for (k, x) in v.iter().take(10) {
                println!("      {k:<26} {x:>10.1}");
            }
            csv.push_str(&format!("{name},{pop},{what},total,{us:.2}\n"));
            for (k, x) in ph {
                csv.push_str(&format!("{name},{pop},{what},{k},{x:.2}\n"));
            }
        }
    }
    let out = dir();
    std::fs::create_dir_all(&out).expect("output dir");
    let path = format!("{out}/commands.csv");
    std::fs::write(&path, csv).expect("write csv");
    println!("\nwrote {path}");
}

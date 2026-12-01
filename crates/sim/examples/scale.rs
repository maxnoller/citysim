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
//! `CITYSIM_SCALE_SECONDS=s` stops it at the first midnight after `s`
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

const THRESHOLDS: [u32; 8] = [20_000, 50_000, 100_000, 150_000, 200_000, 300_000, 400_000, 500_000];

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
        _ => eprintln!("usage: scale grow [max_pop] | scale measure [SAVE...]"),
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
    // `CITYSIM_SCALE_SECONDS=s`: stop at the first midnight after `s`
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
                let mut w = World::new(7);
                let mut p = GridPlayer::dense_map();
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
        if tick_of_day.is_multiple_of(balance::TICKS_PER_HOUR) && !hold {
            let free = free_cells(&w);
            let want = free.map(|f| if f < 300 { 3 } else { 0 });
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
            if !hold && (stalled || pop >= max_pop || w.time.day >= 80) {
                pending = Some(pop);
                night_saved = false;
                done = true;
            }
            day_pops = [day_pops[1], day_pops[2], pop];
            if t0.elapsed().as_secs_f64() > limit {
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
                    "stopped after {:.0} s; run grow again to carry on",
                    t0.elapsed().as_secs_f64()
                );
                return;
            }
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

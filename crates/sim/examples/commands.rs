//! What the player's commands cost in a grown city, phase by phase (issue
//! #127): the edits the game's `CITYSIM_BENCH_SCRIPT=edits` benchmark makes,
//! timed inside `World::apply` (and the next step's extra work) without the
//! graphics.
//!
//! ```text
//! cargo run -p citysim_sim --release --example commands -- SAVE [SAVE...]
//! ```
//!
//! For each save: a load (best of 3); one street of 160 m built out of the
//! town and bulldozed again; a grid of 10 x 10 blocks of 40 m beside the
//! town committed at once (its 22 streets, as the benchmark sends them); a
//! district of 220 x 160 m round the town's centre bulldozed
//! (`BulldozeArea`) and that taken back (`Command::Undo`). Each is the
//! best of 3 on fresh clones; the phases are `citysim_sim::prof` spans
//! (`CITYSIM_COMMANDS_PHASES=n` prints the n largest). `next step` is what
//! the step after the edit costs beyond the same step without it.
use std::collections::BTreeMap;
use std::time::Instant;

use citysim_sim::*;

type Phases = BTreeMap<&'static str, f64>;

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

/// The best of `n` runs of `f` on fresh clones of `w` (clone not timed):
/// its result, phases, time, and the world after it.
fn best<T>(w: &World, n: usize, mut f: impl FnMut(&mut World) -> T) -> (T, Phases, f64, World) {
    let mut out: Option<(T, Phases, f64, World)> = None;
    for _ in 0..n {
        let mut c = w.clone();
        let (r, p, t) = profiled(|| f(&mut c));
        if out.as_ref().is_none_or(|o| t < o.2) {
            out = Some((r, p, t, c));
        }
    }
    out.expect("n > 0")
}

fn step_us(w: &World) -> f64 {
    (0..3)
        .map(|_| {
            let mut c = w.clone();
            let t = Instant::now();
            c.step();
            t.elapsed().as_nanos() as f64 / 1e3
        })
        .fold(f64::INFINITY, f64::min)
}

fn report(what: &str, phases: &Phases, total: f64, extra: Option<f64>) {
    let extra = extra.map_or(String::new(), |e| format!(", next step +{:.2} ms", e / 1e3));
    println!("  {what:<28} {:>9.2} ms{extra}", total / 1e3);
    let n: usize = std::env::var("CITYSIM_COMMANDS_PHASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);
    let mut ph: Vec<_> = phases.iter().filter(|(k, _)| **k != "edit").collect();
    ph.sort_by(|a, b| b.1.total_cmp(a.1));
    for (k, v) in ph.iter().take(n) {
        println!("      {k:<30} {:>9.2}", **v / 1e3);
    }
}

/// The town's centre: the mean of its buildings' centres.
fn centre(w: &World) -> [f32; 2] {
    let (mut s, mut n) = ([0.0f64; 2], 0.0f64);
    for b in w.buildings.values() {
        let c = b.center();
        s[0] += c[0] as f64;
        s[1] += c[1] as f64;
        n += 1.0;
    }
    if n == 0.0 {
        return [MAP_SIZE_M * 0.5; 2];
    }
    [(s[0] / n) as f32, (s[1] / n) as f32]
}

/// A 160 m street out of the town from one of its outermost dead ends
/// (as the benchmark finds it).
fn street(w: &World, c: [f32; 2]) -> Option<Command> {
    let mut nodes: Vec<(f32, [f32; 2], usize)> = w
        .roads
        .nodes
        .iter()
        .filter(|(id, _)| Some(*id) != w.roads.entry)
        .map(|(_, n)| (geom::dist(n.pos, c), n.pos, n.segments.len()))
        .collect();
    nodes.sort_by(|a, b| (a.2 != 1).cmp(&(b.2 != 1)).then(b.0.total_cmp(&a.0)));
    for clearing in [false, true] {
        for (d, p, _) in nodes.iter().take(400) {
            let out = [(p[0] - c[0]) / d.max(1e-3), (p[1] - c[1]) / d.max(1e-3)];
            for turn in [0.0f32, 0.5, -0.5, 1.0, -1.0, 1.57, -1.57] {
                let (s, co) = (libm::sinf(turn), libm::cosf(turn));
                let dir = [out[0] * co - out[1] * s, out[0] * s + out[1] * co];
                let b = [p[0] + dir[0] * 160.0, p[1] + dir[1] * 160.0];
                let cmd = Command::BuildCurve {
                    curve: Curve::straight(*p, b),
                    kind: RoadKind::Street,
                };
                let cmd = if clearing {
                    Command::Clearing(Box::new(cmd))
                } else {
                    cmd
                };
                if w.preview(&cmd).is_ok() {
                    return Some(cmd);
                }
            }
        }
    }
    None
}

/// The streets of a grid of 10 x 10 blocks of 40 m beside the town (east,
/// north, south, west, further out each time), every one of which builds.
fn grid(w: &World, c: [f32; 2]) -> Option<Vec<Command>> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for n in w.roads.nodes.values() {
        lo = [lo[0].min(n.pos[0]), lo[1].min(n.pos[1])];
        hi = [hi[0].max(n.pos[0]), hi[1].max(n.pos[1])];
    }
    let (nu, nv, m) = (10, 10, 40.0f32);
    let w_ = nu as f32 * m;
    let sides: [([f32; 2], [f32; 2], [f32; 2]); 4] = [
        ([hi[0], c[1] - w_ * 0.5], [0.0, 1.0], [1.0, 0.0]),
        ([c[0] - w_ * 0.5, lo[1]], [1.0, 0.0], [0.0, -1.0]),
        ([c[0] - w_ * 0.5, hi[1]], [1.0, 0.0], [0.0, 1.0]),
        ([lo[0], c[1] - w_ * 0.5], [0.0, 1.0], [-1.0, 0.0]),
    ];
    for (a, u, v) in sides {
        for step in [1.0f32, 2.0, 4.0, 8.0] {
            let snap = |x: f32| (x / CELL_SIZE).round() * CELL_SIZE;
            let a = [
                snap(a[0] + v[0] * step * CELL_SIZE),
                snap(a[1] + v[1] * step * CELL_SIZE),
            ];
            let at = |i: f32, j: f32| [a[0] + (u[0] * i + v[0] * j) * m, a[1] + (u[1] * i + v[1] * j) * m];
            let inside =
                |p: [f32; 2]| p[0] > 16.0 && p[1] > 16.0 && p[0] < MAP_SIZE_M - 16.0 && p[1] < MAP_SIZE_M - 16.0;
            if ![at(0.0, 0.0), at(10.0, 0.0), at(0.0, 10.0), at(10.0, 10.0)]
                .into_iter()
                .all(inside)
            {
                continue;
            }
            let mut cmds = Vec::new();
            for j in 0..=nv {
                cmds.push((at(0.0, j as f32), at(nu as f32, j as f32)));
            }
            for i in 0..=nu {
                cmds.push((at(i as f32, 0.0), at(i as f32, nv as f32)));
            }
            let cmds: Vec<Command> = cmds
                .into_iter()
                .map(|(p, q)| Command::BuildCurve {
                    curve: Curve::straight(p, q),
                    kind: RoadKind::Street,
                })
                .collect();
            let mut s = w.command_scratch();
            s.economy.money = i64::MAX / 4;
            if cmds.iter().all(|c| s.apply(c.clone()).is_ok()) {
                return Some(cmds);
            }
        }
    }
    None
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    for f in &files {
        let bytes = std::fs::read(f).expect("read save");
        let (w, phases, total, _) = {
            let (w, p, t) = (0..3)
                .map(|_| profiled(|| World::load(&bytes).expect("save loads")))
                .min_by(|a, b| a.2.total_cmp(&b.2))
                .expect("3 runs");
            (w, p, t, ())
        };
        let mut w = w;
        w.economy.money = i64::MAX / 4;
        println!(
            "\n{f}: pop {}, {} buildings, {} segments, {} cars",
            w.stats.population,
            w.buildings.len(),
            w.roads.segments.len(),
            w.vehicles.len()
        );
        report("load", &phases, total, None);
        // The world as a game has it after a few steps (caches warm).
        w.step();
        let c = centre(&w);
        let plain = step_us(&w);
        if let Some(cmd) = street(&w, c) {
            let (_, p, t, after) = best(&w, 3, |x| x.apply(cmd.clone()));
            report("build a street", &p, t, Some(step_us(&after) - plain));
            // Bulldozed as the benchmark does: a thin quad along it.
            let curve = match &cmd {
                Command::BuildCurve { curve, .. } => *curve,
                Command::Clearing(c) => match **c {
                    Command::BuildCurve { curve, .. } => curve,
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            };
            let (a, b) = (curve.p[0], curve.p[3]);
            let len = geom::dist(a, b);
            let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let n = [-d[1] * 2.5, d[0] * 2.5];
            let (s, e) = (
                [a[0] + d[0] * 6.0, a[1] + d[1] * 6.0],
                [b[0] + d[0] * 2.0, b[1] + d[1] * 2.0],
            );
            let rm = Command::BulldozeArea {
                quad: [
                    [s[0] - n[0], s[1] - n[1]],
                    [e[0] - n[0], e[1] - n[1]],
                    [e[0] + n[0], e[1] + n[1]],
                    [s[0] + n[0], s[1] + n[1]],
                ],
            };
            let mut a2 = after.clone();
            a2.step();
            let plain2 = step_us(&a2);
            let (r, p, t, after2) = best(&a2, 3, |x| x.apply(rm.clone()));
            if r.is_ok() {
                report("bulldoze that street", &p, t, Some(step_us(&after2) - plain2));
            }
        } else {
            println!("  no street to build");
        }
        if std::env::var("CITYSIM_COMMANDS_LOOP").is_ok_and(|v| v == "grid") {
            // For a profiler: the grid alone, 20 times.
            let cmds = grid(&w, c).expect("a site for the grid");
            for _ in 0..20 {
                let mut x = w.clone();
                for c in &cmds {
                    let _ = x.apply(c.clone());
                }
            }
            return;
        }
        if let Some(cmds) = grid(&w, c) {
            let (_, p, t, after) = best(&w, 3, |x| {
                for c in &cmds {
                    let _ = x.apply(c.clone());
                }
            });
            report(
                &format!("a grid at once ({} cmds)", cmds.len()),
                &p,
                t,
                Some(step_us(&after) - plain),
            );
        } else {
            println!("  no site for the grid");
        }
        let quad = [
            [c[0] - 110.0, c[1] - 80.0],
            [c[0] + 110.0, c[1] - 80.0],
            [c[0] + 110.0, c[1] + 80.0],
            [c[0] - 110.0, c[1] + 80.0],
        ];
        let cmd = Command::BulldozeArea { quad };
        let (r, p, t, after) = best(&w, 3, |x| x.apply(cmd.clone()));
        if r.is_ok() {
            report("bulldoze a district", &p, t, Some(step_us(&after) - plain));
            let rec = EditRecord::new(&w, &after, &w);
            let undo = Command::Undo(Box::new(rec));
            let (r, p, t, back) = best(&after, 3, |x| x.apply(undo.clone()));
            match r {
                Ok(_) => {
                    let plain3 = step_us(&after);
                    report("undo the district", &p, t, Some(step_us(&back) - plain3));
                }
                Err(e) => println!("  undo refused: {e:?}"),
            }
        } else {
            println!("  district refused: {r:?}");
        }
    }
}

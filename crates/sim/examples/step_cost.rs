//! What a step costs on a saved city, for comparing builds: loads `SAVE`,
//! runs `WARM` steps, then measures `STEPS` steps (wall time per step and,
//! with `CITYSIM_PROF=1`, the `citysim_sim::prof` spans per step).
//!
//! ```text
//! cargo run -p citysim_sim --release --example step_cost -- SAVE [STEPS] [WARM]
//! ```
//!
//! Instructions: `perf stat -e instructions:u` of a run with `STEPS` and of
//! one with `STEPS` 0, the difference divided by `STEPS`; by function with
//! `valgrind --tool=callgrind --toggle-collect='*World*step*'` (on a
//! release build), or by source line with `perf record -e instructions:u`
//! on the `profiling` build (a run with `STEPS` against one with 0).
//! The last line is a hash of the save after the steps (two builds that
//! should behave alike print the same).
use std::time::Instant;

use citysim_sim::World;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("usage: step_cost SAVE [STEPS] [WARM]");
    let steps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1600);
    let warm: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut w = World::load(&std::fs::read(path).expect("read save")).expect("save loads");
    for _ in 0..warm {
        w.step();
    }
    let prof = std::env::var("CITYSIM_PROF").is_ok_and(|v| v == "1");
    citysim_sim::prof::enable(prof);
    let _ = citysim_sim::prof::take();
    let t0 = Instant::now();
    for _ in 0..steps {
        w.step();
    }
    let secs = t0.elapsed().as_secs_f64();
    citysim_sim::prof::enable(false);
    println!(
        "{} steps: {:.1} us a step, pop {}, {} vehicles",
        steps,
        secs * 1e6 / steps.max(1) as f64,
        w.stats.population,
        w.vehicles.len()
    );
    for (name, calls, ns) in citysim_sim::prof::take() {
        println!("span {name} {calls} {:.2}", ns as f64 / 1e3 / steps.max(1) as f64);
    }
    let bytes = w.save();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    println!("state {h:016x}");
}

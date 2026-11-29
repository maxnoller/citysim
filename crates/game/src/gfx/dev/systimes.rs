//! Dev aid: CPU time of the gfx systems that follow the world, per frame, for
//! the benchmark's `edits` script (`CITYSIM_BENCH_SCRIPT=edits`) or any run
//! with `CITYSIM_SYSTEM_TIMES=1`. A system starts a [`time`] guard at its top;
//! the benchmark takes the frame's times with [`take`]. Off, a guard costs one
//! check of a flag read once.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static ON: OnceLock<bool> = OnceLock::new();
static TIMES: Mutex<BTreeMap<&'static str, f64>> = Mutex::new(BTreeMap::new());

/// Recording is on (read once from the environment).
pub fn on() -> bool {
    *ON.get_or_init(|| {
        std::env::var("CITYSIM_BENCH_SCRIPT").is_ok_and(|v| v == "edits")
            || std::env::var("CITYSIM_SYSTEM_TIMES").is_ok_and(|v| !v.is_empty() && v != "0")
    })
}

/// Adds the time until it is dropped to `name`'s total of this frame.
pub struct Timer(Option<(&'static str, Instant)>);

pub fn time(name: &'static str) -> Timer {
    Timer(on().then(|| (name, Instant::now())))
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some((name, t0)) = self.0 {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let mut t = TIMES.lock().unwrap_or_else(|e| e.into_inner());
            *t.entry(name).or_default() += ms;
        }
    }
}

/// The times recorded since the last call, ms by system.
pub fn take() -> Vec<(&'static str, f64)> {
    let mut t = TIMES.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *t).into_iter().collect()
}

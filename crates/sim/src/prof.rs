//! A span profiler for development tools (`examples/scale.rs`): wall-clock
//! time per named phase of a step, a command, a preview or a load.
//!
//! Off unless [`enable`] switched it on for the current thread. A span that
//! is off costs one thread-local read; nothing it records ever reaches the
//! state. Spans nest: each records its own inclusive time under its name, so
//! a parent's time includes its children's.
//!
//! ```text
//! citysim_sim::prof::enable(true);
//! world.step();
//! for (name, calls, ns) in citysim_sim::prof::take() { ... }
//! ```

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Instant;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static SPANS: RefCell<BTreeMap<&'static str, (u64, u64)>> = const { RefCell::new(BTreeMap::new()) };
}

/// Switch recording on or off for this thread (what was recorded stays
/// until [`take`]).
pub fn enable(on: bool) {
    ON.with(|o| o.set(on));
}

/// Is recording on for this thread?
pub fn enabled() -> bool {
    ON.with(|o| o.get())
}

/// What was recorded since the last call, by name: `(name, calls, total
/// nanoseconds)`, sorted by name.
pub fn take() -> Vec<(&'static str, u64, u64)> {
    SPANS.with(|s| {
        std::mem::take(&mut *s.borrow_mut())
            .into_iter()
            .map(|(k, (n, ns))| (k, n, ns))
            .collect()
    })
}

/// A running span: records its time under its name when dropped.
pub(crate) struct Span {
    name: &'static str,
    start: Option<Instant>,
}

/// Start a span named `name` (a no-op unless recording is on).
pub(crate) fn span(name: &'static str) -> Span {
    Span {
        name,
        start: enabled().then(Instant::now),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(t0) = self.start {
            let ns = t0.elapsed().as_nanos() as u64;
            SPANS.with(|s| {
                let mut s = s.borrow_mut();
                let e = s.entry(self.name).or_insert((0, 0));
                e.0 += 1;
                e.1 += ns;
            });
        }
    }
}

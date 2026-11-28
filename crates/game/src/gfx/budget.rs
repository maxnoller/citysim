//! Work spread over frames runs against a time budget per frame (re-meshing
//! road and tree chunks after an edit or a quality switch:
//! `scene::QUALITY_REMESH_MS`; filling the zone land cache:
//! `land::WARM_MS`). Each caller decides how much it does before it looks
//! (at least one chunk, a whole row).

use std::time::Instant;

/// Milliseconds of this frame's work, from `start`.
#[derive(Debug, Clone, Copy)]
pub(super) struct FrameBudget {
    start: Instant,
    ms: f64,
}

impl FrameBudget {
    /// A budget of `ms` milliseconds from now (`f64::INFINITY`: no limit).
    pub(super) fn start(ms: f64) -> FrameBudget {
        FrameBudget {
            start: Instant::now(),
            ms,
        }
    }

    /// The same start without a limit (a new world: all at once).
    pub(super) fn unlimited(self) -> FrameBudget {
        FrameBudget {
            ms: f64::INFINITY,
            ..self
        }
    }

    /// The milliseconds used so far.
    pub(super) fn used_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// More than the budget has been used.
    pub(super) fn spent(&self) -> bool {
        self.used_ms() > self.ms
    }
}

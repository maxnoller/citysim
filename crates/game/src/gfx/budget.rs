//! Work spread over frames runs against a time budget per frame (re-meshing
//! road and tree chunks after an edit or a quality switch:
//! `scene::QUALITY_REMESH_MS`; filling the zone land cache:
//! `land::WARM_MS`). Each caller decides how much it does before it looks
//! (at least one chunk, a whole row). Road and tree chunks share one
//! `QUALITY_REMESH_MS` a frame between them (`SharedRemesh`), so a quality
//! switch, which re-meshes all of them, costs that much a frame in all.

use std::time::Instant;

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;

/// What the re-meshing systems (roads, trees, the trees outside the map) have used of this frame's shared budget.
#[derive(Resource, Debug, Default)]
pub(super) struct SharedRemesh {
    frame: Option<u32>,
    used_ms: f64,
}

impl SharedRemesh {
    /// A budget of what is left of `total` this frame (`frame`: Bevy's frame count; without one nothing is shared).
    pub(super) fn begin(&mut self, frame: Option<&FrameCount>, total: f64) -> FrameBudget {
        let frame = frame.map(|f| f.0);
        if frame.is_none() || frame != self.frame {
            self.frame = frame;
            self.used_ms = 0.0;
        }
        FrameBudget::start((total - self.used_ms).max(0.0))
    }

    /// Book what `budget` used.
    pub(super) fn end(&mut self, budget: &FrameBudget) {
        self.used_ms += budget.used_ms();
    }
}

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

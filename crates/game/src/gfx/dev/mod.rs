//! Development tooling that drives gfx internals: the windowless benchmark
//! and its scripts (`CITYSIM_BENCH`), the video recorder (`CITYSIM_RECORD`),
//! the model sheet (`CITYSIM_DEMO=models`) and the graphics dev aids
//! (`CITYSIM_GFX_STATS`, `CITYSIM_GFX_QUALITY`, tool demos, building-site
//! showcase, the services' showcases `CITYSIM_GFX_CIVIC`, `CITYSIM_GFX_WASTE`, `CITYSIM_GFX_SCHOOL`). Nothing here runs
//! unless its environment variable is set.
//! (`crate::dev` holds the tooling that needs no gfx internals.)

pub(super) mod bench;
pub(super) mod bench_script;
pub(super) mod civic_showcase;
pub(super) mod model_sheet;
pub(super) mod record;
pub(super) mod stats;
pub(crate) mod systimes;

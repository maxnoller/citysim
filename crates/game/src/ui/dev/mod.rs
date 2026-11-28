//! Development tooling that drives the interface: UI captures and the
//! guided tour (`CITYSIM_UI_SHOTS`, `CITYSIM_UI_TOUR`) and the follow demo
//! of the recorder (`CITYSIM_FOLLOW`). Nothing here runs unless its
//! environment variable is set.

pub(super) mod follow_demo;
pub(super) mod shots;

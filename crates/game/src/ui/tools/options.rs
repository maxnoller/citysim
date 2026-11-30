//! The tools' options the player sets in the drawer (road kind and width, snapping rules, zone brush, ring size),
//! kept between uses.

use super::*;

/// Grid tool block sizes, cells between street centre lines (5 leaves two
/// rows of lots on each side).
pub const BLOCK_CELLS: [u32; 6] = [4, 5, 6, 7, 8, 10];

/// Parallel snap distances, metres between centre lines.
pub const PARALLEL_M: [f32; 6] = [24.0, 32.0, 40.0, 48.0, 56.0, 72.0];

/// A snapping rule the options bar can switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapRule {
    Nodes,
    Roads,
    Angles,
    Lengths,
    Lattice,
    Parallel,
    Extensions,
}

/// Tool options (the options bar).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct ToolOptions {
    pub snap: SnapOptions,
    /// Index into [`BLOCK_CELLS`].
    pub block: usize,
    /// Index into [`PARALLEL_M`].
    pub parallel: usize,
    /// Frontage zoning depth in cells (1..=`balance::BLOCK_DEPTH`).
    pub zone_depth: u8,
    /// What a click with the junction tool sets (None: the next setting).
    pub junction_brush: Option<JunctionSetting>,
    /// The junction tool builds roundabouts of this size instead.
    pub ring_brush: Option<citysim_sim::RoundaboutSize>,
    /// The placing tool: which of the road sides near the pointer the
    /// building faces (R turns it).
    pub place_turn: u8,
    /// The services drawer's group.
    pub service_group: citysim_sim::services::Group,
    /// The line tool: a loop (else there and back), bays at new stops, trams (else buses) on a new line.
    pub line_looped: bool,
    pub line_bays: bool,
    pub line_tram: bool,
    /// The track tool: what it lays (`None`: it lifts track).
    pub track_kind: Option<citysim_sim::transit::TrackKind>,
}

impl Default for ToolOptions {
    fn default() -> Self {
        ToolOptions {
            snap: SnapOptions::default(),
            block: 1,
            parallel: 2,
            zone_depth: balance::BLOCK_DEPTH,
            junction_brush: None,
            ring_brush: None,
            place_turn: 0,
            service_group: citysim_sim::services::Group::Power,
            line_looped: false,
            line_bays: true,
            line_tram: false,
            track_kind: Some(citysim_sim::transit::TrackKind::Reserved),
        }
    }
}

impl ToolOptions {
    pub fn rule(&self, r: SnapRule) -> bool {
        let s = &self.snap;
        match r {
            SnapRule::Nodes => s.nodes,
            SnapRule::Roads => s.roads,
            SnapRule::Angles => s.angles,
            SnapRule::Lengths => s.lengths,
            SnapRule::Lattice => s.lattice,
            SnapRule::Parallel => s.parallel,
            SnapRule::Extensions => s.extensions,
        }
    }

    pub fn toggle(&mut self, r: SnapRule) {
        let s = &mut self.snap;
        let f = match r {
            SnapRule::Nodes => &mut s.nodes,
            SnapRule::Roads => &mut s.roads,
            SnapRule::Angles => &mut s.angles,
            SnapRule::Lengths => &mut s.lengths,
            SnapRule::Lattice => &mut s.lattice,
            SnapRule::Parallel => &mut s.parallel,
            SnapRule::Extensions => &mut s.extensions,
        };
        *f = !*f;
    }

    pub fn block_cells(&self) -> u32 {
        BLOCK_CELLS[self.block.min(BLOCK_CELLS.len() - 1)]
    }

    pub fn block_m(&self) -> f32 {
        self.block_cells() as f32 * citysim_sim::CELL_SIZE
    }

    pub fn parallel_m(&self) -> f32 {
        PARALLEL_M[self.parallel.min(PARALLEL_M.len() - 1)]
    }

    pub fn step_block(&mut self, d: i32) {
        self.block = (self.block as i32 + d).clamp(0, BLOCK_CELLS.len() as i32 - 1) as usize;
    }

    pub fn step_parallel(&mut self, d: i32) {
        self.parallel = (self.parallel as i32 + d).clamp(0, PARALLEL_M.len() as i32 - 1) as usize;
        self.snap.parallel_m = self.parallel_m();
    }

    /// Snapping as the tools use it (Alt held: none).
    pub fn snapping(&self, off: bool) -> SnapOptions {
        if off {
            SnapOptions::none()
        } else {
            SnapOptions {
                parallel_m: self.parallel_m(),
                ..self.snap
            }
        }
    }
}

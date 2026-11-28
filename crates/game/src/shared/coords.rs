//! Coordinates: sim metres `[x, y]` are Bevy `(x, 0, y)`; cells of the map.

use super::*;

/// Sim `(x, y)` metres -> Bevy `(x, height, y)`.
pub fn sim_to_world(p: [f32; 2], height: f32) -> Vec3 {
    Vec3::new(p[0], height, p[1])
}

/// Bevy position -> sim `(x, y)` metres (drops height).
pub fn world_to_sim(v: Vec3) -> [f32; 2] {
    [v.x, v.z]
}

/// Centre of a cell in Bevy space at `height`.
pub fn cell_center(c: Cell, height: f32) -> Vec3 {
    sim_to_world(c.center(), height)
}

/// The cell containing a Bevy-space point (may be out of bounds).
pub fn world_to_cell(v: Vec3) -> Cell {
    Cell::from_pos(world_to_sim(v))
}

//! What moves (cars, people on foot) is sampled after every fixed update
//! that moved the simulation and drawn between two samples at one
//! continuous moment (`vehicles::DrawClock`). Helpers both use.

/// The heading `t` of the way from `a` to `b` (radians), turning the short
/// way round.
pub(super) fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let d = (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    a + d * t
}

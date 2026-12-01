//! The pointer: what it is over in the world (computed here from the world camera's ray), whether it is over the
//! interface, and the scripted pointer of windowless dev runs.

use super::*;

/// Map cell under the mouse; `None` when off the map, off the window, or
/// over UI (`PointerOverUi`). Computed by shared from the `WorldCamera` ray.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HoveredCell(pub Option<Cell>);

/// The ground point under the mouse (sim metres) and the usable zoning
/// cell there (on whatever lattice owns that spot; `None` where there is no
/// zoneable land, e.g. on a road). `None` under the same conditions as [`HoveredCell`]. Computed by
/// shared together with it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct HoveredPoint {
    pub pos: Option<[f32; 2]>,
    pub zone_cell: Option<CellRef>,
}

/// Dev scripts without a window (`CITYSIM_BENCH`): the pointer's position
/// in the world camera's viewport (logical px). Where there is no primary
/// window, shared's hover and ui's tools take the pointer from here (the
/// script presses the mouse buttons in `ButtonInput<MouseButton>`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct ScriptPointer(pub Option<Vec2>);

impl ScriptPointer {
    /// The pointer: the window's cursor, else (no window) the script's.
    pub fn position(&self, window: Option<&Window>) -> Option<Vec2> {
        match window {
            Some(w) => w.cursor_position(),
            None => self.0,
        }
    }
}

/// True while the mouse is over a UI element (written by ui).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PointerOverUi(pub bool);

/// True while a menu is open or the keyboard works a plate (the city window,
/// a drawer or the side panel, F6): gfx must ignore camera keys, wheel and
/// drags (written by ui).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CameraInputBlocked(pub bool);

pub(super) fn compute_hover(
    window: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<WorldCamera>>,
    over_ui: Res<PointerOverUi>,
    script: Res<ScriptPointer>,
    sim: Res<SimWorld>,
    mut hovered: ResMut<HoveredCell>,
    mut point: ResMut<HoveredPoint>,
) {
    let mut cell = None;
    let mut ground = None;
    if !over_ui.0
        && let Some(pos) = script.position(window.single().ok())
        && let Ok((camera, cam_tf)) = cameras.single()
        && let Ok(ray) = camera.viewport_to_world(cam_tf, pos)
        && let Some(hit) = ray.plane_intersection_point(Vec3::ZERO, InfinitePlane3d::new(Vec3::Y))
    {
        let c = world_to_cell(hit);
        cell = c.in_map(sim.world.map).then_some(c);
        ground = cell.map(|_| world_to_sim(hit));
    }
    hovered.set_if_neq(HoveredCell(cell));
    point.set_if_neq(HoveredPoint {
        pos: ground,
        zone_cell: ground.and_then(|p| {
            let z = &sim.world.zoning;
            z.cell_at(p).filter(|&c| z.cell(c).is_some_and(|x| x.usable()))
        }),
    });
}

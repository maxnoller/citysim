//! The world camera (gfx owns it and its controls) and what others may ask of it: an exact pose (dev tooling),
//! following something (ui), a one-off move (ui).

use super::*;

/// Marker for the 3D camera that looks at the map (spawned by gfx). Used for
/// cursor picking and by dev tooling.
#[derive(Component, Debug, Default)]
pub struct WorldCamera;

/// An orbit camera pose: looking at `focus` on the ground from `distance`
/// metres, `yaw` radians around +Y, `pitch` radians above the horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub focus: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl CameraPose {
    pub fn transform(&self) -> Transform {
        let offset = Vec3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        ) * self.distance;
        Transform::from_translation(self.focus + offset).looking_at(self.focus, Vec3::Y)
    }
}

/// When `Some`, the gfx camera must show exactly this pose and ignore player
/// camera input (used by scripted demos and screenshots).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct CameraOverride(pub Option<CameraPose>);

/// While `focus` is `Some`, gfx's camera keeps its focus on what is
/// followed; zoom and rotation stay with the player, panning keys are
/// ignored (ui stops following on them). Written by ui every frame while
/// following a person or car.
///
/// `focus` is the ground point (sim metres) as the sim has it; `on` says
/// what it is, so gfx can hold the camera on that thing as it draws it this
/// frame (a car's body between sim ticks, the off-map traveller's marker)
/// and only falls back to `focus` when it draws nothing there. The camera
/// glides onto a new target (starting to follow, a car handing over to its
/// owner) and then stays locked on it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct CameraFollow {
    pub focus: Option<[f32; 2]>,
    pub on: FollowOn,
}

/// What [`CameraFollow::focus`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FollowOn {
    /// A fixed point (a building, a person inside).
    #[default]
    Point,
    /// A car or truck: gfx follows its drawn body.
    Vehicle(VehicleId),
    /// The person under way off the map of [`RouteView::traveller`]: gfx
    /// follows its marker.
    Traveller,
    /// A person walking on the map: gfx follows their drawn figure.
    Walker(CitizenId),
}

/// Move the camera's focus to a ground point (sim metres), and zoom to
/// `distance` metres when given (sent by ui: links between views).
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub struct CameraGoTo {
    pub focus: [f32; 2],
    pub distance: Option<f32>,
}

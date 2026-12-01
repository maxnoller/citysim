//! City-builder camera: an orbit around a focus point on the ground.
//!
//! * WASD / arrows pan (speed scales with zoom), Q / E rotate,
//!   mouse wheel zooms towards the point under the cursor,
//!   middle-drag rotates (horizontal) and tilts (vertical).
//! * Everything is damped: input moves a target pose and the shown pose
//!   eases towards it.
//! * The tilt follows the zoom: low and cinematic close up, more top-down
//!   (a flatter, map-like view) when zoomed out; middle-drag adds an offset.
//! * Focus is clamped to the map. `CameraOverride` shows an exact pose.
//! * With `DisplaySettings::edge_scroll` the view pans while the cursor
//!   rests at a window edge (only while the window has focus and no mouse
//!   button is held).
//! * While `CameraInputBlocked` (a menu, or the keyboard in a plate) all camera input is ignored.
//! * `CameraFollow` keeps the focus on what is followed (panning ignored):
//!   a car's body or the off-map traveller's marker as drawn this frame
//!   (`follow_drawn`, after they are placed), else its point. It glides
//!   onto a new target (an offset from it that dies away through two
//!   springs in series, so even a long glide starts without a jolt) and is
//!   then locked to it exactly up to 3x, so the followed thing holds still
//!   on screen whatever the frame times. At 6x and 12x the focus follows a
//!   smoothed path of the target instead (the mean of its way round it,
//!   `follow_way`, through a spring that also takes on its velocity, over
//!   three frames so that a figure's one-frame hop does not kick it, kept
//!   within a box round it): the view turns before a car does and after
//!   it, and eases through its stops, while the body stays near the
//!   centre.
//!   `CameraGoTo` moves the focus (and zoom) once.

use bevy::camera::PerspectiveProjection;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use citysim_sim::World;

use super::scene::camera_look;
use super::vehicles::DrawnSet;
use crate::shared::{
    CameraFollow, CameraGoTo, CameraInputBlocked, CameraOverride, CameraPose, DisplaySettings, DrawnPoses, FollowOn,
    GameSet, PointerOverUi, SimClock, SimWorld, WorldCamera, cell_center,
};

pub const MIN_DISTANCE: f32 = 22.0;
pub const MAX_DISTANCE: f32 = 2000.0;
/// Extra tilt the player can add with middle-drag, radians.
const MAX_TILT_OFFSET: f32 = 0.45;
const MIN_PITCH: f32 = 0.22;
const MAX_PITCH: f32 = 1.48;
/// How far the focus may leave the map, metres.
const FOCUS_MARGIN: f32 = 60.0;
/// Edge scrolling: band along the window border, logical pixels.
const EDGE_BAND: f32 = 6.0;

/// Pan direction (x right, y forward) for a cursor at `pos` in a window of
/// `size`: non-zero only within `EDGE_BAND` of a border.
pub fn edge_pan(pos: Vec2, size: Vec2) -> Vec2 {
    let mut pan = Vec2::ZERO;
    if pos.x <= EDGE_BAND {
        pan.x -= 1.0;
    } else if pos.x >= size.x - EDGE_BAND {
        pan.x += 1.0;
    }
    if pos.y <= EDGE_BAND {
        pan.y += 1.0;
    } else if pos.y >= size.y - EDGE_BAND {
        pan.y -= 1.0;
    }
    pan
}

/// The player-controlled pose of the world camera.
#[derive(Component, Debug, Clone, Copy)]
pub struct CameraRig {
    /// Where input wants the camera (pitch is derived, see `tilt`).
    pub target: CameraPose,
    /// Pose actually shown this frame.
    pub current: CameraPose,
    /// Player tilt offset added to the zoom-derived pitch.
    pub tilt: f32,
}

/// Pitch for a zoom distance before the player's tilt offset.
pub fn auto_pitch(distance: f32) -> f32 {
    let t = ((distance / MIN_DISTANCE).ln() / (MAX_DISTANCE / MIN_DISTANCE).ln()).clamp(0.0, 1.0);
    0.50 + 0.70 * t.powf(1.1)
}

/// Starting pose: looking at the inner end of the highway stub.
pub fn start_pose(map: citysim_sim::MapSize) -> CameraPose {
    let stub_end = map
        .highway_entry_cell()
        .offset(citysim_sim::balance::HIGHWAY_STUB_CELLS - 1, 0);
    let distance = 300.0;
    CameraPose {
        focus: cell_center(stub_end, 0.0) + Vec3::new(60.0, 0.0, 0.0),
        yaw: 0.6,
        pitch: auto_pitch(distance),
        distance,
    }
}

/// Dev aid: `CITYSIM_GFX_POSE="x,z,yaw,pitch,distance"` (metres, radians)
/// shows that pose, taking precedence over `CameraOverride`, so gfx
/// screenshots of any spot are reproducible.
#[derive(Resource, Default)]
struct GfxPose(Option<CameraPose>);

fn gfx_pose_from_env() -> Option<CameraPose> {
    let s = std::env::var("CITYSIM_GFX_POSE").ok()?;
    let v: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 5).then(|| CameraPose {
        focus: Vec3::new(v[0], 0.0, v[1]),
        yaw: v[2],
        pitch: v[3],
        distance: v[4],
    })
}

/// Dev aid: `CITYSIM_GFX_TOUR=1` flies a fixed camera path (for videos);
/// `CITYSIM_GFX_TOUR=4` flies it four times slower (record a slow machine,
/// then speed the video up).
#[derive(Resource, Default)]
struct GfxTour(bool, f32);

/// Tour keyframes: (seconds, focus x, focus z, yaw, pitch, distance).
const TOUR: [(f32, f32, f32, f32, f32, f32); 6] = [
    (0.0, 330.0, 1010.0, 0.25, 1.05, 760.0),
    (5.0, 400.0, 1000.0, 0.7, 0.85, 330.0),
    (10.0, 300.0, 1030.0, 1.3, 0.42, 120.0),
    (15.0, 285.0, 1032.0, 2.2, 0.3, 70.0),
    (19.0, 330.0, 1040.0, 2.9, 0.45, 160.0),
    (24.0, 420.0, 1010.0, 3.4, 0.9, 520.0),
];

fn tour_pose(t: f32) -> CameraPose {
    let k = TOUR.iter().rposition(|f| f.0 <= t).unwrap_or(0).min(TOUR.len() - 2);
    let (a, b) = (TOUR[k], TOUR[k + 1]);
    let u = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let u = u * u * (3.0 - 2.0 * u);
    let l = |x: f32, y: f32| x + (y - x) * u;
    CameraPose {
        focus: Vec3::new(l(a.1, b.1), 0.0, l(a.2, b.2)),
        yaw: l(a.3, b.3),
        pitch: l(a.4, b.4),
        distance: (a.5.ln() + (b.5.ln() - a.5.ln()) * u).exp(),
    }
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        let tour_var = std::env::var("CITYSIM_GFX_TOUR").unwrap_or_default();
        let tour = !tour_var.is_empty() && tour_var != "0";
        let slow = tour_var.parse::<f32>().unwrap_or(1.0).max(1.0);
        app.insert_resource(GfxPose(gfx_pose_from_env()))
            .insert_resource(GfxTour(tour, slow))
            .add_systems(Startup, spawn_camera)
            .add_systems(
                Update,
                (home_on_new_map, camera_controls, apply_rig)
                    .chain()
                    .in_set(GameSet::Tools),
            )
            .add_systems(Update, follow_drawn.in_set(GameSet::Render).after(DrawnSet::Traveller));
    }
}

fn spawn_camera(mut commands: Commands, sim: Option<Res<SimWorld>>) {
    let pose = start_pose(sim.map_or(citysim_sim::MapSize::STANDARD, |s| s.world.map));
    commands.spawn((
        Name::new("World camera"),
        WorldCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 40f32.to_radians(),
            near: 0.5,
            far: 40_000.0,
            ..default()
        }),
        pose.transform(),
        CameraRig {
            target: pose,
            current: pose,
            tilt: 0.0,
        },
        camera_look(),
    ));
}

/// The farthest zoom on a map of `map_m` metres a side: [`MAX_DISTANCE`] on
/// the standard map, as much further as the map is larger.
pub fn max_distance(map_m: f32) -> f32 {
    MAX_DISTANCE * (map_m / citysim_sim::MapSize::STANDARD.size_m()).max(1.0)
}

fn clamp_target(rig: &mut CameraRig) {
    let m = super::scene::map_m();
    let p = &mut rig.target;
    p.distance = p.distance.clamp(MIN_DISTANCE, max_distance(m));
    rig.tilt = rig.tilt.clamp(-MAX_TILT_OFFSET, MAX_TILT_OFFSET);
    p.pitch = (auto_pitch(p.distance) + rig.tilt).clamp(MIN_PITCH, MAX_PITCH);
    p.focus.x = p.focus.x.clamp(-FOCUS_MARGIN, m + FOCUS_MARGIN);
    p.focus.z = p.focus.z.clamp(-FOCUS_MARGIN, m + FOCUS_MARGIN);
    p.focus.y = 0.0;
}

/// Ground point (y = 0) under the cursor, from the shown camera.
fn cursor_ground(window: &Window, camera: &Camera, tf: &GlobalTransform) -> Option<Vec3> {
    let pos = window.cursor_position()?;
    let ray = camera.viewport_to_world(tf, pos).ok()?;
    let hit = ray.plane_intersection_point(Vec3::ZERO, InfinitePlane3d::new(Vec3::Y))?;
    // Ignore hits near the horizon (they would fling the camera away).
    ((hit - tf.translation()).length() < 6000.0).then_some(hit)
}

#[allow(clippy::too_many_arguments)]
fn camera_controls(
    time: Res<Time<Real>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    over_ui: Res<PointerOverUi>,
    blocked: Res<CameraInputBlocked>,
    display: Res<DisplaySettings>,
    overridden: Res<CameraOverride>,
    (follow, mut goto): (Res<CameraFollow>, MessageReader<CameraGoTo>),
    gfx_pose: Res<GfxPose>,
    tour: Res<GfxTour>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut rigs: Query<(&mut CameraRig, &Camera, &GlobalTransform)>,
) {
    let dt = time.delta_secs().min(0.1);
    let jump = goto.read().last().copied();
    for (mut rig, camera, cam_tf) in &mut rigs {
        let toured = tour.0.then(|| tour_pose(time.elapsed_secs() / tour.1 - 1.0));
        if let Some(pose) = toured.or(gfx_pose.0).or(overridden.0) {
            rig.target = pose;
            rig.current = pose;
            rig.tilt = pose.pitch - auto_pitch(pose.distance);
            continue;
        }
        // A menu or a focused plate owns the keyboard and mouse: no input,
        // but the shown pose still settles towards the target.
        let input = !blocked.0;
        let mut pan = Vec2::ZERO;
        if keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]) {
            pan.y += 1.0;
        }
        if keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown]) {
            pan.y -= 1.0;
        }
        if keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowRight]) {
            pan.x += 1.0;
        }
        if keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowLeft]) {
            pan.x -= 1.0;
        }
        if display.edge_scroll
            && pan == Vec2::ZERO
            && !mouse.any_pressed([MouseButton::Left, MouseButton::Right, MouseButton::Middle])
            && let Ok(w) = window.single()
            && w.focused
            && let Some(pos) = w.cursor_position()
        {
            pan = edge_pan(pos, Vec2::new(w.width(), w.height()));
        }
        let boost = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
            2.5
        } else {
            1.0
        };
        if let Some(j) = jump {
            rig.target.focus = Vec3::new(j.focus[0], 0.0, j.focus[1]);
            if let Some(d) = j.distance {
                rig.target.distance = d;
            }
        }
        // Following: `follow_drawn` moves the focus later in the frame.
        let following = follow.focus.is_some();
        if following {
            pan = Vec2::ZERO;
        }
        if input && pan != Vec2::ZERO {
            let yaw = rig.target.yaw;
            let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
            let right = Vec3::new(-forward.z, 0.0, forward.x);
            let speed = rig.target.distance.max(60.0) * 1.1 * boost;
            rig.target.focus += (forward * pan.y + right * pan.x).normalize() * speed * dt;
        }
        if input && keys.pressed(KeyCode::KeyQ) {
            rig.target.yaw -= 1.6 * dt;
        }
        if input && keys.pressed(KeyCode::KeyE) {
            rig.target.yaw += 1.6 * dt;
        }
        if input && mouse.pressed(MouseButton::Middle) {
            rig.target.yaw -= motion.delta.x * 0.006;
            rig.tilt += motion.delta.y * 0.004;
        }
        if input && !over_ui.0 {
            let lines = match scroll.unit {
                MouseScrollUnit::Line => scroll.delta.y,
                MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
            };
            if lines != 0.0 {
                let old = rig.target.distance;
                let new = (old * 0.85f32.powf(lines)).clamp(MIN_DISTANCE, max_distance(super::scene::map_m()));
                rig.target.distance = new;
                // Keep the ground point under the cursor roughly in place.
                if let Ok(w) = window.single()
                    && let Some(hit) = cursor_ground(w, camera, cam_tf)
                {
                    let k = 1.0 - new / old;
                    let f = rig.target.focus;
                    rig.target.focus = f + (hit - f).with_y(0.0) * k;
                }
            }
        }
        clamp_target(&mut rig);
        // Ease the shown pose towards the target.
        let a = 1.0 - (-dt * 9.0).exp();
        let t = rig.target;
        let c = &mut rig.current;
        if !following {
            c.focus = c.focus.lerp(t.focus, a);
        }
        // Zoom in log space so it feels even at all distances.
        c.distance = (c.distance.ln() + (t.distance.ln() - c.distance.ln()) * a).exp();
        c.pitch += (t.pitch - c.pitch) * a;
        let dyaw = (t.yaw - c.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        c.yaw += dyaw * a;
        // Keep both yaws near each other so the angle never unwinds.
        rig.target.yaw = rig.current.yaw + (dyaw - dyaw * a);
    }
}

/// How fast the camera glides onto a new followed target (rad/s of each of
/// the two critically damped springs in series: the offset follows a goal
/// that itself springs to zero, so the glide's acceleration starts at nought).
const FOLLOW_GLIDE: f32 = 11.0;
/// A followed point that moves further than this in a frame jumped (a new
/// building): glide there.
const FOLLOW_JUMP_M: f32 = 12.0;
/// From this sim speed index (6x) the focus follows a smoothed path of the
/// target.
pub(super) const SMOOTH_FROM_SPEED: usize = 2;
/// How tightly the smoothed focus tracks the rounded way (rad/s of a
/// critically damped spring that also takes on its velocity: no lag on a
/// straight run, a stop spread over about `1 / SMOOTH_W` s).
const SMOOTH_W: f32 = 3.5;
/// Most the smoothed focus may lag the target: this share of the camera
/// distance (the body stays well inside the view), metres.
pub(super) fn smooth_box(distance: f32) -> f32 {
    (distance * 0.25).clamp(4.0, 40.0)
}
/// At 6x and 12x the smoothed focus follows the mean of the target's way
/// over this many metres either side of it (`follow_way`): a little more
/// than the box, as the corner it cuts is at most a quarter of this each
/// way (at a right angle; half of it back at a U-turn), and a turn is
/// spread over twice this and the bend.
fn look_half(distance: f32) -> f32 {
    smooth_box(distance) * 1.2
}
/// Seconds between readings of the way ahead from the simulation.
const WAY_EVERY_S: f32 = 0.1;
/// How fast the window round the target grows or shrinks to `look_half`
/// (rad/s of an exponential ease), and how fast a seam between two readings
/// of the way ahead dies away (rad/s of a critically damped spring).
const LOOK_EASE: f32 = 2.0;
/// Below this half window (metres) the velocity the smoothing takes on
/// eases from the way's pace to the rounded point's own (down to half of it).
const PACE_FROM_M: f32 = 3.0;
const SEAM_W: f32 = 4.0;

/// What the camera follows and how far it still is from it.
#[derive(Default)]
struct FollowState {
    /// What was followed last frame, and whether it was drawn.
    on: Option<(FollowOn, bool)>,
    /// The followed point last frame.
    last: Vec3,
    /// The camera's focus minus the followed point, and how fast that
    /// changes: it springs towards `goal`, which springs to zero.
    offset: Vec3,
    offset_vel: Vec3,
    goal: Vec3,
    goal_vel: Vec3,
    /// The glide's spring rate: slower for a far target, so a long glide
    /// eases in.
    glide_w: f32,
    /// The target's own speed is not known yet (its first frame).
    target_unknown: bool,
    /// At 6x and 12x: the smoothed point followed instead of the target,
    /// and its velocity.
    smooth: Option<(Vec3, Vec3)>,
    /// The target's way behind and ahead (`follow_way`), when it was last
    /// read from the simulation (real seconds), the half window used on it
    /// (eases to `look_half`), the point on it the smoothing follows last
    /// frame with its velocities and the body's speeds over the last two
    /// frames (oldest first), and the seams left by a new reading of the way
    /// in that point and in the way's pace (`Way::pace`), each dying away,
    /// with their rates of change.
    way: super::follow_way::Way,
    way_at: Option<f32>,
    look: f32,
    seen: Option<(Vec3, [Vec3; 2], [f32; 2])>,
    seam: (Vec3, Vec3),
    pace_seam: (Vec3, Vec3),
    /// The shown focus last frame and its velocity (following or not).
    focus: Option<Vec3>,
    focus_vel: Vec3,
}

/// Critically damped spring: error `e` and its velocity `v` after `dt`
/// (exact solution, stable for any step).
fn spring(e: Vec3, v: Vec3, w: f32, dt: f32) -> (Vec3, Vec3) {
    let k = (-w * dt).exp();
    let c = v + e * w;
    ((e + c * dt) * k, (v - c * (w * dt)) * k)
}

/// The glide's spring rate for a target `d` metres away: `FOLLOW_GLIDE` up
/// close, slower for a far one (its accelerations scale with the square of
/// the rate, its first jerk with the fourth power).
fn glide_rate(d: f32) -> f32 {
    (FOLLOW_GLIDE * (40.0 / d.max(1.0)).sqrt()).clamp(4.5, FOLLOW_GLIDE)
}

/// The glide's two springs over `dt`: `goal` springs to zero (exactly),
/// the offset is pulled towards the goal (`-w^2 (offset - goal) - 2w
/// (offset' - goal')`, in small semi-implicit steps), so the offset's own
/// acceleration starts from nothing however far the glide.
fn glide(st: &mut FollowState, dt: f32) {
    let n = (dt / (1.0 / 240.0)).ceil().max(1.0) as usize;
    let h = dt / n as f32;
    let w = st.glide_w;
    for _ in 0..n {
        let acc = -(st.offset - st.goal) * (w * w) - (st.offset_vel - st.goal_vel) * (2.0 * w);
        st.offset_vel += acc * h;
        st.offset += st.offset_vel * h;
        let (g, gv) = spring(st.goal, st.goal_vel, w, h);
        st.goal = g;
        st.goal_vel = gv;
    }
}

/// The smoothed point after `dt` following `p` (moving at `vel`):
/// `f'' = w^2 (p - f) + 2w (vel - f')`, in small semi-implicit steps, never
/// further than `box_m` from the `body`.
fn smooth_step(s: (Vec3, Vec3), (p, vel): (Vec3, Vec3), body: Vec3, box_m: f32, dt: f32) -> (Vec3, Vec3) {
    let (mut f, mut u) = s;
    let n = (dt / (1.0 / 240.0)).ceil().max(1.0) as usize;
    let h = dt / n as f32;
    // The target moves on through the steps.
    let p0 = p - vel * dt;
    for k in 1..=n {
        let pk = p0 + vel * (h * k as f32);
        let acc = (pk - f) * (SMOOTH_W * SMOOTH_W) + (vel - u) * (2.0 * SMOOTH_W);
        u += acc * h;
        f += u * h;
    }
    let d = f - body;
    if d.length() > box_m {
        f = body + d.normalize() * box_m;
    }
    (f, u)
}

/// The median of three frames' velocities, axis by axis (`median3`). A
/// drawn figure can jump a metre in a frame (stepping back from the kerb
/// when it stops there and up to it again when it crosses, its sideways
/// place turned on a corner's short legs); taken on, the velocity of that
/// one frame would kick the view (the spring takes on velocity at once). The
/// median drops a one-frame jump, which the spring then takes in like any
/// lag, and passes a change of speed that lasts a frame late. A frame late
/// is also what it gives whenever the velocity changes steadily (round a
/// corner, speeding up): the velocity of the frame before. So the smoothing
/// takes on the way's direction from its shape this frame (`Way::pace`), and
/// only the body's speed and, where the way says little, the rounded point's
/// velocity through the median.
fn median_vel(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    Vec3::new(median3(a.x, b.x, c.x), median3(a.y, b.y, c.y), median3(a.z, b.z, c.z))
}

/// The middle one of three.
fn median3(a: f32, b: f32, c: f32) -> f32 {
    a.max(b).min(a.min(b).max(c))
}

/// The way ahead of what is followed, as the simulation has it (sim
/// metres): a car's lanes to where it stops, a person's legs to the door.
fn way_ahead(w: &World, on: FollowOn) -> Option<Vec<[f32; 2]>> {
    match on {
        FollowOn::Vehicle(v) => citysim_sim::inspect::vehicle_path(w, v),
        FollowOn::Walker(c) => citysim_sim::walk::walker_of(w, c).map(|(_, x)| x.ahead()),
        FollowOn::Traveller | FollowOn::Point => None,
    }
}

/// Keep the camera on the followed thing as it is drawn this frame: the
/// focus is the drawn point (or at 6x and 12x a smoothed path of it) plus
/// an offset that dies away (a glide onto a new target that starts at the
/// camera's own speed and without a jolt: never a snap or a lurch), so
/// once settled the followed body stays put on screen.
#[allow(clippy::too_many_arguments)]
fn follow_drawn(
    time: Res<Time<Real>>,
    follow: Res<CameraFollow>,
    drawn: Res<DrawnPoses>,
    overridden: Res<CameraOverride>,
    gfx_pose: Res<GfxPose>,
    tour: Res<GfxTour>,
    clock: Option<Res<SimClock>>,
    sim: Option<Res<SimWorld>>,
    mut rigs: Query<(&mut CameraRig, &mut Transform)>,
    mut state: Local<FollowState>,
) {
    let dt = time.delta_secs().min(0.1);
    let scripted = tour.0 || gfx_pose.0.is_some() || overridden.0.is_some();
    let fast = clock.is_some_and(|c| c.speed >= SMOOTH_FROM_SPEED && !c.paused);
    // The point, and whether it is a drawn one (moving continuously).
    let point = follow.focus.filter(|_| !scripted).map(|f| {
        let (p, drawn) = match follow.on {
            FollowOn::Vehicle(v) => drawn.vehicle(v).map_or((f, false), |d| (d.pos, true)),
            FollowOn::Traveller => drawn.traveller.map_or((f, false), |t| (t, true)),
            FollowOn::Walker(c) => drawn.walker(c).map_or((f, false), |p| (p, true)),
            FollowOn::Point => (f, false),
        };
        let m = super::scene::map_m();
        let p = Vec3::new(
            p[0].clamp(-FOCUS_MARGIN, m + FOCUS_MARGIN),
            0.0,
            p[1].clamp(-FOCUS_MARGIN, m + FOCUS_MARGIN),
        );
        (p, (follow.on, drawn))
    });
    let Ok((mut rig, mut tf)) = rigs.single_mut() else {
        return;
    };
    if let Some((p, source)) = point {
        // A new target (or the same one drawn / not drawn any more), or a
        // point that jumped: glide from where the camera is, as fast as it
        // moves.
        let fresh = state.on != Some(source) || (!source.1 && p.distance(state.last) > FOLLOW_JUMP_M);
        let target_vel = if !fresh && dt > 1e-5 {
            (p - state.last) / dt
        } else {
            Vec3::ZERO
        };
        if fresh {
            state.offset = rig.current.focus - p;
            state.offset_vel = state.focus_vel;
            state.goal = state.offset;
            state.goal_vel = state.offset_vel;
            state.glide_w = glide_rate(state.offset.length());
            state.target_unknown = true;
            state.smooth = None;
            state.way = Default::default();
            state.way_at = None;
        } else {
            if state.target_unknown && dt > 1e-5 {
                // Now the target's speed is known: the camera keeps its own.
                state.offset_vel -= target_vel;
                state.goal_vel = state.offset_vel;
                state.target_unknown = false;
            }
            glide(&mut state, dt);
        }
        if state.offset.length() < 1e-4 && state.offset_vel.length() < 1e-3 && state.goal.length() < 1e-4 {
            state.offset = Vec3::ZERO;
            state.offset_vel = Vec3::ZERO;
            state.goal = Vec3::ZERO;
            state.goal_vel = Vec3::ZERO;
        }
        if source.1 {
            state.way.drawn(p);
        }
        // At 6x and 12x the camera follows a smoothed path of a drawn
        // target: a spring after the mean of its way round it (so it turns
        // before the body and after it); slowing down hands what it still
        // lags to the glide.
        let mut followed = p;
        if fast && source.1 && !fresh {
            let distance = rig.current.distance;
            let now = time.elapsed_secs();
            if state.way_at.is_none_or(|t| now - t >= WAY_EVERY_S)
                && let Some(pts) = sim.as_ref().and_then(|s| way_ahead(&s.world, follow.on))
            {
                // A new reading may differ a little from the last: carry
                // the difference over and let it die away.
                let look = state.look;
                let before = (state.way.rounded(p, look), state.way.pace(p, look));
                state.way.set_ahead(&pts);
                let after = (state.way.rounded(p, look), state.way.pace(p, look));
                state.seam.0 += before.0 - after.0;
                if let (Some(b), Some(a)) = (before.1, after.1) {
                    state.pace_seam.0 += b.0 - a.0;
                }
                state.way_at = Some(now);
            }
            state.look += (look_half(distance) - state.look) * (1.0 - (-LOOK_EASE * dt).exp());
            state.seam = spring(state.seam.0, state.seam.1, SEAM_W, dt);
            state.pace_seam = spring(state.pace_seam.0, state.pace_seam.1, SEAM_W, dt);
            let look = state.look;
            let c = state.way.rounded(p, look) + state.seam.0;
            // The velocity the smoothing takes on: the rounded way's pace
            // (`Way::pace`, with its own seam) at the body's speed, the
            // median of its last three frames' (`median3`). The rounded
            // point's own velocity from frame to frame is rough (the window
            // easing, the nearest point of the sim's way stepping from leg
            // to leg as the drawn body cuts a corner), and its median is a
            // frame late all through a turn; taking on either, at 12x the
            // spring falls behind and swings out of corners, and a car that
            // turns soon after the last turn or a start can pull it to the
            // edge of the box, where the clamp kinks the view (issue 59).
            // Where the window is short (a new follow, the end of the way)
            // the pace says little: there the median of the rounded point's
            // own velocity (`median_vel`), easing into the pace between half
            // of `PACE_FROM_M` and `PACE_FROM_M`.
            let (speeds, vels) = match state.seen {
                Some((r, [v0, v1], [s0, s1])) if dt > 1e-5 => ([s0, s1, target_vel.length()], [v0, v1, (c - r) / dt]),
                Some((_, [v0, v1], [s0, s1])) => ([s0, s1, s1], [v0, v1, v1]),
                None => ([target_vel.length(); 3], [target_vel; 3]),
            };
            state.seen = Some((c, [vels[1], vels[2]], [speeds[1], speeds[2]]));
            let own = median_vel(vels[0], vels[1], vels[2]);
            let c_vel = match state.way.pace(p, look) {
                Some((pace, h)) => {
                    let speed = median3(speeds[0], speeds[1], speeds[2]);
                    let k = (h / PACE_FROM_M * 2.0 - 1.0).clamp(0.0, 1.0);
                    own.lerp((pace + state.pace_seam.0) * speed, k)
                }
                None => own,
            };
            let s = state.smooth.unwrap_or((p, target_vel));
            let s = smooth_step(s, (c, c_vel), p, smooth_box(distance), dt);
            state.smooth = Some(s);
            followed = s.0;
        } else {
            state.look = 0.0;
            state.seen = None;
            state.seam = (Vec3::ZERO, Vec3::ZERO);
            state.pace_seam = (Vec3::ZERO, Vec3::ZERO);
            state.way_at = None;
            if let Some((f, u)) = state.smooth.take() {
                state.offset += f - p;
                state.goal += f - p;
                state.offset_vel += u - target_vel;
                state.goal_vel += u - target_vel;
            }
        }
        rig.target.focus = p;
        rig.current.focus = followed + state.offset;
        let new = rig.current.transform();
        if *tf != new {
            *tf = new;
        }
        state.on = Some(source);
        state.last = p;
    } else {
        state.on = None;
        state.smooth = None;
    }
    let focus = rig.current.focus;
    if let Some(last) = state.focus
        && dt > 1e-5
    {
        state.focus_vel = (focus - last) / dt;
    }
    state.focus = Some(focus);
}

/// A world on a map of another size arrived (a new game, a load): the
/// camera goes to its highway, as at the start (on a map of the same size
/// it stays where it was).
fn home_on_new_map(sim: Res<SimWorld>, mut last: Local<Option<citysim_sim::MapSize>>, mut q: Query<&mut CameraRig>) {
    let map = sim.world.map;
    if last.replace(map).is_none_or(|was| was == map) {
        return;
    }
    let pose = start_pose(map);
    for mut rig in &mut q {
        rig.target = pose;
        rig.current = pose;
        rig.tilt = 0.0;
    }
}

fn apply_rig(mut q: Query<(&CameraRig, &mut Transform)>) {
    for (rig, mut t) in &mut q {
        let new = rig.current.transform();
        if *t != new {
            *t = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_scroll_only_at_the_border() {
        let size = Vec2::new(1280.0, 720.0);
        assert_eq!(edge_pan(Vec2::new(640.0, 360.0), size), Vec2::ZERO);
        assert_eq!(edge_pan(Vec2::new(2.0, 360.0), size), Vec2::new(-1.0, 0.0));
        assert_eq!(edge_pan(Vec2::new(1279.0, 1.0), size), Vec2::new(1.0, 1.0));
        assert_eq!(edge_pan(Vec2::new(640.0, 719.0), size), Vec2::new(0.0, -1.0));
    }

    #[test]
    fn a_one_frame_hop_is_dropped_and_a_change_of_speed_kept() {
        let (still, run) = (Vec3::ZERO, Vec3::new(0.0, 0.0, 20.0));
        let hop = Vec3::new(5.0, 0.0, 80.0);
        // Standing, a hop of one frame, standing again: still throughout.
        assert_eq!(median_vel(still, still, hop), still);
        assert_eq!(median_vel(still, hop, still), still);
        // Standing, then walking: walking a frame late.
        assert_eq!(median_vel(still, still, run), still);
        assert_eq!(median_vel(still, run, run), run);
        // A hop as the walk starts: the walk.
        assert_eq!(median_vel(still, hop, run), run);
    }

    #[test]
    fn pitch_flattens_towards_top_down_when_zooming_out() {
        assert!(auto_pitch(MIN_DISTANCE) < auto_pitch(300.0));
        assert!(auto_pitch(300.0) < auto_pitch(MAX_DISTANCE));
        assert!(auto_pitch(MAX_DISTANCE) < MAX_PITCH);
        assert!(auto_pitch(MIN_DISTANCE) > MIN_PITCH);
    }
}

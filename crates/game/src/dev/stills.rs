//! `CITYSIM_STILLS=dir`: windowless screenshots of the 3D scene (and the
//! HUD on top of it), several from one start, then exit.
//!
//! The app runs without a window (`main.rs`, as for `CITYSIM_BENCH` and
//! `CITYSIM_RECORD`): no display, no Xvfb, no slow presentation. The world
//! camera renders to an image of `CITYSIM_SHOT_SIZE` (default 1920x1080),
//! which is also the interface's default camera, so the HUD is drawn as in
//! a 1920x1080 window (it sees no cursor: nothing is hovered).
//!
//! `CITYSIM_STILLS_LIST="name=view;name=view+overlay;..."` (default
//! `wide=wide`) names the shots; each is saved as `dir/name.png`. A view is
//! `wide`, `street`, `close` (the autoshot presets for the demo), a named
//! view of the model sheet (`CITYSIM_DEMO=models`, `sheet::view`: `sheet`,
//! `res`, `r1`, `cars`, ...) or an exact pose `x,z,yaw,pitch,distance` (sim
//! metres, radians, metres, as `CITYSIM_GFX_POSE`); `+zones` / `+traffic`
//! shows that overlay. `CITYSIM_STILLS_HUD=0` leaves the interface out. The time
//! of day is the demo's (`CITYSIM_DEMO_HOUR`) or pinned with
//! `CITYSIM_GFX_HOUR`. `CITYSIM_STILLS_SETTLE=s` seconds between moving the
//! camera and the capture (default 0.75, and at least 20 frames: overlays
//! refresh four times a second), `CITYSIM_SHOT_DELAY` seconds of running
//! after the scene is ready before the first shot (default 1). The process
//! exits with 0 once every file is written.

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::ui::IsDefaultUiCamera;

use super::{DemoKind, ShotView};
use crate::shared::{CameraOverride, CameraPose, GameSet, OverlayMode, SceneReady, SimCommand, SimWorld, WorldCamera};

/// `CITYSIM_STILLS` is set: the app runs windowless (see `main.rs`).
pub fn enabled() -> bool {
    std::env::var_os("CITYSIM_STILLS").is_some_and(|v| !v.is_empty())
}

#[derive(Debug, Clone, PartialEq)]
enum View {
    Preset(ShotView),
    Pose([f32; 5]),
    /// A named view of the model sheet (`sheet::view`).
    Sheet(CameraPose),
    /// Close behind a vehicle on a kind of trip (`trip:movein`,
    /// `trip:moveout`, `trip:lorry`, `trip:delivery`), picked when the shot
    /// is taken: a moving household nearest its new home, else the first;
    /// `trip:walker` close to a person walking.
    Trip(String),
}

#[derive(Debug, Clone, PartialEq)]
struct Still {
    name: String,
    view: View,
    overlay: OverlayMode,
}

fn parse_list(s: &str) -> Vec<Still> {
    s.split(';')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .filter_map(|entry| {
            let (name, spec) = entry.split_once('=').unwrap_or((entry, entry));
            let (view, overlay) = match spec.split_once('+') {
                Some((v, "zones")) => (v, OverlayMode::Zones),
                Some((v, "traffic")) => (v, OverlayMode::Traffic),
                Some((v, "parking")) => (v, OverlayMode::Parking),
                Some((v, "air")) => (v, OverlayMode::Air),
                Some((v, "noise")) => (v, OverlayMode::Noise),
                Some((v, "value")) => (v, OverlayMode::LandValue),
                Some((v, "power")) => (v, OverlayMode::Service(citysim_sim::Service::Power)),
                Some((v, "water")) => (v, OverlayMode::Service(citysim_sim::Service::Water)),
                Some((v, "transit")) => (v, OverlayMode::Transit),
                Some((v, o)) => {
                    error!(
                        "stills: unknown overlay {o:?} in {entry:?} (zones, traffic, parking, air, noise, value, power, \
                         water or transit)"
                    );
                    (v, OverlayMode::None)
                }
                None => (spec, OverlayMode::None),
            };
            let view = match view.trim() {
                "wide" => View::Preset(ShotView::Wide),
                "street" => View::Preset(ShotView::Street),
                "close" => View::Preset(ShotView::Close),
                name if super::sheet::view(name).is_some() => View::Sheet(super::sheet::view(name)?),
                name if name.starts_with("trip:") => View::Trip(name[5..].to_string()),
                pose => {
                    let v: Vec<f32> = pose.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if v.len() != 5 {
                        error!("stills: {entry:?}: a view is wide, street, close or x,z,yaw,pitch,distance");
                        return None;
                    }
                    View::Pose([v[0], v[1], v[2], v[3], v[4]])
                }
            };
            Some(Still {
                name: name.trim().to_string(),
                view,
                overlay,
            })
        })
        .collect()
}

#[derive(Resource)]
struct Stills {
    dir: std::path::PathBuf,
    size: (u32, u32),
    list: Vec<Still>,
    demo: Option<DemoKind>,
    /// Seconds between moving the camera and the capture.
    settle: f32,
    delay: f32,
    image: Option<Handle<Image>>,
    /// Seconds since the scene was ready.
    t: f32,
    /// Index of the shot being prepared; frames and seconds since its
    /// camera was set.
    index: usize,
    frames: u32,
    since: f32,
    started: bool,
    /// Shots handed to the screenshot system and not yet written.
    pending: u32,
    sent_sample: bool,
    /// Draw the interface (`CITYSIM_STILLS_HUD=0`: the 3D scene alone).
    hud: bool,
}

pub struct StillsPlugin {
    pub demo: Option<DemoKind>,
}

impl Plugin for StillsPlugin {
    fn build(&self, app: &mut App) {
        let dir = std::path::PathBuf::from(std::env::var("CITYSIM_STILLS").unwrap_or_default());
        let _ = std::fs::create_dir_all(&dir);
        let list = parse_list(&std::env::var("CITYSIM_STILLS_LIST").unwrap_or_else(|_| "wide=wide".into()));
        let size = std::env::var("CITYSIM_SHOT_SIZE")
            .ok()
            .and_then(|s| {
                let (a, b) = s.split_once('x')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            })
            .unwrap_or((1920u32, 1080u32));
        let env_num = |name: &str| std::env::var(name).ok().and_then(|s| s.parse::<f32>().ok());
        app.insert_resource(Stills {
            dir,
            size,
            list,
            demo: self.demo,
            settle: env_num("CITYSIM_STILLS_SETTLE").unwrap_or(0.75),
            delay: env_num("CITYSIM_SHOT_DELAY").unwrap_or(1.0),
            image: None,
            t: 0.0,
            index: 0,
            frames: 0,
            since: 0.0,
            started: false,
            pending: 0,
            sent_sample: false,
            hud: std::env::var("CITYSIM_STILLS_HUD").map_or(true, |v| v != "0"),
        })
        .add_systems(Update, run_stills.in_set(GameSet::Input));
    }
}

#[derive(Component)]
struct StillShot;

/// A pose close to a vehicle on a `kind` of trip (see `View::Trip`).
fn trip_pose(world: &citysim_sim::World, kind: &str) -> Option<CameraPose> {
    use citysim_sim::{Place, TripPurpose};
    let mut best: Option<(f32, [f32; 2], f32)> = None;
    for (id, v) in world.vehicles.iter() {
        let Some(t) = world.traffic.trips.get(id) else { continue };
        let long = t.from == Place::Entry || t.to == Place::Entry;
        let wanted = match kind {
            "movein" => t.purpose == TripPurpose::MoveIn,
            "moveout" => t.purpose == TripPurpose::MoveOut,
            "lorry" => t.purpose == TripPurpose::Goods && long,
            "delivery" => t.purpose == TripPurpose::Goods && !long,
            _ => false,
        };
        if !wanted || v.speed < 0.5 && kind == "lorry" {
            continue;
        }
        // Nearest its destination building (arriving), else anywhere off
        // the highway stub.
        let score = match t.to_building.and_then(|b| world.buildings.get(b)) {
            Some(b) => {
                let c = b.center();
                ((v.pos[0] - c[0]).powi(2) + (v.pos[1] - c[1]).powi(2)).sqrt()
            }
            None => 1000.0 - v.pos[0].min(900.0),
        };
        if v.pos[0] < 110.0 || best.is_some_and(|b| b.0 <= score) {
            continue;
        }
        best = Some((score, v.pos, v.heading));
    }
    if kind == "stop" {
        // The stop with most people waiting, from across the road.
        let (_, st) = world.transit.stops.iter().max_by_key(|(_, s)| s.queue.len())?;
        let seg = world.roads.segments.get(st.segment)?;
        let d = seg.pose(st.from_a, 0.0).dir;
        let side = st.queue.first().map_or(1.0, |w| if w.forward { 1.0 } else { -1.0 });
        let p = [st.pos[0] - d[1] * side * 5.0, st.pos[1] + d[0] * side * 5.0];
        return Some(CameraPose {
            focus: Vec3::new(p[0], 1.0, p[1]),
            yaw: (d[0] * side).atan2(-d[1] * side) + 0.5,
            pitch: 0.3,
            distance: 18.0,
        });
    }
    if kind == "tram" || kind == "tramstrip" || kind == "tramstreet" || kind == "tramsignal" {
        // A tram: at a stop (`tram`), running on a reserved strip (`tramstrip`) or on track in the street
        // (`tramstreet`), or near a signalled junction it is about to cross (`tramsignal`); from ahead and above.
        use citysim_sim::transit::{BusState, TrackKind};
        let mut pick: Option<(f32, [f32; 2], f32)> = None;
        for (v, b) in world.transit.buses.iter() {
            let Some(veh) = world.vehicles.get(v).filter(|x| x.class.is_tram()) else {
                continue;
            };
            let Some(s) = veh.segment else { continue };
            let track = citysim_sim::transit::track_on(world, s);
            let Some(seg) = world.roads.segments.get(s) else {
                continue;
            };
            let ahead = if veh.forward { seg.b } else { seg.a };
            let to_end = seg.length - veh.progress;
            let signal = world
                .traffic
                .junction_states
                .get(ahead)
                .is_some_and(|j| j.control == citysim_sim::JunctionControl::Signal);
            let score = match kind {
                "tram" if b.state == BusState::AtStop => 10.0 + b.aboard.len() as f32,
                "tramstrip" if track == Some(TrackKind::Reserved) && veh.speed > 3.0 => veh.speed,
                "tramstreet" if track == Some(TrackKind::Street) && seg.kind != citysim_sim::RoadKind::Avenue => {
                    10.0 + veh.speed
                }
                "tramsignal" if signal && to_end < 60.0 && to_end > 15.0 => 100.0 - to_end,
                _ => continue,
            };
            if pick.is_none_or(|p| score > p.0) {
                pick = Some((score, veh.pos, veh.heading));
            }
        }
        let (_, p, h) = pick?;
        let (fwd, right) = ([h.cos(), h.sin()], [-h.sin(), h.cos()]);
        let o = [fwd[0] * 0.9 - right[0] * 0.45, fwd[1] * 0.9 - right[1] * 0.45];
        let (focus_ahead, dist, pitch) = match kind {
            "tramsignal" => (22.0, 46.0, 0.55),
            // At a stop: from higher up, the platform and the people on it.
            "tram" => (0.0, 30.0, 0.8),
            // In a street between buildings: from above, so the roofs stay out of the way.
            "tramstreet" => (0.0, 34.0, 0.95),
            _ => (4.0, 38.0, 0.45),
        };
        return Some(CameraPose {
            focus: Vec3::new(p[0] + fwd[0] * focus_ahead, 1.5, p[1] + fwd[1] * focus_ahead),
            yaw: o[0].atan2(o[1]),
            pitch,
            distance: dist,
        });
    }
    if kind == "bus" || kind == "bay" || kind == "lane" {
        // A line's bus at a stop where people wait on its side (or in a bay), from the pavement behind them.
        let mut pick: Option<(usize, [f32; 2], f32)> = None;
        for (v, b) in world.transit.buses.iter() {
            if b.state != citysim_sim::transit::BusState::AtStop || kind == "bay" && !b.in_bay {
                continue;
            }
            let Some(veh) = world.vehicles.get(v) else { continue };
            // In its lane on a street with a car waiting behind it.
            if kind == "lane" {
                let one_lane = veh
                    .segment
                    .and_then(|s| world.roads.segments.get(s))
                    .is_some_and(|s| s.lane_count() == 1);
                let held = world.vehicles.values().any(|o| {
                    o.segment == veh.segment
                        && o.forward == veh.forward
                        && o.lane == 0
                        && o.speed < 0.5
                        && o.progress < veh.progress
                        && veh.progress - o.progress < 20.0
                });
                if b.in_bay || !one_lane || !held {
                    continue;
                }
            }
            let Some(call) = world
                .transit
                .lines
                .get(b.line)
                .and_then(|l| l.plan.calls.get(b.call as usize))
            else {
                continue;
            };
            let stop = world.transit.stops.get(call.stop);
            // A stop with a shelter (not a narrow street's), people waiting on the bus's side.
            let sheltered = stop
                .and_then(|s| world.roads.segments.get(s.segment))
                .is_some_and(|g| g.kind != citysim_sim::RoadKind::Narrow);
            let waiting = stop.map_or(0, |s| s.queue.iter().filter(|w| w.forward == call.forward).count()) * 4
                + b.aboard.len() / 8
                + if sheltered { 20 } else { 0 };
            if pick.is_none_or(|p| waiting > p.0) {
                pick = Some((waiting, veh.pos, veh.heading));
            }
        }
        let (_, p, h) = pick?;
        let (fwd, right) = ([h.cos(), h.sin()], [-h.sin(), h.cos()]);
        // From ahead of it and across the road: the bus's front and doors, the people at the kerb beyond.
        let o = [fwd[0] * 0.95 - right[0] * 0.3, fwd[1] * 0.95 - right[1] * 0.3];
        return Some(CameraPose {
            focus: Vec3::new(p[0] + right[0] * 2.5, 1.2, p[1] + right[1] * 2.5),
            yaw: o[0].atan2(o[1]),
            pitch: 0.5,
            distance: 26.0,
        });
    }
    if kind == "walker" {
        // Someone on foot with a way still to go, looked at from close by.
        let (_, w) = world
            .walking
            .walkers
            .iter()
            .filter(|(_, w)| w.left_m() > 40.0 && w.done_m() > 5.0)
            .max_by(|a, b| a.1.left_m().total_cmp(&b.1.left_m()))?;
        return Some(CameraPose {
            focus: Vec3::new(w.pos[0], 0.0, w.pos[1]),
            yaw: 0.8,
            pitch: 0.45,
            distance: 16.0,
        });
    }
    let (_, p, h) = best?;
    Some(CameraPose {
        focus: Vec3::new(p[0], 0.0, p[1]),
        // Looking along the vehicle from behind and to one side.
        yaw: std::f32::consts::FRAC_PI_2 - h + 0.9,
        pitch: 0.62,
        distance: 30.0,
    })
}

#[allow(clippy::too_many_arguments)]
fn run_stills(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut st: ResMut<Stills>,
    ready: Res<SceneReady>,
    mut camera: ResMut<CameraOverride>,
    mut overlay: ResMut<OverlayMode>,
    mut images: ResMut<Assets<Image>>,
    cams: Query<(Entity, Option<&RenderTarget>), With<WorldCamera>>,
    in_flight: Query<(), With<StillShot>>,
    mut out: MessageWriter<SimCommand>,
    mut exit: MessageWriter<AppExit>,
    sim: Res<SimWorld>,
) {
    if !st.sent_sample && st.demo.is_none() {
        st.sent_sample = true;
        for cmd in super::autoshot::sample_city() {
            out.write(SimCommand(cmd));
        }
    }
    for (cam, target) in &cams {
        if !matches!(target, Some(RenderTarget::Image(_))) {
            let (w, h) = st.size;
            let image = images.add(Image::new_target_texture(w, h, TextureFormat::Bgra8UnormSrgb, None));
            commands.entity(cam).insert(RenderTarget::Image(image.clone().into()));
            if st.hud {
                commands.entity(cam).insert(IsDefaultUiCamera);
            }
            st.image = Some(image);
        }
    }
    let Some(still) = st.list.get(st.index).cloned() else {
        // All shots handed over: exit once the last one is on disk.
        if in_flight.is_empty() {
            info!("stills: {} shots in {}", st.list.len(), st.dir.display());
            exit.write(AppExit::Success);
        }
        return;
    };
    let pose = match still.view {
        View::Preset(v) => super::autoshot::view_pose(v, st.demo, citysim_sim::scenarios::layout_offset(&sim.world)),
        View::Pose([x, z, yaw, pitch, distance]) => CameraPose {
            focus: Vec3::new(x, 0.0, z),
            yaw,
            pitch,
            distance,
        },
        View::Sheet(pose) => pose,
        View::Trip(kind) => match trip_pose(&sim.world, &kind) {
            Some(p) => p,
            None => {
                if st.frames == 0 && st.since == 0.0 {
                    warn!("stills: no vehicle on a {kind} trip yet");
                }
                camera.0.unwrap_or_else(|| {
                    let off = citysim_sim::scenarios::layout_offset(&sim.world);
                    super::autoshot::view_pose(ShotView::Street, st.demo, off)
                })
            }
        },
    };
    camera.0 = Some(pose);
    overlay.set_if_neq(still.overlay);
    if !ready.0 {
        return;
    }
    let dt = time.delta_secs().min(0.25);
    st.t += dt;
    if st.t > st.delay + 120.0 {
        error!("stills: timed out");
        exit.write(AppExit::error());
        return;
    }
    if !st.started {
        if st.t < st.delay {
            return;
        }
        st.started = true;
        st.frames = 0;
        st.since = 0.0;
    }
    st.frames += 1;
    st.since += dt;
    if st.frames < 20 || st.since < st.settle {
        return;
    }
    let Some(image) = st.image.clone() else { return };
    let path = st.dir.join(format!("{}.png", still.name));
    info!("stills: saving {}", path.display());
    st.pending += 1;
    commands
        .spawn((Screenshot::image(image), StillShot))
        .observe(save_to_disk(path))
        .observe(|ev: On<ScreenshotCaptured>, mut commands: Commands| {
            commands.entity(ev.entity).despawn();
        });
    st.index += 1;
    st.frames = 0;
    st.since = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_parses_presets_poses_and_overlays() {
        let l = parse_list("a=wide; b=street+traffic;c=100,200,0.5,0.9,300+zones;;bad=1,2");
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].view, View::Preset(ShotView::Wide));
        assert_eq!(l[1].overlay, OverlayMode::Traffic);
        assert_eq!(l[2].view, View::Pose([100.0, 200.0, 0.5, 0.9, 300.0]));
        assert_eq!(l[2].overlay, OverlayMode::Zones);
        assert_eq!(parse_list("close")[0].name, "close");
    }
}

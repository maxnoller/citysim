//! Chimney smoke: soft puffs rising and drifting from the stacks of the
//! bigger works (`MeshBuilder::emitters`), only while the works is on shift
//! and thicker the busier it is, blown along by the simulation's wind
//! (`citysim_sim::fields::wind`, the wind that carries its air pollution). A
//! fixed pool of puff entities is shared by the stacks nearest the camera,
//! so the cost never grows with the city; Low quality has none.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::buildings::{BuildingEntities, BuildingModels};
use super::mesh_util::MeshBuilder;
use super::props;
use crate::shared::{GameSet, GraphicsQuality, SimWorld, WorldCamera};

const MAX_STACKS: usize = 32;
const PUFFS: usize = 9;
/// Stacks further than this from the camera do not smoke.
const RANGE: f32 = 650.0;

#[derive(Component)]
pub(super) struct Puff(usize);

#[derive(Default)]
struct Stacks {
    /// Where each smoking stack is, and how busy its works is (0..1).
    points: Vec<(Vec3, f32)>,
    since: f32,
    frames: u32,
    /// The buildings whose models have stacks (kept while the drawn
    /// buildings are the same: most buildings have none, and looking at
    /// every one of them twice a second cost a millisecond in a big city).
    with_stacks: Vec<citysim_sim::BuildingId>,
}

pub struct SmokePlugin;

impl Plugin for SmokePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, animate.in_set(GameSet::Render));
    }
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut m = MeshBuilder::new();
    props::blob(&mut m, Vec3::ZERO, Vec3::ONE, Color::WHITE, 0.0);
    let mesh = meshes.add(m.build());
    let mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.78, 0.77, 0.74, 0.42),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });
    for i in 0..MAX_STACKS * PUFFS {
        commands.spawn((
            Name::new("Smoke"),
            Puff(i),
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::default(),
            Visibility::Hidden,
            NotShadowCaster,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn animate(
    time: Res<Time<Real>>,
    quality: Res<GraphicsQuality>,
    sim: Res<SimWorld>,
    index: Res<BuildingEntities>,
    models: Res<BuildingModels>,
    parents: Query<&GlobalTransform>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut puffs: Query<(&Puff, &mut Transform, &mut Visibility)>,
    mut stacks: Local<Stacks>,
) {
    let Ok(cam) = cams.single() else { return };
    let cam = cam.translation();
    stacks.since += time.delta_secs();
    stacks.frames += 1;
    if index.is_changed() {
        stacks.with_stacks = index
            .0
            .iter()
            .filter(|(_, d)| !models.emitters(d.key).is_empty())
            .map(|(id, _)| *id)
            .collect();
        stacks.with_stacks.sort();
    }
    // Twice a second, and not more often than every 15 frames.
    if stacks.since > 0.5 && stacks.frames >= 15 {
        stacks.since = 0.0;
        stacks.frames = 0;
        let mut pts: Vec<(f32, Vec3, f32)> = Vec::new();
        if *quality != GraphicsQuality::Low {
            let world = &sim.world;
            for (id, d) in stacks.with_stacks.iter().filter_map(|id| Some((*id, index.0.get(id)?))) {
                let local = models.emitters(d.key);
                if local.is_empty() {
                    continue;
                }
                // Smoke while the works is on shift, more the busier it is.
                let staff = world.people.places.get(id).map_or(0, |p| p.staff_present) as f32;
                let jobs = world.buildings.get(id).map_or(1, |b| b.uses.jobs().max(1)) as f32;
                if staff <= 0.0 {
                    continue;
                }
                let busy = (staff / jobs).clamp(0.15, 1.0);
                // (Where its entity is now, growing; else where it stands.)
                let g = d
                    .entity
                    .and_then(|e| parents.get(e).ok())
                    .map_or(d.tf, |g| g.compute_transform());
                for &p in local {
                    let w = g.transform_point(d.model_tf.transform_point(p));
                    let d = w.distance(cam);
                    if d < RANGE {
                        pts.push((d, w, busy));
                    }
                }
            }
        }
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        stacks.points = pts.into_iter().take(MAX_STACKS).map(|(_, p, b)| (p, b)).collect();
    }
    let t = time.elapsed_secs();
    // The sim's wind (sim (x, y) is (x, z) here): puffs drift with it, and
    // lean over more the stronger it blows.
    let w = citysim_sim::fields::wind(&sim.world).velocity();
    let wind = Vec3::new(w[0], 0.0, w[1]) * 0.55;
    for (puff, mut tf, mut vis) in &mut puffs {
        let stack = puff.0 / PUFFS;
        let Some(&(p, busy)) = stacks.points.get(stack) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let k = puff.0 % PUFFS;
        // A quiet works sends up fewer puffs.
        if k as f32 >= PUFFS as f32 * (0.35 + 0.65 * busy) {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        let seed = (stack as f32 * 0.37).fract();
        let phase = (t / 9.0 + k as f32 / PUFFS as f32 + seed).fract();
        let rise = phase * 13.0;
        let pos =
            p + Vec3::Y * (rise + 0.6) + wind * phase * 10.0 + Vec3::new((t * 0.7 + k as f32).sin(), 0.0, 0.0) * 0.4;
        let grow = (1.0 + phase * 3.6) * (0.7 + 0.45 * busy);
        // Fades out sooner (the tail of a long plume read as a pale band
        // across the town from afar) and with distance from the camera.
        let fade = 1.0 - ((phase - 0.55) / 0.35).clamp(0.0, 1.0);
        let fade = fade * (1.0 - ((p.distance(cam) - 350.0) / 300.0).clamp(0.0, 1.0));
        let s = grow * fade.max(0.05) * (0.85 + 0.3 * ((k as f32 * 1.7).sin() * 0.5 + 0.5));
        *tf = Transform::from_translation(pos).with_scale(Vec3::new(s, s * 0.8, s));
        vis.set_if_neq(Visibility::Inherited);
    }
}

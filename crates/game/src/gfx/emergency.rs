//! What the fire, police and health services leave on the map (`citysim_sim::services`):
//! * their vehicles at work: each run working at a call (`services::at_work`; off the road then, not in
//!   `world.vehicles`) is drawn standing at the kerb where the simulation puts it, its lights flashing
//!   (`TAG_SIREN`), redrawn when `world.services.civic.version` changes;
//! * fires: a building with an open fire call burns: flames on its roof and out of its front, smaller once the
//!   fire engines are at work, and a dark smoke column (`smoke.rs` reads [`Fires`]). A fixed pool of flame
//!   entities serves the fires nearest the camera;
//! * ruins: a burnt-out building (`civic.ruins`, already gone from `world.buildings`) leaves a charred shell on
//!   its lot (broken walls, no roof, rubble, a chimney standing), one mesh for all of them, redrawn when the list
//!   changes. Scorched buildings (`civic.damaged`) carry `TAG_SCORCHED` (`buildings::building_tags`).

use std::collections::HashMap;

use bevy::camera::primitives::Aabb;
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use citysim_sim::services::{self, CallState, IncidentKind};

use super::buildings::{BuildingEntities, BuildingsSync, lot_of};
use super::city_material::TAG_SIREN;
use super::mesh_util::{Glow, MeshBuilder, SOIL_EARTH};
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};
use super::road_geom::ROAD_Y;
use super::scene::{QualityApplied, WorldMaterials, drawn_quality};
use super::vehicles::{VehicleModels, level_for, near_distance, service_model};
use crate::shared::{GameSet, GraphicsQuality, SimWorld, WorldCamera};

/// Fires drawn with flames at once (the nearest the camera), and flames per fire.
const MAX_FIRES: usize = 12;
const FLAMES: usize = 8;
/// How often the burning buildings are looked up again, seconds.
const FIRES_EVERY_S: f32 = 0.3;

pub struct EmergencyPlugin;

impl Plugin for EmergencyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Fires>().add_systems(Startup, setup).add_systems(
            Update,
            (sync_at_work, find_fires, draw_flames, draw_ruins)
                .chain()
                .in_set(GameSet::Render)
                .after(BuildingsSync),
        );
    }
}

/// A burning building: the middle of its roof (world), its lot's half extents (across, deep) and front direction
/// (sim axes), and how hard it burns (1 before the fire engines are at work, less while they are).
#[derive(Debug, Clone, Copy)]
pub(super) struct FireSpot {
    pub top: Vec3,
    pub half: Vec2,
    pub front: Vec2,
    pub strength: f32,
}

/// The buildings burning now (`smoke.rs` sends a smoke column up from each).
#[derive(Resource, Default)]
pub(super) struct Fires {
    pub spots: Vec<FireSpot>,
}

/// A vehicle at work at the kerb.
#[derive(Component)]
struct AtWorkVehicle {
    model: super::vehicles::VModel,
    meshes: [Handle<Mesh>; 3],
    lod: usize,
}

/// One flame of the pool: fire slot and flame number.
#[derive(Component)]
struct Flame(usize);

/// The charred shells of burnt-out buildings.
#[derive(Component)]
struct Ruins;

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(FlameMesh(meshes.add(flame_mesh().build())));
}

#[derive(Resource)]
struct FlameMesh(Handle<Mesh>);

fn spawn_pool(commands: &mut Commands, mesh: &Handle<Mesh>, mats: &WorldMaterials) {
    for i in 0..MAX_FIRES * FLAMES {
        commands.spawn((
            Name::new("Flame"),
            Flame(i),
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mats.lit.clone()),
            Transform::default(),
            Visibility::Hidden,
            NotShadowCaster,
        ));
    }
    commands.spawn((
        Name::new("Ruins"),
        Ruins,
        MeshMaterial3d(mats.lit.clone()),
        Transform::default(),
        Visibility::Hidden,
    ));
}

/// A flame: tongues of tapered prisms, red-orange outside, yellow at the heart, about 1 m across and 2 m high
/// (scaled per flame).
pub(super) fn flame_mesh() -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let outer = Color::srgb(1.0, 0.36, 0.08);
    let mid = Color::srgb(1.0, 0.58, 0.14);
    let heart = Color::srgb(1.0, 0.86, 0.42);
    m.glow(Glow::Flame, 0.0, |m| {
        let tongue = |m: &mut MeshBuilder, c: Vec3, r: f32, h: f32, col: Color, phase: f32| {
            let n = 5;
            let tip = c + Vec3::new(r * 0.3, h, -r * 0.2);
            let ring: Vec<Vec3> = (0..n)
                .map(|i| {
                    let a = (i as f32 / n as f32 + phase) * std::f32::consts::TAU;
                    c + Vec3::new(a.cos() * r, 0.0, a.sin() * r)
                })
                .collect();
            let waist: Vec<Vec3> = ring
                .iter()
                .map(|p| c + (*p - c) * 0.75 + Vec3::Y * h * 0.4 + Vec3::new(0.08, 0.0, 0.05))
                .collect();
            for i in 0..n {
                let j = (i + 1) % n;
                m.quad_c(
                    [ring[j], ring[i], waist[i], waist[j]],
                    [lin(shade(col, 0.9)), lin(shade(col, 0.9)), lin(col), lin(col)],
                );
                m.tri_c(waist[j], waist[i], tip, [lin(col), lin(col), lin(mix(col, heart, 0.5))]);
            }
        };
        tongue(m, Vec3::new(0.0, 0.0, 0.0), 0.55, 2.0, outer, 0.0);
        tongue(m, Vec3::new(0.35, 0.0, 0.2), 0.35, 1.4, mid, 0.3);
        tongue(m, Vec3::new(-0.3, 0.0, -0.15), 0.32, 1.25, mid, 0.6);
        tongue(m, Vec3::new(0.05, 0.05, 0.0), 0.3, 1.1, heart, 0.1);
    });
    m
}

/// Vehicles at work at the kerb: one entity per working run, its model by class, its lights flashing; redrawn
/// when the calls change (`civic.version`) or another world comes, its level of detail by the camera's distance.
#[allow(clippy::too_many_arguments)]
fn sync_at_work(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mats: Res<WorldMaterials>,
    quality: (Option<Res<QualityApplied>>, Res<GraphicsQuality>),
    mut models: ResMut<VehicleModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut last: Local<Option<(u64, u64)>>,
    mut entities: Local<HashMap<u32, Entity>>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut q: Query<(&mut AtWorkVehicle, &Transform, &mut Mesh3d)>,
) {
    let world = &sim.world;
    let key = (sim.generation, world.services.civic.version);
    if *last != Some(key) {
        *last = Some(key);
        let now = services::at_work(world);
        let mut keep: HashMap<u32, Entity> = HashMap::new();
        for a in &now {
            let Some(model) = service_model(a.class) else { continue };
            let dir = Vec2::from(a.dir);
            let tf = Transform::from_xyz(a.pos[0], ROAD_Y, a.pos[1])
                .with_rotation(Quat::from_rotation_y(-dir.y.atan2(dir.x)));
            match entities.remove(&a.run) {
                Some(e) if q.get(e).is_ok_and(|(v, _, _)| v.model == model) => {
                    commands.entity(e).insert(tf);
                    keep.insert(a.run, e);
                }
                old => {
                    if let Some(e) = old {
                        commands.entity(e).despawn();
                    }
                    let handles = models.meshes_of(model, &mut meshes);
                    let e = commands
                        .spawn((
                            Name::new("Vehicle at work"),
                            Mesh3d(handles[1].clone()),
                            AtWorkVehicle {
                                model,
                                meshes: handles,
                                lod: 1,
                            },
                            MeshMaterial3d(mats.lit.clone()),
                            MeshTag::new(TAG_SIREN),
                            tf,
                        ))
                        .id();
                    keep.insert(a.run, e);
                }
            }
        }
        for (_, e) in entities.drain() {
            commands.entity(e).despawn();
        }
        *entities = keep;
    }
    let cam = cams.single().map_or(Vec3::ZERO, |c| c.translation());
    let near_m = near_distance(drawn_quality(quality.0.as_deref(), *quality.1));
    for (mut v, t, mut mesh) in &mut q {
        let lod = level_for(cam.distance(t.translation), v.lod, near_m);
        if lod != v.lod || mesh.0 != v.meshes[lod] {
            v.lod = lod;
            mesh.0 = v.meshes[lod].clone();
        }
    }
}

/// The burning buildings, looked up a few times a second: every open fire call whose building is drawn.
fn find_fires(
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    index: Res<BuildingEntities>,
    children: Query<&Children>,
    boxes: Query<(&Aabb, &Transform)>,
    mut fires: ResMut<Fires>,
    mut since: Local<f32>,
) {
    *since += time.delta_secs();
    if *since < FIRES_EVERY_S {
        return;
    }
    *since = 0.0;
    let world = &sim.world;
    let mut spots = Vec::new();
    for (_, call) in services::calls(world) {
        if call.kind != IncidentKind::Fire {
            continue;
        }
        let Some(b) = world.buildings.get(call.building) else {
            continue;
        };
        // The model's height (its tallest part), else a storey or two by its level.
        let mut top: f32 = 0.0;
        if let Some(&(parent, _, _)) = index.0.get(&call.building)
            && let Ok(kids) = children.get(parent)
        {
            for k in kids.iter() {
                if let Ok((aabb, tf)) = boxes.get(k) {
                    top = top.max(aabb.max().y * tf.scale.y);
                }
            }
        }
        if top <= 0.5 {
            top = 3.5 + 3.0 * b.level as f32;
        }
        let lot = lot_of(b);
        let strength = match call.state {
            CallState::Working => 0.55,
            _ => 1.0,
        };
        spots.push(FireSpot {
            top: Vec3::new(lot.c.x, top, lot.c.y),
            half: lot.half,
            front: lot.f,
            strength,
        });
    }
    fires.spots = spots;
}

/// Flames on the fires nearest the camera: most along the roof, two out of the front windows, each flickering in
/// size (the shader flickers their glow).
#[allow(clippy::too_many_arguments)]
fn draw_flames(
    mut commands: Commands,
    time: Res<Time<Real>>,
    fires: Res<Fires>,
    mesh: Option<Res<FlameMesh>>,
    mats: Option<Res<WorldMaterials>>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut pool: Query<(&Flame, &mut Transform, &mut Visibility)>,
    mut spawned: Local<bool>,
) {
    if pool.is_empty() {
        // The pool waits for the scene's materials.
        if let (Some(mesh), Some(mats)) = (mesh, mats)
            && !*spawned
        {
            *spawned = true;
            spawn_pool(&mut commands, &mesh.0, &mats);
        }
        return;
    }
    let cam = cams.single().map_or(Vec3::ZERO, |c| c.translation());
    let mut order: Vec<&FireSpot> = fires.spots.iter().collect();
    order.sort_by(|a, b| a.top.distance(cam).total_cmp(&b.top.distance(cam)));
    let t = time.elapsed_secs();
    for (flame, mut tf, mut vis) in &mut pool {
        let (slot, k) = (flame.0 / FLAMES, flame.0 % FLAMES);
        let Some(f) = order.get(slot) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        // Fewer flames on a fire being fought.
        if k as f32 >= FLAMES as f32 * (0.3 + 0.7 * f.strength) {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        let right = Vec2::new(-f.front.y, f.front.x);
        let seed = (slot * 7 + k * 13) as f32;
        let (pos, size) = if k < FLAMES - 2 {
            // On the roof, spread over the lot's inner part.
            let u = ((k as f32 * 0.618 + 0.21) % 1.0) * 2.0 - 1.0;
            let v = ((k as f32 * 0.382 + 0.57) % 1.0) * 2.0 - 1.0;
            let p = Vec2::new(f.top.x, f.top.z) + right * (u * f.half.x * 0.55) + f.front * (v * f.half.y * 0.45);
            (Vec3::new(p.x, f.top.y * 0.86, p.y), 1.6 + 0.9 * f.strength)
        } else {
            // Out of a front window on the first floor.
            let side = if k == FLAMES - 1 { 0.35 } else { -0.3 };
            let p = Vec2::new(f.top.x, f.top.z) + right * (side * f.half.x) + f.front * (f.half.y * 0.92);
            (
                Vec3::new(p.x, (f.top.y * 0.35).clamp(2.6, 5.0), p.y),
                0.8 + 0.5 * f.strength,
            )
        };
        let w = 1.0 + 0.18 * (t * 6.3 + seed).sin() + 0.1 * (t * 11.7 + seed * 1.7).sin();
        let h = 1.0 + 0.3 * (t * 7.9 + seed * 0.7).sin() + 0.15 * (t * 13.1 + seed).sin();
        let s = size * (0.85 + 0.3 * ((seed * 0.37).sin() * 0.5 + 0.5));
        *tf = Transform::from_translation(pos)
            .with_rotation(Quat::from_rotation_y(t * 0.6 + seed))
            .with_scale(Vec3::new(s * w, s * h, s * w));
        vis.set_if_neq(Visibility::Inherited);
    }
}

/// The ruins' mesh, redrawn when the list changes.
fn draw_ruins(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut last: Local<Option<(u64, u64)>>,
    q: Query<Entity, With<Ruins>>,
) {
    let Ok(entity) = q.single() else { return };
    let civic = &sim.world.services.civic;
    let key = (sim.generation, civic.version);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let mut m = MeshBuilder::with_ground_ao(0.3);
    for r in &civic.ruins {
        let fp = &r.footprint;
        let (w, d) = (fp.size[0] as f32, fp.size[1] as f32);
        let built = d.min(citysim_sim::balance::BUILT_DEPTH as f32);
        let f = Vec2::new(fp.rotation.cos(), fp.rotation.sin());
        let c = Vec2::from(fp.center) + f * (d - built) * citysim_sim::CELL_SIZE * 0.5;
        let half = Vec2::new(w, built) * citysim_sim::CELL_SIZE * 0.5;
        let local = ruin(half, r.level, r.seed);
        // (As `buildings::front_rotation`: the model's +z towards the front.)
        let yaw = std::f32::consts::FRAC_PI_2 - fp.rotation;
        m.append(&local, Vec3::new(c.x, 0.0, c.y), yaw, Vec3::ONE, [1.0; 4]);
    }
    if m.is_empty() {
        commands.entity(entity).insert(Visibility::Hidden); // never remove Mesh3d: see cursor.rs
    } else {
        commands
            .entity(entity)
            .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
    }
}

/// A burnt-out building's shell on a lot `half` (across, deep; front towards `+z`): scorched ground, the walls
/// broken off at uneven heights with gaps where windows and doors were, blackened at their tops, heaps of rubble
/// and fallen beams inside, a chimney still standing.
pub(super) fn ruin(half: Vec2, level: u8, seed: u32) -> MeshBuilder {
    let mut m = MeshBuilder::with_ground_ao(0.3);
    let mut rng = Stream::new(seed ^ 0x5EED_A5E5);
    let soot = Color::srgb(0.11, 0.1, 0.095);
    let ash = Color::srgb(0.36, 0.34, 0.32);
    let wall = mix(rng.pick(&palette::TOWN_RENDERS), soot, 0.8);
    let brick = mix(rng.pick(&palette::BRICKS), soot, 0.6);
    m.glow(Glow::Soil, SOIL_EARTH, |m| {
        m.quad_up(
            [
                Vec3::new(-half.x, 0.04, -half.y),
                Vec3::new(half.x, 0.04, -half.y),
                Vec3::new(half.x, 0.04, half.y),
                Vec3::new(-half.x, 0.04, half.y),
            ],
            lin(mix(palette::EARTH, soot, 0.75)),
        )
    });
    let (x0, x1) = (-half.x + 0.8, half.x - 0.8);
    let (z0, z1) = (-half.y + 1.2, half.y - 1.6);
    let storeys = (level as f32 + 1.0).min(4.0);
    let tall = storeys * 3.0 * 0.75;
    let t = 0.35;
    // Walls in pieces: (start, end) corners of each side, the pieces' heights from the stream.
    let sides = [
        (Vec2::new(x0, z1), Vec2::new(x1, z1)),
        (Vec2::new(x1, z1), Vec2::new(x1, z0)),
        (Vec2::new(x1, z0), Vec2::new(x0, z0)),
        (Vec2::new(x0, z0), Vec2::new(x0, z1)),
    ];
    for (a, b) in sides {
        let len = a.distance(b);
        let n = (len / 1.5).ceil().max(1.0) as usize;
        let dir = (b - a) / len;
        for i in 0..n {
            let (s0, s1) = (len * i as f32 / n as f32, len * (i + 1) as f32 / n as f32);
            let gap = rng.chance(0.22);
            let h = if gap {
                rng.range(0.3, 1.0)
            } else {
                tall * rng.range(0.25, 1.0)
            };
            let p0 = a + dir * s0;
            let p1 = a + dir * s1;
            let (lo, hi) = (p0.min(p1) - Vec2::splat(t * 0.5), p0.max(p1) + Vec2::splat(t * 0.5));
            m.cuboid2(Vec3::new(lo.x, 0.0, lo.y), Vec3::new(hi.x, h, hi.y), wall, soot);
            // The blackened top of the break.
            if h > 1.2 {
                m.cuboid2(
                    Vec3::new(lo.x - 0.01, h - 0.6, lo.y - 0.01),
                    Vec3::new(hi.x + 0.01, h, hi.y + 0.01),
                    shade(soot, 1.4),
                    soot,
                );
            }
        }
    }
    // Rubble heaps and fallen beams inside, a chimney standing.
    let heaps = 3 + rng.below(4);
    for _ in 0..heaps {
        let p = Vec3::new(rng.range(x0 + 1.0, x1 - 1.0), 0.0, rng.range(z0 + 1.0, z1 - 1.0));
        let room = (half.x - p.x.abs()).min(half.y - p.z.abs());
        let r = rng.range(1.2, 2.6).min(room);
        m.cone(
            p,
            r,
            rng.range(0.7, 1.6),
            7,
            mix(ash, brick, rng.range(0.0, 0.6)),
            rng.f(),
        );
    }
    for _ in 0..3 + rng.below(3) {
        let p = Vec3::new(
            rng.range(x0 + 0.8, x1 - 0.8),
            rng.range(0.4, 1.1),
            rng.range(z0 + 0.8, z1 - 0.8),
        );
        let room = (half.x - p.x.abs()).min(half.y - p.z.abs()) * 2.0 - 0.4;
        let l = rng.range(2.5, 4.5).min(room);
        m.box_yaw(
            p,
            Vec3::new(l, 0.22, 0.22),
            rng.range(0.0, std::f32::consts::TAU),
            soot,
            shade(soot, 1.3),
        );
    }
    let cx = if rng.chance(0.5) { x0 + 1.0 } else { x1 - 1.0 };
    let cz = rng.range(z0 + 1.0, z1 - 1.0);
    m.surface(Glow::Brick, |m| {
        m.cuboid2(
            Vec3::new(cx - 0.4, 0.0, cz - 0.4),
            Vec3::new(cx + 0.4, tall + 1.2, cz + 0.4),
            brick,
            soot,
        )
    });
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruins_stay_on_their_lot_and_below_the_building() {
        for seed in 0..40 {
            for level in 1..=4u8 {
                let half = Vec2::new(4.0 + (seed % 3) as f32 * 4.0, 8.0);
                let m = ruin(half, level, seed);
                for p in &m.pos {
                    assert!(
                        p[0].abs() <= half.x + 1e-3 && p[2].abs() <= half.y + 1e-3,
                        "{seed} {level} {p:?}"
                    );
                    assert!(p[1] >= -1e-3 && p[1] < 15.0, "{seed} {level} {p:?}");
                }
            }
        }
    }
}

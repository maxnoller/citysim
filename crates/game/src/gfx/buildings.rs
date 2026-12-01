//! Buildings: one entity per `world.buildings` entry, synced when
//! `versions.buildings` changes. Models come from `building_gen`, cached by
//! `(kind, lot size, level, variant)` and shared, all with one material, so
//! thousands of buildings batch into few draws. New buildings grow in with
//! an ease-out; removed ones shrink out before despawning.

use std::collections::HashMap;

use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use citysim_sim::{Building, BuildingId, CELL_SIZE, Use};

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::tasks::{ComputeTaskPool, TaskPool};

use super::building_gen::{self, CORNER_LEFT, END_LEFT, END_RIGHT, Lod, ModelKey, OFFICE_GROUND, OPEN_FRONT, VARIANTS};
use super::follow::{DirtyChunks, WorldChanges};
use super::land::{self, Inset, Lot, RoadEdges};
use super::mesh_util::add_gpu;
use super::road_geom::chunk_of;
use super::scene::{QualityApplied, WorldMaterials};
use crate::shared::{GameSet, GraphicsQuality, SimWorld, WorldCamera};

const GROW_SECS: f32 = 0.75;
const SHRINK_SECS: f32 = 0.35;
/// Buildings younger than this (sim ticks) animate in; older ones (e.g. from
/// a loaded save) just appear.
const ANIMATE_IF_YOUNGER: u64 = 3 * citysim_sim::TICKS_PER_SECOND as u64;

/// New buildings stand as a building site this long (sim ticks): first
/// foundations, then the frame with scaffolding (and a crane when tall).
pub const SITE_TICKS: u64 = 3 * citysim_sim::balance::TICKS_PER_HOUR as u64;

/// Camera distance (m) where buildings cross-fade to their distant model.
pub const LOD_DISTANCE: std::ops::Range<f32> = 430.0..470.0;

/// A building's models on the GPU: the near one only once a building of this
/// key has come close to the camera (most never do), the middle and distant
/// ones while a building drawn as an entity uses them (`evict_models` lets go
/// of the others; they come back from their geometry kept on the CPU).
#[derive(Clone, Default)]
struct Models {
    near: Option<Handle<Mesh>>,
    mid: Option<Handle<Mesh>>,
    far: Option<Handle<Mesh>>,
}

type Geometry = std::sync::Arc<super::mesh_util::MeshBuilder>;

/// Cache of generated building models per key: their geometry (on the CPU,
/// for the merged far meshes and to upload again) and their meshes (GPU
/// only, `MeshBuilder::build_gpu`).
#[derive(Resource, Default)]
pub struct BuildingModels {
    meshes: HashMap<ModelKey, Models>,
    mid_cpu: HashMap<ModelKey, Geometry>,
    far_cpu: HashMap<ModelKey, Geometry>,
    /// The distant model without its windows (`merged::without_windows`).
    distant_cpu: HashMap<ModelKey, Geometry>,
    emitters: HashMap<ModelKey, Vec<Vec3>>,
    driveways: HashMap<ModelKey, Vec<(f32, f32)>>,
    doors: HashMap<ModelKey, Vec<Vec2>>,
    sites: HashMap<(ModelKey, u8), Handle<Mesh>>,
    /// When each model was last used by a building drawn as an entity, and
    /// each near model by one near the camera (seconds).
    seen: HashMap<ModelKey, f32>,
    near_seen: HashMap<ModelKey, f32>,
}

/// Model meshes are kept this long after a building of their key was last
/// drawn as an entity (near ones: near the camera), so zooming out and back
/// in or panning to and fro finds them made; near ones at most `NEAR_KEPT`
/// (the most recently used).
const KEEP_S: f32 = 60.0;
const NEAR_KEPT: usize = 120;

/// One generated model: middle and distant geometry, smoke emitters,
/// driveways and doors.
type Generated = (
    ModelKey,
    Geometry,
    Geometry,
    Geometry,
    Vec<Vec3>,
    Vec<(f32, f32)>,
    Vec<Vec2>,
);

fn generate_pair(key: ModelKey) -> Generated {
    let mut mid = building_gen::generate(key, Lod::Mid);
    let emitters = std::mem::take(&mut mid.emitters);
    let driveways = std::mem::take(&mut mid.driveways);
    let doors = mid.doors.iter().map(|p| Vec2::new(p.x, p.z)).collect();
    mid.doors.clear();
    mid.spots.clear();
    let mut far = building_gen::generate(key, Lod::Far);
    far.emitters.clear();
    far.driveways.clear();
    far.doors.clear();
    far.spots.clear();
    let distant = super::merged::without_windows(&far);
    (
        key,
        std::sync::Arc::new(mid),
        std::sync::Arc::new(far),
        std::sync::Arc::new(distant),
        emitters,
        driveways,
        doors,
    )
}

/// Run `f` over `keys` side by side on the compute threads.
fn in_parallel<T: Send + 'static>(keys: Vec<ModelKey>, f: fn(ModelKey) -> T) -> Vec<T> {
    if keys.len() == 1 {
        return vec![f(keys[0])];
    }
    let pool = ComputeTaskPool::get_or_init(TaskPool::default);
    pool.scope(|s| {
        for k in keys {
            s.spawn(async move { f(k) });
        }
    })
}

impl BuildingModels {
    /// Number of distinct building models.
    pub fn count(&self) -> usize {
        self.meshes.len()
    }

    pub fn site(&mut self, key: ModelKey, stage: u8, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        // Sites only depend on the lot, the tier and the stage.
        let k = ModelKey {
            variant: key.variant % 4,
            ..key
        };
        self.sites
            .entry((k, stage))
            .or_insert_with(|| add_gpu(meshes, building_gen::site(k, stage).build_gpu()))
            .clone()
    }

    /// Generate the middle and distant models of `keys` not yet cached,
    /// side by side (a loaded city needs hundreds at once).
    pub fn prepare(&mut self, keys: impl IntoIterator<Item = ModelKey>, _meshes: &mut Assets<Mesh>) {
        let mut todo: Vec<ModelKey> = keys.into_iter().filter(|k| !self.far_cpu.contains_key(k)).collect();
        todo.sort_by_key(|k| (k.kind as u8, k.form as u8, k.cells, k.level, k.variant));
        todo.dedup();
        if todo.is_empty() {
            return;
        }
        for (key, mid, far, distant, emitters, driveways, doors) in in_parallel(todo, generate_pair) {
            self.mid_cpu.insert(key, mid);
            self.far_cpu.insert(key, far);
            self.distant_cpu.insert(key, distant);
            self.emitters.insert(key, emitters);
            self.driveways.insert(key, driveways);
            self.doors.insert(key, doors);
            self.meshes.entry(key).or_default();
        }
    }

    /// Generate the near models of `keys` that lack one (at most `cap` a
    /// call, so a fast camera move spreads the work over frames).
    fn prepare_near(&mut self, keys: impl IntoIterator<Item = ModelKey>, cap: usize, meshes: &mut Assets<Mesh>) {
        let mut todo: Vec<ModelKey> = keys
            .into_iter()
            .filter(|k| self.meshes.get(k).is_some_and(|m| m.near.is_none()))
            .collect();
        todo.sort_by_key(|k| (k.kind as u8, k.form as u8, k.cells, k.level, k.variant));
        todo.dedup();
        todo.truncate(cap);
        if todo.is_empty() {
            return;
        }
        fn near(key: ModelKey) -> (ModelKey, Mesh) {
            (key, building_gen::generate(key, Lod::Near).build_gpu())
        }
        for (key, mesh) in in_parallel(todo, near) {
            let h = add_gpu(meshes, mesh);
            if let Some(m) = self.meshes.get_mut(&key) {
                m.near = Some(h);
            }
        }
    }

    /// The (middle, distant) models of `key`.
    pub fn get(&mut self, key: ModelKey, meshes: &mut Assets<Mesh>) -> (Handle<Mesh>, Handle<Mesh>) {
        self.prepare([key], meshes);
        let upload = |g: &Geometry, meshes: &mut Assets<Mesh>| add_gpu(meshes, g.as_ref().clone().build_gpu());
        let m = self.meshes.entry(key).or_default();
        let mid = m.mid.get_or_insert_with(|| upload(&self.mid_cpu[&key], meshes)).clone();
        let far = m.far.get_or_insert_with(|| upload(&self.far_cpu[&key], meshes)).clone();
        (mid, far)
    }

    /// Let go of the meshes of models nothing near the camera has used for
    /// `KEEP_S`: middle and distant ones no building drawn as an entity had
    /// (`used` now), near ones no building near the camera had (`near_used`;
    /// at most `NEAR_KEPT`, the most recently used). A camera moving to and
    /// fro finds them made; the entities hold their own handles, so what is
    /// shown stays.
    fn evict(
        &mut self,
        used: &std::collections::HashSet<ModelKey>,
        near_used: &std::collections::HashSet<ModelKey>,
        now: f32,
    ) {
        for k in used {
            self.seen.insert(*k, now);
        }
        for k in near_used {
            self.near_seen.insert(*k, now);
        }
        let mut kept: Vec<(f32, ModelKey)> = Vec::new();
        for (k, m) in self.meshes.iter_mut() {
            let seen = self.seen.get(k).copied().unwrap_or(f32::NEG_INFINITY);
            if now - seen > KEEP_S {
                m.mid = None;
                m.far = None;
            }
            if m.near.is_some() {
                let seen = self.near_seen.get(k).copied().unwrap_or(f32::NEG_INFINITY);
                if now - seen > KEEP_S {
                    m.near = None;
                } else {
                    kept.push((seen, *k));
                }
            }
        }
        // (Those near the camera now are never let go, however many.)
        kept.retain(|(seen, _)| *seen < now);
        let room = NEAR_KEPT.saturating_sub(near_used.len());
        if kept.len() > room {
            kept.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, k) in &kept[room..] {
                if let Some(m) = self.meshes.get_mut(k) {
                    m.near = None;
                }
            }
        }
        self.seen
            .retain(|k, _| self.meshes.get(k).is_some_and(|m| m.mid.is_some()));
        self.near_seen
            .retain(|k, _| self.meshes.get(k).is_some_and(|m| m.near.is_some()));
    }

    /// Driveway x ranges at the lot front, in model space (after `get`).
    pub fn driveways(&self, key: ModelKey) -> &[(f32, f32)] {
        self.driveways.get(&key).map_or(&[], Vec::as_slice)
    }

    /// Front doors, model space `(x, z)` (the model's front is `+z`), after
    /// `get`.
    pub fn doors(&self, key: ModelKey) -> &[Vec2] {
        self.doors.get(&key).map_or(&[], Vec::as_slice)
    }

    /// The distant model's geometry, and without its windows (after `get`).
    fn far_model(&self, key: ModelKey) -> Option<(Geometry, Geometry)> {
        Some((self.far_cpu.get(&key)?.clone(), self.distant_cpu.get(&key)?.clone()))
    }

    /// Chimney tops that smoke, in model space (after `get`).
    pub fn emitters(&self, key: ModelKey) -> &[Vec3] {
        self.emitters.get(&key).map_or(&[], Vec::as_slice)
    }
}

/// The detailed part of a building: the middle model, cross-faded with the
/// near one (a sibling entity, `near`) when the camera comes close.
#[derive(Component)]
pub(super) struct BuildingDetail {
    key: ModelKey,
    model_tf: Transform,
    near: Option<Entity>,
    /// The distant model beside this one, if it is in (`FAR_IN`).
    far: Option<Entity>,
}

impl BuildingDetail {
    /// The near model beside this one, if it is in.
    #[cfg(test)]
    pub fn near_entity(&self) -> Option<Entity> {
        self.near
    }
}

/// A building's near model: a sibling of its `BuildingDetail`, seen up to
/// the near distance and dithered into the middle model across
/// `near_fade`.
#[derive(Component)]
pub(super) struct BuildingNear;

/// Camera distance (m) up to which buildings show their near model, per
/// quality (Low: never).
pub fn near_distance(q: GraphicsQuality) -> f32 {
    match q {
        GraphicsQuality::Low => 0.0,
        GraphicsQuality::Medium => 110.0,
        GraphicsQuality::High => 150.0,
    }
}

/// Where the near and middle models cross-fade (camera distance, m): the
/// near model's `VisibilityRange` ends and the middle one's starts here, so
/// window frames, sills and roof clutter dissolve in rather than pop.
pub fn near_fade(q: GraphicsQuality) -> Option<std::ops::Range<f32>> {
    let d = near_distance(q);
    (d > 0.0).then_some(d - NEAR_FADE..d + NEAR_FADE)
}

/// Half the width of the near / middle cross-fade, metres.
const NEAR_FADE: f32 = 12.0;
/// The near model is put in this far beyond the fade (made the first time
/// a building of its key comes this close) and taken out again this much
/// further out, so it is in place before the fade starts.
const NEAR_AHEAD: f32 = 40.0;
const NEAR_DROP: f32 = 80.0;

/// Near models generated per frame at most.
const NEAR_PER_FRAME: usize = 12;

/// Spawn a finished building's two parts under its entity: the detailed
/// part (middle model; `swap_near` puts the near one in up close) and the
/// distant model, cross-faded at `LOD_DISTANCE`.
fn spawn_models(
    p: &mut ChildSpawnerCommands,
    model_tf: Transform,
    key: ModelKey,
    (mid, far): &(Handle<Mesh>, Handle<Mesh>),
    mats: &WorldMaterials,
    far_now: bool,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::spawn_models");
    let far = far_now.then(|| p.spawn(far_model(model_tf, far.clone(), mats)).id());
    p.spawn((
        model_tf,
        Mesh3d(mid.clone()),
        MeshMaterial3d(mats.shown(super::merged::Shown::Mid)),
        VisibilityRange {
            start_margin: 0.0..0.0,
            end_margin: LOD_DISTANCE,
            use_aabb: false,
        },
        BuildingDetail {
            key,
            model_tf,
            near: None,
            far,
        },
    ));
}

/// A building's distant model (a sibling of its `BuildingDetail`), seen
/// beyond `LOD_DISTANCE`.
fn far_model(model_tf: Transform, far: Handle<Mesh>, mats: &WorldMaterials) -> impl Bundle {
    (
        model_tf,
        Mesh3d(far),
        MeshMaterial3d(mats.shown(super::merged::Shown::Far)),
        VisibilityRange {
            start_margin: LOD_DISTANCE,
            end_margin: 1e6..1e6,
            use_aabb: false,
        },
    )
}

/// A building drawn as an entity has its distant model as an entity of its
/// own only from this camera distance on (well ahead of the fade, which
/// starts at `LOD_DISTANCE.start`), and loses it again inside `FAR_OUT`: most
/// buildings near the camera need just their middle model.
const FAR_IN: f32 = LOD_DISTANCE.start - 60.0;
const FAR_OUT: f32 = LOD_DISTANCE.start - 100.0;

/// Put the near model in beside the middle one for buildings coming close
/// to the camera and take it out again far beyond the fade; the two
/// cross-fade through their `VisibilityRange`s (`near_fade`). Near models
/// are made the first time a building of their key comes close, at most
/// `NEAR_PER_FRAME` a frame. A quality change moves the fade.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn swap_near(
    mut commands: Commands,
    applied: Option<Res<QualityApplied>>,
    requested: Res<GraphicsQuality>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut models: ResMut<BuildingModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Res<WorldMaterials>,
    mut parts: Query<(&ChildOf, &GlobalTransform, &mut BuildingDetail, &mut VisibilityRange), Without<BuildingNear>>,
    mut nears: Query<&mut VisibilityRange, With<BuildingNear>>,
    mut last_fade: Local<Option<std::ops::Range<f32>>>,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::swap_near");
    let Ok(cam) = cams.single() else { return };
    let cam = cam.translation();
    let fade = near_fade(super::scene::drawn_quality(applied.as_deref(), *requested));
    let moved = *last_fade != fade;
    *last_fade = fade.clone();
    let reach = |on: bool| {
        fade.as_ref()
            .map_or(f32::NEG_INFINITY, |f| f.end + if on { NEAR_DROP } else { NEAR_AHEAD })
    };
    // Near models still to make for buildings now in reach.
    let missing: Vec<ModelKey> = parts
        .iter()
        .filter(|(_, t, p, _)| p.near.is_none() && t.translation().distance(cam) < reach(false))
        .map(|(_, _, p, _)| p.key)
        .filter(|k| models.meshes.get(k).is_some_and(|m| m.near.is_none()))
        .collect();
    if !missing.is_empty() {
        models.prepare_near(missing, NEAR_PER_FRAME, &mut meshes);
    }
    for (parent, t, mut p, mut range) in &mut parts {
        let d = t.translation().distance(cam);
        // The distant model, ahead of the middle / distant fade.
        let want_far = d > if p.far.is_some() { FAR_OUT } else { FAR_IN };
        match (want_far, p.far) {
            (true, None) => {
                let (_, far) = models.get(p.key, &mut meshes);
                p.far = Some(
                    commands
                        .spawn((far_model(p.model_tf, far, &mats), ChildOf(parent.parent())))
                        .id(),
                );
            }
            (false, Some(e)) => {
                commands.entity(e).try_despawn();
                p.far = None;
            }
            _ => {}
        }
        let want = d < reach(p.near.is_some());
        match (want, p.near, fade.as_ref()) {
            (true, None, Some(f)) => {
                let Some(mesh) = models.meshes.get(&p.key).and_then(|m| m.near.clone()) else {
                    continue;
                };
                let e = commands
                    .spawn((
                        BuildingNear,
                        p.model_tf,
                        Mesh3d(mesh),
                        MeshMaterial3d(mats.shown(super::merged::Shown::Near)),
                        VisibilityRange {
                            start_margin: 0.0..0.0,
                            end_margin: f.clone(),
                            use_aabb: false,
                        },
                        ChildOf(parent.parent()),
                    ))
                    .id();
                p.near = Some(e);
                range.start_margin = f.clone();
            }
            (false, Some(e), _) | (_, Some(e), None) => {
                commands.entity(e).try_despawn();
                p.near = None;
                range.start_margin = 0.0..0.0;
            }
            (true, Some(e), Some(f)) if moved => {
                range.start_margin = f.clone();
                if let Ok(mut r) = nears.get_mut(e) {
                    r.end_margin = f.clone();
                }
            }
            _ => {}
        }
    }
}

/// Seconds between two looks at which models' meshes are still used.
const EVICT_EVERY_S: f32 = 2.0;
/// Near models are kept for buildings this much beyond the distance where
/// they are put in (a camera moving to and fro does not make them again).
const NEAR_KEEP_M: f32 = 60.0;

/// Every `EVICT_EVERY_S`, let go of the meshes of models nothing near the
/// camera uses (`BuildingModels::evict`): the middle and distant meshes of
/// keys no building drawn as an entity has, the near meshes of keys no
/// building within reach of the near band has. Their geometry stays on the
/// CPU (the near model is made again when needed).
#[allow(clippy::too_many_arguments)]
fn evict_models(
    time: Res<Time<Real>>,
    applied: Option<Res<QualityApplied>>,
    requested: Res<GraphicsQuality>,
    spawned: Res<Spawned>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut models: ResMut<BuildingModels>,
    mut since: Local<(f32, u32)>,
    mut clock: Local<f32>,
) {
    // The keep's clock runs with real time, but at most 1/60 s a frame: a
    // model is kept `KEEP_S` and at least `KEEP_S` x 60 frames (a slow frame
    // rate, as on a software renderer, would let go and upload the same
    // models again and again).
    *clock += time.delta_secs().min(1.0 / 60.0);
    // (Every `EVICT_EVERY_S`, and not more often than every 120 frames: it
    // looks at every building.)
    since.0 += time.delta_secs();
    since.1 += 1;
    if since.0 < EVICT_EVERY_S || since.1 < 120 {
        return;
    }
    *since = (0.0, 0);
    let eye = cams.single().ok().map(GlobalTransform::translation);
    let reach = near_fade(super::scene::drawn_quality(applied.as_deref(), *requested))
        .map_or(0.0, |f| f.end + NEAR_DROP + NEAR_KEEP_M);
    let mut used = std::collections::HashSet::new();
    let mut near_used = std::collections::HashSet::new();
    for d in spawned.entities.values().filter(|d| d.entity.is_some()) {
        used.insert(d.key);
        if eye.is_none_or(|e| d.tf.translation.distance(e) < reach) {
            near_used.insert(d.key);
        }
    }
    models.evict(&used, &near_used, *clock);
}

#[derive(Component)]
pub(super) struct BuildingVisual;

/// A building as drawn: its entity (none while its chunk is drawn merged,
/// far from the camera), its model, the model's transform under the entity
/// and the entity's own.
#[derive(Clone, Copy, Debug)]
pub struct DrawnBuilding {
    pub entity: Option<Entity>,
    pub key: ModelKey,
    pub model_tf: Transform,
    pub tf: Transform,
}

/// Drawn building per sim building. Highlights draw over these.
#[derive(Resource, Default)]
pub struct BuildingEntities(pub HashMap<BuildingId, DrawnBuilding>);

/// Where driveways meet the road side (sim metres): street furniture keeps
/// clear of them. `version` changes whenever the set changes.
#[derive(Resource, Default)]
pub struct DrivewayMouths {
    pub version: u64,
    pub points: Vec<Vec2>,
}

/// Where each finished building's front doors are (sim metres, on the
/// ground at the facade), from the drawn models: the entrance a walker
/// would use: the sim lets people in and out at the same doors
/// (`walk::doors`, from a table the door tests keep in step with the models;
/// this includes the fit beside curved roads, which the sim does not know).
/// `version` changes whenever any door moves.
/// Several doors for a terrace (one per house); a building under
/// construction has none.
#[derive(Resource, Default)]
pub struct BuildingDoors {
    pub version: u64,
    pub doors: HashMap<BuildingId, Vec<Vec2>>,
}

impl BuildingDoors {
    /// The door of `b` nearest to `p` (sim metres), if it has any.
    #[allow(dead_code)]
    pub fn nearest(&self, b: BuildingId, p: Vec2) -> Option<Vec2> {
        self.doors
            .get(&b)?
            .iter()
            .copied()
            .min_by(|x, y| x.distance_squared(p).total_cmp(&y.distance_squared(p)))
    }
}

/// A building still under construction (its children show the site).
#[derive(Component)]
struct Site {
    id: BuildingId,
    key: ModelKey,
    model_tf: Transform,
    stage: u8,
    /// Sim tick the works started (built, or rebuilt for a level-up).
    start: u64,
}

/// A level-up big enough to rebuild visibly (a site with scaffolding and,
/// for tall buildings, a crane): to the top levels, or any level-up of a
/// large (2x2) lot.
fn rebuild_shows_site(old: ModelKey, new: ModelKey) -> bool {
    new.kind == old.kind
        && new.cells == old.cells
        && new.level > old.level
        && (new.level >= 3 || new.cells.0 >= 2 && new.cells.1 >= 2)
}

fn site_stage(age: u64) -> Option<u8> {
    if age >= SITE_TICKS {
        None
    } else if age < SITE_TICKS / 2 {
        Some(0)
    } else {
        Some(1)
    }
}

#[derive(Component)]
struct Growing {
    start: f32,
}

#[derive(Component)]
pub(super) struct Shrinking {
    start: f32,
}

/// One building as drawn (see [`DrawnBuilding`]).
#[derive(Clone, Copy)]
struct Drawn {
    entity: Option<Entity>,
    key: ModelKey,
    pose: [u32; 3],
    inset: Inset,
    tf: Transform,
    model_tf: Transform,
    /// Its entity shows a building site (sites are entities wherever they
    /// are; they are few).
    site: bool,
}

impl Drawn {
    fn public(&self) -> DrawnBuilding {
        DrawnBuilding {
            entity: self.entity,
            key: self.key,
            model_tf: self.model_tf,
            tf: self.tf,
        }
    }
}

/// A chunk of buildings (`BCHUNK_M`): drawn as entities near the camera,
/// as one merged mesh of their distant models beyond (`merged`).
#[derive(Default)]
struct BandChunk {
    /// Drawn as entities (else merged).
    entities: bool,
    members: Vec<BuildingId>,
    /// The merged meshes' entities (the distant models; without their
    /// windows beyond `DISTANT`) and the hash of what they hold.
    merged: Option<[Entity; 2]>,
    merged_hash: Option<u64>,
}

/// Where buildings are drawn as entities: chunks whose nearest point is
/// within `enter` of the camera (until beyond `leave`). Beyond, every
/// building is past the middle / distant cross-fade (`LOD_DISTANCE`), so
/// the merged distant models are exactly what the entities would show.
const BAND: super::merged::Band = super::merged::Band {
    size: BCHUNK_M,
    enter: LOD_DISTANCE.end + 50.0,
    leave: LOD_DISTANCE.end + 90.0,
};

#[derive(Resource, Default)]
struct Spawned {
    key: Option<((u64, u64), (u64, u64))>,
    entities: HashMap<BuildingId, Drawn>,
    /// Chunks with buildings, by `BCHUNK_M` chunk.
    bands: HashMap<IVec2, BandChunk>,
    /// Chunks whose merged mesh may be out of date.
    stale: std::collections::HashSet<IVec2>,
    /// Buildings without power (their models stay dark at night).
    dark: std::collections::HashSet<BuildingId>,
    /// Roads key the fitted lots were made for.
    edges_key: Option<(u64, u64)>,
    /// Fitted lot per building (and the pose it was fitted for).
    insets: HashMap<BuildingId, ([u32; 3], Inset)>,
    /// Buildings rebuilt for a big level-up: sim tick the works started
    /// (they show a building site again, with a crane when tall).
    rebuilt: HashMap<BuildingId, u64>,
    /// A new world (a load) is being filled in, `FILL_PER_FRAME` buildings
    /// a frame nearest the camera first, without grow animations or sites.
    filling: bool,
    /// Chunks the world's changes reached since the buildings were last
    /// looked at (only buildings there are checked again).
    dirty: DirtyChunks,
    /// The chunk each spawned building's lot is in.
    at: HashMap<BuildingId, IVec2>,
    /// Each building's doors and driveway mouths (world, sim metres), from
    /// which `BuildingDoors` and `DrivewayMouths` are made.
    marks: HashMap<BuildingId, (Vec<Vec2>, Vec<Vec2>)>,
}

/// Chunks of the buildings' change tracking, metres, and how far from a
/// change a building can change (its fit follows the road edges near it).
const BCHUNK_M: f32 = 64.0;
const BREACH_M: f32 = 48.0;

/// Buildings spawned per frame while a loaded world fills in (spawning all
/// of a big city's at once took one frame 30-60 ms).
const FILL_PER_FRAME: usize = 160;

/// Rows of a lot the building itself stands on (the rest is its yard).
fn built_rows(b: &Building) -> i32 {
    // A placed building's model covers its whole lot.
    if b.is_placed() {
        return b.size().1;
    }
    b.size().1.min(citysim_sim::balance::BUILT_DEPTH as i32)
}

/// The part of a building's lot it stands on, in its own frame (see
/// `land::Lot`): the front rows; a deeper lot's yard lies behind it.
pub fn lot_of(b: &Building) -> Lot {
    let (w, d) = b.size();
    let built = built_rows(b);
    let f = Vec2::from(b.front_dir());
    Lot {
        c: Vec2::from(b.center()) + f * (d - built) as f32 * CELL_SIZE * 0.5,
        f,
        half: Vec2::new(w as f32, built as f32) * CELL_SIZE * 0.5,
    }
}

/// How a building is fitted on its lot: clear of the roads and, on a
/// curve, inside the narrowing or widening lot with a little room to its
/// neighbours.
/// Beyond the lot's half diagonal, how far road edges can change its fit
/// (generous: strip lots fit inside their lattice quad).
const FIT_REACH_M: f32 = 12.0;

fn fit_building(world: &citysim_sim::World, b: &Building, edges: &RoadEdges) -> Inset {
    let lot = lot_of(b);
    match world.zoning.lattice(b.footprint.lattice) {
        Some(l) if l.is_strip() => {
            let Some(q) = world.zoning.lot_quad(&b.footprint) else {
                return land::fit(lot, edges);
            };
            // The built part of the quad: from the front edge back by the
            // built rows' share of the lot.
            let (_, d) = b.size();
            let t = built_rows(b) as f32 / d.max(1) as f32;
            let q = q.map(Vec2::from);
            let back_l = q[0] + (q[3] - q[0]) * t;
            let back_r = q[1] + (q[2] - q[1]) * t;
            land::fit_in_quad(lot, [q[0], q[1], back_r, back_l], 0.4, edges)
        }
        _ => land::fit(lot, edges),
    }
}

/// The system that syncs buildings (and the driveway mouths).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuildingsSync;

pub struct BuildingsPlugin;

impl Plugin for BuildingsPlugin {
    fn build(&self, app: &mut App) {
        crate::gfx::follow::needed(app);
        app.init_resource::<BuildingModels>()
            .init_resource::<Spawned>()
            .init_resource::<BuildingEntities>()
            .init_resource::<DrivewayMouths>()
            .init_resource::<BuildingDoors>()
            .add_systems(
                Update,
                (
                    sync_buildings
                        .in_set(BuildingsSync)
                        .in_set(super::follow::Rebuild::Buildings),
                    advance_sites.in_set(BuildingsSync),
                    band_buildings
                        .in_set(BuildingsSync)
                        .in_set(super::follow::Rebuild::Buildings),
                    animate_buildings,
                    swap_near,
                    brownout,
                    evict_models,
                )
                    .chain()
                    .in_set(GameSet::Render)
                    .after(super::land::LandUpdate),
            );
    }
}

/// Model key and placement for a building.
pub fn model_key(world: &citysim_sim::World, b: &Building) -> ModelKey {
    let key = model_key_bare(b);
    ModelKey {
        variant: key.variant | variant_bits(world, b),
        ends: free_ends(world, b, &key),
        ..key
    }
}

/// A building's model key without what its surroundings decide.
fn model_key_bare(b: &Building) -> ModelKey {
    let (w, _) = b.size();
    let d = built_rows(b);
    let office_ground = b.zone == citysim_sim::Zone::Mixed && b.uses.first().is_some_and(|u| u.kind == Use::Offices);
    ModelKey {
        kind: b.zone,
        form: b.form,
        cells: (w.clamp(1, 255) as u8, d.clamp(1, 255) as u8),
        level: b.level.max(1),
        variant: (b.seed % VARIANTS) as u8 | if office_ground { OFFICE_GROUND } else { 0 },
        facility: b.placed.map(|p| p.facility),
        ends: 0,
    }
}

/// `ModelKey::ends`: which of a joined building's party walls no joined
/// neighbour as high stands against (a probe a little beyond each side of
/// the lot, a few metres behind its front, finds the neighbour's lot).
fn free_ends(world: &citysim_sim::World, b: &Building, key: &ModelKey) -> u8 {
    let Some(eave) = building_gen::joined_eave(key) else {
        return 0;
    };
    let lot = lot_of(b);
    // Model +x is the building's right.
    let right = Vec2::new(lot.f.y, -lot.f.x);
    let back = (lot.half.y - 4.0).max(-lot.half.y * 0.5);
    let mut ends = 0;
    for (side, bit) in [(-1.0f32, END_LEFT), (1.0, END_RIGHT)] {
        let p = lot.c + lot.f * back + right * side * (lot.half.x + 2.0);
        let joined = citysim_sim::zoning::building_at(world, [p.x, p.y])
            .and_then(|id| world.buildings.get(id))
            // (A neighbour on the side street, facing it, is not a
            // neighbour in the row.)
            .filter(|n| n.footprint != b.footprint && Vec2::from(n.front_dir()).dot(lot.f) > 0.7)
            .and_then(|n| building_gen::joined_eave(&model_key_bare(n)))
            .is_some_and(|e| e > eave - 1.5);
        if !joined {
            ends |= bit;
        }
    }
    ends
}

/// The flags of a building's model that its surroundings decide: which
/// side a corner building's side street is on (`CORNER_LEFT`), and whether
/// a town-centre building or shop fronts a pedestrian street or a square
/// (`OPEN_FRONT`: a café sets its tables out).
fn variant_bits(world: &citysim_sim::World, b: &Building) -> u8 {
    use citysim_sim::{Facing, Form, RoadKind, Zone, lots};
    let fp = &b.footprint;
    let Some(lattice) = world.zoning.lattice(fp.lattice) else {
        return 0;
    };
    let f = b.front_dir();
    // Model +x is the building's right.
    let right = [f[1], -f[0]];
    let front = lots::front_cells(fp, b.facing);
    let mut bits = 0;
    if b.form == Form::Corner {
        'cells: for &c in &front {
            let Some(cell) = world.zoning.cell(c) else { continue };
            for g in Facing::ALL {
                if g == b.facing || !cell.fronts_on(g) {
                    continue;
                }
                let v = lattice.dir(g);
                let side = v[0] * right[0] + v[1] * right[1];
                if side.abs() > 0.5 {
                    if side < 0.0 {
                        bits |= CORNER_LEFT;
                    }
                    break 'cells;
                }
            }
        }
    }
    if matches!(b.zone, Zone::Mixed | Zone::Commercial) {
        let pedestrian = world.zoning.blocks.iter().any(|blk| {
            blk.lattice == fp.lattice
                && blk.front == b.facing
                && front.iter().any(|&c| blk.contains(c))
                && world
                    .roads
                    .segments
                    .get(blk.segment)
                    .is_some_and(|s| s.kind == RoadKind::Pedestrian)
        });
        let lot = lot_of(b);
        let edge = lot.c + lot.f * lot.half.y;
        let square = [6.0f32, 11.0, 16.0].into_iter().any(|k| {
            let p = edge + lot.f * k;
            world
                .zoning
                .cell_at([p.x, p.y])
                .and_then(|c| world.zoning.cell(c))
                .is_some_and(|x| x.zone == Some(Zone::Square))
        });
        if pedestrian || square {
            bits |= OPEN_FRONT;
        }
    }
    bits
}

/// Rotation turning the model's front (+z) towards `rotation` (the sim's
/// front direction, `atan2` in sim axes).
pub fn front_rotation(rotation: f32) -> Quat {
    Quat::from_rotation_y(std::f32::consts::FRAC_PI_2 - rotation)
}

/// Where a building stands (centre and rotation bits), to notice moves.
fn pose_key(b: &Building) -> [u32; 3] {
    let c = b.center();
    [c[0].to_bits(), c[1].to_bits(), b.rotation().to_bits()]
}

/// Placement of a building: (parent transform, model child transform).
pub fn placement(b: &Building, inset: Inset) -> (Transform, Transform) {
    let c = lot_of(b).c;
    let tf = Transform::from_xyz(c.x, 0.0, c.y).with_rotation(front_rotation(b.rotation()));
    let model_tf = Transform::from_xyz(inset.shift.x, 0.0, inset.shift.y).with_scale(inset.scale);
    (tf, model_tf)
}

impl Spawned {
    /// Note `id` as standing in chunk `c` (its merged mesh is redone).
    fn join(&mut self, id: BuildingId, c: IVec2, eye: Option<Vec3>) {
        let ch = self.bands.entry(c).or_insert_with(|| BandChunk {
            entities: BAND.entities(eye, c, false),
            ..default()
        });
        ch.members.push(id);
        self.at.insert(id, c);
        self.stale.insert(c);
    }

    /// `id` is no longer drawn where it was.
    fn part(&mut self, id: BuildingId) {
        if let Some(c) = self.at.remove(&id) {
            if let Some(ch) = self.bands.get_mut(&c) {
                ch.members.retain(|m| *m != id);
            }
            self.stale.insert(c);
        }
    }

    /// Is chunk `c` drawn as entities?
    fn as_entities(&self, c: IVec2) -> bool {
        self.bands.get(&c).is_none_or(|ch| ch.entities)
    }
}

/// Spawn a finished building's entity (its models under it).
fn spawn_building(
    commands: &mut Commands,
    models: &mut BuildingModels,
    meshes: &mut Assets<Mesh>,
    mats: &WorldMaterials,
    d: &Drawn,
    grow: Option<f32>,
    eye: Option<Vec3>,
) -> Entity {
    let handles = models.get(d.key, meshes);
    let far_now = eye.is_none_or(|e| (d.tf * d.model_tf).translation.distance(e) > FAR_IN);
    let mut ec = commands.spawn((BuildingVisual, Visibility::default()));
    ec.with_children(|p| spawn_models(p, d.model_tf, d.key, &handles, mats, far_now));
    match grow {
        Some(now) => {
            ec.insert((d.tf.with_scale(Vec3::new(0.9, 0.01, 0.9)), Growing { start: now }));
        }
        None => {
            ec.insert(d.tf);
        }
    }
    ec.id()
}

#[allow(clippy::too_many_arguments)]
fn sync_buildings(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Res<WorldMaterials>,
    mut models: ResMut<BuildingModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut spawned: ResMut<Spawned>,
    mut index: ResMut<BuildingEntities>,
    edges: Res<RoadEdges>,
    mut mouths: ResMut<DrivewayMouths>,
    mut doors: ResMut<BuildingDoors>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    changes: Res<WorldChanges>,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::sync_buildings");
    use citysim_sim::changes::Kind;
    spawned
        .dirty
        .mark(&changes, &[Kind::Buildings, Kind::Roads], BCHUNK_M, BREACH_M);
    let key = (sim.key(sim.world.versions.buildings), sim.key(sim.world.versions.roads));
    if spawned.key == Some(key) && !spawned.filling {
        return;
    }
    let reloaded = spawned.key.is_some_and(|((g, _), _)| g != sim.generation);
    spawned.key = Some(key);
    if reloaded {
        spawned.filling = true;
    }
    // Spawning as if loaded: no grow animation, no building sites.
    let fresh = spawned.filling;
    let sp = &mut *spawned;
    let now = time.elapsed_secs();
    let world = &sim.world;
    let buildings = &world.buildings;
    let eye = cams.single().ok().map(GlobalTransform::translation);
    // Only buildings in chunks a change reached are looked at again (all
    // of them for a new world or a change the log could not place).
    let full = reloaded || fresh || sp.dirty.all;
    let dirty = std::mem::take(&mut sp.dirty);
    let chunk = |b: &Building| chunk_of(lot_of(b).c, BCHUNK_M);
    let near = |b: &Building| full || dirty.contains(chunk(b));
    // Each building's fit changes only with the roads or its own lot.
    if sp.edges_key != edges.key {
        sp.edges_key = edges.key;
        // Refit only the buildings near roads that changed.
        sp.insets.retain(|id, _| {
            buildings.get(*id).is_some_and(|b| {
                if !near(b) {
                    return true;
                }
                let lot = lot_of(b);
                let r = Vec2::splat(lot.half.length() + FIT_REACH_M);
                edges.unchanged_in(lot.c - r, lot.c + r)
            })
        });
    }
    let mut insets = std::mem::take(&mut sp.insets);
    if full {
        insets.retain(|id, _| buildings.contains_key(*id));
    }
    // Buildings looked at again (their doors and mouths follow).
    let mut touched: Vec<BuildingId> = Vec::new();
    let mut inset_of = |id: BuildingId, b: &Building| {
        let pose = pose_key(b);
        if let Some((k, i)) = insets.get(&id)
            && *k == pose
        {
            return *i;
        }
        let i = fit_building(world, b, &edges);
        insets.insert(id, (pose, i));
        i
    };
    let tick = world.time.tick;
    let mut rebuilt: Vec<BuildingId> = Vec::new();
    let mut gone: Vec<BuildingId> = Vec::new();
    let mut dropped: Vec<(BuildingId, Option<Entity>)> = Vec::new();
    {
        let at = &sp.at;
        sp.entities.retain(|id, d| {
            // Out of reach of every change: as it was.
            if !full && at.get(id).is_some_and(|c| !dirty.contains(*c)) {
                return true;
            }
            touched.push(*id);
            let keep = buildings.get(*id).is_some_and(|b| {
                !reloaded && model_key(world, b) == d.key && pose_key(b) == d.pose && inset_of(*id, b) == d.inset
            });
            if !buildings.contains_key(*id) {
                gone.push(*id);
            }
            if !keep
                && !reloaded
                && let Some(b) = buildings.get(*id)
                && rebuild_shows_site(d.key, model_key(world, b))
            {
                rebuilt.push(*id);
            }
            if !keep {
                dropped.push((*id, d.entity));
            }
            keep
        });
    }
    for (id, entity) in dropped {
        // Near the camera it shrinks out; a merged one is just left out of
        // its chunk's mesh.
        let shown = sp.at.get(&id).is_none_or(|c| sp.as_entities(*c));
        if let Some(e) = entity {
            if shown && !reloaded {
                commands.entity(e).remove::<Growing>().insert(Shrinking { start: now });
            } else {
                commands.entity(e).despawn();
            }
        }
        index.0.remove(&id);
        sp.part(id);
    }
    for id in rebuilt {
        sp.rebuilt.insert(id, tick);
    }
    sp.rebuilt
        .retain(|id, t| buildings.contains_key(*id) && tick.saturating_sub(*t) < SITE_TICKS && !reloaded);
    let mut missing: Vec<(BuildingId, &Building)> = buildings
        .iter()
        .filter(|(id, b)| near(b) && !sp.entities.contains_key(id))
        .collect();
    for (_, b) in &missing {
        let c = chunk(b);
        sp.bands.entry(c).or_insert_with(|| BandChunk {
            entities: BAND.entities(eye, c, false),
            ..default()
        });
    }
    if fresh {
        // A loaded world: the buildings drawn as entities spawn
        // `FILL_PER_FRAME` a frame, nearest the camera first; those drawn
        // merged need no entity and all join their chunks at once.
        let flat = eye.map_or(Vec2::ZERO, |e| Vec2::new(e.x, e.z));
        let (mut ents, merged): (Vec<_>, Vec<_>) = missing.into_iter().partition(|(_, b)| sp.as_entities(chunk(b)));
        ents.sort_by(|a, b| {
            let d = |b: &Building| Vec2::from(b.center()).distance_squared(flat);
            d(a.1).total_cmp(&d(b.1))
        });
        if ents.len() <= FILL_PER_FRAME {
            sp.filling = false;
        }
        ents.truncate(FILL_PER_FRAME);
        missing = merged;
        missing.extend(ents);
    }
    touched.extend(missing.iter().map(|(id, _)| *id));
    // New models for this frame, generated side by side.
    models.prepare(missing.iter().map(|(_, b)| model_key(world, b)), &mut meshes);
    for (id, b) in missing {
        let mk = model_key(world, b);
        let young = world.time.tick.saturating_sub(b.created_tick) < ANIMATE_IF_YOUNGER && !fresh;
        let inset = inset_of(id, b);
        // The inset lives on the model children, so the grow animation can
        // scale the parent freely.
        let (tf, model_tf) = placement(b, inset);
        let start = sp.rebuilt.get(&id).copied().unwrap_or(b.created_tick);
        let age = world.time.tick.saturating_sub(start);
        let c = chunk(b);
        let mut d = Drawn {
            entity: None,
            key: mk,
            pose: pose_key(b),
            inset,
            tf,
            model_tf,
            site: false,
        };
        // (A placed building stands at once: the player's own, working from the click.)
        if !fresh
            && !b.is_placed()
            && let Some(stage) = site_stage(age)
        {
            let mesh = models.site(mk, stage, &mut meshes);
            let mut ec = commands.spawn((
                BuildingVisual,
                Visibility::default(),
                Site {
                    id,
                    key: mk,
                    model_tf,
                    stage,
                    start,
                },
                tf,
            ));
            ec.with_children(|p| {
                p.spawn((model_tf, Mesh3d(mesh), MeshMaterial3d(mats.lit.clone())));
            });
            d.entity = Some(ec.id());
            d.site = true;
        } else if sp.as_entities(c) {
            d.entity = Some(spawn_building(
                &mut commands,
                &mut models,
                &mut meshes,
                &mats,
                &d,
                young.then_some(now),
                eye,
            ));
        }
        index.0.insert(id, d.public());
        sp.entities.insert(id, d);
        sp.join(id, c, eye);
    }
    for id in gone {
        insets.remove(&id);
    }
    sp.insets = insets;
    // Published once a loaded world has filled in (the roads re-mesh for
    // them).
    if sp.filling {
        return;
    }
    // Driveway mouths and doors of every finished (or growing) building:
    // again for the buildings looked at (all of them for a new world).
    let ids: Vec<BuildingId> = if full {
        sp.marks.clear();
        sp.entities.keys().copied().collect()
    } else {
        touched
    };
    let mut marks_changed = full;
    for id in ids {
        let Some((d, b)) = sp.entities.get(&id).zip(buildings.get(id)) else {
            marks_changed |= sp.marks.remove(&id).is_some();
            continue;
        };
        let (key, inset) = (d.key, d.inset);
        let lot = lot_of(b);
        let ds: Vec<Vec2> = models
            .doors(key)
            .iter()
            .map(|d| {
                lot.world(Vec2::new(
                    inset.shift.x + d.x * inset.scale.x,
                    inset.shift.y + d.y * inset.scale.z,
                ))
            })
            .collect();
        let ms: Vec<Vec2> = models
            .driveways(key)
            .iter()
            .map(|&(x0, x1)| {
                let x = (x0 + x1) * 0.5;
                lot.world(Vec2::new(
                    inset.shift.x + x * inset.scale.x,
                    inset.shift.y + lot.half.y * inset.scale.z,
                ))
            })
            .collect();
        if sp.marks.get(&id) != Some(&(ds.clone(), ms.clone())) {
            sp.marks.insert(id, (ds, ms));
            marks_changed = true;
        }
    }
    if !marks_changed {
        return;
    }
    let mut points: Vec<Vec2> = sp.marks.values().flat_map(|(_, m)| m.iter().copied()).collect();
    let door_map: HashMap<BuildingId, Vec<Vec2>> = sp
        .marks
        .iter()
        .filter(|(_, (d, _))| !d.is_empty())
        .map(|(id, (d, _))| (*id, d.clone()))
        .collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    if points != mouths.points {
        mouths.points = points;
        mouths.version += 1;
    }
    if door_map != doors.doors {
        doors.doors = door_map;
        doors.version += 1;
    }
}

/// Move building sites on: foundations -> frame -> the finished building
/// (which then grows in; in a chunk drawn merged it joins the merged mesh).
#[allow(clippy::too_many_arguments)]
fn advance_sites(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Res<WorldMaterials>,
    mut models: ResMut<BuildingModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut spawned: ResMut<Spawned>,
    mut index: ResMut<BuildingEntities>,
    mut sites: Query<(Entity, &mut Site, &mut Transform, &Children), Without<Shrinking>>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::advance_sites");
    let eye = cams.single().ok().map(GlobalTransform::translation);
    let world = &sim.world;
    for (e, mut site, mut tf, children) in &mut sites {
        if !world.buildings.contains_key(site.id) {
            continue;
        }
        let stage = site_stage(world.time.tick.saturating_sub(site.start));
        if stage == Some(site.stage) {
            continue;
        }
        for c in children.iter() {
            commands.entity(c).despawn();
        }
        let model_tf = site.model_tf;
        match stage {
            Some(st) => {
                site.stage = st;
                let mesh = models.site(site.key, st, &mut meshes);
                commands.entity(e).with_children(|p| {
                    p.spawn((model_tf, Mesh3d(mesh), MeshMaterial3d(mats.lit.clone())));
                });
            }
            None => {
                let sp = &mut *spawned;
                let merged = sp.at.get(&site.id).is_some_and(|c| !sp.as_entities(*c));
                if let Some(d) = sp.entities.get_mut(&site.id) {
                    d.site = false;
                    if merged {
                        d.entity = None;
                    }
                    index.0.insert(site.id, d.public());
                }
                if let Some(c) = sp.at.get(&site.id).copied() {
                    sp.stale.insert(c);
                }
                if merged {
                    commands.entity(e).despawn();
                    continue;
                }
                let handles = models.get(site.key, &mut meshes);
                tf.scale = Vec3::new(0.9, 0.01, 0.9);
                commands
                    .entity(e)
                    .remove::<Site>()
                    .insert(Growing {
                        start: time.elapsed_secs(),
                    })
                    .with_children(|p| {
                        let far_now = eye.is_none_or(|e| (*tf * model_tf).translation.distance(e) > FAR_IN);
                        spawn_models(p, model_tf, site.key, &handles, &mats, far_now)
                    });
            }
        }
    }
}

/// Buildings spawned per frame for chunks coming into the camera's band.
/// (A fast camera brings a few chunks a frame; more at once flooded the
/// frame's visibility and transform work.)
const BAND_SPAWN_PER_FRAME: usize = 60;

/// What a chunk's merged mesh holds: its finished buildings' models,
/// places and power (in a fixed order).
fn merged_hash(sp: &Spawned, ch: &BandChunk) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut ids: Vec<BuildingId> = ch.members.clone();
    ids.sort();
    for id in ids {
        let Some(d) = sp.entities.get(&id).filter(|d| !d.site) else {
            continue;
        };
        id.hash(&mut h);
        d.key.hash(&mut h);
        for v in [d.tf.translation, d.model_tf.translation, d.model_tf.scale] {
            v.to_array().map(f32::to_bits).hash(&mut h);
        }
        d.tf.rotation.to_array().map(f32::to_bits).hash(&mut h);
        sp.dark.contains(&id).hash(&mut h);
    }
    h.finish()
}

/// The merged mesh of a chunk's finished buildings' distant models (local
/// to the chunk's centre), or none if it has none.
fn merged_mesh(sp: &Spawned, ch: &BandChunk, models: &BuildingModels, c: IVec2) -> Option<[Mesh; 2]> {
    let centre = super::merged::chunk_centre(c, BCHUNK_M);
    let to_local = Transform::from_translation(-centre);
    let mut far = super::mesh_util::MeshBuilder::new();
    let mut distant = super::mesh_util::MeshBuilder::new();
    let mut ids: Vec<BuildingId> = ch.members.clone();
    ids.sort();
    for id in ids {
        let Some(d) = sp.entities.get(&id).filter(|d| !d.site) else {
            continue;
        };
        let Some((model, bare)) = models.far_model(d.key) else {
            continue;
        };
        let world = d.tf * d.model_tf;
        let xf = (to_local * world).compute_affine();
        let dark = sp.dark.contains(&id);
        super::merged::append(&mut far, &model, xf, world.translation, dark);
        super::merged::append(&mut distant, &bare, xf, world.translation, dark);
    }
    (!far.is_empty()).then(|| [far.build_gpu(), distant.build_gpu()])
}

/// Where a merged chunk's distant models give way to the same without their
/// windows (camera distance to the chunk's centre, m).
const DISTANT: std::ops::Range<f32> = 950.0..1050.0;

/// Show or hide a chunk's merged meshes.
fn show_merged(commands: &mut Commands, ch: &BandChunk, v: Visibility) {
    for e in ch.merged.into_iter().flatten() {
        commands.entity(e).insert(v);
    }
}

/// The merged far meshes' entities (with windows; the window-free ones
/// beyond `DISTANT` are `MergedDistant`).
#[derive(Component)]
pub(super) struct MergedBuildings;

#[derive(Component)]
pub(super) struct MergedDistant;

/// Draw each chunk of buildings as entities near the camera and as one
/// merged mesh beyond (`BAND`), switching in one frame when the camera
/// moves; keep the merged meshes up to date with what changed (in the
/// frame's rebuild budget).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn band_buildings(
    mut commands: Commands,
    mats: Res<WorldMaterials>,
    mut models: ResMut<BuildingModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut spawned: ResMut<Spawned>,
    mut index: ResMut<BuildingEntities>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    growing: Query<(), Or<(With<Growing>, With<Shrinking>)>>,
    budget: Res<super::follow::RebuildBudget>,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::band_buildings");
    let share = budget.share();
    let eye = cams.single().ok().map(GlobalTransform::translation);
    let sp = &mut *spawned;
    sp.bands.retain(|c, ch| {
        if ch.members.is_empty() {
            for e in ch.merged.into_iter().flatten() {
                commands.entity(e).despawn();
            }
            sp.stale.remove(c);
            return false;
        }
        true
    });
    // Chunks to change over, nearest first.
    let mut turn: Vec<(f32, IVec2, bool)> = sp
        .bands
        .iter()
        .filter_map(|(c, ch)| {
            let want = BAND.entities(eye, *c, ch.entities);
            (want != ch.entities).then(|| {
                let d = eye.map_or(0.0, |e| super::merged::chunk_distance(e, *c, BCHUNK_M));
                (d, *c, want)
            })
        })
        .collect();
    turn.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spawned_now = 0;
    let mut built = 0;
    for (_, c, want) in turn {
        if want {
            // Into the band: its buildings become entities (the merged
            // mesh hides once they all are).
            let members = sp.bands[&c].members.clone();
            let mut all = true;
            for id in members {
                let Some(d) = sp.entities.get(&id).copied() else {
                    continue;
                };
                if d.entity.is_some() {
                    continue;
                }
                if spawned_now >= BAND_SPAWN_PER_FRAME {
                    all = false;
                    break;
                }
                let e = spawn_building(&mut commands, &mut models, &mut meshes, &mats, &d, None, eye);
                spawned_now += 1;
                if let Some(d) = sp.entities.get_mut(&id) {
                    d.entity = Some(e);
                    index.0.insert(id, d.public());
                }
            }
            if all {
                let ch = sp.bands.get_mut(&c).expect("chunk");
                ch.entities = true;
                show_merged(&mut commands, ch, Visibility::Hidden);
            }
        } else {
            // Out of the band: once its merged mesh is up to date, the
            // finished buildings' entities go (sites stay; a building still
            // growing or shrinking finishes first).
            if sp.bands[&c].members.iter().any(|id| {
                sp.entities
                    .get(id)
                    .and_then(|d| d.entity)
                    .is_some_and(|e| growing.contains(e))
            }) {
                continue;
            }
            if sp.stale.contains(&c) || sp.bands[&c].merged_hash.is_none() {
                if built > 0 && !share.may_start(built) {
                    continue;
                }
                rebuild_merged(&mut commands, sp, &models, &mut meshes, &mats, c, false);
                built += 1;
            }
            let members = sp.bands[&c].members.clone();
            for id in members {
                if let Some(d) = sp.entities.get_mut(&id)
                    && !d.site
                    && let Some(e) = d.entity.take()
                {
                    commands.entity(e).despawn();
                    index.0.insert(id, d.public());
                }
            }
            let ch = sp.bands.get_mut(&c).expect("chunk");
            ch.entities = false;
            show_merged(&mut commands, ch, Visibility::Inherited);
        }
    }
    // Merged meshes of chunks something changed in (drawn merged now: the
    // others are redone when they leave the band).
    let mut stale: Vec<IVec2> = sp
        .stale
        .iter()
        .copied()
        .filter(|c| sp.bands.get(c).is_some_and(|ch| !ch.entities))
        .collect();
    stale.sort_by_key(|c| (c.y, c.x));
    for c in stale {
        if !share.may_start(built) {
            break;
        }
        rebuild_merged(&mut commands, sp, &models, &mut meshes, &mats, c, true);
        built += 1;
    }
}

/// Bring chunk `c`'s merged mesh up to date (`show`: and show it).
fn rebuild_merged(
    commands: &mut Commands,
    sp: &mut Spawned,
    models: &BuildingModels,
    meshes: &mut Assets<Mesh>,
    mats: &WorldMaterials,
    c: IVec2,
    show: bool,
) {
    sp.stale.remove(&c);
    let Some(ch) = sp.bands.get(&c) else { return };
    let hash = merged_hash(sp, ch);
    if ch.merged_hash == Some(hash) {
        return;
    }
    let mesh = merged_mesh(sp, ch, models, c);
    let ch = sp.bands.get_mut(&c).expect("chunk");
    ch.merged_hash = Some(hash);
    let vis = if show && mesh.is_some() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    match (mesh, ch.merged) {
        (Some([far, distant]), Some([e, d])) => {
            commands
                .entity(e)
                .insert((Mesh3d(super::mesh_util::add_gpu(meshes, far)), vis));
            commands
                .entity(d)
                .insert((Mesh3d(super::mesh_util::add_gpu(meshes, distant)), vis));
        }
        (Some([far, distant]), None) => {
            let at = Transform::from_translation(super::merged::chunk_centre(c, BCHUNK_M));
            let e = commands
                .spawn((
                    Name::new("Buildings merged"),
                    MergedBuildings,
                    Mesh3d(super::mesh_util::add_gpu(meshes, far)),
                    MeshMaterial3d(mats.shown(super::merged::Shown::Merged)),
                    at,
                    vis,
                    VisibilityRange {
                        start_margin: 0.0..0.0,
                        end_margin: DISTANT,
                        use_aabb: false,
                    },
                ))
                .id();
            let d = commands
                .spawn((
                    Name::new("Buildings merged distant"),
                    MergedDistant,
                    Mesh3d(super::mesh_util::add_gpu(meshes, distant)),
                    MeshMaterial3d(mats.shown(super::merged::Shown::MergedDistant)),
                    at,
                    vis,
                    VisibilityRange {
                        start_margin: DISTANT,
                        end_margin: 1e6..1e6,
                        use_aabb: false,
                    },
                ))
                .id();
            ch.merged = Some([e, d]);
        }
        // Nothing finished in it: hidden (never remove `Mesh3d`).
        (None, Some(_)) => show_merged(commands, ch, Visibility::Hidden),
        (None, None) => {}
    }
}

/// Ease-out with a slight overshoot.
fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.4;
    let c3 = c1 + 1.0;
    let u = t - 1.0;
    1.0 + c3 * u * u * u + c1 * u * u
}

fn animate_buildings(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut growing: Query<(Entity, &Growing, &mut Transform), Without<Shrinking>>,
    mut shrinking: Query<(Entity, &Shrinking, &mut Transform), Without<Growing>>,
) {
    let now = time.elapsed_secs();
    for (e, g, mut t) in &mut growing {
        let k = ((now - g.start) / GROW_SECS).clamp(0.0, 1.0);
        if k >= 1.0 {
            t.scale = Vec3::ONE;
            commands.entity(e).remove::<Growing>();
        } else {
            let y = ease_out_back(k).max(0.01);
            let xz = 0.9 + 0.1 * (k * 2.0).min(1.0);
            t.scale = Vec3::new(xz, y, xz);
        }
    }
    for (e, s, mut t) in &mut shrinking {
        let k = ((now - s.start) / SHRINK_SECS).clamp(0.0, 1.0);
        if k >= 1.0 {
            commands.entity(e).despawn();
        } else {
            let y = (1.0 - k * k).max(0.01);
            t.scale = Vec3::new(1.0 - 0.1 * k, y, 1.0 - 0.1 * k);
        }
    }
}

/// `MeshTag` bit of a building's models: it has no power, so its windows, shop fronts, signs and lamps stay dark
/// at night (`city.wesl`).
pub const TAG_DARK: u32 = 2;

/// Buildings that go without power: their models (middle, far and near, however often they are rebuilt) carry
/// `TAG_DARK`; the others none; a merged chunk's mesh is redone with theirs dark (`merged::DARK_KIND`). Only the
/// buildings whose state changed, or whose entities are new, are touched.
#[allow(clippy::too_many_arguments)]
fn brownout(
    mut commands: Commands,
    sim: Res<SimWorld>,
    entities: Res<BuildingEntities>,
    mut spawned: ResMut<Spawned>,
    children: Query<&Children>,
    tags: Query<Option<&bevy::mesh::MeshTag>>,
    mut dark: Local<HashMap<BuildingId, Option<Entity>>>,
    mut last: Local<Option<(u64, u64)>>,
    mut frames: Local<u32>,
) {
    let w = &sim.world;
    let key = (sim.generation, w.services.version);
    // (Every few frames anyway: near models come and go with the camera.)
    *frames += 1;
    if *last == Some(key) && !entities.is_changed() && !frames.is_multiple_of(20) {
        return;
    }
    *last = Some(key);
    let mut now: HashMap<BuildingId, Option<Entity>> = HashMap::new();
    for id in w.services.short_of(citysim_sim::Service::Power) {
        if let Some(d) = entities.0.get(&id) {
            now.insert(id, d.entity);
        }
    }
    let set = |commands: &mut Commands, root: Entity, on: bool| {
        let Ok(kids) = children.get(root) else { return };
        for k in kids.iter() {
            let want = if on { TAG_DARK } else { 0 };
            let has = tags.get(k).ok().flatten().map_or(0, |t| t.value);
            if has != want {
                commands.entity(k).insert(bevy::mesh::MeshTag::new(want));
            }
        }
    };
    for (id, e) in dark.iter() {
        if now.get(id) != Some(e)
            && let Some(e) = e
        {
            set(&mut commands, *e, false);
        }
    }
    for e in now.values().flatten() {
        set(&mut commands, *e, true);
    }
    // Merged chunks whose buildings' power changed.
    let sp = &mut *spawned;
    let was = std::mem::take(&mut sp.dark);
    sp.dark = now.keys().copied().collect();
    for id in was.symmetric_difference(&sp.dark) {
        if let Some(c) = sp.at.get(id) {
            sp.stale.insert(*c);
        }
    }
    *dark = now;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_rotation_turns_the_model_front_towards_the_sim_front() {
        for k in 0..16 {
            let r = k as f32 * 0.4 - 3.0;
            let front = front_rotation(r) * Vec3::Z;
            assert!(front.distance(Vec3::new(r.cos(), 0.0, r.sin())) < 1e-5, "{r}");
            // The lot frame's x is the model's x.
            let lot = Lot {
                c: Vec2::ZERO,
                f: Vec2::new(r.cos(), r.sin()),
                half: Vec2::ONE,
            };
            let x = front_rotation(r) * Vec3::X;
            assert!(lot.world(Vec2::X).distance(Vec2::new(x.x, x.z)) < 1e-5, "{r}");
        }
    }

    #[test]
    fn grow_easing_ends_at_one() {
        assert!(ease_out_back(0.0).abs() < 1e-6);
        assert!((ease_out_back(1.0) - 1.0).abs() < 1e-6);
    }
}

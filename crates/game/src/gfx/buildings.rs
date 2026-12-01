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

/// A building's models: the near one only once a building of this key has
/// come close to the camera (most never do), the middle and distant ones
/// from the start.
#[derive(Clone)]
struct Models {
    near: Option<Handle<Mesh>>,
    mid: Handle<Mesh>,
    far: Handle<Mesh>,
}

/// Cache of generated building models per key. The meshes live on the GPU
/// only (`MeshBuilder::build_gpu`).
#[derive(Resource, Default)]
pub struct BuildingModels {
    meshes: HashMap<ModelKey, Models>,
    emitters: HashMap<ModelKey, Vec<Vec3>>,
    driveways: HashMap<ModelKey, Vec<(f32, f32)>>,
    doors: HashMap<ModelKey, Vec<Vec2>>,
    sites: HashMap<(ModelKey, u8), Handle<Mesh>>,
}

/// One generated model: middle and distant meshes, smoke emitters and
/// driveways.
type Generated = (ModelKey, [Mesh; 2], Vec<Vec3>, Vec<(f32, f32)>, Vec<Vec2>);

fn generate_pair(key: ModelKey) -> Generated {
    let mut mid = building_gen::generate(key, Lod::Mid);
    let emitters = std::mem::take(&mut mid.emitters);
    let driveways = std::mem::take(&mut mid.driveways);
    let doors = mid.doors.iter().map(|p| Vec2::new(p.x, p.z)).collect();
    (
        key,
        [mid.build_gpu(), building_gen::generate(key, Lod::Far).build_gpu()],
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
    /// Is `key`'s model made?
    pub fn has(&self, key: ModelKey) -> bool {
        self.meshes.contains_key(&key)
    }

    pub fn prepare(&mut self, keys: impl IntoIterator<Item = ModelKey>, meshes: &mut Assets<Mesh>) {
        let mut todo: Vec<ModelKey> = keys.into_iter().filter(|k| !self.meshes.contains_key(k)).collect();
        todo.sort_by_key(|k| (k.kind as u8, k.form as u8, k.cells, k.level, k.variant));
        todo.dedup();
        if todo.is_empty() {
            return;
        }
        for (key, [mid, far], emitters, driveways, doors) in in_parallel(todo, generate_pair) {
            self.emitters.insert(key, emitters);
            self.driveways.insert(key, driveways);
            self.doors.insert(key, doors);
            self.meshes.insert(
                key,
                Models {
                    near: None,
                    mid: add_gpu(meshes, mid),
                    far: add_gpu(meshes, far),
                },
            );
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
        let m = &self.meshes[&key];
        (m.mid.clone(), m.far.clone())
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
) {
    let _t = crate::gfx::dev::systimes::time("buildings::spawn_models");
    p.spawn((
        model_tf,
        Mesh3d(mid.clone()),
        MeshMaterial3d(mats.lit.clone()),
        VisibilityRange {
            start_margin: 0.0..0.0,
            end_margin: LOD_DISTANCE,
            use_aabb: false,
        },
        BuildingDetail {
            key,
            model_tf,
            near: None,
        },
    ));
    p.spawn((
        model_tf,
        Mesh3d(far.clone()),
        MeshMaterial3d(mats.lit.clone()),
        VisibilityRange {
            start_margin: LOD_DISTANCE,
            end_margin: 1e6..1e6,
            use_aabb: false,
        },
    ));
}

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
        let want = t.translation().distance(cam) < reach(p.near.is_some());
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
                        MeshMaterial3d(mats.lit.clone()),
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

#[derive(Component)]
pub(super) struct BuildingVisual;

/// Drawn building per sim building: (parent entity, model key, model child
/// transform). Highlights draw over these.
#[derive(Resource, Default)]
pub struct BuildingEntities(pub HashMap<BuildingId, (Entity, ModelKey, Transform)>);

/// The world's buildings by the `BCHUNK_M` square their lot's centre is in,
/// kept by `sync_buildings` as it looks at the buildings near each change
/// (all of them for a new world): caches that draw something per building
/// find a chunk's buildings here instead of looking at every one. An entry
/// can outlive its building (or follow an id given to a new one): readers
/// look the building up and check where it is.
#[derive(Resource, Default)]
pub struct BuildingChunks {
    by_chunk: HashMap<IVec2, std::collections::BTreeSet<BuildingId>>,
    at: HashMap<BuildingId, IVec2>,
}

impl BuildingChunks {
    /// The buildings whose lot's centre is in the box `lo..hi` grown to whole
    /// squares, in id (slot) order.
    pub fn within(&self, lo: Vec2, hi: Vec2) -> Vec<BuildingId> {
        let (b0, b1) = (chunk_of(lo, BCHUNK_M), chunk_of(hi, BCHUNK_M));
        let mut v: Vec<BuildingId> = (b0.y..=b1.y)
            .flat_map(|y| (b0.x..=b1.x).map(move |x| IVec2::new(x, y)))
            .flat_map(|c| self.by_chunk.get(&c).into_iter().flatten().copied())
            .collect();
        v.sort();
        v
    }

    fn place(&mut self, id: BuildingId, c: IVec2) {
        match self.at.insert(id, c) {
            Some(old) if old == c => return,
            Some(old) => self.unfile(id, old),
            None => {}
        }
        self.by_chunk.entry(c).or_default().insert(id);
    }

    fn forget(&mut self, id: BuildingId) {
        if let Some(c) = self.at.remove(&id) {
            self.unfile(id, c);
        }
    }

    fn unfile(&mut self, id: BuildingId, c: IVec2) {
        if let Some(s) = self.by_chunk.get_mut(&c) {
            s.remove(&id);
            if s.is_empty() {
                self.by_chunk.remove(&c);
            }
        }
    }
}

/// Where driveways meet the road side (sim metres): street furniture keeps
/// clear of them. `version` changes whenever the set changes.
#[derive(Resource, Default)]
pub struct DrivewayMouths {
    pub version: u64,
    /// The points by `MOUTH_BUCKET_M` square (each point as often as it is a
    /// mouth).
    buckets: HashMap<IVec2, Vec<Vec2>>,
    /// Points added or taken away, with the version they changed in (the
    /// last `MOUTH_LOG`); `log_from`: the first version the log covers.
    log: std::collections::VecDeque<(u64, Vec2)>,
    log_from: u64,
}

/// Bucket side of [`DrivewayMouths`], metres.
const MOUTH_BUCKET_M: f32 = 32.0;
/// Changed points kept for readers a few frames behind.
const MOUTH_LOG: usize = 65_536;

impl DrivewayMouths {
    /// Every mouth within the box `lo..hi` (as often as it is one, in no
    /// particular order).
    pub fn within(&self, lo: Vec2, hi: Vec2) -> impl Iterator<Item = Vec2> + '_ {
        let (b0, b1) = (chunk_of(lo, MOUTH_BUCKET_M), chunk_of(hi, MOUTH_BUCKET_M));
        (b0.y..=b1.y)
            .flat_map(move |y| (b0.x..=b1.x).map(move |x| IVec2::new(x, y)))
            .flat_map(|b| self.buckets.get(&b).into_iter().flatten().copied())
            .filter(move |p| p.x >= lo.x && p.y >= lo.y && p.x <= hi.x && p.y <= hi.y)
    }

    /// The points added or taken away since version `v` (`None`: the log
    /// cannot say, everything may have changed).
    pub fn changed_since(&self, v: u64) -> Option<Vec<Vec2>> {
        if v == self.version {
            return Some(Vec::new());
        }
        if v < self.log_from || v > self.version {
            return None;
        }
        Some(self.log.iter().filter(|e| e.0 > v).map(|e| e.1).collect())
    }

    fn add(&mut self, p: Vec2) {
        self.buckets.entry(chunk_of(p, MOUTH_BUCKET_M)).or_default().push(p);
        self.log.push_back((self.version + 1, p));
    }

    fn remove(&mut self, p: Vec2) {
        let b = chunk_of(p, MOUTH_BUCKET_M);
        if let Some(v) = self.buckets.get_mut(&b)
            && let Some(i) = v.iter().position(|q| *q == p)
        {
            v.swap_remove(i);
            if v.is_empty() {
                self.buckets.remove(&b);
            }
        }
        self.log.push_back((self.version + 1, p));
    }

    /// Start again from nothing (readers redo everything).
    fn reset(&mut self) {
        self.buckets.clear();
        self.log.clear();
        self.version += 1;
        self.log_from = self.version;
    }

    /// Done with a round of changes: the version moves if anything changed.
    fn publish(&mut self) {
        if self.log.back().is_some_and(|e| e.0 > self.version) {
            self.version += 1;
        }
        while self.log.len() > MOUTH_LOG {
            if let Some((v, _)) = self.log.pop_front() {
                self.log_from = self.log_from.max(v);
            }
        }
    }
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

#[derive(Default)]
struct Spawned {
    key: Option<((u64, u64), (u64, u64))>,
    entities: HashMap<BuildingId, (Entity, ModelKey, [u32; 3], Inset)>,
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
    /// The chunk each spawned building's lot is in, and the other way round.
    at: HashMap<BuildingId, IVec2>,
    in_chunk: HashMap<IVec2, std::collections::BTreeSet<BuildingId>>,
    /// Milliseconds a dirty chunk took to look at again, on average (how
    /// many fit in a frame's share of the rebuild budget).
    ms_per_chunk: f64,
    /// Each building's doors and driveway mouths (world, sim metres), from
    /// which `BuildingDoors` and `DrivewayMouths` are made.
    marks: HashMap<BuildingId, (Vec<Vec2>, Vec<Vec2>)>,
}

/// Chunks of the buildings' change tracking, metres, and how far from a
/// change a building can change (its fit follows the road edges near it).
const BCHUNK_M: f32 = 64.0;
/// Chunks of buildings redone in one frame after an edit, at most.
const MAX_CHUNKS_PER_FRAME: usize = 12;
/// Models not yet made that one frame makes after an edit, at most (a
/// street through a dense district changes hundreds of lots at once).
const NEW_MODELS_PER_FRAME: usize = 16;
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
            .init_resource::<BuildingEntities>()
            .init_resource::<DrivewayMouths>()
            .init_resource::<BuildingChunks>()
            .init_resource::<BuildingDoors>()
            .init_resource::<super::city_material::BrownoutGrid>()
            .add_systems(
                Update,
                (
                    sync_buildings
                        .in_set(BuildingsSync)
                        .in_set(super::follow::Rebuild::Buildings),
                    advance_sites,
                    animate_buildings,
                    swap_near,
                    building_tags,
                    brownout_grid,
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

#[allow(clippy::too_many_arguments)]
fn sync_buildings(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Res<WorldMaterials>,
    mut models: ResMut<BuildingModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut spawned: Local<Spawned>,
    mut index: ResMut<BuildingEntities>,
    edges: Res<RoadEdges>,
    mut mouths: ResMut<DrivewayMouths>,
    mut doors: ResMut<BuildingDoors>,
    mut by_chunk: ResMut<BuildingChunks>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    changes: Res<WorldChanges>,
    rebuild: Res<super::follow::RebuildBudget>,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::sync_buildings");
    use citysim_sim::changes::Kind;
    spawned
        .dirty
        .mark(&changes, &[Kind::Buildings, Kind::Roads], BCHUNK_M, BREACH_M);
    let key = (sim.key(sim.world.versions.buildings), sim.key(sim.world.versions.roads));
    if spawned.key == Some(key) && !spawned.filling && spawned.dirty.is_empty() {
        return;
    }
    let share = rebuild.share();
    let eye = cams
        .single()
        .map_or(Vec2::ZERO, |t| Vec2::new(t.translation().x, t.translation().z));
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
    // Only buildings in chunks a change reached are looked at again (all
    // of them for a new world or a change the log could not place).
    let full = reloaded || fresh || sp.dirty.all;
    let chunk = |b: &Building| chunk_of(lot_of(b).c, BCHUNK_M);
    // Each building's fit changes only with the roads or its own lot: the
    // fits near roads that changed are dropped (those of the chunks the
    // changes reached; every one for a new world).
    if sp.edges_key != edges.key {
        sp.edges_key = edges.key;
        let stale = |b: &Building| {
            let lot = lot_of(b);
            let r = Vec2::splat(lot.half.length() + FIT_REACH_M);
            !edges.unchanged_in(lot.c - r, lot.c + r)
        };
        if full {
            sp.insets.retain(|id, _| buildings.get(*id).is_some_and(|b| !stale(b)));
        } else {
            for c in sp.dirty.chunks() {
                for id in sp.in_chunk.get(&c).into_iter().flatten() {
                    if buildings.get(*id).is_none_or(stale) {
                        sp.insets.remove(id);
                    }
                }
            }
        }
    }
    // This frame's chunks: as many as the rebuild budget's share allows
    // (by the time a chunk took so far, and by the time their buildings'
    // fits take now, worked out chunk by chunk), nearest the camera first;
    // the rest wait for the next frames.
    let mut dirty = DirtyChunks::default();
    let mut done_chunks = 0usize;
    if full {
        dirty = std::mem::take(&mut sp.dirty);
    } else {
        let mut order: Vec<IVec2> = sp.dirty.chunks().collect();
        let centre = |c: IVec2| (c.as_vec2() + 0.5) * BCHUNK_M;
        order.sort_by(|a, b| {
            centre(*a)
                .distance_squared(eye)
                .total_cmp(&centre(*b).distance_squared(eye))
                .then((a.x, a.y).cmp(&(b.x, b.y)))
        });
        let room = (super::follow::REBUILD_MS - rebuild.used_ms()).max(0.0);
        // (A first estimate errs on the slow side; a frame takes at most a
        // few chunks whatever the estimate says.)
        let per = if sp.ms_per_chunk > 0.0 { sp.ms_per_chunk } else { 1.0 };
        let unlimited = rebuild.unlimited();
        let n = if unlimited {
            usize::MAX
        } else {
            ((room / per.max(0.05)) as usize)
                .min(MAX_CHUNKS_PER_FRAME)
                .max(usize::from(share.may_start(0)))
        };
        let t0 = std::time::Instant::now();
        for c in order.into_iter().take(n) {
            if done_chunks > 0 && !unlimited && t0.elapsed().as_secs_f64() * 1000.0 > room {
                break;
            }
            sp.dirty.clear(c);
            dirty.insert(c);
            done_chunks += 1;
            // The fits of the chunk's buildings, now (the costly part after
            // a road edit through a dense district).
            let lo = c.as_vec2() * BCHUNK_M;
            let mut ids: Vec<BuildingId> = sp.in_chunk.get(&c).into_iter().flatten().copied().collect();
            ids.extend(citysim_sim::zoning::buildings_in_box(
                world,
                lo.into(),
                (lo + BCHUNK_M).into(),
            ));
            for id in ids {
                let Some(b) = buildings.get(id) else { continue };
                if chunk(b) != c {
                    continue;
                }
                let pose = pose_key(b);
                if sp.insets.get(&id).is_some_and(|(k, _)| *k == pose) {
                    continue;
                }
                let i = fit_building(world, b, &edges);
                sp.insets.insert(id, (pose, i));
            }
        }
    }
    let near = |b: &Building| full || dirty.contains(chunk(b));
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
    let at = &mut sp.at;
    let in_chunk = &mut sp.in_chunk;
    let mut gone: Vec<BuildingId> = Vec::new();
    // Out of reach of every change: as it was (only the spawned buildings
    // of this frame's chunks are looked at).
    let looked: Vec<BuildingId> = if full {
        sp.entities.keys().copied().collect()
    } else {
        let mut v: Vec<BuildingId> = dirty
            .chunks()
            .flat_map(|c| in_chunk.get(&c).into_iter().flatten().copied())
            .collect();
        // (Spawned before the chunk index: looked at once.)
        v.extend(sp.entities.keys().filter(|id| !at.contains_key(*id)).copied());
        v.sort();
        v.dedup();
        v
    };
    for id in looked {
        let Some((e, k, f, i)) = sp.entities.get(&id).copied() else {
            continue;
        };
        let id = &id;
        touched.push(*id);
        let keep = buildings
            .get(*id)
            .is_some_and(|b| !reloaded && model_key(world, b) == k && pose_key(b) == f && inset_of(*id, b) == i);
        if !buildings.contains_key(*id) {
            gone.push(*id);
        }
        if !keep
            && !reloaded
            && let Some(b) = buildings.get(*id)
            && rebuild_shows_site(k, model_key(world, b))
        {
            rebuilt.push(*id);
        }
        if !keep {
            commands.entity(e).remove::<Growing>().insert(Shrinking { start: now });
            index.0.remove(id);
            if let Some(c) = at.remove(id)
                && let Some(set) = in_chunk.get_mut(&c)
            {
                set.remove(id);
                if set.is_empty() {
                    in_chunk.remove(&c);
                }
            }
            sp.entities.remove(id);
        }
    }
    for id in rebuilt {
        sp.rebuilt.insert(id, tick);
    }
    sp.rebuilt
        .retain(|id, t| buildings.contains_key(*id) && tick.saturating_sub(*t) < SITE_TICKS && !reloaded);
    // (The chunk index of every building near a change follows here.)
    if full {
        *by_chunk = BuildingChunks::default();
    }
    for &id in &gone {
        by_chunk.forget(id);
    }
    let mut missing: Vec<(BuildingId, &Building)> = Vec::new();
    // The buildings of this frame's chunks (every building for a new world):
    // through the simulation's spatial index, in id order.
    let candidates: Vec<BuildingId> = if full {
        buildings.keys().collect()
    } else {
        let mut v: Vec<BuildingId> = dirty
            .chunks()
            .flat_map(|c| {
                let lo = c.as_vec2() * BCHUNK_M;
                citysim_sim::zoning::buildings_in_box(world, lo.into(), (lo + BCHUNK_M).into())
            })
            .collect();
        v.sort();
        v.dedup();
        v
    };
    for id in candidates {
        let Some(b) = buildings.get(id) else { continue };
        if !near(b) {
            continue;
        }
        by_chunk.place(id, chunk(b));
        if !sp.entities.contains_key(&id) {
            missing.push((id, b));
        }
    }
    if fresh {
        let eye = cams
            .single()
            .map_or(Vec2::ZERO, |t| Vec2::new(t.translation().x, t.translation().z));
        missing.sort_by(|a, b| {
            let d = |b: &Building| Vec2::from(b.center()).distance_squared(eye);
            d(a.1).total_cmp(&d(b.1))
        });
        if missing.len() <= FILL_PER_FRAME {
            sp.filling = false;
        }
        missing.truncate(FILL_PER_FRAME);
    }
    if !fresh && !full {
        // New models are the costly part: at most `NEW_MODELS_PER_FRAME` not
        // made yet a frame, nearest the camera first; the buildings needing
        // more wait in their chunks for the next frames.
        missing.sort_by(|a, b| {
            let d = |b: &Building| Vec2::from(b.center()).distance_squared(eye);
            d(a.1).total_cmp(&d(b.1)).then(a.0.cmp(&b.0))
        });
        let mut new_keys: Vec<ModelKey> = Vec::new();
        let mut later: Vec<IVec2> = Vec::new();
        missing.retain(|(_, b)| {
            let mk = model_key(world, b);
            if models.has(mk) || new_keys.contains(&mk) {
                return true;
            }
            if new_keys.len() < NEW_MODELS_PER_FRAME {
                new_keys.push(mk);
                return true;
            }
            later.push(chunk(b));
            false
        });
        for c in later {
            sp.dirty.insert(c);
        }
    }
    touched.extend(missing.iter().map(|(id, _)| *id));
    for (id, b) in &missing {
        let c = chunk(b);
        if let Some(old) = sp.at.insert(*id, c)
            && old != c
            && let Some(set) = sp.in_chunk.get_mut(&old)
        {
            set.remove(id);
        }
        sp.in_chunk.entry(c).or_default().insert(*id);
    }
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
            index.0.insert(id, (ec.id(), mk, model_tf));
            sp.entities.insert(id, (ec.id(), mk, pose_key(b), inset));
            continue;
        }
        let handles = models.get(mk, &mut meshes);
        let mut ec = commands.spawn((BuildingVisual, Visibility::default()));
        ec.with_children(|p| spawn_models(p, model_tf, mk, &handles, &mats));
        if young {
            ec.insert((tf.with_scale(Vec3::new(0.9, 0.01, 0.9)), Growing { start: now }));
        } else {
            ec.insert(tf);
        }
        index.0.insert(id, (ec.id(), mk, model_tf));
        sp.entities.insert(id, (ec.id(), mk, pose_key(b), inset));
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
        mouths.reset();
        doors.doors.clear();
        doors.version += 1;
        sp.entities.keys().copied().collect()
    } else {
        touched
    };
    // Only the marks that changed move in the published sets.
    let mut doors_changed = false;
    for id in ids {
        let Some(((_, key, _, inset), b)) = sp.entities.get(&id).zip(buildings.get(id)) else {
            if let Some((d, m)) = sp.marks.remove(&id) {
                for p in m {
                    mouths.remove(p);
                }
                doors_changed |= !d.is_empty() && doors.doors.remove(&id).is_some();
            }
            continue;
        };
        let lot = lot_of(b);
        let ds: Vec<Vec2> = models
            .doors(*key)
            .iter()
            .map(|d| {
                lot.world(Vec2::new(
                    inset.shift.x + d.x * inset.scale.x,
                    inset.shift.y + d.y * inset.scale.z,
                ))
            })
            .collect();
        let ms: Vec<Vec2> = models
            .driveways(*key)
            .iter()
            .map(|&(x0, x1)| {
                let x = (x0 + x1) * 0.5;
                lot.world(Vec2::new(
                    inset.shift.x + x * inset.scale.x,
                    inset.shift.y + lot.half.y * inset.scale.z,
                ))
            })
            .collect();
        let old = sp.marks.get(&id);
        if old.is_some_and(|o| o.0 == ds && o.1 == ms) {
            continue;
        }
        if old.is_none_or(|o| o.1 != ms) {
            for &p in old.map(|o| o.1.as_slice()).unwrap_or(&[]) {
                mouths.remove(p);
            }
            for &p in &ms {
                mouths.add(p);
            }
        }
        if old.is_none_or(|o| o.0 != ds) {
            doors_changed = true;
            if ds.is_empty() {
                doors.doors.remove(&id);
            } else {
                doors.doors.insert(id, ds.clone());
            }
        }
        sp.marks.insert(id, (ds, ms));
    }
    mouths.publish();
    if doors_changed {
        doors.version += 1;
    }
    if done_chunks > 0 {
        let per = share.elapsed_ms() / done_chunks as f64;
        sp.ms_per_chunk = if sp.ms_per_chunk > 0.0 {
            sp.ms_per_chunk * 0.7 + per * 0.3
        } else {
            per
        };
    }
}

/// Move building sites on: foundations -> frame -> the finished building
/// (which then grows in).
#[allow(clippy::too_many_arguments)]
fn advance_sites(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Res<WorldMaterials>,
    mut models: ResMut<BuildingModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut sites: Query<(Entity, &mut Site, &mut Transform, &Children), Without<Shrinking>>,
) {
    let _t = crate::gfx::dev::systimes::time("buildings::advance_sites");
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
                let handles = models.get(site.key, &mut meshes);
                tf.scale = Vec3::new(0.9, 0.01, 0.9);
                commands
                    .entity(e)
                    .remove::<Site>()
                    .insert(Growing {
                        start: time.elapsed_secs(),
                    })
                    .with_children(|p| spawn_models(p, model_tf, site.key, &handles, &mats));
            }
        }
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

use super::city_material::TAG_SCORCHED;

/// `MeshTag` bit of a building's models: it has no power, so its windows, shop fronts, signs and lamps stay dark
/// at night (`city.wesl`).
pub const TAG_DARK: u32 = 2;

/// Buildings that go without power, and buildings a fire scorched (`civic.damaged`, and those burning now): their
/// models (middle, far and near, however often they are rebuilt) carry `TAG_DARK` and `TAG_SCORCHED`; the others
/// none. Only the buildings whose state changed, or whose entities are new, are touched.
#[allow(clippy::too_many_arguments)]
fn building_tags(
    mut commands: Commands,
    sim: Res<SimWorld>,
    entities: Res<BuildingEntities>,
    children: Query<&Children>,
    tags: Query<Option<&bevy::mesh::MeshTag>>,
    mut tagged: Local<HashMap<BuildingId, (Entity, u32)>>,
    mut last: Local<Option<(u64, u64, u64)>>,
    mut frames: Local<u32>,
) {
    let w = &sim.world;
    let key = (sim.generation, w.services.version, w.services.civic.version);
    // (Every few frames anyway: near models come and go with the camera.)
    *frames += 1;
    if *last == Some(key) && !entities.is_changed() && !frames.is_multiple_of(20) {
        return;
    }
    *last = Some(key);
    let mut now: HashMap<BuildingId, (Entity, u32)> = HashMap::new();
    let mut add = |id: BuildingId, bit: u32| {
        if let Some(&(e, _, _)) = entities.0.get(&id) {
            now.entry(id).or_insert((e, 0)).1 |= bit;
        }
    };
    for id in w.services.short_of(citysim_sim::Service::Power) {
        add(id, TAG_DARK);
    }
    for &id in w.services.civic.damaged.keys() {
        add(id, TAG_SCORCHED);
    }
    for (_, call) in citysim_sim::services::calls(w) {
        if call.kind == citysim_sim::services::IncidentKind::Fire {
            add(call.building, TAG_SCORCHED);
        }
    }
    let set = |commands: &mut Commands, root: Entity, want: u32| {
        let Ok(kids) = children.get(root) else { return };
        for k in kids.iter() {
            let has = tags.get(k).ok().flatten().map_or(0, |t| t.value);
            if has != want {
                commands.entity(k).insert(bevy::mesh::MeshTag::new(want));
            }
        }
    };
    for (id, &(e, _)) in tagged.iter() {
        if now.get(id).map(|n| n.0) != Some(e) {
            set(&mut commands, e, 0);
        }
    }
    for &(e, bits) in now.values() {
        set(&mut commands, e, bits);
    }
    *tagged = now;
}

/// How often the brown-out grid may be worked out again, seconds (it walks every building when some go without).
const BROWNOUT_EVERY_S: f32 = 2.0;

/// The street lamps' and lit signs' brown-out (`city_material::BrownoutGrid`): a cell is dark when at least half the
/// buildings within a cell of it go without power. Worked out again when the sharing-out changes (at most every
/// `BROWNOUT_EVERY_S`); with nobody short of power, nothing is walked.
fn brownout_grid(
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mut grid: ResMut<super::city_material::BrownoutGrid>,
    mut last: Local<Option<(u64, u64, f32)>>,
) {
    use super::city_material::{BROWNOUT_CELL_M, BROWNOUT_N, BrownoutGrid};
    let w = &sim.world;
    let now = time.elapsed_secs();
    let key = (sim.generation, w.services.version);
    if let Some((g, v, at)) = *last
        && ((g, v) == key || (g == key.0 && now - at < BROWNOUT_EVERY_S))
    {
        return;
    }
    *last = Some((key.0, key.1, now));
    let n = BROWNOUT_N as i32;
    let cell = |p: [f32; 2]| {
        let c = (Vec2::from(p) / BROWNOUT_CELL_M).floor().as_ivec2();
        (c.x >= 0 && c.y >= 0 && c.x < n && c.y < n).then_some(c)
    };
    let mut short = vec![0u16; BROWNOUT_N * BROWNOUT_N];
    let mut any = false;
    for id in w.services.short_of(citysim_sim::Service::Power) {
        if let Some(c) = w.buildings.get(id).and_then(|b| cell(b.center())) {
            short[(c.y * n + c.x) as usize] += 1;
            any = true;
        }
    }
    let mut next = BrownoutGrid::default();
    if any {
        let mut all = vec![0u16; BROWNOUT_N * BROWNOUT_N];
        for (_, b) in w.buildings.iter() {
            if let Some(c) = cell(b.center()) {
                all[(c.y * n + c.x) as usize] += 1;
            }
        }
        for y in 0..n {
            for x in 0..n {
                let (mut s, mut a) = (0u32, 0u32);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (cx, cy) = (x + dx, y + dy);
                        if cx >= 0 && cy >= 0 && cx < n && cy < n {
                            let k = (cy * n + cx) as usize;
                            s += short[k] as u32;
                            a += all[k] as u32;
                        }
                    }
                }
                if s > 0 && s * 2 >= a {
                    next.0[(y * n + x) as usize] = 1.0;
                }
            }
        }
    }
    if *grid != next {
        *grid = next;
    }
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

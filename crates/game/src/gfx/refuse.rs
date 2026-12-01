//! What the refuse service leaves on the map (`citysim_sim::services::waste`):
//! * refuse lorries standing off the road between legs (`waste::rounds`, those with `at`): at the kerb of the street
//!   they empty (the stop's street, as the sim's `at` is its middle), or on the tip's forecourt while they unload,
//!   amber beacons turning (`TAG_SIREN`); their models are the moving lorry's (`vehicles::VehicleModels`), levels of
//!   detail by distance. The list is read again when `waste.version` moves and four times a second;
//! * a landfill's mound (`building_waste::landfill_mound`): one mesh per landfill, a child of its building, rebuilt
//!   when its fill (`waste::fill_share`) moves a step (of 40), looked at when `waste.version` moves (at most once a
//!   second) and every few seconds;
//! * bins at every building's front, on the pavement at the lot's edge (wheelie bins for houses, big containers for
//!   flats, shops and works, lids in the German colours), and bags of refuse piling up beside them once refuse has
//!   waited more than `balance::WASTE_OVERDUE_DAYS` (`waste::days_waiting`), more the longer it waits. One mesh per
//!   128 m chunk: the buildings of the chunks an edit touched are found again (`follow::DirtyChunks`, the change
//!   log), and the chunks are swept for their piles when `waste.version` moves (at most every two seconds) and every
//!   15 s, a chunk redrawn only when its piles changed, within `SWEEP_MS` a frame. Drawn up to a few hundred metres.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{Hash, Hasher};

use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use citysim_sim::changes::Kind;
use citysim_sim::services::waste::{self, RoundStage};
use citysim_sim::services::{self, Facility};
use citysim_sim::{Building, BuildingId, CELL_SIZE, Facing, LatticeId, World, balance};

use super::budget::FrameBudget;
use super::building_gen::Rect;
use super::buildings::{BuildingEntities, BuildingsSync, lot_of};
use super::city_material::TAG_SIREN;
use super::follow::{self, DirtyChunks, WorldChanges};
use super::mesh_util::MeshBuilder;
use super::noise::{Stream, hash};
use super::palette::shade;
use super::props::blob;
use super::road_geom::ROAD_Y;
use super::scene::{QualityApplied, WorldMaterials, drawn_quality};
use super::vehicles::{VModel, VehicleModels, level_for, near_distance};
use crate::shared::{GameSet, GraphicsQuality, SceneReady, SimWorld, WorldCamera};

pub struct RefusePlugin;

impl Plugin for RefusePlugin {
    fn build(&self, app: &mut App) {
        follow::needed(app);
        app.add_systems(
            Update,
            (sync_lorries, sync_mounds, sync_bins)
                .in_set(GameSet::Render)
                .after(BuildingsSync),
        );
    }
}

// ------------------------------------------------------------------------------------------------ lorries

/// How often the lorries standing are looked up again anyway, seconds.
const LORRIES_EVERY_S: f32 = 0.25;

/// A refuse lorry standing at a stop or a tip.
#[derive(Component)]
struct StandingLorry {
    meshes: [Handle<Mesh>; 3],
    lod: usize,
}

/// Where the lorry of round `r` stands (sim metres) and which way it faces, if it is off the road: at the kerb in
/// the middle of the street it empties, or on the tip's forecourt (none while it unloads out of town).
pub(super) fn standing_pose(world: &World, r: &waste::RoundView) -> Option<(Vec2, Vec2)> {
    r.at?;
    match r.stage {
        RoundStage::Collecting { stop, .. } => {
            let round = world.services.waste.rounds.get(&r.round)?;
            let s = world.roads.segments.get(*round.stops.get(stop as usize)?)?;
            let pose = s.curve.pose_at(s.length * 0.5, s.kind.lane_offset_m(0) + 1.2);
            Some((Vec2::from(pose.pos), Vec2::from(pose.dir)))
        }
        RoundStage::Unloading { tip: Some(t), .. } => {
            let b = world.buildings.get(t)?;
            let f = Vec2::from(b.front_dir());
            let p = Vec2::from(services::drive_point(b));
            let len = citysim_sim::VehicleClass::RefuseLorry.dims()[0];
            Some(match b.placed.map(|x| x.facility) {
                // Backed up to the tipping hall's doors.
                Some(Facility::Incinerator) => (p - f * (len * 0.5 - 1.6), f),
                // On the weighbridge.
                Some(Facility::Landfill) => (p - f * 8.5, -f),
                _ => (p - f * (len * 0.5 + 1.5), -f),
            })
        }
        _ => None,
    }
}

#[derive(Default)]
struct LorryState {
    key: Option<(u64, u64)>,
    since: f32,
    entities: HashMap<u32, Entity>,
}

#[allow(clippy::too_many_arguments)]
fn sync_lorries(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Option<Res<WorldMaterials>>,
    quality: (Option<Res<QualityApplied>>, Res<GraphicsQuality>),
    mut models: ResMut<VehicleModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut state: Local<LorryState>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut q: Query<(&mut StandingLorry, &Transform, &mut Mesh3d)>,
) {
    let Some(mats) = mats else { return };
    let world = &sim.world;
    let key = (sim.generation, world.services.waste.version);
    state.since += time.delta_secs();
    if state.key != Some(key) || state.since >= LORRIES_EVERY_S {
        state.key = Some(key);
        state.since = 0.0;
        let mut keep: HashMap<u32, Entity> = HashMap::new();
        for r in waste::rounds(world) {
            let Some((p, dir)) = standing_pose(world, &r) else {
                continue;
            };
            let tf = Transform::from_xyz(p.x, ROAD_Y, p.y).with_rotation(Quat::from_rotation_y(-dir.y.atan2(dir.x)));
            let e = match state.entities.remove(&r.round) {
                Some(e) if q.contains(e) => {
                    commands.entity(e).insert(tf);
                    e
                }
                _ => {
                    let handles = models.meshes_of(VModel::RefuseLorry, &mut meshes);
                    commands
                        .spawn((
                            Name::new("Refuse lorry at work"),
                            Mesh3d(handles[1].clone()),
                            StandingLorry {
                                meshes: handles,
                                lod: 1,
                            },
                            MeshMaterial3d(mats.lit.clone()),
                            MeshTag::new(TAG_SIREN),
                            tf,
                        ))
                        .id()
                }
            };
            keep.insert(r.round, e);
        }
        for (_, e) in state.entities.drain() {
            commands.entity(e).try_despawn();
        }
        state.entities = keep;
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

// ------------------------------------------------------------------------------------------------ landfill mounds

/// Steps of a landfill's fill drawn (a new mound every 2.5 %).
const FILL_STEPS: f32 = 40.0;
/// How often the mounds follow `waste.version` at most, and look anyway, seconds.
const MOUNDS_FOLLOW_S: f32 = 1.0;
const MOUNDS_EVERY_S: f32 = 5.0;

#[derive(Component)]
struct Mound;

#[derive(Default)]
struct MoundState {
    /// The world and buildings the landfills were found for.
    found: Option<(u64, u64)>,
    landfills: Vec<BuildingId>,
    version: Option<u64>,
    since: f32,
    /// Per landfill: its building's entity, the mound's, the fill step drawn.
    drawn: HashMap<BuildingId, (Entity, Entity, u32)>,
}

#[allow(clippy::too_many_arguments)]
fn sync_mounds(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Option<Res<WorldMaterials>>,
    index: Res<BuildingEntities>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut state: Local<MoundState>,
    mounds: Query<(), With<Mound>>,
) {
    let Some(mats) = mats else { return };
    let world = &sim.world;
    state.since += time.delta_secs();
    let found = (sim.generation, world.versions.buildings);
    let version = world.services.waste.version;
    let due = state.found != Some(found)
        || state.since >= MOUNDS_EVERY_S
        || (state.version != Some(version) && state.since >= MOUNDS_FOLLOW_S)
        || index.is_changed();
    if !due {
        return;
    }
    state.since = 0.0;
    state.version = Some(version);
    if state.found != Some(found) {
        state.found = Some(found);
        state.landfills = world
            .buildings
            .iter()
            .filter(|(_, b)| b.placed.is_some_and(|p| p.facility == Facility::Landfill))
            .map(|(id, _)| id)
            .collect();
    }
    let mut keep: HashMap<BuildingId, (Entity, Entity, u32)> = HashMap::new();
    for &id in &state.landfills {
        let (Some(b), Some(&(parent, _, model_tf))) = (world.buildings.get(id), index.0.get(&id)) else {
            continue;
        };
        let step = (waste::fill_share(world, id) * FILL_STEPS).round() as u32;
        if let Some(&(p, e, s)) = state.drawn.get(&id)
            && p == parent
            && s == step
            && mounds.contains(e)
        {
            keep.insert(id, (p, e, s));
            continue;
        }
        if let Some(&(p, e, _)) = state.drawn.get(&id)
            && p == parent
        {
            commands.entity(e).try_despawn();
        }
        let (w, d) = b.size();
        let (w, d) = (w as f32 * CELL_SIZE, d as f32 * CELL_SIZE);
        let lot = Rect {
            x0: -w * 0.5,
            x1: w * 0.5,
            z0: -d * 0.5,
            z1: d * 0.5,
        };
        let m = super::building_waste::landfill_mound(lot, step as f32 / FILL_STEPS, b.seed);
        let e = commands
            .spawn((
                Name::new("Landfill mound"),
                Mound,
                Mesh3d(meshes.add(m.build())),
                MeshMaterial3d(mats.lit.clone()),
                model_tf,
                ChildOf(parent),
            ))
            .id();
        keep.insert(id, (parent, e, step));
    }
    // Gone landfills: their mounds go with their buildings' entities; any left over go now.
    for (id, (p, e, _)) in state.drawn.drain() {
        if !keep.contains_key(&id) && index.0.get(&id).is_some_and(|x| x.0 == p) {
            commands.entity(e).try_despawn();
        }
    }
    state.drawn = keep;
}

// ------------------------------------------------------------------------------------------------ bins and piles

/// Chunks of the bins, metres; how far they are drawn (from the chunk's middle, faded over the band).
const BIN_CHUNK_M: f32 = 128.0;
const BIN_RANGE_M: (f32, f32) = (300.0, 340.0);
/// Milliseconds a frame the sweep may take (at least one chunk a frame).
const SWEEP_MS: f64 = 0.6;
/// How often a sweep follows `waste.version` at most, and runs anyway (piles grow with time), seconds.
const SWEEP_FOLLOW_S: f32 = 2.0;
const SWEEP_EVERY_S: f32 = 15.0;

/// A building's bins: where the row starts (on the pavement at the lot's front), its direction along the front and
/// out to the road, how many and how big, and room for them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    id: BuildingId,
    start: Vec2,
    along: Vec2,
    out: Vec2,
    room: f32,
    bins: u8,
    big: bool,
    seed: u32,
}

#[derive(Default)]
struct BinChunk {
    spots: Vec<Spot>,
    /// The piles drawn (a hash of every spot's stage); `None`: never drawn.
    sig: Option<u64>,
    entity: Option<Entity>,
}

/// The zoning's blocks by lattice and the side they front (to find the street before a building).
type BlockIndex = HashMap<(LatticeId, Facing), Vec<usize>>;

#[derive(Default)]
struct BinState {
    generation: Option<u64>,
    /// The blocks, and the world, roads and zoning they were indexed for.
    blocks: BlockIndex,
    blocks_key: Option<(u64, u64, u64)>,
    dirty: DirtyChunks,
    chunks: BTreeMap<(i32, i32), BinChunk>,
    queue: VecDeque<(i32, i32)>,
    version: Option<u64>,
    since: f32,
}

/// The bins of building `b`, if it has any (the player's buildings have their own yards).
fn spot_of(world: &World, blocks: &BlockIndex, id: BuildingId, b: &Building) -> Option<Spot> {
    if b.is_placed() || b.uses.is_empty() {
        return None;
    }
    // On the footway, beyond a cycle track along the lot (`road_geom::Style::cycle`) if the street has one.
    let front = citysim_sim::lots::front_cells(&b.footprint, b.facing);
    let cycle = blocks
        .get(&(b.footprint.lattice, b.facing))
        .into_iter()
        .flatten()
        .filter_map(|&k| world.zoning.blocks.get(k))
        .find(|blk| front.iter().any(|&c| blk.contains(c)))
        .and_then(|blk| world.roads.segments.get(blk.segment))
        .map_or(0.0, |s| super::road_geom::style(s.kind).cycle);
    let lot = lot_of(b);
    let along = Vec2::new(-lot.f.y, lot.f.x);
    let (homes, jobs) = (b.uses.homes(), b.uses.jobs());
    let big = homes > 4 || jobs > 6;
    let seed = hash(b.seed ^ 0xB1B5_0001);
    let bins = if big {
        (1 + (homes + jobs) / 14).min(4) as u8
    } else {
        2 + u8::from(seed.is_multiple_of(3))
    };
    let room = (lot.half.x * 2.0 - 1.2).max(0.8);
    // Near one end of the front, so the door and the drive stay clear.
    let side = if seed & 0x10 == 0 { -1.0 } else { 1.0 };
    let start = lot.c + lot.f * (lot.half.y + cycle + 0.55) + along * side * (lot.half.x - 0.6);
    Some(Spot {
        id,
        start,
        along: along * -side,
        out: lot.f,
        room,
        bins,
        big,
        seed,
    })
}

/// How far refuse waiting `days` has piled up: 0 (none beside the bins) to 4.
fn pile_stage(days: f32) -> u8 {
    let over = days - balance::WASTE_OVERDUE_DAYS;
    if over <= 0.0 {
        return 0;
    }
    let span = (balance::WASTE_PILE_CAP_DAYS - balance::WASTE_OVERDUE_DAYS).max(0.5);
    (1.0 + over / span * 4.0).floor().clamp(1.0, 4.0) as u8
}

/// Lids of the bins in turn: residual (anthracite), paper (blue), organic (brown), packaging (yellow).
const LIDS: [Color; 4] = [
    Color::srgb(0.20, 0.21, 0.22),
    Color::srgb(0.18, 0.40, 0.70),
    Color::srgb(0.42, 0.29, 0.18),
    Color::srgb(0.85, 0.72, 0.18),
];
const BIN_BODY: Color = Color::srgb(0.23, 0.25, 0.27);
/// Bags: black and grey sacks, yellow packaging sacks, now and then a blue or white one; cardboard.
const BAGS: [Color; 7] = [
    Color::srgb(0.10, 0.10, 0.11),
    Color::srgb(0.13, 0.13, 0.14),
    Color::srgb(0.30, 0.31, 0.32),
    Color::srgb(0.88, 0.78, 0.22),
    Color::srgb(0.90, 0.80, 0.25),
    Color::srgb(0.32, 0.45, 0.70),
    Color::srgb(0.86, 0.86, 0.83),
];
const CARDBOARD: Color = Color::srgb(0.66, 0.53, 0.36);

/// A building's bins, and its pile at `stage`, into `m` (relative to `origin`).
fn draw_spot(m: &mut MeshBuilder, s: &Spot, stage: u8, origin: Vec2) {
    let mut rng = Stream::new(s.seed);
    let (w, d, h) = if s.big { (1.3, 1.05, 1.3) } else { (0.6, 0.72, 1.05) };
    let gap = 0.12;
    let at = |a: f32, o: f32| s.start - origin + s.along * a + s.out * o;
    let yaw = (-s.out.y).atan2(s.out.x);
    let first = rng.below(4) as usize;
    let mut used = 0.0;
    for k in 0..s.bins {
        if used + w > s.room {
            break;
        }
        let c = at(used + w * 0.5, 0.0);
        let lid = LIDS[if k == 0 { 0 } else { (first + k as usize) % 4 }];
        // The body (its top in the lid's colour), the lid's lip over the front.
        m.box_yaw(Vec3::new(c.x, 0.0, c.y), Vec3::new(d, h, w), yaw, BIN_BODY, lid);
        let f = at(used + w * 0.5, d * 0.5 + 0.04);
        m.box_yaw(
            Vec3::new(f.x, h - 0.12, f.y),
            Vec3::new(0.08, 0.12, w * 0.96),
            yaw,
            shade(lid, 0.85),
            lid,
        );
        used += w + gap;
    }
    if stage == 0 {
        return;
    }
    // Bags beside the bins, two deep, a second layer from stage 3; cardboard from stage 2; on the bins at 4.
    let per = if s.big { 6 } else { 3 };
    let n = (stage as usize * per).min(24);
    let start = used + 0.1;
    for k in 0..n {
        let (col, row, layer) = ((k / 2) % 6, k % 2, k / 12);
        let a = start + col as f32 * 0.5 + rng.range(-0.08, 0.08) + layer as f32 * 0.25;
        let o = -0.25 + row as f32 * 0.5 + rng.range(-0.06, 0.06);
        let p = at(a, o);
        let r = rng.range(0.3, 0.38);
        let bag = BAGS[rng.below(BAGS.len() as u32) as usize];
        let y = r * 0.8 + layer as f32 * 0.45;
        blob(
            m,
            Vec3::new(p.x, y, p.y),
            Vec3::new(r, r * 0.8, r * 0.9),
            bag,
            rng.range(0.0, 3.0),
        );
    }
    if stage >= 2 {
        for k in 0..(stage as usize - 1) {
            let p = at(start + 0.3 + k as f32 * 0.7, 0.75);
            let s3 = Vec3::new(rng.range(0.4, 0.7), rng.range(0.25, 0.5), rng.range(0.4, 0.6));
            m.box_yaw(
                Vec3::new(p.x, 0.0, p.y),
                s3,
                yaw + rng.range(-0.4, 0.4),
                CARDBOARD,
                shade(CARDBOARD, 1.1),
            );
        }
    }
    if stage >= 4 {
        let mut a = w * 0.5;
        while a < used {
            let p = at(a, rng.range(-0.1, 0.1));
            let r = rng.range(0.28, 0.34);
            let bag = BAGS[rng.below(3) as usize];
            blob(
                m,
                Vec3::new(p.x, h + r * 0.5, p.y),
                Vec3::new(r, r * 0.8, r * 0.9),
                bag,
                0.0,
            );
            a += w + gap;
        }
    }
}

fn chunk_key(p: Vec2) -> (i32, i32) {
    ((p.x / BIN_CHUNK_M).floor() as i32, (p.y / BIN_CHUNK_M).floor() as i32)
}

#[allow(clippy::too_many_arguments)]
fn sync_bins(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mats: Option<Res<WorldMaterials>>,
    changes: Res<WorldChanges>,
    ready: Option<Res<SceneReady>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut state: Local<BinState>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
) {
    let Some(mats) = mats else { return };
    let world = &sim.world;
    let st = &mut *state;
    if st.generation != Some(sim.generation) {
        st.generation = Some(sim.generation);
        for (_, c) in std::mem::take(&mut st.chunks) {
            if let Some(e) = c.entity {
                commands.entity(e).try_despawn();
            }
        }
        st.queue.clear();
        st.dirty.all = true;
        st.version = None;
    }
    st.dirty
        .mark(&changes, &[Kind::Buildings, Kind::Roads], BIN_CHUNK_M, 4.0);
    // The buildings of the chunks changes reached, found again.
    if !st.dirty.is_empty() {
        let bk = (sim.generation, world.versions.roads, world.versions.grid);
        if st.blocks_key != Some(bk) {
            st.blocks_key = Some(bk);
            st.blocks.clear();
            for (k, blk) in world.zoning.blocks.iter().enumerate() {
                st.blocks.entry((blk.lattice, blk.front)).or_default().push(k);
            }
        }
        let dirty = std::mem::take(&mut st.dirty);
        let mut found: BTreeMap<(i32, i32), Vec<Spot>> = BTreeMap::new();
        for (id, b) in world.buildings.iter() {
            let k = chunk_key(lot_of(b).c);
            if !dirty.contains(IVec2::new(k.0, k.1)) {
                continue;
            }
            if let Some(s) = spot_of(world, &st.blocks, id, b) {
                found.entry(k).or_default().push(s);
            }
        }
        let marked: Vec<(i32, i32)> = if dirty.all {
            // Nearest the camera first.
            let eye = cams
                .single()
                .map_or(Vec2::ZERO, |t| Vec2::new(t.translation().x, t.translation().z));
            let mut v: Vec<(i32, i32)> = st.chunks.keys().copied().chain(found.keys().copied()).collect();
            let d = |k: &(i32, i32)| {
                Vec2::new((k.0 as f32 + 0.5) * BIN_CHUNK_M, (k.1 as f32 + 0.5) * BIN_CHUNK_M).distance_squared(eye)
            };
            v.sort_by(|a, b| d(b).total_cmp(&d(a)));
            v
        } else {
            dirty.chunks().map(|c| (c.x, c.y)).collect()
        };
        for k in marked {
            let spots = found.remove(&k).unwrap_or_default();
            let c = st.chunks.entry(k).or_default();
            if c.spots != spots {
                c.spots = spots;
                c.sig = None;
                st.queue.push_front(k);
            }
        }
    }
    // A sweep for the piles.
    st.since += time.delta_secs();
    let version = world.services.waste.version;
    if (st.version != Some(version) && st.since >= SWEEP_FOLLOW_S) || st.since >= SWEEP_EVERY_S {
        st.version = Some(version);
        st.since = 0.0;
        let all: Vec<(i32, i32)> = st.chunks.keys().copied().collect();
        st.queue.extend(all);
    }
    // (All at once while the scene loads.)
    let budget = FrameBudget::start(SWEEP_MS);
    let budget = if ready.is_some_and(|r| r.0) {
        budget
    } else {
        budget.unlimited()
    };
    let mut done = 0;
    while let Some(k) = st.queue.pop_front() {
        if done > 0 && budget.spent() {
            st.queue.push_front(k);
            break;
        }
        done += 1;
        let Some(c) = st.chunks.get_mut(&k) else { continue };
        if c.spots.is_empty() {
            if let Some(e) = c.entity {
                commands.entity(e).try_despawn();
            }
            st.chunks.remove(&k);
            continue;
        }
        let stages: Vec<u8> = c
            .spots
            .iter()
            .map(|s| pile_stage(waste::days_waiting(world, s.id)))
            .collect();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        stages.hash(&mut h);
        c.spots.len().hash(&mut h);
        let sig = h.finish();
        if c.sig == Some(sig) {
            continue;
        }
        c.sig = Some(sig);
        let origin = Vec2::new((k.0 as f32 + 0.5) * BIN_CHUNK_M, (k.1 as f32 + 0.5) * BIN_CHUNK_M);
        let mut m = MeshBuilder::with_ground_ao(0.3);
        for (s, &stage) in c.spots.iter().zip(&stages) {
            draw_spot(&mut m, s, stage, origin);
        }
        match (c.entity, m.is_empty()) {
            (Some(e), true) => {
                // (Never remove a `Mesh3d` to hide: see cursor.rs.)
                commands.entity(e).insert(Visibility::Hidden);
            }
            (Some(e), false) => {
                commands
                    .entity(e)
                    .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
            }
            (None, true) => {}
            (None, false) => {
                let e = commands
                    .spawn((
                        Name::new("Bins"),
                        Mesh3d(meshes.add(m.build())),
                        MeshMaterial3d(mats.lit.clone()),
                        Transform::from_xyz(origin.x, 0.0, origin.y),
                        Visibility::Inherited,
                        VisibilityRange {
                            start_margin: 0.0..0.0,
                            end_margin: BIN_RANGE_M.0..BIN_RANGE_M.1,
                            use_aabb: false,
                        },
                        NotShadowCaster,
                    ))
                    .id();
                c.entity = Some(e);
            }
        }
    }
}

/// The model sheet's mound: a landfill of half size `hw` x `hd` filled to `fill`.
pub(crate) fn sheet_mound(hw: f32, hd: f32, fill: f32) -> MeshBuilder {
    let lot = Rect {
        x0: -hw,
        x1: hw,
        z0: -hd,
        z1: hd,
    };
    super::building_waste::landfill_mound(lot, fill, 11)
}

/// The model sheet's bins and piles: houses' and flats' bins at every stage, side by side along `+x`, fronts
/// towards `+z`.
pub(crate) fn sheet_piles() -> MeshBuilder {
    let mut m = MeshBuilder::with_ground_ao(0.3);
    let mut x = 0.0;
    for big in [false, true] {
        for stage in 0..=4 {
            let s = Spot {
                id: BuildingId::default(),
                start: Vec2::new(x, 0.0),
                along: Vec2::X,
                out: Vec2::Y,
                room: 8.0,
                bins: if big { 3 } else { 2 },
                big,
                seed: 3 + stage as u32,
            };
            draw_spot(&mut m, &s, stage, Vec2::ZERO);
            x += 9.0;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piles_start_after_the_overdue_days_and_grow_to_the_cap() {
        assert_eq!(pile_stage(0.0), 0);
        assert_eq!(pile_stage(balance::WASTE_OVERDUE_DAYS), 0);
        assert_eq!(pile_stage(balance::WASTE_OVERDUE_DAYS + 0.01), 1);
        assert_eq!(pile_stage(balance::WASTE_PILE_CAP_DAYS), 4);
        let mut last = 0;
        for k in 0..=60 {
            let s = pile_stage(k as f32 * 0.1);
            assert!(s >= last);
            last = s;
        }
    }

    /// Bins and bags stay on the pavement just before the lot and within its width.
    #[test]
    fn bins_and_piles_stand_before_their_lot() {
        let s = Spot {
            id: BuildingId::default(),
            start: Vec2::new(-5.4, 4.55),
            along: Vec2::X,
            out: Vec2::Y,
            room: 10.8,
            bins: 3,
            big: false,
            seed: 7,
        };
        for big in [false, true] {
            for stage in 0..=4 {
                let mut m = MeshBuilder::new();
                draw_spot(&mut m, &Spot { big, ..s }, stage, Vec2::ZERO);
                assert!(!m.is_empty());
                for p in &m.pos {
                    assert!(p[0] > -6.0 && p[0] < 6.0, "{big} {stage} {p:?}");
                    // (sim y is world z.)
                    assert!(p[2] > 3.6 && p[2] < 6.2, "{big} {stage} {p:?}");
                    assert!(p[1] >= -0.01 && p[1] < 2.2, "{big} {stage} {p:?}");
                }
            }
        }
    }
}

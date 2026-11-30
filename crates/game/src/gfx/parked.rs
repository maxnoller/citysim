//! Parked cars: every household car that stands on a parking space (`citysim_sim::parking::parked`), at the kerb or on
//! a lot, drawn as the same model the car drives as (`vehicles::car_for` of the car's own seed and the class it gives,
//! `traffic::private_car`), lights off.
//!
//! Cheap for thousands. Near the camera (chunks of `CHUNK_M` within `BAND`) each car is two entities sharing the
//! models' meshes (the renderer batches them), the middle model and the distant one cross-faded by `VisibilityRange`.
//! Beyond, where every car shows its distant model anyway, a chunk's cars are one merged mesh of their distant models
//! (`merged`), cut off with the chunk beyond `CUT_OFF_M` of its centre. Only cars whose place changed are touched, and
//! only when the sim says a car parked or left (`world.parking.version`); a merged chunk is redone when one of its cars
//! came or went, a few a frame (`MERGE_MS`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use citysim_sim::parking::{self, CarKey};

use super::building_gen::Lod;
use super::merged::{Band, chunk_centre};
use super::mesh_util::{MeshBuilder, add_gpu};
use super::road_geom::{ROAD_Y, chunk_of};
use super::scene::WorldMaterials;
use super::vehicles::{VModel, car_for};
use crate::shared::{GameSet, SimWorld, WorldCamera};

/// Where the middle model gives way to the distant one, and the distance beyond which parked cars are not drawn
/// (metres, with the fade margins).
const MID_TO_FAR: (f32, f32) = (220.0, 250.0);
const CUT_OFF_M: (f32, f32) = (620.0, 680.0);

/// Chunks of parked cars, metres.
const CHUNK_M: f32 = 64.0;
/// Where parked cars are entities: chunks within `enter` of the camera (until beyond `leave`). Beyond, every car is
/// past the middle / distant cross-fade, so the merged distant models are what the entities would show.
const BAND: Band = Band {
    size: CHUNK_M,
    enter: MID_TO_FAR.1 + 40.0,
    leave: MID_TO_FAR.1 + 80.0,
};
/// Merged meshes are kept only for chunks this near the camera (nearest point): beyond the cut-off nothing is drawn,
/// so farther chunks hold no mesh (it is made as the camera comes near, like any stale chunk).
const KEEP_M: f32 = CUT_OFF_M.1 + 320.0;
const MAKE_M: f32 = CUT_OFF_M.1 + 60.0;
/// Milliseconds a frame for redoing merged chunks (at least one a frame).
const MERGE_MS: f64 = 0.7;
/// Cars made entities a frame as chunks come into the band.
const SPAWN_PER_FRAME: usize = 400;

/// A parked car's entity (both levels of detail).
#[derive(Component)]
pub(super) struct ParkedCar;

/// A chunk's merged mesh of parked cars.
#[derive(Component)]
pub(super) struct MergedParked;

/// A parked car: where it stands, its model, its two entities (none while its chunk is merged).
struct Shown {
    pos: Vec2,
    heading: f32,
    model: VModel,
    entities: Option<[Entity; 2]>,
    chunk: IVec2,
}

impl Shown {
    fn transform(&self, up: f32) -> Transform {
        // Kerb bays are at road level; lots a little above; a garage's cars on its decks.
        Transform::from_xyz(self.pos.x, ROAD_Y + 0.005 + up, self.pos.y)
            .with_rotation(Quat::from_rotation_y(-self.heading))
    }
}

#[derive(Default)]
struct PChunk {
    entities: bool,
    members: Vec<CarKey>,
    merged: Option<Entity>,
}

#[derive(Resource, Default)]
struct Parked {
    generation: u64,
    version: u64,
    cars: HashMap<CarKey, (Shown, f32)>,
    chunks: HashMap<IVec2, PChunk>,
    /// Merged chunks to redo.
    stale: HashSet<IVec2>,
    /// Parked (lights dark) meshes of each car model: middle, distant; and the distant one's geometry for merging.
    meshes: HashMap<VModel, [Handle<Mesh>; 2]>,
    far_cpu: HashMap<VModel, Arc<MeshBuilder>>,
}

/// A car model with its lights dark (parked), in the given level of detail.
fn parked_builder(model: VModel, lod: Lod) -> MeshBuilder {
    let mut m = model.builder(lod);
    m.uv.fill([0.0, 0.0]);
    m
}

impl Parked {
    fn meshes_of(&mut self, model: VModel, meshes: &mut Assets<Mesh>) -> [Handle<Mesh>; 2] {
        if !self.meshes.contains_key(&model) {
            let far = parked_builder(model, Lod::Far);
            self.far_cpu.insert(model, Arc::new(far.clone()));
            self.meshes.insert(
                model,
                [
                    add_gpu(meshes, parked_builder(model, Lod::Mid).build_gpu()),
                    add_gpu(meshes, far.build_gpu()),
                ],
            );
        }
        self.meshes[&model].clone()
    }

    fn as_entities(&self, c: IVec2) -> bool {
        self.chunks.get(&c).is_none_or(|ch| ch.entities)
    }
}

fn spawn_car(
    commands: &mut Commands,
    mats: &WorldMaterials,
    [mid, far]: [Handle<Mesh>; 2],
    tf: Transform,
) -> [Entity; 2] {
    let near = commands
        .spawn((
            ParkedCar,
            Mesh3d(mid),
            MeshMaterial3d(mats.lit.clone()),
            tf,
            Visibility::default(),
            VisibilityRange {
                start_margin: 0.0..0.0,
                end_margin: MID_TO_FAR.0..MID_TO_FAR.1,
                use_aabb: false,
            },
        ))
        .id();
    let distant = commands
        .spawn((
            ParkedCar,
            Mesh3d(far),
            MeshMaterial3d(mats.lit.clone()),
            tf,
            Visibility::default(),
            // (Beyond 220 m a car's shadow is a pixel or two.)
            bevy::light::NotShadowCaster,
            VisibilityRange {
                start_margin: MID_TO_FAR.0..MID_TO_FAR.1,
                end_margin: CUT_OFF_M.0..CUT_OFF_M.1,
                use_aabb: false,
            },
        ))
        .id();
    [near, distant]
}

fn sync_parked(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mats: Res<WorldMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut st: ResMut<Parked>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
) {
    let _t = crate::gfx::dev::systimes::time("parked::sync_parked");
    let world = &sim.world;
    let eye = cams.single().ok().map(GlobalTransform::translation);
    let st = &mut *st;
    if st.generation != sim.generation {
        for (_, (s, _)) in st.cars.drain() {
            for e in s.entities.into_iter().flatten() {
                commands.entity(e).despawn();
            }
        }
        for (_, ch) in st.chunks.drain() {
            if let Some(e) = ch.merged {
                commands.entity(e).despawn();
            }
        }
        st.stale.clear();
        st.generation = sim.generation;
        st.version = u64::MAX;
    }
    if st.version != world.parking.version {
        st.version = world.parking.version;
        let now: HashMap<CarKey, (Vec2, f32, u32, f32)> = parking::parked(world)
            .map(|(k, p, h, seed, up)| (k, (Vec2::from(p), h, seed, up)))
            .collect();
        let mut gone: Vec<(CarKey, IVec2)> = Vec::new();
        st.cars.retain(|k, (s, _)| {
            let keep = now.contains_key(k);
            if !keep {
                for e in s.entities.into_iter().flatten() {
                    commands.entity(e).despawn();
                }
                gone.push((*k, s.chunk));
            }
            keep
        });
        for (k, c) in gone {
            leave(st, k, c);
        }
        for (k, (pos, heading, seed, up)) in now {
            // The middle and distant models (plates without characters) are
            // shared by every plate of a body and paint.
            let model = car_for(citysim_sim::traffic::private_car(seed), seed).shared();
            if let Some((s, u)) = st.cars.get(&k) {
                if s.pos == pos && s.heading == heading && s.model == model && *u == up {
                    continue;
                }
                for e in s.entities.into_iter().flatten() {
                    commands.entity(e).despawn();
                }
                let c = s.chunk;
                st.cars.remove(&k);
                leave(st, k, c);
            }
            let chunk = chunk_of(pos, CHUNK_M);
            let ch = st.chunks.entry(chunk).or_insert_with(|| PChunk {
                entities: BAND.entities(eye, chunk, false),
                ..default()
            });
            ch.members.push(k);
            let mut s = Shown {
                pos,
                heading,
                model,
                entities: None,
                chunk,
            };
            if st.as_entities(chunk) {
                let handles = st.meshes_of(model, &mut meshes);
                s.entities = Some(spawn_car(&mut commands, &mats, handles, s.transform(up)));
            } else {
                st.meshes_of(model, &mut meshes);
                st.stale.insert(chunk);
            }
            st.cars.insert(k, (s, up));
        }
    }
    band(&mut commands, st, &mats, &mut meshes, eye);
}

/// Car `k` no longer stands in chunk `c`.
fn leave(st: &mut Parked, k: CarKey, c: IVec2) {
    if let Some(ch) = st.chunks.get_mut(&c) {
        ch.members.retain(|m| *m != k);
        if !ch.entities {
            st.stale.insert(c);
        }
    }
}

/// Switch chunks between entities and merged as the camera moves; redo the merged chunks whose cars changed.
fn band(commands: &mut Commands, st: &mut Parked, mats: &WorldMaterials, meshes: &mut Assets<Mesh>, eye: Option<Vec3>) {
    let start = Instant::now();
    let mut turn: Vec<(f32, IVec2, bool)> = st
        .chunks
        .iter()
        .filter_map(|(c, ch)| {
            let want = BAND.entities(eye, *c, ch.entities);
            (want != ch.entities).then(|| {
                let d = eye.map_or(0.0, |e| super::merged::chunk_distance(e, *c, CHUNK_M));
                (d, *c, want)
            })
        })
        .collect();
    turn.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spawned = 0;
    for (_, c, want) in turn {
        let members = st.chunks[&c].members.clone();
        if want {
            if spawned + members.len() > SPAWN_PER_FRAME && spawned > 0 {
                break;
            }
            for k in members {
                let Some((s, up)) = st.cars.get(&k) else { continue };
                if s.entities.is_some() {
                    continue;
                }
                let (model, tf) = (s.model, s.transform(*up));
                let handles = st.meshes_of(model, meshes);
                let e = spawn_car(commands, mats, handles, tf);
                if let Some((s, _)) = st.cars.get_mut(&k) {
                    s.entities = Some(e);
                }
                spawned += 1;
            }
            let ch = st.chunks.get_mut(&c).expect("chunk");
            ch.entities = true;
            if let Some(e) = ch.merged {
                commands.entity(e).insert(Visibility::Hidden);
            }
            st.stale.remove(&c);
        } else {
            st.chunks.get_mut(&c).expect("chunk").entities = false;
            rebuild(commands, st, mats, meshes, c);
            for k in members {
                if let Some((s, _)) = st.cars.get_mut(&k)
                    && let Some(es) = s.entities.take()
                {
                    for e in es {
                        commands.entity(e).despawn();
                    }
                }
            }
        }
    }
    // Out of reach: the merged mesh goes (the chunk is made again when the camera comes near).
    let dist = |c: IVec2| eye.map_or(0.0, |e| super::merged::chunk_distance(e, c, CHUNK_M));
    let far: Vec<IVec2> = st
        .chunks
        .iter()
        .filter(|(c, ch)| !ch.entities && ch.merged.is_some() && dist(**c) > KEEP_M)
        .map(|(c, _)| *c)
        .collect();
    for c in far {
        if let Some(e) = st.chunks.get_mut(&c).and_then(|ch| ch.merged.take()) {
            commands.entity(e).despawn();
        }
        st.stale.insert(c);
    }
    let mut stale: Vec<(f32, IVec2)> = st
        .stale
        .iter()
        .map(|c| (dist(*c), *c))
        .filter(|(d, _)| *d < MAKE_M)
        .collect();
    stale.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (i, (_, c)) in stale.into_iter().enumerate() {
        if i > 0 && start.elapsed().as_secs_f64() * 1000.0 > MERGE_MS {
            break;
        }
        rebuild(commands, st, mats, meshes, c);
    }
    st.chunks.retain(|_, ch| {
        let keep = !ch.members.is_empty();
        if !keep && let Some(e) = ch.merged {
            commands.entity(e).despawn();
        }
        keep
    });
}

/// Redo chunk `c`'s merged mesh (shown: it is drawn merged).
fn rebuild(commands: &mut Commands, st: &mut Parked, mats: &WorldMaterials, meshes: &mut Assets<Mesh>, c: IVec2) {
    st.stale.remove(&c);
    let Some(ch) = st.chunks.get(&c) else { return };
    let centre = chunk_centre(c, CHUNK_M);
    let mut out = MeshBuilder::new();
    let mut keys = ch.members.clone();
    keys.sort();
    for k in keys {
        let Some((s, up)) = st.cars.get(&k) else { continue };
        let Some(model) = st.far_cpu.get(&s.model) else {
            continue;
        };
        let tf = s.transform(*up);
        let local = Transform::from_translation(-centre) * tf;
        super::merged::append(&mut out, model, local.compute_affine(), tf.translation, false);
    }
    let ch = st.chunks.get_mut(&c).expect("chunk");
    if out.is_empty() {
        if let Some(e) = ch.merged {
            commands.entity(e).insert(Visibility::Hidden);
        }
        return;
    }
    let mesh = Mesh3d(add_gpu(meshes, out.build_gpu()));
    match ch.merged {
        Some(e) => {
            commands.entity(e).insert((mesh, Visibility::Inherited));
        }
        None => {
            ch.merged = Some(
                commands
                    .spawn((
                        Name::new("Parked cars merged"),
                        MergedParked,
                        mesh,
                        MeshMaterial3d(mats.lit.clone()),
                        Transform::from_translation(centre),
                        Visibility::Inherited,
                        bevy::light::NotShadowCaster,
                        VisibilityRange {
                            start_margin: 0.0..0.0,
                            end_margin: CUT_OFF_M.0..CUT_OFF_M.1,
                            use_aabb: false,
                        },
                    ))
                    .id(),
            );
        }
    }
}

pub struct ParkedPlugin;

impl Plugin for ParkedPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Parked>()
            .add_systems(Update, sync_parked.in_set(GameSet::Render));
    }
}

//! Parked cars: every household car that stands on a parking space (`citysim_sim::parking::parked`), at the kerb or on
//! a lot, drawn as the same model the car drives as (`vehicles::car_for` of the car's own seed and the class it gives,
//! `traffic::private_car`), lights off.
//!
//! Cheap for thousands: each car is two entities sharing the models' meshes (the renderer batches them), the middle
//! model near the camera and the distant one further out, cross-faded by `VisibilityRange`, nothing beyond
//! `CUT_OFF_M`. Only cars whose place changed are touched, and only when the sim says a car parked or left
//! (`world.parking.version`).

use std::collections::HashMap;

use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use citysim_sim::parking::{self, CarKey};

use super::building_gen::Lod;
use super::mesh_util::add_gpu;
use super::road_geom::ROAD_Y;
use super::scene::WorldMaterials;
use super::vehicles::{VModel, car_for};
use crate::shared::{GameSet, SimWorld};

/// Where the middle model gives way to the distant one, and the distance beyond which parked cars are not drawn
/// (metres, with the fade margins).
const MID_TO_FAR: (f32, f32) = (220.0, 250.0);
const CUT_OFF_M: (f32, f32) = (620.0, 680.0);

/// A parked car's entity (both levels of detail).
#[derive(Component)]
pub(super) struct ParkedCar;

/// A parked car on screen: where it stands, its model, its two entities.
struct Shown {
    pos: Vec2,
    heading: f32,
    model: VModel,
    entities: [Entity; 2],
}

#[derive(Resource, Default)]
struct Parked {
    generation: u64,
    version: u64,
    cars: HashMap<CarKey, Shown>,
    /// Parked (lights dark) meshes of each car model: middle, distant.
    meshes: HashMap<VModel, [Handle<Mesh>; 2]>,
}

/// A car model with its lights dark (parked), in the given level of detail.
fn parked_mesh(model: VModel, lod: Lod, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
    let mut m = model.builder(lod);
    for uv in &mut m.uv {
        *uv = [0.0, 0.0];
    }
    add_gpu(meshes, m.build_gpu())
}

fn sync_parked(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mats: Res<WorldMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut st: ResMut<Parked>,
) {
    let world = &sim.world;
    if st.generation != sim.generation {
        let st = &mut *st;
        for (_, s) in st.cars.drain() {
            for e in s.entities {
                commands.entity(e).despawn();
            }
        }
        st.generation = sim.generation;
        st.version = u64::MAX;
    }
    if st.version == world.parking.version {
        return;
    }
    st.version = world.parking.version;
    let now: HashMap<CarKey, (Vec2, f32, u32, f32)> = parking::parked(world)
        .map(|(k, p, h, seed, up)| (k, (Vec2::from(p), h, seed, up)))
        .collect();
    let st = &mut *st;
    st.cars.retain(|k, s| {
        let keep = now.contains_key(k);
        if !keep {
            for e in s.entities {
                commands.entity(e).despawn();
            }
        }
        keep
    });
    for (k, (pos, heading, seed, up)) in now {
        // The middle and distant models (plates without characters) are
        // shared by every plate of a body and paint.
        let model = car_for(citysim_sim::traffic::private_car(seed), seed).shared();
        // Kerb bays are at road level; lots a little above; a garage's cars on its decks.
        let y = ROAD_Y + 0.005 + up;
        let tf = Transform::from_xyz(pos.x, y, pos.y).with_rotation(Quat::from_rotation_y(-heading));
        if let Some(s) = st.cars.get_mut(&k) {
            if s.pos == pos && s.heading == heading && s.model == model {
                continue;
            }
            s.pos = pos;
            s.heading = heading;
            for e in s.entities {
                commands.entity(e).insert(tf);
            }
            if s.model != model {
                s.model = model;
                for e in s.entities {
                    commands.entity(e).despawn();
                }
                st.cars.remove(&k);
            } else {
                continue;
            }
        }
        let meshes_of = st.meshes.entry(model).or_insert_with(|| {
            [
                parked_mesh(model, Lod::Mid, &mut meshes),
                parked_mesh(model, Lod::Far, &mut meshes),
            ]
        });
        let [mid, far] = meshes_of.clone();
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
                VisibilityRange {
                    start_margin: MID_TO_FAR.0..MID_TO_FAR.1,
                    end_margin: CUT_OFF_M.0..CUT_OFF_M.1,
                    use_aabb: false,
                },
            ))
            .id();
        st.cars.insert(
            k,
            Shown {
                pos,
                heading,
                model,
                entities: [near, distant],
            },
        );
    }
}

pub struct ParkedPlugin;

impl Plugin for ParkedPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Parked>()
            .add_systems(Update, sync_parked.in_set(GameSet::Render));
    }
}

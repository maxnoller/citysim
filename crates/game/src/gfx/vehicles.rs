//! Vehicles: one entity per `world.vehicles` entry with a shared low-poly
//! model that tells the trip (`model_for`):
//! * a household's own car (a compact hatchback; a saloon, liftback or
//!   compact crossover; an estate or people carrier, by its class, in a
//!   European street's paints) for commuting, shopping and leisure, chosen
//!   by the car's seed, so a family keeps its car all day;
//! * a removal van (or a hired panel van) for a household moving in or out;
//! * goods between the highway and the town (imports, exports): an
//!   articulated lorry (curtain-side, box, tanker, flatbed, container);
//!   goods inside the town: a rigid lorry (box, curtain-side, dropside) or a
//!   panel van, by the class the simulation gives the trip;
//! * the city's services: a fire engine, a police patrol car, an ambulance,
//!   a refuse lorry (`service_gen`), their blue lights flashing while the
//!   simulation says the siren is on (`Vehicle::siren`, `TAG_SIREN`).
//!
//! Each vehicle has a class in the simulation (`VehicleClass`: compact,
//! car, estate, van, lorry, long lorry) with a body length the rules space it
//! by; its model is drawn for that class at that length.
//!
//! Placement is the simulation's own body pose (`drive::body_pose`): the
//! chord between the body's front and rear on its way (its lane with what is
//! left of a lane change, its turn path in a junction box), so a car turning
//! cuts a little inside and one changing lanes points where it goes.
//!
//! Samples are taken after every fixed update that moved the sim (at fast
//! speeds a tick's steps are spread over several, so each is sampled) and
//! the body is drawn between the last two, at a drawn moment
//! ([`DrawClock`]) that runs one fixed update behind the newest sample with
//! real time: the body moves at the same pace whatever the frame times.
//! Paused, the drawn moment glides on to the newest sample and stops there
//! (no jump); resumed, it runs on from where it stopped. People on foot
//! (`people.rs`) are drawn at the same moment.
//!
//! Where the highlighted, followed and routed vehicles are drawn goes to
//! `shared::DrawnPoses` each frame ([`DrawnSet`]) for the ring, the
//! diamond, the camera and the interface's marks.
//!
//! Brake lights come on when the sim says the car brakes or it stands.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use citysim_sim::{TripPurpose, Vehicle, VehicleId, World};

use bevy::mesh::MeshTag;
use bevy::tasks::{ComputeTaskPool, TaskPool};
use citysim_sim::Place;

use super::building_gen::Lod;
use super::bus_gen;
use super::city_material::{TAG_BRAKE, TAG_SIREN};
use super::lorry_gen;
use super::mesh_util::add_gpu;
use super::motion::lerp_angle;
use super::noise::hash;
use super::palette;
use super::road_geom::ROAD_Y;
use super::scene::{QualityApplied, WorldMaterials, drawn_quality};
use super::service_gen;
use super::vehicle_gen;
use crate::shared::{
    CameraFollow, DrawnPoses, DrawnVehicle, FollowOn, GameSet, GraphicsQuality, RouteView, SimStep, SimWorld,
    WorldCamera, WorldHighlight, WorldTarget,
};

/// If a vehicle moves further than this in one tick it teleported.
const TELEPORT_M: f32 = 30.0;

/// Camera distance beyond which vehicles use the distant model (with a
/// little hysteresis so they do not flicker between models).
const LOD_FAR: f32 = 340.0;
const LOD_NEAR: f32 = 310.0;
/// Hysteresis at the near / middle switch, metres.
const NEAR_HYST: f32 = 8.0;

/// Number plates per car body and paint (and firm names per van livery):
/// the near models differ only in them, the others are shared.
const PLATES: u32 = 4;

/// Distance up to which vehicles show their near model, per quality.
pub(super) fn near_distance(q: GraphicsQuality) -> f32 {
    match q {
        GraphicsQuality::Low => 0.0,
        GraphicsQuality::Medium => 60.0,
        GraphicsQuality::High => 90.0,
    }
}

/// The level of detail (0 near, 1 middle, 2 far) of a vehicle `d` metres
/// from the camera that showed level `was`, near models up to `near_m`.
pub(super) fn level_for(d: f32, was: usize, near_m: f32) -> usize {
    let far = if was == 2 { d > LOD_NEAR } else { d > LOD_FAR };
    let near = if was == 0 {
        d < near_m + NEAR_HYST
    } else {
        d < near_m - NEAR_HYST
    };
    if far {
        2
    } else if near && near_m > 0.0 {
        0
    } else {
        1
    }
}

/// Which model a vehicle shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum VModel {
    /// A private car: body type, paint and which of its plates.
    Car {
        shape: u8,
        paint: u8,
        plate: u8,
    },
    /// A panel van in a firm's livery (deliveries, a van hired for a move):
    /// the livery and which of its firms (name and plates).
    Van {
        livery: u8,
        firm: u8,
    },
    /// A removal van (livery).
    Mover(u8),
    /// A rigid lorry (body, livery).
    Delivery {
        kind: u8,
        livery: u8,
    },
    /// An articulated lorry (trailer, livery), at the bus's length when
    /// `long`.
    Lorry {
        kind: u8,
        livery: u8,
        long: bool,
    },
    /// A line's bus (`bus_gen`): articulated or not, the line number it
    /// shows (only the near model draws it).
    Bus {
        artic: bool,
        number: u16,
    },
    /// A line's tram (`tram_gen`), the line number it shows.
    Tram {
        number: u16,
    },
    /// The city's services (`service_gen`): a fire engine, a police patrol
    /// car, an ambulance, a refuse lorry.
    FireEngine,
    PoliceCar,
    Ambulance,
    RefuseLorry,
}

impl VModel {
    /// Length and width, metres.
    pub fn size(self) -> (f32, f32) {
        match self {
            VModel::Car { shape, .. } => vehicle_gen::car_size(shape as u32),
            VModel::Van { .. } | VModel::Mover(_) => lorry_gen::MOVING_VAN_SIZE,
            VModel::Delivery { .. } => (lorry_gen::TRUCK_LEN, lorry_gen::TRUCK_WIDTH),
            VModel::Lorry { long: false, .. } => (lorry_gen::LORRY_LEN, lorry_gen::LORRY_WIDTH),
            VModel::Lorry { long: true, .. } => (lorry_gen::BUS_LEN, lorry_gen::BUS_WIDTH),
            VModel::Bus { artic: false, .. } => bus_gen::BUS_SIZE,
            VModel::Bus { artic: true, .. } => bus_gen::ARTIC_SIZE,
            VModel::Tram { .. } => super::tram_gen::TRAM_SIZE,
            m => {
                let [l, w] = m.service_class().map_or([0.0; 2], |c| c.dims());
                (l, w)
            }
        }
    }

    /// The service class a service vehicle's model is drawn for.
    pub fn service_class(self) -> Option<citysim_sim::VehicleClass> {
        use citysim_sim::VehicleClass as C;
        match self {
            VModel::FireEngine => Some(C::FireEngine),
            VModel::PoliceCar => Some(C::PoliceCar),
            VModel::Ambulance => Some(C::Ambulance),
            VModel::RefuseLorry => Some(C::RefuseLorry),
            _ => None,
        }
    }

    /// The model whose middle and distant meshes this one shares (they
    /// differ only near the camera: plates' characters, firms' names).
    pub fn shared(self) -> VModel {
        match self {
            VModel::Car { shape, paint, .. } => VModel::Car { shape, paint, plate: 0 },
            VModel::Van { livery, .. } => VModel::Van { livery, firm: 0 },
            VModel::Bus { artic, .. } => VModel::Bus { artic, number: 0 },
            VModel::Tram { .. } => VModel::Tram { number: 0 },
            m => m,
        }
    }

    pub fn builder(self, lod: Lod) -> super::mesh_util::MeshBuilder {
        match self {
            VModel::Car { shape, paint, plate } => {
                let seed = (shape as u32 * 16 + paint as u32) * PLATES + plate as u32;
                vehicle_gen::car_model(palette::CAR_BODIES[paint as usize], shape as u32, seed, lod)
            }
            VModel::Van { livery, firm } => {
                vehicle_gen::delivery_van(livery as usize, livery as u32 * PLATES + firm as u32, lod)
            }
            VModel::Mover(l) => lorry_gen::moving_van(l as usize, lod),
            VModel::Delivery { kind, livery } => {
                let (a, b, c) = palette::TRUCK_LIVERIES[livery as usize];
                lorry_gen::truck_model(a, b, c, kind as u32, lod)
            }
            VModel::Lorry { kind, livery, .. } => {
                let (a, b, c) = lorry_gen::LORRY_LIVERIES[livery as usize];
                // The bus's length when `long`.
                let (len, w) = self.size();
                lorry_gen::articulated(len, w, a, b, c, kind as u32, lod)
            }
            VModel::Bus { artic, number } => bus_gen::bus_model(artic, number, lod),
            VModel::Tram { number } => super::tram_gen::tram_model(number, lod),
            VModel::FireEngine => service_gen::fire_engine(lod),
            VModel::PoliceCar => service_gen::police_car(lod),
            VModel::Ambulance => service_gen::ambulance(lod),
            VModel::RefuseLorry => service_gen::refuse_lorry(lod),
        }
    }

    fn build(self, lod: Lod) -> Mesh {
        self.builder(lod).build_gpu()
    }
}

/// A car body of `class` for a seed (the car's own, so a family keeps its
/// car): within the class, a shape by the seed (cars: mostly saloons, some
/// liftbacks, a few compact crossovers; estates: mostly estates, some
/// people carriers), a paint and plates.
pub(super) fn car_for(class: citysim_sim::VehicleClass, seed: u32) -> VModel {
    use citysim_sim::VehicleClass as C;
    let h = hash(seed ^ 0x51ED_270B);
    let shape = match class {
        C::Compact => 1,
        C::Estate => {
            if h.is_multiple_of(4) {
                2
            } else {
                4
            }
        }
        _ => match h % 25 {
            0..=13 => 0,
            14..=21 => 3,
            _ => 5,
        },
    };
    VModel::Car {
        shape,
        paint: vehicle_gen::paint(h / 32) as u8,
        plate: ((h >> 24) % PLATES) as u8,
    }
}

/// The model that tells a vehicle's trip (see the module docs): drawn for
/// its class (`Vehicle::class`), at its length.
pub(super) fn model_for(world: &World, id: VehicleId, v: &Vehicle) -> VModel {
    use citysim_sim::VehicleClass as C;
    let trip = world.traffic.trips.get(id);
    let h = hash(v.seed ^ 0x2C1B_3C6D);
    let household = trip.and_then(|t| household_seed(world, t)).unwrap_or(v.seed);
    if let Some(m) = service_model(v.class) {
        return m;
    }
    match v.class {
        C::Tram => VModel::Tram {
            number: citysim_sim::transit::bus_view(world, id).map_or(0, |b| b.number),
        },
        C::Bus | C::ArticBus => VModel::Bus {
            artic: v.class == C::ArticBus,
            number: citysim_sim::transit::bus_view(world, id).map_or(0, |b| b.number),
        },
        C::LongLorry => {
            // Exports leave in anything; imports come curtained, boxed or in
            // a container.
            let export = trip.is_some_and(|t| t.to == Place::Entry);
            let kind = if export {
                h % lorry_gen::LORRY_KINDS
            } else {
                [0, 1, 0, 4, 1][h as usize % 5]
            };
            VModel::Lorry {
                kind: kind as u8,
                livery: ((h / 8) as usize % lorry_gen::LORRY_LIVERIES.len()) as u8,
                long: false,
            }
        }
        C::Lorry => VModel::Delivery {
            kind: match h % 10 {
                0..=4 => 0,
                5..=7 => 1,
                _ => 2,
            },
            livery: ((h / 8) as usize % palette::TRUCK_LIVERIES.len()) as u8,
        },
        C::Van => {
            if trip.is_some_and(|t| t.purpose == TripPurpose::Goods) {
                VModel::Van {
                    livery: ((h / 8) as usize % palette::TRUCK_LIVERIES.len()) as u8,
                    firm: ((h >> 16) % PLATES) as u8,
                }
            } else {
                // A household moving: mostly a removal firm's van, some hire
                // a panel van (white).
                let k = hash(household);
                if k.is_multiple_of(3) {
                    VModel::Van {
                        livery: (k / 3 % 2) as u8,
                        firm: ((k >> 16) % PLATES) as u8,
                    }
                } else {
                    VModel::Mover((k / 3 % lorry_gen::MOVING_LIVERIES.len() as u32) as u8)
                }
            }
        }
        // A household's own car: the one that stands parked when it is not
        // driving (`parked.rs` draws it there with the same model).
        class => match citysim_sim::parking::car_on_road(world, id) {
            Some((_, seed)) => car_for(class, seed),
            None => car_for(class, household),
        },
    }
}

/// The model of a service vehicle's class (`None` for the others).
pub(super) fn service_model(class: citysim_sim::VehicleClass) -> Option<VModel> {
    use citysim_sim::VehicleClass as C;
    match class {
        C::FireEngine => Some(VModel::FireEngine),
        C::PoliceCar => Some(VModel::PoliceCar),
        C::Ambulance => Some(VModel::Ambulance),
        C::RefuseLorry => Some(VModel::RefuseLorry),
        _ => None,
    }
}

/// Seed of the household a trip belongs to (its driver's or owner's).
fn household_seed(world: &World, trip: &citysim_sim::traffic::Trip) -> Option<u32> {
    let c = trip.citizen.or(trip.owner)?;
    let hh = world.citizens.get(c)?.household;
    world.households.get(hh).map(|h| h.seed)
}

#[derive(Resource, Default)]
pub struct VehicleModels {
    /// Every model shown so far: its near mesh.
    near: HashMap<VModel, Handle<Mesh>>,
    /// The middle and distant meshes, by `VModel::shared`.
    rest: HashMap<VModel, [Handle<Mesh>; 2]>,
}

impl VehicleModels {
    pub fn count(&self) -> usize {
        self.near.len()
    }

    /// Build the models of `wanted` not built yet (side by side on the
    /// compute threads).
    fn prepare(&mut self, wanted: impl IntoIterator<Item = VModel>, meshes: &mut Assets<Mesh>) {
        let mut todo: Vec<VModel> = wanted.into_iter().filter(|m| !self.near.contains_key(m)).collect();
        todo.sort();
        todo.dedup();
        if todo.is_empty() {
            return;
        }
        // Each shared middle and distant pair is built once.
        let mut sharing: HashSet<VModel> = HashSet::new();
        let jobs: Vec<(VModel, bool)> = todo
            .into_iter()
            .map(|m| {
                let s = m.shared();
                let rest = !self.rest.contains_key(&s) && sharing.insert(s);
                (m, rest)
            })
            .collect();
        let pool = ComputeTaskPool::get_or_init(TaskPool::default);
        let built: Vec<(VModel, Mesh, Option<[Mesh; 2]>)> = pool.scope(|s| {
            for (m, rest) in jobs {
                s.spawn(async move {
                    let others = rest.then(|| [Lod::Mid, Lod::Far].map(|l| m.build(l)));
                    (m, m.build(Lod::Near), others)
                });
            }
        });
        for (k, near, rest) in built {
            self.near.insert(k, add_gpu(meshes, near));
            if let Some([a, b]) = rest {
                self.rest.insert(k.shared(), [add_gpu(meshes, a), add_gpu(meshes, b)]);
            }
        }
    }

    /// The near, middle and distant meshes of `model`, built first if need be.
    pub(super) fn meshes_of(&mut self, model: VModel, meshes: &mut Assets<Mesh>) -> [Handle<Mesh>; 3] {
        self.prepare([model], meshes);
        [0, 1, 2].map(|l| self.mesh(model, l))
    }

    fn mesh(&self, model: VModel, level: usize) -> Handle<Mesh> {
        match level {
            0 => self.near[&model].clone(),
            l => self.rest[&model.shared()][l.min(2) - 1].clone(),
        }
    }
}

/// A pose: body centre (sim metres) and heading (radians).
pub(super) type Pose = (Vec2, f32);

#[derive(Component)]
pub(super) struct VehicleVisual {
    /// The body's pose at the last three samples ([`DrawClock`]), newest
    /// last.
    poses: [Pose; 3],
    /// The pose drawn this frame.
    shown: Pose,
    seed: u32,
    model: VModel,
    /// The model and level of detail the entity's mesh shows.
    mesh_model: Option<(VModel, usize)>,
    /// Level of detail: 0 near, 1 middle, 2 far.
    lod: usize,
    /// Speed at the last sample, and whether the brake lights are on.
    speed: f32,
    brake: bool,
    /// A service vehicle on a call: its blue lights flash.
    siren: bool,
    /// The `MeshTag` the entity shows (brake lights, blue lights).
    shown_tag: Option<u32>,
}

/// Brake lights: the sim's flag, or standing.
fn braking(v: &Vehicle) -> bool {
    v.braking || v.speed < 0.8
}

impl VehicleVisual {
    fn new(world: &World, id: VehicleId, v: &Vehicle) -> Self {
        let model = model_for(world, id, v);
        let now = place(world, id, v);
        VehicleVisual {
            poses: [now; 3],
            shown: now,
            seed: v.seed,
            model,
            mesh_model: None,
            lod: 1,
            speed: v.speed,
            brake: braking(v),
            siren: v.siren,
            shown_tag: None,
        }
    }

    /// Take the sim's newest state of the vehicle (after a fixed update
    /// that moved the sim).
    fn sample(&mut self, world: &World, id: VehicleId, v: &Vehicle) {
        if self.seed != v.seed {
            *self = VehicleVisual {
                lod: self.lod,
                mesh_model: self.mesh_model,
                shown_tag: self.shown_tag,
                ..VehicleVisual::new(world, id, v)
            };
            return;
        }
        self.model = model_for(world, id, v);
        let now = place(world, id, v);
        self.speed = v.speed;
        if self.poses[2].0.distance(now.0) > TELEPORT_M {
            self.poses = [now; 3];
        } else {
            self.poses = [self.poses[1], self.poses[2], now];
        }
    }

    /// The pose at `k` samples after the oldest kept (0..=2).
    fn pose_at(&self, k: f32) -> Pose {
        let (a, b, t) = if k <= 1.0 {
            (self.poses[0], self.poses[1], k.max(0.0))
        } else {
            (self.poses[1], self.poses[2], (k - 1.0).min(1.0))
        };
        (a.0.lerp(b.0, t), lerp_angle(a.1, b.1, t))
    }
}

/// The moment cars (and people on foot) are drawn at, in samples (fixed
/// updates that moved the sim): one behind the newest sample plus the
/// fixed clock's overstep while the sim runs. It only ever moves forward,
/// at the pace of real time (a little faster to catch up after a stall).
#[derive(Resource, Debug)]
pub(super) struct DrawClock {
    /// Samples taken (the newest is number `newest`).
    newest: u64,
    /// The sim tick at the last three samples, newest last.
    ticks: [u64; 3],
    /// The drawn moment, in samples.
    s: f64,
    /// The last fixed update moved the sim.
    moving: bool,
    /// The sim tick at the last fixed update, and the world's generation.
    last_tick: u64,
    generation: u64,
}

impl Default for DrawClock {
    fn default() -> Self {
        DrawClock {
            newest: 2,
            ticks: [0; 3],
            s: 2.0,
            moving: false,
            last_tick: 0,
            // Not a world's: the first frame starts over.
            generation: u64::MAX,
        }
    }
}

impl DrawClock {
    /// The drawn moment as samples after the oldest kept (0..=2).
    pub fn k(&self) -> f32 {
        (self.s - (self.newest as f64 - 2.0)).clamp(0.0, 2.0) as f32
    }

    /// The last fixed update moved the sim.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Samples taken so far: changes when a fixed update moved the sim.
    pub fn newest(&self) -> u64 {
        self.newest
    }

    /// The clock belongs to the world of this generation (it starts over in
    /// `sync_vehicles` when the world is replaced).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The drawn moment as a sim tick (fractional).
    pub fn tick(&self) -> f64 {
        let k = self.k() as f64;
        let [a, b, c] = self.ticks.map(|t| t as f64);
        if k <= 1.0 {
            a + (b - a) * k
        } else {
            b + (c - b) * (k - 1.0)
        }
    }

    /// Advance the drawn moment by `dt` seconds of a fixed clock with
    /// period `h` s and overstep fraction `over`.
    fn advance(&mut self, dt: f64, h: f64, over: f64) {
        let newest = self.newest as f64;
        let target = if self.moving {
            newest - 1.0 + over.clamp(0.0, 1.0)
        } else {
            newest
        };
        let step = dt / h.max(1e-6);
        // Behind (after a stall or a pause): catch up a little faster.
        let behind = target - self.s > step + 1e-6;
        let s = self.s + if behind { step * 1.5 } else { step };
        self.s = s.min(target).max(self.s);
        if target - self.s > 2.0 {
            self.s = target;
        }
        self.s = self.s.max(newest - 2.0);
    }
}

/// Placing what moves this frame, in `GameSet::Render`: the cars, the
/// people on foot (`people.rs`; both with their [`DrawnPoses`]), then the off-map traveller's
/// marker (`route.rs`). Order after `Traveller` to read where things are
/// drawn this frame (the ring, the diamond, the camera).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum DrawnSet {
    Vehicles,
    People,
    Traveller,
}

/// The entity drawing each vehicle.
#[derive(Resource, Default)]
pub(super) struct VehicleEntities(pub HashMap<VehicleId, Entity>);

/// Centre and heading of a vehicle's body: the simulation's body pose
/// (`drive::body_pose`), the one rule for where a body is.
fn place(world: &World, id: VehicleId, v: &Vehicle) -> (Vec2, f32) {
    let (p, d) = citysim_sim::drive::body_pose(world, id, v);
    (Vec2::from(p), d[1].atan2(d[0]))
}

/// When the models were last prepared: (samples, vehicles).
#[derive(Default)]
struct SyncState {
    prepared: (u64, usize),
}

pub struct VehiclesPlugin;

impl Plugin for VehiclesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VehicleModels>()
            .init_resource::<VehicleEntities>()
            .init_resource::<DrawClock>()
            .add_systems(FixedUpdate, sample_vehicles.after(SimStep))
            .configure_sets(
                Update,
                (DrawnSet::Vehicles, DrawnSet::People, DrawnSet::Traveller)
                    .chain()
                    .in_set(GameSet::Render),
            )
            .add_systems(
                Update,
                (sync_vehicles, publish_drawn).chain().in_set(DrawnSet::Vehicles),
            );
    }
}

/// Oriented footprints `(centre, heading, half length, half width)`
/// overlap (separating axis test), with `slack` metres of tolerance.
#[cfg(test)]
fn boxes_overlap(a: (Vec2, f32, f32, f32), b: (Vec2, f32, f32, f32), slack: f32) -> bool {
    let axes = |h: f32| [Vec2::from_angle(h), Vec2::from_angle(h).perp()];
    let extent = |bx: (Vec2, f32, f32, f32), ax: Vec2| {
        let (f, r) = (Vec2::from_angle(bx.1), Vec2::from_angle(bx.1).perp());
        bx.2 * f.dot(ax).abs() + bx.3 * r.dot(ax).abs()
    };
    for ax in axes(a.1).into_iter().chain(axes(b.1)) {
        let d = (a.0 - b.0).dot(ax).abs();
        if d + slack >= extent(a, ax) + extent(b, ax) {
            return false;
        }
    }
    true
}

/// After every fixed update: a new sample of every drawn vehicle when the
/// sim moved.
pub(super) fn sample_vehicles(
    sim: Res<SimWorld>,
    entities: Res<VehicleEntities>,
    mut clock: ResMut<DrawClock>,
    mut q: Query<&mut VehicleVisual>,
) {
    let world = &sim.world;
    let tick = world.time.tick;
    if clock.generation != sim.generation {
        // A new world: `sync_vehicles` starts over.
        return;
    }
    clock.moving = tick != clock.last_tick;
    clock.last_tick = tick;
    if !clock.moving {
        return;
    }
    clock.newest += 1;
    clock.ticks = [clock.ticks[1], clock.ticks[2], tick];
    for (&id, &e) in &entities.0 {
        if let Ok(mut vis) = q.get_mut(e)
            && let Some(v) = world.vehicles.get(id)
        {
            vis.sample(world, id, v);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_vehicles(
    mut commands: Commands,
    sim: Res<SimWorld>,
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    mut models: ResMut<VehicleModels>,
    mut meshes: ResMut<Assets<Mesh>>,
    quality: (Option<Res<QualityApplied>>, Res<GraphicsQuality>),
    mats: Res<WorldMaterials>,
    mut clock: ResMut<DrawClock>,
    mut entities: ResMut<VehicleEntities>,
    mut state: Local<SyncState>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut q: Query<(&mut VehicleVisual, &mut Transform, &mut Mesh3d, &mut MeshTag)>,
) {
    let cam = cams.single().map_or(Vec3::ZERO, |c| c.translation());
    let world = &sim.world;
    if clock.generation != sim.generation {
        for (_, e) in entities.0.drain() {
            commands.entity(e).despawn();
        }
        let tick = world.time.tick;
        *clock = DrawClock {
            newest: 2,
            ticks: [tick; 3],
            s: 2.0,
            moving: false,
            last_tick: tick,
            generation: sim.generation,
        };
        state.prepared = (0, 0);
    }
    let vehicles = &world.vehicles;
    entities.0.retain(|id, e| {
        let keep = vehicles.contains_key(*id);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    clock.advance(
        time.delta_secs_f64(),
        fixed.timestep().as_secs_f64(),
        fixed.overstep_fraction_f64(),
    );
    let k = clock.k();
    let near_m = near_distance(drawn_quality(quality.0.as_deref(), *quality.1));
    let level_at = |d: f32, was: usize| level_for(d, was, near_m);
    // Models of new vehicles (and of trips that changed), built side by
    // side before they are needed.
    let now = (clock.newest, vehicles.len());
    if now != state.prepared || entities.0.len() != vehicles.len() {
        state.prepared = now;
        models.prepare(vehicles.iter().map(|(id, v)| model_for(world, id, v)), &mut meshes);
    }
    for (id, v) in vehicles.iter() {
        match entities.0.get(&id) {
            Some(&e) => {
                if let Ok((mut vis, _, _, _)) = q.get_mut(e) {
                    vis.brake = braking(v);
                    vis.siren = v.siren;
                }
            }
            None => {
                let mut vis = VehicleVisual::new(world, id, v);
                let (p, h) = vis.poses[2];
                let pos = Vec3::new(p.x, ROAD_Y, p.y);
                vis.lod = level_at(cam.distance(pos), 1);
                vis.mesh_model = Some((vis.model, vis.lod));
                let mesh = models.mesh(vis.model, vis.lod);
                let e = commands
                    .spawn((
                        vis,
                        Mesh3d(mesh),
                        MeshMaterial3d(mats.lit.clone()),
                        MeshTag::new(0),
                        Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(-h)),
                    ))
                    .id();
                entities.0.insert(id, e);
            }
        }
    }
    for (mut vis, mut t, mut mesh, mut tag) in &mut q {
        let want = if vis.brake { TAG_BRAKE } else { 0 } | if vis.siren { TAG_SIREN } else { 0 };
        if vis.shown_tag != Some(want) {
            vis.shown_tag = Some(want);
            // A tag, not a second material: swapping materials would make
            // the renderer re-specialise the car.
            *tag = MeshTag::new(want);
        }
        let (p, h) = vis.pose_at(k);
        vis.shown = (p, h);
        let new = Transform::from_xyz(p.x, ROAD_Y, p.y).with_rotation(Quat::from_rotation_y(-h));
        if *t != new {
            *t = new;
        }
        let d = cam.distance(new.translation);
        let lod = level_at(d, vis.lod);
        if vis.mesh_model != Some((vis.model, lod)) {
            vis.lod = lod;
            vis.mesh_model = Some((vis.model, lod));
            mesh.0 = models.mesh(vis.model, lod);
        }
    }
}

/// Where the vehicles the interface points at are drawn this frame (body
/// centre, heading, half the length of its own model: cars, vans, lorries).
/// New vehicles spawned this frame are not drawn yet (their entity comes
/// with the next command flush): they are left out.
fn publish_drawn(
    hl: Res<WorldHighlight>,
    follow: Res<CameraFollow>,
    route: Res<RouteView>,
    entities: Res<VehicleEntities>,
    q: Query<&VehicleVisual>,
    mut drawn: ResMut<DrawnPoses>,
) {
    let mut ids: Vec<VehicleId> = Vec::with_capacity(4);
    for t in [&hl.selected, &hl.hovered] {
        if let Some(WorldTarget::Vehicle(v)) = t {
            ids.push(*v);
        }
    }
    if let FollowOn::Vehicle(v) = follow.on {
        ids.push(v);
    }
    ids.extend(route.vehicle);
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if out.iter().any(|(v, _)| *v == id) {
            continue;
        }
        let Some(vis) = entities.0.get(&id).and_then(|e| q.get(*e).ok()) else {
            continue;
        };
        out.push((
            id,
            DrawnVehicle {
                pos: vis.shown.0.to_array(),
                heading: vis.shown.1,
                half_length: vis.model.size().0 * 0.5,
            },
        ));
    }
    if drawn.vehicles != out {
        drawn.vehicles = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::{Cell, Command};

    #[test]
    fn angle_lerp_takes_the_short_way() {
        let a = lerp_angle(3.0, -3.0, 0.5);
        assert!((a.abs() - std::f32::consts::PI).abs() < 0.2, "{a}");
    }

    #[test]
    fn box_overlap_basics() {
        let a = (Vec2::ZERO, 0.0, 2.0, 0.9);
        assert!(boxes_overlap(a, (Vec2::new(3.9, 0.0), 0.0, 2.0, 0.9), 0.0));
        assert!(!boxes_overlap(a, (Vec2::new(4.1, 0.0), 0.0, 2.0, 0.9), 0.0));
        assert!(!boxes_overlap(a, (Vec2::new(0.0, 2.0), 0.0, 2.0, 0.9), 0.0));
        assert!(boxes_overlap(a, (Vec2::new(2.5, 1.5), 1.0, 2.0, 0.9), 0.0));
    }

    fn town() -> World {
        let mut w = World::new(1);
        w.economy.money = 1_000_000;
        for (a, b, kind) in [
            ((11, 128), (40, 128), citysim_sim::RoadKind::Avenue),
            ((30, 110), (30, 150), citysim_sim::RoadKind::Street),
            ((40, 128), (55, 113), citysim_sim::RoadKind::Street),
        ] {
            w.apply(Command::BuildRoad {
                from: Cell::new(a.0, a.1),
                to: Cell::new(b.0, b.1),
                kind,
            })
            .expect("road");
        }
        w
    }

    #[test]
    fn lanes_are_offset_to_the_right_of_travel() {
        let w = town();
        let mut v = Vehicle::default();
        let (s, _) = w.roads.segments.iter().next().expect("segment");
        v.segment = Some(s);
        v.forward = true;
        v.progress = 10.0;
        let (pa, pb) = w.roads.segment_ends(s);
        let dir = (Vec2::from(pb) - Vec2::from(pa)).normalize();
        let (p, h) = place(&w, VehicleId::default(), &v);
        let on_line = Vec2::from(pa) + dir * 8.0;
        let side = p - on_line;
        assert!(side.dot(Vec2::new(-dir.y, dir.x)) > 1.0, "{side}");
        assert!((Vec2::from_angle(h) - dir).length() < 1e-4);
    }

    /// Vehicles of a busy scripted town, drawn exactly as `sync_vehicles`
    /// does: (overlapping pairs, samples).
    fn drawn_overlaps(world: &mut World, warmup: u32, ticks: u32) -> (usize, usize, Vec<String>) {
        let mut examples = Vec::new();
        let (mut events, mut samples) = (0, 0);
        for tick in 0..warmup + ticks {
            world.step();
            if tick < warmup {
                continue;
            }
            let boxes: Vec<_> = world
                .vehicles
                .iter()
                .map(|(id, v)| {
                    let (l, w) = model_for(world, id, v).size();
                    let (p, h) = place(world, id, v);
                    (id, (p, h, l * 0.5, w * 0.5))
                })
                .collect();
            samples += boxes.len();
            for i in 0..boxes.len() {
                for j in i + 1..boxes.len() {
                    let (a, b) = (boxes[i].1, boxes[j].1);
                    if a.0.distance(b.0) < 6.0 && boxes_overlap(a, b, 0.15) {
                        events += 1;
                        if examples.len() < 10 {
                            let d = |id: VehicleId| {
                                let v = &world.vehicles[id];
                                format!(
                                    "seg {:?} fwd {} p {:.1} lane {} jm {:?}",
                                    v.segment,
                                    v.forward,
                                    v.progress,
                                    v.lane,
                                    v.junction.as_ref().map(|j| (j.movement, j.distance))
                                )
                            };
                            examples.push(format!("{} vs {}", d(boxes[i].0), d(boxes[j].0)));
                        }
                    }
                }
            }
        }
        (events, samples, examples)
    }

    #[test]
    fn drawn_vehicles_do_not_overlap_in_a_busy_town() {
        let mut w = World::new(1);
        let mut player = citysim_sim::scenarios::GridPlayer::new(&[
            citysim_sim::Zone::Residential,
            citysim_sim::Zone::Commercial,
            citysim_sim::Zone::Industrial,
        ]);
        while w.stats.population < 1_200 && w.time.day < 40 {
            player.act(&mut w);
            w.step();
        }
        let (events, samples, ex) = drawn_overlaps(&mut w, 0, 2_000);
        println!("{events} overlaps in {samples} samples");
        for e in &ex {
            println!("{e}");
        }
        assert!(samples > 10_000, "too few vehicles: {samples}");
        // Pairs touching inside busy boxes (movements the sim lets run
        // together whose bodies brush) are tolerated up to 1 %.
        assert!((events as f64) < samples as f64 * 0.01, "{events} / {samples}");
    }
}

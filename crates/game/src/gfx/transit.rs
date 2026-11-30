//! Public transport on the map (`citysim_sim::transit`): every stop's pole with the round "H" sign and a timetable
//! case at the kerb and its glass shelter at the back of the pavement, on each side of the road a line serves it,
//! the yellow zigzag where a bus pulls into a bay; the people waiting at the stops near the camera, standing by the
//! shelter (the sim keeps them as counts in a queue: up to `MAX_SHOWN` per side are drawn, each as themselves).
//!
//! The stops' mesh is made again when the stops, lines or roads change (`Transit::version`, `versions.roads`): a
//! town has a few hundred stops at most, a few milliseconds of work spread over nothing (it happens on a click).

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use citysim_sim::transit::{StopId, stop_sides};
use citysim_sim::{RoadKind, World};

use super::mesh_util::{MeshBuilder, add_gpu};
use super::people::{PeopleModels, looks};
use super::person_gen::STAND;
use super::road_geom::{ROAD_Y, WALK_Y, shelter};
use super::scene::WorldMaterials;
use crate::shared::{
    GameSet, LineToolView, OverlayMode, SimWorld, WorldCamera, WorldHighlight, WorldTarget, line_colour,
};

/// People drawn waiting per side of a stop, at most, and how far from the camera.
const MAX_SHOWN: usize = 14;
const SHOW_M: f32 = 260.0;
/// Figures in the pool (reused).
const POOL: usize = 240;

const CASE: Color = Color::srgb(0.88, 0.88, 0.86);
const ZIGZAG: Color = Color::srgb(0.93, 0.76, 0.16);
/// The track tool's view of the track there is.
const TRACK_STRIP: Color = Color::srgb(0.36, 0.62, 0.32);
const TRACK_STEEL: Color = Color::srgb(0.62, 0.64, 0.68);

pub struct TransitGfxPlugin;

impl Plugin for TransitGfxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StopsMesh>()
            .add_systems(Startup, setup_ribbons)
            .add_systems(
                Update,
                (stops_mesh, waiting_people, draw_ribbons)
                    .chain()
                    .in_set(GameSet::Render),
            );
    }
}

#[derive(Resource, Default)]
struct StopsMesh {
    key: Option<(u64, u64, u64)>,
    entity: Option<Entity>,
    figures: Vec<Entity>,
}

/// A stop's place on one side of its road: the kerb point, the back of the pavement, the direction of travel.
pub struct Kerb {
    pub kerb: Vec2,
    pub back: Vec2,
    pub dir: Vec2,
    /// Out from the road (towards the pavement's back).
    pub out: Vec2,
    /// The parking lane is there (a bay).
    pub bay: bool,
}

/// Is stop `s` a tram platform in the middle of a reserved strip (`track` draws the island)?
pub fn island(world: &World, s: StopId) -> bool {
    world.transit.stops.get(s).is_some_and(|st| {
        citysim_sim::transit::track_on(world, st.segment) == Some(citysim_sim::transit::TrackKind::Reserved)
            && world
                .transit
                .lines
                .values()
                .any(|l| l.fleet.is_tram() && l.stops().any(|x| x == s))
    })
}

/// Where stop `s` stands on side `forward` of its road (`a -> b` travel: its right-hand kerb; on a tram island,
/// that side of the island).
pub fn kerb_of(world: &World, s: StopId, forward: bool) -> Option<Kerb> {
    let st = world.transit.stops.get(s)?;
    let seg = world.roads.segments.get(st.segment)?;
    if island(world, s) {
        let p0 = seg.pose(st.from_a.clamp(0.0, seg.length), 0.0);
        let sign = if forward { 1.0 } else { -1.0 };
        let d = Vec2::new(p0.dir[0], p0.dir[1]) * sign;
        let out = Vec2::new(-d.y, d.x);
        let centre = Vec2::new(p0.pos[0], p0.pos[1]);
        let w = seg.kind.median_half_width_m().max(0.9);
        // (`out` towards the track: the people face it.)
        return Some(Kerb {
            kerb: centre + out * (w - 0.35),
            back: centre + out * 0.1,
            dir: d,
            out: -out,
            bay: false,
        });
    }
    let t = st.from_a.clamp(0.0, seg.length);
    let bays = citysim_sim::parking::kerb_bays(world, st.segment);
    let out_m = citysim_sim::parking::bay_out(&bays[usize::from(forward)], t);
    let h = seg.kind.half_width_m() + out_m;
    let pave = citysim_sim::walk::pavement_m(seg.kind);
    let sign = if forward { 1.0 } else { -1.0 };
    let p0 = seg.pose(t, 0.0);
    let d = Vec2::new(p0.dir[0], p0.dir[1]) * sign;
    let out = Vec2::new(-d.y, d.x);
    let centre = Vec2::new(p0.pos[0], p0.pos[1]);
    Some(Kerb {
        kerb: centre + out * (h + 0.35),
        back: centre + out * (h + pave - 0.12),
        dir: d,
        out,
        bay: out_m > 0.5,
    })
}

fn lift(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}

/// The stop's pole at the kerb: the round "H" sign read along the road, a timetable case below.
fn pole(m: &mut MeshBuilder, at: Vec2, along: Vec2) {
    let base = lift(at, WALK_Y);
    super::road_geom::signs::on_pole(m, base, -along, super::road_geom::signs::bus_stop);
    let yaw = (-along.y).atan2(along.x);
    m.detail_only(|m| {
        m.box_yaw(
            base + Vec3::new(0.0, 1.25, 0.0) + lift(-along * 0.06, 0.0),
            Vec3::new(0.06, 0.55, 0.42),
            yaw,
            CASE,
            CASE,
        );
    });
}

/// A yellow zigzag along a bay, `half` metres either side of the stop, in the parking lane beside the kerb.
fn zigzag(m: &mut MeshBuilder, kerb: &Kerb, half: f32) {
    let y = ROAD_Y + 0.012;
    let mid = kerb.kerb - kerb.out * (0.35 + 1.0);
    let n = ((2.0 * half) / 1.6).round().max(2.0) as i32;
    let w = 0.09;
    let pts: Vec<Vec2> = (0..=n)
        .map(|k| {
            let t = -half + 2.0 * half * k as f32 / n as f32;
            let o = if k % 2 == 0 { 0.75 } else { -0.75 };
            mid + kerb.dir * t + kerb.out * o
        })
        .collect();
    for p in pts.windows(2) {
        let (a, b) = (p[0], p[1]);
        let d = (b - a).normalize_or_zero();
        let s = Vec2::new(-d.y, d.x) * w;
        m.quad_facing(
            [lift(a - s, y), lift(b - s, y), lift(b + s, y), lift(a + s, y)],
            Vec3::Y,
            ZIGZAG,
        );
    }
}

fn build_stops(world: &World) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    for (s, st) in world.transit.stops.iter() {
        let sides = stop_sides(world, s);
        let long = world
            .transit
            .lines
            .values()
            .filter(|l| l.stops().any(|x| x == s))
            .map(|l| l.fleet.class().dims()[0])
            .fold(12.0f32, f32::max);
        let kind = world.roads.segments.get(st.segment).map(|x| x.kind);
        for (i, &served) in sides.iter().enumerate() {
            if !served {
                continue;
            }
            // (A tram island's furniture is the track's: `track`.)
            if island(world, s) {
                continue;
            }
            let Some(k) = kerb_of(world, s, i == 1) else { continue };
            // The sign where the bus's front door stops, the shelter behind the middle.
            pole(&mut m, k.kerb + k.dir * (long * 0.5 - 1.0), k.dir);
            if kind != Some(RoadKind::Narrow) {
                shelter(&mut m, k.back, k.dir, -k.out);
            }
            let used = world.transit.lines.values().any(|l| {
                l.plan.calls.iter().any(|c| {
                    c.stop == s && c.forward == (i == 1) && citysim_sim::transit::bay_room(world, s, c.forward, l.fleet)
                })
            });
            if k.bay && st.bay && used {
                zigzag(&mut m, &k, long * 0.5 + 2.0);
            }
        }
    }
    m
}

#[allow(clippy::too_many_arguments)]
fn stops_mesh(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mut state: ResMut<StopsMesh>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Option<Res<WorldMaterials>>,
) {
    let Some(mats) = mats else { return };
    let w = &sim.world;
    let key = (sim.generation, w.transit.version, w.versions.roads);
    if state.key == Some(key) {
        return;
    }
    state.key = Some(key);
    if let Some(e) = state.entity.take() {
        commands.entity(e).despawn();
    }
    if w.transit.stops.is_empty() {
        return;
    }
    let m = build_stops(w);
    if m.is_empty() {
        return;
    }
    let handle = add_gpu(&mut meshes, m.build_gpu());
    let e = commands
        .spawn((Mesh3d(handle), MeshMaterial3d(mats.lit.clone()), Transform::IDENTITY))
        .id();
    state.entity = Some(e);
}

/// The people waiting at the stops near the camera, standing by the shelter in a loose group facing the road.
fn waiting_people(
    mut commands: Commands,
    sim: Res<SimWorld>,
    models: Option<Res<PeopleModels>>,
    mats: Option<Res<WorldMaterials>>,
    mut state: ResMut<StopsMesh>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
    mut q: Query<(&mut Transform, &mut Mesh3d, &mut MeshTag, &mut Visibility)>,
) {
    let (Some(models), Some(mats)) = (models, mats) else {
        return;
    };
    let w = &sim.world;
    let cam = cams.single().map_or(Vec3::ZERO, |c| c.translation());
    let cam2 = Vec2::new(cam.x, cam.z);
    let mut want: Vec<(Vec3, f32, usize, f32, u32)> = Vec::new();
    if !w.transit.stops.is_empty() {
        let mut near: Vec<(f32, StopId)> = w
            .transit
            .stops
            .iter()
            .filter(|(_, s)| !s.queue.is_empty())
            .map(|(id, s)| (Vec2::new(s.pos[0], s.pos[1]).distance(cam2), id))
            .filter(|(d, _)| *d < SHOW_M + cam.y.max(0.0) * 0.5)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, s) in near {
            let st = &w.transit.stops[s];
            for side in [false, true] {
                let Some(k) = kerb_of(w, s, side) else { continue };
                for (n, q) in st.queue.iter().filter(|q| q.forward == side).enumerate() {
                    if n >= MAX_SHOWN || want.len() >= POOL {
                        break;
                    }
                    let (seed, stage) = w
                        .citizens
                        .get(q.who)
                        .map_or((n as u32, citysim_sim::LifeStage::Adult), |c| (c.seed, c.stage));
                    let (build, scale, tag) = looks(seed, stage);
                    // A loose group along the pavement behind the kerb, the first by the shelter.
                    let row = (n / 5) as f32;
                    let col = (n % 5) as f32 - 2.0;
                    let jitter = ((seed >> 3) % 100) as f32 / 100.0 - 0.5;
                    let p = (k.kerb + k.back) * 0.5 + k.dir * (col * 0.85 + jitter * 0.3) + k.out * (row * 0.6 - 0.3);
                    let face = (-k.out + k.dir * jitter * 0.6).normalize_or_zero();
                    let yaw = (-face.y).atan2(face.x);
                    want.push((Vec3::new(p.x, WALK_Y, p.y), yaw, build, scale, tag));
                }
            }
        }
    }
    while state.figures.len() < want.len().min(POOL) {
        let e = commands
            .spawn((
                Mesh3d(models.mesh(0, STAND, false)),
                MeshMaterial3d(mats.lit.clone()),
                MeshTag::new(0),
                Transform::IDENTITY,
                Visibility::Hidden,
            ))
            .id();
        state.figures.push(e);
    }
    for (i, &e) in state.figures.iter().enumerate() {
        let Ok((mut t, mut mesh, mut tag, mut vis)) = q.get_mut(e) else {
            continue;
        };
        match want.get(i) {
            Some(&(p, yaw, build, scale, tg)) => {
                let far = p.distance(cam) > 130.0;
                let h = models.mesh(build, STAND, far);
                if mesh.0 != h {
                    mesh.0 = h;
                }
                *t = Transform::from_translation(p)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::splat(scale));
                if tag.value != tg {
                    *tag = MeshTag::new(tg);
                }
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

// ------------------------------------------------------------------ lines on the map ----

#[derive(Component)]
struct Ribbons;

fn setup_ribbons(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        Name::new("Transit lines"),
        Ribbons,
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            depth_bias: 6.0,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        bevy::light::NotShadowCaster,
    ));
}

fn lin(c: Color) -> [f32; 4] {
    c.to_linear().to_f32_array()
}

/// A band `w` metres wide along `pts` at height `y`.
fn ribbon(m: &mut MeshBuilder, pts: &[[f32; 2]], w: f32, y: f32, col: [f32; 4]) {
    for p in pts.windows(2) {
        let (a, b) = (Vec2::from(p[0]), Vec2::from(p[1]));
        let d = (b - a).normalize_or_zero();
        if d == Vec2::ZERO {
            continue;
        }
        let s = Vec2::new(-d.y, d.x) * (w * 0.5);
        m.quad_up([lift(a - s, y), lift(b - s, y), lift(b + s, y), lift(a + s, y)], col);
    }
}

/// A disc of radius `r` at `p`, with a ring of `ring` round it.
fn disc(m: &mut MeshBuilder, p: Vec2, r: f32, y: f32, col: [f32; 4], ring: [f32; 4]) {
    let pts = |r: f32, y: f32| -> Vec<Vec3> {
        (0..16)
            .map(|k| {
                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                lift(p + Vec2::new(a.cos(), a.sin()) * r, y)
            })
            .collect()
    };
    m.fan_up(lift(p, y), &pts(r + 0.9, y), ring);
    m.fan_up(lift(p, y + 0.01), &pts(r, y + 0.01), col);
}

fn lines_mesh(world: &World, only: Option<citysim_sim::LineId>, tool: &LineToolView, map: bool, k: f32) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let y = ROAD_Y + 0.25;
    let white = lin(Color::WHITE);
    if map || only.is_some() {
        for (i, (id, l)) in world.transit.lines.iter().enumerate() {
            if only.is_some_and(|o| o != id) && !map {
                continue;
            }
            let picked = only == Some(id);
            let col = lin(line_colour(l.colour));
            // Lines side by side where they share a road (by their order), on the side they run.
            let off = (2.0 + (i % 3) as f32 * 0.9) * k.sqrt();
            let w = if picked { 1.6 } else { 0.9 } * k;
            for leg in citysim_sim::transit::line_path(world, id, off, 4.0) {
                ribbon(&mut m, &leg, w, y + if picked { 0.02 } else { 0.0 }, col);
            }
        }
        for (s, st) in world.transit.stops.iter() {
            let served = world
                .transit
                .lines
                .iter()
                .filter(|(id, l)| (map || only == Some(*id)) && l.stops().any(|x| x == s))
                .map(|(_, l)| l.colour)
                .next();
            let Some(c) = served else { continue };
            let r = (2.2 + (st.queue.len().min(80) as f32).sqrt() * 0.8) * k.sqrt();
            disc(&mut m, Vec2::from(st.pos), r, y + 0.04, lin(line_colour(c)), white);
        }
    }
    if tool.active && tool.track {
        // The track there is: the strips green, track in the street steel.
        for (&s, t) in &world.transit.tracks {
            let Some(seg) = world.roads.segments.get(s) else {
                continue;
            };
            let n = ((seg.length / 6.0).ceil() as usize).max(1);
            let pts: Vec<[f32; 2]> = (0..=n)
                .map(|i| seg.pose(seg.length * i as f32 / n as f32, 0.0).pos)
                .collect();
            let col = if t.kind == citysim_sim::transit::TrackKind::Reserved {
                lin(TRACK_STRIP)
            } else {
                lin(TRACK_STEEL)
            };
            ribbon(&mut m, &pts, 1.0 * k, y + 0.02, col);
        }
    }
    if tool.active {
        let col = match (tool.ok, tool.track) {
            (true, false) => lin(Color::srgb(0.98, 0.78, 0.2)),
            (true, true) => lin(Color::srgb(0.55, 0.78, 0.98)),
            (false, _) => lin(Color::srgb(0.9, 0.25, 0.2)),
        };
        for leg in &tool.legs {
            ribbon(&mut m, leg, 1.4 * k, y + 0.05, col);
        }
        if tool.legs.is_empty() {
            // Not checked yet (or refused): the points joined straight.
            let pts: Vec<[f32; 2]> = tool.points.iter().map(|p| p.0).collect();
            ribbon(&mut m, &pts, 0.5 * k, y + 0.05, col);
        }
        for &(p, new) in &tool.stops {
            disc(
                &mut m,
                Vec2::from(p),
                if new { 2.4 } else { 3.0 },
                y + 0.08,
                if new { white } else { col },
                lin(Color::srgb(0.12, 0.13, 0.15)),
            );
        }
        for &(p, via) in &tool.points {
            if via {
                disc(&mut m, Vec2::from(p), 1.2, y + 0.1, col, white);
            }
        }
        if let Some(e) = tool.error_at {
            disc(
                &mut m,
                Vec2::from(e),
                4.0,
                y + 0.12,
                lin(Color::srgb(0.9, 0.2, 0.2)),
                white,
            );
        }
    }
    m
}

/// What the ribbons were made for: the tool's points, the transit and roads versions, the line shown, the width step.
type RibbonKey = (f32, u64, u64, u64, u32);

#[allow(clippy::too_many_arguments)]
fn draw_ribbons(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mode: Res<OverlayMode>,
    hl: Res<WorldHighlight>,
    tool: Res<LineToolView>,
    time: Res<Time<Real>>,
    mut last: Local<Option<RibbonKey>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<(Entity, &mut Visibility), With<Ribbons>>,
    cams: Query<&GlobalTransform, With<WorldCamera>>,
) {
    let Ok((e, mut vis)) = q.single_mut() else { return };
    let map = *mode == OverlayMode::Transit;
    let only = match &hl.selected {
        Some(WorldTarget::Line(l)) => Some(*l),
        _ => None,
    };
    if !map && only.is_none() && !tool.active {
        vis.set_if_neq(Visibility::Hidden);
        *last = None;
        return;
    }
    let now = time.elapsed_secs();
    let w = &sim.world;
    // Wider from higher up, so the lines read at any height (in steps, so the mesh is not made every frame).
    let height = cams.single().map_or(100.0, |c| c.translation().y);
    let step = (height / 60.0).max(1.0).log2().round() as u32;
    let k = (1u32 << step.min(4)) as f32;
    let key = (w.transit.version, w.versions.roads, sim.generation);
    let fresh = last.is_some_and(|(t, v, r, g, s)| (v, r, g, s) == (key.0, key.1, key.2, step) && now - t < 1.0);
    if fresh && !tool.is_changed() && !mode.is_changed() && !hl.is_changed() {
        return;
    }
    *last = Some((now, key.0, key.1, key.2, step));
    let m = lines_mesh(w, only, &tool, map, k);
    if m.is_empty() {
        vis.set_if_neq(Visibility::Hidden);
    } else {
        commands
            .entity(e)
            .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
    }
}

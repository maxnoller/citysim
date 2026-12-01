//! Traffic overlay (`OverlayMode::Traffic`): a light veil dims the map and
//! each direction of every segment gets a strip coloured by its load /
//! capacity (`congestion_in`) in the bands shared with the ui legend:
//! green below `CONGESTION_BUSY`, amber up to `CONGESTION_JAM`, red from it
//! on. Strips follow the road layout (they stop at junction edges) and
//! refresh a few times a second.
//!
//! Parking overlay (`OverlayMode::Parking`): under the same veil, each run of
//! kerb bays is coloured by the share of its spaces taken, in the same bands,
//! and every space on a lot is a small patch, green while free, red while a
//! car stands on it or is on its way to it. Refreshed once a second.
//!
//! Service maps (`OverlayMode::Service`): under the veil, every road in the service's colour where its network has
//! enough, amber where some of its buildings go without, grey where no provider reaches; every building that needs
//! the service a patch, green while served and red while it goes without; providers in the service's colour.
//! Redrawn at every sharing-out (`world.services.version`) or road change.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use citysim_sim::RoadNetwork;

use super::mesh_util::MeshBuilder;
use super::palette::{self, lin, mix};
use super::road_geom::{self, LiveLayout};
use crate::shared::{CONGESTION_BUSY, CONGESTION_JAM, GameSet, OverlayMode, SimWorld};

const REFRESH_SECS: f32 = 0.25;
const STRIP_Y: f32 = 0.30;

#[derive(Component)]
struct TrafficStrips;

#[derive(Component)]
struct Veil;

#[derive(Component)]
struct ParkingPatches;

#[derive(Component)]
struct ServicePatches;

#[derive(Default)]
struct OverlayState {
    layout_key: Option<(u64, u64)>,
    last: f32,
}

pub struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup).add_systems(
            Update,
            (follow_map, draw_traffic, draw_parking, draw_service).in_set(GameSet::Render),
        );
    }
}

/// The veil over a map `s` metres a side (and 400 m round it).
fn veil_mesh(s: f32) -> Mesh {
    let m = 400.0;
    let mut b = MeshBuilder::new();
    b.quad_up(
        [
            Vec3::new(-m, 0.0, -m),
            Vec3::new(s + m, 0.0, -m),
            Vec3::new(s + m, 0.0, s + m),
            Vec3::new(-m, 0.0, s + m),
        ],
        [1.0; 4],
    );
    b.build()
}

/// The veil follows the map's size (a world of another size arrived; it is
/// made for the standard map at start).
fn follow_map(
    sim: Res<SimWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut veil: Query<&mut Mesh3d, With<Veil>>,
    mut made_for: Local<Option<citysim_sim::MapSize>>,
) {
    let map = sim.world.map;
    let was = made_for.replace(map).unwrap_or(citysim_sim::MapSize::STANDARD);
    if was == map {
        return;
    }
    for mut m in &mut veil {
        m.0 = meshes.add(veil_mesh(map.size_m()));
    }
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let veil_mat = materials.add(StandardMaterial {
        base_color: mix(palette::SKY_HORIZON, Color::WHITE, 0.3).with_alpha(0.5),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    commands.spawn((
        Name::new("Traffic veil"),
        Veil,
        Mesh3d(meshes.add(veil_mesh(citysim_sim::MapSize::STANDARD.size_m()))),
        MeshMaterial3d(veil_mat),
        Transform::from_xyz(0.0, 0.22, 0.0),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    commands.spawn((
        Name::new("Parking overlay"),
        ParkingPatches,
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            depth_bias: 4.0,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    commands.spawn((
        Name::new("Service map"),
        ServicePatches,
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            depth_bias: 4.0,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    commands.spawn((
        Name::new("Traffic overlay"),
        TrafficStrips,
        // Opaque, so the (transparent) veil can never be drawn over it.
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            depth_bias: 4.0,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
}

/// Overlay colour for a congestion level (`congestion_in`, 0..=1): one hue
/// per band, with a gentle ramp inside each band (greener when quieter,
/// deeper red when fully stopped) so the band edges stay unmistakable.
pub fn congestion_color(t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t < CONGESTION_BUSY {
        let k = t / CONGESTION_BUSY;
        mix(
            palette::TRAFFIC_FREE,
            mix(palette::TRAFFIC_FREE, palette::TRAFFIC_BUSY, 0.2),
            k,
        )
    } else if t < CONGESTION_JAM {
        let k = (t - CONGESTION_BUSY) / (CONGESTION_JAM - CONGESTION_BUSY);
        mix(
            palette::TRAFFIC_BUSY,
            mix(palette::TRAFFIC_BUSY, palette::TRAFFIC_JAM, 0.3),
            k,
        )
    } else {
        let k = (t - CONGESTION_JAM) / (1.0 - CONGESTION_JAM).max(1e-3);
        mix(palette::TRAFFIC_JAM, palette::shade(palette::TRAFFIC_JAM, 0.7), k)
    }
}

fn strips(roads: &RoadNetwork, layout: &LiveLayout) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    for s in layout.segs() {
        let Some(seg) = s.id.and_then(|id| roads.segments.get(id)) else {
            continue;
        };
        let (t0, t1) = s.span();
        if t1 - t0 < 0.1 {
            continue;
        }
        let h = s.style.h;
        // Forward travel (a -> b) drives on the right (+offset) side.
        for (forward, side) in [(true, 1.0f32), (false, -1.0)] {
            let c = lin(congestion_color(seg.congestion_in(forward)));
            let (o0, o1) = (side * 0.2, side * (h - 0.15));
            road_geom::strip(&mut m, &s.frame, t0, t1, o0.min(o1), o0.max(o1), STRIP_Y, c);
        }
    }
    // Junction surfaces take the colour of their worst approach, so an
    // overloaded junction reads as one red patch.
    for node in layout.nodes() {
        if node.kind != road_geom::NodeKind::Junction {
            continue;
        }
        let mut worst = 0.0f32;
        let mut ring = Vec::with_capacity(node.arms.len() * 2 + 1);
        for arm in &node.arms {
            if let Some(seg) = roads.segments.get(arm.seg) {
                // Travel towards this node is `a -> b` when it is `b`.
                worst = worst.max(seg.congestion_in(seg.b == node.id));
            }
            let h = arm.style.h - 0.15;
            ring.push(arm.at(0.0, -h));
            ring.push(arm.at(0.0, h));
        }
        let col = lin(congestion_color(worst));
        if let Some(r) = &node.ring {
            // Round the ring (the island stays clear), and the arm throats.
            let (c, r0, r1) = (r.center, r.dims.inner_r + 0.2, r.dims.outer_r - 0.15);
            let n = ((r1 * std::f32::consts::TAU) / 2.0).ceil().max(24.0) as usize;
            let at = |k: usize, rad: f32| {
                let a = k as f32 / n as f32 * std::f32::consts::TAU;
                Vec3::new(c.x + rad * a.cos(), STRIP_Y, c.y + rad * a.sin())
            };
            for k in 0..n {
                m.quad_up([at(k, r0), at(k + 1, r0), at(k + 1, r1), at(k, r1)], col);
            }
            for arm in &node.arms {
                let h = arm.style.h - 0.15;
                let inner = (arm.center - c).length() - r1 + 0.5;
                let q = [arm.at(0.0, -h), arm.at(0.0, h), arm.at(-inner, h), arm.at(-inner, -h)];
                m.quad_up(q.map(|p| Vec3::new(p.x, STRIP_Y, p.y)), col);
            }
            continue;
        }
        let ring: Vec<Vec3> = ring.iter().map(|p| Vec3::new(p.x, STRIP_Y, p.y)).collect();
        m.fan_up(Vec3::new(node.pos.x, STRIP_Y, node.pos.y), &ring, col);
    }
    m
}

type StripsQuery = (Entity, &'static mut Visibility);

#[allow(clippy::too_many_arguments)]
fn draw_traffic(
    mut commands: Commands,
    mode: Res<OverlayMode>,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mut state: Local<OverlayState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut strips_q: Query<StripsQuery, (With<TrafficStrips>, Without<Veil>)>,
    mut veil: Query<&mut Visibility, (With<Veil>, Without<TrafficStrips>)>,
    shared: Res<super::roads::SharedLayout>,
) {
    let _t = crate::gfx::dev::systimes::time("overlay::draw_traffic");
    let on = *mode == OverlayMode::Traffic;
    let Ok((entity, mut vis)) = strips_q.single_mut() else {
        return;
    };
    let target = if on { Visibility::Inherited } else { Visibility::Hidden };
    vis.set_if_neq(target);
    // (The veil is under both maps.)
    let veiled = if on || matches!(*mode, OverlayMode::Parking | OverlayMode::Service(_)) || mode.field().is_some() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut v in &mut veil {
        v.set_if_neq(veiled);
    }
    if !on {
        state.last = -1.0;
        return;
    }
    let key = sim.key(sim.world.versions.roads);
    if shared.key != Some(key) {
        return;
    }
    let roads_changed = state.layout_key != Some(key);
    state.layout_key = Some(key);
    let now = time.elapsed_secs();
    if !roads_changed && !mode.is_changed() && now - state.last < REFRESH_SECS && state.last >= 0.0 {
        return;
    }
    state.last = now;
    let m = strips(&sim.world.roads, &shared.live);
    if m.is_empty() {
        commands.entity(entity).insert(Visibility::Hidden); // never remove Mesh3d: see cursor.rs
    } else {
        commands
            .entity(entity)
            .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
    }
}

/// How full the kerbs and car parks are (see the module docs).
fn parking_patches(world: &citysim_sim::World) -> MeshBuilder {
    use citysim_sim::parking::{self, SpotKey};
    let mut m = MeshBuilder::new();
    let ix = &world.parking.index;
    // Kerb: each run of a street side, coloured by its share taken.
    let mut runs: std::collections::BTreeMap<(citysim_sim::SegmentId, u8), (u32, u32)> = Default::default();
    for s in ix.spots() {
        if let SpotKey::Kerb { segment, side, .. } = s.key {
            let e = runs.entry((segment, side)).or_default();
            e.1 += 1;
            if parking::taken(world, s.key) {
                e.0 += 1;
            }
        }
    }
    for ((sid, side), (used, all)) in runs {
        let Some(seg) = world.roads.segments.get(sid) else {
            continue;
        };
        let col = lin(congestion_color(used as f32 / all.max(1) as f32));
        let bays = parking::kerb_bays(world, sid);
        let sign = if side == 1 { 1.0 } else { -1.0 };
        let h = seg.kind.half_width_m();
        for &(a, b) in &bays[side as usize] {
            let n = ((b - a) / 2.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let (t0, t1) = (
                    a + (b - a) * k as f32 / n as f32,
                    a + (b - a) * (k + 1) as f32 / n as f32,
                );
                let p = |t: f32, o: f32| {
                    let q = seg.pose(t, sign * o).pos;
                    Vec3::new(q[0], STRIP_Y, q[1])
                };
                let (o0, o1) = (h + 0.2, h + citysim_sim::balance::KERB_BAY_W_M - 0.1);
                m.quad_up([p(t0, o0), p(t1, o0), p(t1, o1), p(t0, o1)], col);
            }
        }
    }
    // Lots: every space a patch.
    for (b, _) in world.buildings.iter() {
        for (k, (p, h)) in parking::lot_spots(world, b).into_iter().enumerate() {
            let taken = parking::taken(
                world,
                SpotKey::Lot {
                    building: b,
                    k: k as u16,
                },
            );
            let col = lin(congestion_color(if taken { 1.0 } else { 0.0 }));
            let (along, across) = (Vec2::from_angle(h) * 2.2, Vec2::from_angle(h).perp() * 1.1);
            let c = Vec2::from(p);
            let q = [
                c - along - across,
                c + along - across,
                c + along + across,
                c - along + across,
            ];
            m.quad_up(q.map(|v| Vec3::new(v.x, STRIP_Y, v.y)), col);
        }
    }
    m
}

fn draw_parking(
    mut commands: Commands,
    mode: Res<OverlayMode>,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    mut last: Local<Option<(f32, u64)>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<(Entity, &mut Visibility), With<ParkingPatches>>,
) {
    let Ok((entity, mut vis)) = q.single_mut() else { return };
    let on = *mode == OverlayMode::Parking;
    if !on {
        vis.set_if_neq(Visibility::Hidden);
        *last = None;
        return;
    }
    let now = time.elapsed_secs();
    let generation = sim.generation;
    if last.is_some_and(|(t, g)| g == generation && now - t < 1.0) && !mode.is_changed() {
        return;
    }
    *last = Some((now, generation));
    let m = parking_patches(&sim.world);
    if m.is_empty() {
        commands.entity(entity).insert(Visibility::Hidden); // never remove Mesh3d: see cursor.rs
    } else {
        commands
            .entity(entity)
            .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
    }
}

/// The colour of a networked service on its map (the interface's `theme::service_color`).
pub fn service_color(s: citysim_sim::Service) -> Color {
    match s {
        citysim_sim::Service::Power => Color::srgb_u8(0xf2, 0xc9, 0x4c),
        citysim_sim::Service::Water => Color::srgb_u8(0x5a, 0xa9, 0xe6),
        citysim_sim::Service::Sewage => Color::srgb_u8(0x9b, 0x8f, 0x5a),
        citysim_sim::Service::Parking => Color::srgb_u8(0x6f, 0x8f, 0xb3),
    }
}

/// The service map's mesh (see the module docs).
fn service_patches(world: &citysim_sim::World, s: citysim_sim::Service, layout: &LiveLayout) -> MeshBuilder {
    use citysim_sim::services;
    let mut m = MeshBuilder::new();
    let ok = service_color(s);
    let grey = Color::srgb(0.55, 0.57, 0.6);
    for g in layout.segs() {
        let Some(id) = g.id else { continue };
        let (t0, t1) = g.span();
        if t1 - t0 < 0.1 {
            continue;
        }
        let col = match services::road_network(world, s, id) {
            Some(n) if n.supply + n.stored <= 0.0 && n.import <= 0.0 => grey,
            Some(n) if n.short > 0 => mix(palette::TRAFFIC_JAM, palette::TRAFFIC_BUSY, 0.35),
            Some(_) => ok,
            None => grey,
        };
        let h = g.style.h * 0.45;
        road_geom::strip(&mut m, &g.frame, t0, t1, -h, h, STRIP_Y, lin(col));
    }
    for (id, b) in world.buildings.iter() {
        let provider = b.placed.and_then(|p| p.spec().provides).is_some_and(|p| p.0 == s);
        let col = if provider {
            mix(ok, Color::WHITE, 0.15)
        } else if world.services.lack(id).has(s) {
            palette::TRAFFIC_JAM
        } else if services::consumes(world, id, s) {
            palette::TRAFFIC_FREE
        } else {
            continue;
        };
        let q = b.corners().map(Vec2::from);
        let c = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        let q = q.map(|p| p + (c - p).normalize_or_zero() * 1.0);
        m.quad_up(q.map(|v| Vec3::new(v.x, STRIP_Y + 0.02, v.y)), lin(col));
    }
    m
}

/// What the service map was last drawn for: world, roads, sharing-out, service.
type ServiceKey = (u64, u64, u64, Option<citysim_sim::Service>);

#[allow(clippy::too_many_arguments)]
fn draw_service(
    mut commands: Commands,
    mode: Res<OverlayMode>,
    sim: Res<SimWorld>,
    shared: Res<super::roads::SharedLayout>,
    mut last: Local<Option<ServiceKey>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<(Entity, &mut Visibility), With<ServicePatches>>,
) {
    let Ok((entity, mut vis)) = q.single_mut() else { return };
    let OverlayMode::Service(s) = *mode else {
        vis.set_if_neq(Visibility::Hidden);
        *last = None;
        return;
    };
    let w = &sim.world;
    let key = (sim.generation, w.versions.roads, w.services.version, Some(s));
    if *last == Some(key) || shared.key != Some(sim.key(w.versions.roads)) {
        return;
    }
    *last = Some(key);
    let m = service_patches(w, s, &shared.live);
    if m.is_empty() {
        commands.entity(entity).insert(Visibility::Hidden); // never remove Mesh3d: see cursor.rs
    } else {
        commands
            .entity(entity)
            .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue(t: f32) -> f32 {
        Hsla::from(congestion_color(t)).hue
    }

    #[test]
    fn congestion_bands_are_green_amber_red() {
        // Green (hue ~ 90-150) below BUSY.
        for t in [0.0, 0.25, CONGESTION_BUSY - 0.01] {
            assert!((85.0..160.0).contains(&hue(t)), "{t}: {}", hue(t));
        }
        // Amber (hue ~ 25-55) between BUSY and JAM.
        for t in [CONGESTION_BUSY, 0.65, CONGESTION_JAM - 0.01] {
            assert!((25.0..55.0).contains(&hue(t)), "{t}: {}", hue(t));
        }
        // Red (hue < 15 or > 345) from JAM on.
        for t in [CONGESTION_JAM, 0.9, 1.0, 1.5] {
            let h = hue(t);
            assert!(!(15.0..345.0).contains(&h), "{t}: {h}");
        }
    }
}

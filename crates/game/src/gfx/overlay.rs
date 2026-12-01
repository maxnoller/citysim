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
//!
//! Fire, police and health maps (`OverlayMode::Service` of an emergency service): roads by the estimated response of
//! the best station (green within the service's cover, amber up to `shared::COVER_NEAR` times it, red beyond, grey
//! where none reaches; the bands of `shared::cover_band` the ui legend names), the stations in the service's colour;
//! the police map adds crime as translucent red, the health map care as a soft green. Redrawn at a road or building
//! change, when the calls change (`civic.version`, at most once a second) and every few seconds anyway.
//!
//! The refuse map (`OverlayMode::Service(Service::Waste)`): roads in the service's colour where a depot's lorries
//! reach them on a round (`services::segment_response` within `WASTE_ROUND_S`), grey where none does; every building
//! that puts refuse out a patch coloured by how long its refuse has waited (`waste::days_waiting`, the bands of
//! `shared::waste_band`: green under a day, amber up to `WASTE_OVERDUE_DAYS`, red beyond); depots and tips in the
//! service's colour with a white edge, a landfill filled from the back by how full it is (`waste::fill_share`,
//! darker). Redrawn at a road or building change, when `waste.version` moves (at most once a second) and every few
//! seconds anyway.
//!
//! The education map (`OverlayMode::Service(Service::Education)`): every home a patch in the band of
//! `shared::school_band` (the worse of its primary and secondary reach: green with a free place within reach, amber
//! within a catchment whose schools are full, red outside every catchment, grey with no school of the level in town);
//! roads within a school's reach (`services::segment_response` within `cover_s(Education)`, a primary school's
//! catchment) tinted lightly in the service's colour, the rest grey; every school's lot in the service's colour with a
//! white edge, and high over it a ring that fills round from its front by the places taken (`education::taken` /
//! `places`: a deep shade, amber once full, the rest white), so it reads from far off and over the school's walls. The
//! homes' bands come from a sweep over the homes, `EDU_SWEEP_MS` a frame while the map is shown, a pass at most every
//! `EDU_PASS_S` (a band asks every school for its reach: the 1,500 homes of the European demo take 0.5-2 ms, a bigger
//! town more). The map is redrawn when a pass changed a band, at a road or building change, and when a school's places
//! taken or places change (at most once a second).

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use citysim_sim::RoadNetwork;

use super::mesh_util::MeshBuilder;
use super::palette::{self, lin, mix};
use super::road_geom::{self, LiveLayout};
use crate::shared::{
    CARE_SRGB, CONGESTION_BUSY, CONGESTION_JAM, CRIME_SRGB, GameSet, OverlayMode, SchoolBand, SimWorld, cover_band,
    school_band, waste_band,
};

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

/// The police and health maps' translucent tint (crime, care).
#[derive(Component)]
struct ServiceTint;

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
            (follow_map, draw_traffic, draw_parking, draw_service, draw_education).in_set(GameSet::Render),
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
        Name::new("Service map tint"),
        ServiceTint,
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        })),
        // Over the veil (0.22 m, also blended: this one is nearer the camera, so drawn after it), under the roads'
        // strips.
        Transform::from_xyz(0.0, 0.26, 0.0),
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
    let veiled = if on
        || matches!(
            *mode,
            OverlayMode::Parking | OverlayMode::Service(_) | OverlayMode::Transit
        )
        || mode.field().is_some()
    {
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
        citysim_sim::Service::Fire => Color::srgb_u8(0xe0, 0x4a, 0x3a),
        citysim_sim::Service::Police => Color::srgb_u8(0x3f, 0x6f, 0xd8),
        citysim_sim::Service::Health => Color::srgb_u8(0x4c, 0xb8, 0x8a),
        citysim_sim::Service::Waste => Color::srgb_u8(0xb0, 0x8a, 0x4e),
        citysim_sim::Service::Education => Color::srgb_u8(0xa8, 0x7f, 0xe0),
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

/// The emergency services' maps (fire, police, health): every road coloured by the estimated response of the
/// service's best station at its ends (`services::segment_response`, the bands of `shared::cover_band`, blended along
/// the road), the service's stations in its colour. The tint (crime, care) is [`emergency_tint`].
fn emergency_patches(world: &citysim_sim::World, s: citysim_sim::Service, layout: &LiveLayout) -> MeshBuilder {
    use citysim_sim::services;
    let mut m = MeshBuilder::new();
    let band = |secs: Option<f32>| {
        let [r, g, b] = cover_band(s, secs).srgb();
        Color::srgb(r, g, b)
    };
    for g in layout.segs() {
        let Some(id) = g.id else { continue };
        let (t0, t1) = g.span();
        if t1 - t0 < 0.1 {
            continue;
        }
        let [ra, rb] = services::segment_response(world, s, id);
        let len = g.len().max(0.1);
        // Pieces of about 12 m, each in the band of the response interpolated at its middle (the nearer end's when
        // only one end is reached).
        let n = ((t1 - t0) / 12.0).ceil().clamp(1.0, 24.0) as usize;
        let h = g.style.h * 0.45;
        for k in 0..n {
            let (a, b) = (
                t0 + (t1 - t0) * k as f32 / n as f32,
                t0 + (t1 - t0) * (k + 1) as f32 / n as f32,
            );
            let u = ((a + b) * 0.5 / len).clamp(0.0, 1.0);
            let secs = match (ra, rb) {
                (Some(x), Some(y)) => Some(x + (y - x) * u),
                (Some(x), None) if u < 0.5 => Some(x),
                (None, Some(y)) if u >= 0.5 => Some(y),
                _ => None,
            };
            road_geom::strip(&mut m, &g.frame, a, b, -h, h, STRIP_Y, lin(band(secs)));
        }
    }
    // The stations: their lot in the service's colour, a white edge.
    let ok = service_color(s);
    for (_, b) in world.buildings.iter() {
        let Some(p) = b.placed else { continue };
        if p.facility.emergency() != Some(s) {
            continue;
        }
        let q = b.corners().map(Vec2::from);
        let c = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        let outer = q.map(|p| p + (c - p).normalize_or_zero() * 0.5);
        let inner = q.map(|p| p + (c - p).normalize_or_zero() * 1.6);
        m.quad_up(outer.map(|v| Vec3::new(v.x, STRIP_Y + 0.02, v.y)), lin(Color::WHITE));
        m.quad_up(inner.map(|v| Vec3::new(v.x, STRIP_Y + 0.04, v.y)), lin(ok));
    }
    m
}

/// The refuse map (see the module docs).
fn waste_patches(world: &citysim_sim::World, layout: &LiveLayout) -> MeshBuilder {
    use citysim_sim::services::{self, waste};
    use citysim_sim::{Facility, Service};
    let mut m = MeshBuilder::new();
    let ok = service_color(Service::Waste);
    let grey = Color::srgb(0.55, 0.57, 0.6);
    let round = services::cover_s(Service::Waste);
    for g in layout.segs() {
        let Some(id) = g.id else { continue };
        let (t0, t1) = g.span();
        if t1 - t0 < 0.1 {
            continue;
        }
        let reached = services::segment_response(world, Service::Waste, id)
            .iter()
            .any(|r| r.is_some_and(|t| t <= round));
        let col = if reached { mix(ok, Color::WHITE, 0.1) } else { grey };
        let h = g.style.h * 0.35;
        road_geom::strip(&mut m, &g.frame, t0, t1, -h, h, STRIP_Y, lin(col));
    }
    let inset = |b: &citysim_sim::Building, k: f32| {
        let q = b.corners().map(Vec2::from);
        let c = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        q.map(|p| p + (c - p).normalize_or_zero() * k)
    };
    let up = |q: [Vec2; 4], y: f32| q.map(|v| Vec3::new(v.x, y, v.y));
    for (id, b) in world.buildings.iter() {
        match b.placed.map(|p| p.facility) {
            Some(f) if f.is_depot() || f.is_tip() => {
                m.quad_up(up(inset(b, 0.5), STRIP_Y + 0.02), lin(Color::WHITE));
                let inner = inset(b, 1.6);
                m.quad_up(up(inner, STRIP_Y + 0.04), lin(ok));
                if f == Facility::Landfill {
                    // How full: from the back (corners 2, 3) towards the front (1, 0).
                    let s = waste::fill_share(world, id);
                    if s > 0.0 {
                        let q = [
                            inner[3].lerp(inner[0], s),
                            inner[2].lerp(inner[1], s),
                            inner[2],
                            inner[3],
                        ];
                        m.quad_up(up(q, STRIP_Y + 0.06), lin(palette::shade(ok, 0.45)));
                    }
                }
            }
            Some(_) => {}
            None if b.uses.is_empty() => {}
            None => {
                let [r, g, bl] = waste_band(waste::days_waiting(world, id)).srgb();
                m.quad_up(up(inset(b, 1.0), STRIP_Y + 0.02), lin(Color::srgb(r, g, bl)));
            }
        }
    }
    m
}

/// Sample spacing of the police and health maps' tints, metres.
const TINT_STEP: f32 = 32.0;

/// The police map's crime (translucent red where thieves have been, `services::crime_at`) or the health map's care
/// (a soft green where a clinic or hospital is within reach, `services::care_at`, over the built-up land): a grid of
/// `TINT_STEP` quads whose corners carry the value as alpha, so the patches have soft edges. Only where the value is
/// above nothing.
fn emergency_tint(world: &citysim_sim::World, s: citysim_sim::Service) -> MeshBuilder {
    use citysim_sim::{Service, balance, services};
    let mut m = MeshBuilder::new();
    let (rgb, most, f): (_, f32, &dyn Fn([f32; 2]) -> f32) = match s {
        Service::Police => (CRIME_SRGB, 0.85, &|p| services::crime_at(world, p)),
        Service::Health => (CARE_SRGB, 0.38, &|p| services::care_at(world, p)),
        _ => return m,
    };
    // Where to look: the crime cells (and their neighbours), or the map where care can reach.
    let n = (world.map.size_m() / TINT_STEP).ceil() as i32;
    let mut cells: std::collections::BTreeSet<(i32, i32)> = Default::default();
    match s {
        Service::Police => {
            let per = (balance::CRIME_CELL_M / TINT_STEP).round().max(1.0) as i32;
            for &(i, j) in world.services.civic.crime.keys() {
                let (i, j) = (i as i32 * per, j as i32 * per);
                for di in -per - 1..2 * per + 1 {
                    for dj in -per - 1..2 * per + 1 {
                        cells.insert((i + di, j + dj));
                    }
                }
            }
        }
        _ => {
            // Where people live and work (and a cell round it): care matters there.
            for (_, b) in world.buildings.iter() {
                let c = b.center();
                let (i, j) = ((c[0] / TINT_STEP).floor() as i32, (c[1] / TINT_STEP).floor() as i32);
                for di in -1..=1 {
                    for dj in -1..=1 {
                        cells.insert((i + di, j + dj));
                    }
                }
            }
        }
    }
    let mut at: std::collections::HashMap<(i32, i32), f32> = Default::default();
    let mut value = |i: i32, j: i32| -> f32 {
        *at.entry((i, j))
            .or_insert_with(|| f([i as f32 * TINT_STEP, j as f32 * TINT_STEP]).clamp(0.0, 1.0))
    };
    let y = 0.0;
    for (i, j) in cells {
        if i < 0 || j < 0 || i >= n || j >= n {
            continue;
        }
        let v = [value(i, j), value(i + 1, j), value(i + 1, j + 1), value(i, j + 1)];
        if v.iter().all(|&v| v < 0.02) {
            continue;
        }
        let p = |di: i32, dj: i32| Vec3::new((i + di) as f32 * TINT_STEP, y, (j + dj) as f32 * TINT_STEP);
        // (The square root: a single break-in reads, a street of them stands out.)
        let col = |v: f32| [rgb[0], rgb[1], rgb[2], v.sqrt() * most].map(|c| c.max(0.0));
        // (sRGB to linear as `palette::lin` does, alpha kept.)
        let col = |v: f32| {
            let c = col(v);
            let l = lin(Color::srgb(c[0], c[1], c[2]));
            [l[0], l[1], l[2], c[3]]
        };
        m.quad_c(
            [p(0, 0), p(0, 1), p(1, 1), p(1, 0)],
            [col(v[0]), col(v[3]), col(v[2]), col(v[1])],
        );
    }
    m
}

/// What the service map was last drawn for: world, roads, buildings, service.
type ServiceKey = (u64, u64, u64, Option<citysim_sim::Service>);

/// How often an emergency map (and the refuse map) follows its calls and cover (`civic.version`; `waste.version`),
/// and redraws anyway (the measured slowdowns, crime fading; piles growing), seconds.
const EMERGENCY_FOLLOW_S: f32 = 1.0;
const EMERGENCY_EVERY_S: f32 = 4.0;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_service(
    mut commands: Commands,
    mode: Res<OverlayMode>,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    shared: Res<super::roads::SharedLayout>,
    mut last: Local<Option<(ServiceKey, u64, u64, f32)>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<(Entity, &mut Visibility), (With<ServicePatches>, Without<ServiceTint>)>,
    mut tint: Query<(Entity, &mut Visibility), (With<ServiceTint>, Without<ServicePatches>)>,
) {
    let Ok((entity, mut vis)) = q.single_mut() else { return };
    let Ok((tint_e, mut tint_vis)) = tint.single_mut() else {
        return;
    };
    let OverlayMode::Service(s) = *mode else {
        vis.set_if_neq(Visibility::Hidden);
        tint_vis.set_if_neq(Visibility::Hidden);
        *last = None;
        return;
    };
    if s == citysim_sim::Service::Education {
        // (`draw_education` draws it on the same entity.)
        tint_vis.set_if_neq(Visibility::Hidden);
        *last = None;
        return;
    }
    let w = &sim.world;
    let now = time.elapsed_secs();
    let key = (sim.generation, w.versions.roads, w.versions.buildings, Some(s));
    // The networked services' maps follow every sharing-out; the emergency ones their calls and cover, at most once
    // a second, and every few seconds anyway.
    let waste_map = s == citysim_sim::Service::Waste;
    let (sv, cv) = (
        w.services.version,
        if waste_map {
            w.services.waste.version
        } else {
            w.services.civic.version
        },
    );
    if let Some((k, lsv, lcv, at)) = *last
        && k == key
    {
        let due = if s.is_emergency() || waste_map {
            (lcv != cv && now - at >= EMERGENCY_FOLLOW_S) || now - at >= EMERGENCY_EVERY_S
        } else {
            lsv != sv
        };
        if !due {
            return;
        }
    }
    *last = Some((key, sv, cv, now));
    // (Drawn over the shared road layout once it follows these roads.)
    if shared.key != Some(sim.key(w.versions.roads)) {
        *last = None;
        return;
    }
    let l = &shared.live;
    let (m, t) = if s.is_emergency() {
        (emergency_patches(w, s, l), emergency_tint(w, s))
    } else if waste_map {
        (waste_patches(w, l), MeshBuilder::new())
    } else {
        (service_patches(w, s, l), MeshBuilder::new())
    };
    for (e, m) in [(entity, m), (tint_e, t)] {
        if m.is_empty() {
            commands.entity(e).insert(Visibility::Hidden); // never remove Mesh3d: see cursor.rs
        } else {
            commands
                .entity(e)
                .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
        }
    }
}

/// The education map's sweep over the homes: milliseconds a frame, and how often a pass starts (seconds).
const EDU_SWEEP_MS: f64 = 0.5;
const EDU_PASS_S: f32 = 1.0;

/// The homes' bands on the education map, worked out a slice of homes a frame (see the module docs).
#[derive(Default)]
struct SchoolSweep {
    generation: Option<u64>,
    bands: std::collections::HashMap<citysim_sim::BuildingId, SchoolBand>,
    /// Homes still to look at in this pass.
    todo: Vec<citysim_sim::BuildingId>,
    pass_started: f32,
    /// A band changed in this pass.
    changed: bool,
    /// What this pass's work cost so far, milliseconds, and the homes it banded.
    pass_ms: f64,
    pass_homes: usize,
}

impl SchoolSweep {
    /// Work for `budget`; true when a pass ended that changed a band (or the first pass ended).
    fn run(
        &mut self,
        world: &citysim_sim::World,
        generation: u64,
        now: f32,
        budget: super::budget::FrameBudget,
    ) -> bool {
        if self.generation != Some(generation) {
            *self = SchoolSweep {
                generation: Some(generation),
                pass_started: f32::NEG_INFINITY,
                changed: true,
                ..default()
            };
        }
        if self.todo.is_empty() {
            if now - self.pass_started < EDU_PASS_S {
                return false;
            }
            self.pass_started = now;
            self.todo = world
                .buildings
                .iter()
                .filter(|(_, b)| b.has_homes() && !b.is_placed())
                .map(|(id, _)| id)
                .collect();
            // (Popped from the back: the first homes first.)
            self.todo.reverse();
            self.pass_ms = 0.0;
            self.pass_homes = 0;
            if self.todo.is_empty() {
                let had = !self.bands.is_empty();
                self.bands.clear();
                return had;
            }
        }
        let t0 = std::time::Instant::now();
        while let Some(id) = self.todo.pop() {
            if world.buildings.contains_key(id) {
                let band = school_band(world, id);
                if self.bands.insert(id, band) != Some(band) {
                    self.changed = true;
                }
                self.pass_homes += 1;
            }
            if budget.spent() {
                break;
            }
        }
        self.pass_ms += t0.elapsed().as_secs_f64() * 1000.0;
        if !self.todo.is_empty() {
            return false;
        }
        debug!(
            "education map: {} homes banded in {:.2} ms",
            self.pass_homes, self.pass_ms
        );
        // Homes gone since.
        let before = self.bands.len();
        self.bands
            .retain(|&id, _| world.buildings.get(id).is_some_and(|b| b.has_homes()));
        std::mem::take(&mut self.changed) || self.bands.len() != before
    }
}

/// The education map's places taken round a school's lot (a deep shade of the service's colour).
const SCHOOL_TAKEN: Color = Color::srgb(0.30, 0.17, 0.55);

/// Height of the education map's gauges over the schools (above the tallest school, its ridge turret's finial).
const GAUGE_Y: f32 = 24.0;

/// A gauge ring of outer radius `r1` round `c`, high over the ground: the first `share` of it from `front` round
/// clockwise (seen from above) in `fill`, the rest white, on a dark rim.
fn gauge(m: &mut MeshBuilder, c: Vec2, front: Vec2, r1: f32, share: f32, fill: Color) {
    let n = 40;
    let r0 = r1 - (r1 * 0.3).clamp(1.6, 2.6);
    let a0 = front.y.atan2(front.x);
    let at = |t: f32, r: f32, y: f32| {
        // (The angle grows from +x towards +z: clockwise seen from above, north up.)
        let a = a0 + t * std::f32::consts::TAU;
        Vec3::new(c.x + r * a.cos(), y, c.y + r * a.sin())
    };
    let rim = lin(Color::srgb(0.16, 0.15, 0.2));
    for k in 0..n {
        let (t0, t1) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
        m.quad_up(
            [
                at(t0, r0 - 0.35, GAUGE_Y - 0.05),
                at(t1, r0 - 0.35, GAUGE_Y - 0.05),
                at(t1, r1 + 0.35, GAUGE_Y - 0.05),
                at(t0, r1 + 0.35, GAUGE_Y - 0.05),
            ],
            rim,
        );
        // The piece the share covers, then the rest.
        let cut = ((share - t0) / (t1 - t0)).clamp(0.0, 1.0);
        let tc = t0 + (t1 - t0) * cut;
        for (u0, u1, col) in [(t0, tc, fill), (tc, t1, Color::WHITE)] {
            if u1 - u0 > 1e-5 {
                m.quad_up(
                    [
                        at(u0, r0, GAUGE_Y),
                        at(u1, r0, GAUGE_Y),
                        at(u1, r1, GAUGE_Y),
                        at(u0, r1, GAUGE_Y),
                    ],
                    lin(col),
                );
            }
        }
    }
}

/// The schools' places taken and places, by school: what the map's fill shows.
fn school_fills(world: &citysim_sim::World) -> Vec<(citysim_sim::BuildingId, u32, u32)> {
    use citysim_sim::services::education;
    world
        .buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|p| p.facility.school_level().is_some()))
        .map(|(id, _)| (id, education::taken(world, id), education::places(world, id)))
        .collect()
}

/// The education map's mesh (see the module docs).
fn education_patches(
    world: &citysim_sim::World,
    layout: &LiveLayout,
    bands: &std::collections::HashMap<citysim_sim::BuildingId, SchoolBand>,
) -> MeshBuilder {
    use citysim_sim::services::{self, education};
    use citysim_sim::{BuildingId, Service};
    let mut m = MeshBuilder::new();
    let ok = service_color(Service::Education);
    let grey = Color::srgb(0.55, 0.57, 0.6);
    let reach = services::cover_s(Service::Education);
    let schools = world
        .buildings
        .values()
        .any(|b| b.placed.is_some_and(|p| p.facility.school_level().is_some()));
    for g in layout.segs() {
        let Some(id) = g.id else { continue };
        let (t0, t1) = g.span();
        if t1 - t0 < 0.1 {
            continue;
        }
        let near = schools
            && services::segment_response(world, Service::Education, id)
                .iter()
                .any(|r| r.is_some_and(|t| t <= reach));
        let col = if near { mix(ok, Color::WHITE, 0.45) } else { grey };
        let h = g.style.h * 0.35;
        road_geom::strip(&mut m, &g.frame, t0, t1, -h, h, STRIP_Y, lin(col));
    }
    let inset = |b: &citysim_sim::Building, k: f32| {
        let q = b.corners().map(Vec2::from);
        let c = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        q.map(|p| p + (c - p).normalize_or_zero() * k)
    };
    let up = |q: [Vec2; 4], y: f32| q.map(|v| Vec3::new(v.x, y, v.y));
    let rgb = |c: [f32; 3]| Color::srgb(c[0], c[1], c[2]);
    // Homes in their band (those the sweep has not reached yet are left out).
    let mut ids: Vec<(&BuildingId, &SchoolBand)> = bands.iter().collect();
    ids.sort_by_key(|x| *x.0);
    for (&id, &band) in ids {
        let Some(b) = world.buildings.get(id) else { continue };
        m.quad_up(up(inset(b, 1.0), STRIP_Y + 0.02), lin(rgb(band.srgb())));
    }
    // The schools: the lot in the service's colour with a white edge (amber once full), and over it, above the
    // roofs, a ring that fills round from the front by the places taken: it reads from far off and over the school's
    // own walls and yards.
    for (id, b) in world.buildings.iter() {
        if !b.placed.is_some_and(|p| p.facility.school_level().is_some()) {
            continue;
        }
        let (taken, places) = (education::taken(world, id), education::places(world, id));
        let full = places > 0 && taken >= places;
        let share = if places == 0 {
            0.0
        } else {
            (taken as f32 / places as f32).clamp(0.0, 1.0)
        };
        let edge = if full {
            rgb(SchoolBand::Full.srgb())
        } else {
            Color::WHITE
        };
        m.quad_up(up(inset(b, 0.5), STRIP_Y + 0.02), lin(edge));
        m.quad_up(up(inset(b, 1.8), STRIP_Y + 0.04), lin(ok));
        let q = b.corners().map(Vec2::from);
        let c = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        let front = ((q[0] + q[1]) * 0.5 - c).normalize_or(Vec2::Y);
        let r1 = (q[0].distance(q[1]).min(q[1].distance(q[2])) * 0.3).clamp(5.0, 10.0);
        gauge(&mut m, c, front, r1, share, if full { edge } else { SCHOOL_TAKEN });
    }
    m
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_education(
    mut commands: Commands,
    mode: Res<OverlayMode>,
    sim: Res<SimWorld>,
    time: Res<Time<Real>>,
    shared: Res<super::roads::SharedLayout>,
    mut sweep: Local<SchoolSweep>,
    mut last: Local<Option<((u64, u64, u64), Vec<(citysim_sim::BuildingId, u32, u32)>, f32)>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<Entity, With<ServicePatches>>,
) {
    if *mode != OverlayMode::Service(citysim_sim::Service::Education) {
        *last = None;
        return;
    }
    let _t = crate::gfx::dev::systimes::time("overlay::draw_education");
    let Ok(entity) = q.single_mut() else { return };
    let w = &sim.world;
    let now = time.elapsed_secs();
    let budget = super::budget::FrameBudget::start(EDU_SWEEP_MS);
    let swept = sweep.run(w, sim.generation, now, budget);
    let key = (sim.generation, w.versions.roads, w.versions.buildings);
    let fills = school_fills(w);
    let due = match &*last {
        None => true,
        // (Schools send no vehicles: their reach changes with the roads alone.)
        Some((k, f, at)) => *k != key || swept || (*f != fills && now - at >= EMERGENCY_FOLLOW_S),
    };
    if !due {
        return;
    }
    *last = Some((key, fills, now));
    // (Drawn over the shared road layout once it follows these roads.)
    if shared.key != Some(sim.key(w.versions.roads)) {
        *last = None;
        return;
    }
    let l = &shared.live;
    let t0 = std::time::Instant::now();
    let m = education_patches(w, l, &sweep.bands);
    debug!(
        "education map: drawn in {:.2} ms ({} homes)",
        t0.elapsed().as_secs_f64() * 1000.0,
        sweep.bands.len()
    );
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

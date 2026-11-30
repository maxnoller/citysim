//! Draws `world.roads` (the graph only — never the grid) with the geometry
//! from `road_geom`. The network is split into square chunks; after a road
//! edit only the chunks whose pieces the live layout redid
//! ([`road_geom::LiveLayout`]) or whose driveway mouths moved are hashed
//! again, and only those whose hash changed are re-meshed.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap};
use std::hash::Hasher;

use bevy::prelude::*;

use super::buildings::DrivewayMouths;
use super::mesh_util::MeshBuilder;
use super::road_geom::{self, LAYOUT_CHUNK_M, SegLayout, chunk_of};
use super::scene::{QUALITY_REMESH_MS, QualityApplied, WorldMaterials, drawn_quality};
use crate::shared::{GameSet, GraphicsQuality, SimWorld};

const CHUNK: f32 = LAYOUT_CHUNK_M;

#[derive(Default)]
struct RoadChunks {
    /// The world (generation), layout serial and driveway mouths version
    /// the chunks follow.
    generation: Option<u64>,
    serial: Option<u64>,
    mouths: Option<u64>,
    quality: Option<GraphicsQuality>,
    /// Chunks to hash again (and re-mesh where the hash changed), as
    /// `(y, x)` so they are done row by row.
    dirty: BTreeSet<(i32, i32)>,
    /// Per chunk: hash of its pieces, the road mesh and the lamp-light
    /// mesh entities (`None` while that mesh would be empty: Bevy warns
    /// about meshes without vertices).
    chunks: HashMap<IVec2, (u64, Option<Entity>, Option<Entity>)>,
}

/// Additive material of the street lamps' light pools; its brightness
/// follows the night (set by `daynight`).
#[derive(Resource, Clone)]
pub struct LampPools {
    pub material: Handle<StandardMaterial>,
}

/// Marker for the light pool meshes (shown only after dusk).
#[derive(Component)]
pub struct LampPoolMesh;

/// Radius of a lamp's light pool on the ground, m.
const POOL_R: f32 = 7.5;

/// The driveway mouths along a segment's sides (sorted), which its
/// pavement keeps clear.
fn avoid_of(s: &SegLayout, mouths: &DrivewayMouths) -> Vec<Vec2> {
    if s.style.walk <= 0.0 {
        return Vec::new();
    }
    let reach = s.style.outer() + 2.0;
    let pts: Vec<Vec2> = s.frame.pts.iter().map(|p| p.1).collect();
    let lo = pts.iter().fold(Vec2::splat(f32::MAX), |a, p| a.min(*p)) - reach;
    let hi = pts.iter().fold(Vec2::splat(f32::MIN), |a, p| a.max(*p)) + reach;
    let mut avoid: Vec<Vec2> = mouths
        .within(lo, hi)
        .filter(|&p| {
            pts.windows(2)
                .map(|w| super::land::point_seg(p, w[0], w[1]))
                .fold(f32::MAX, f32::min)
                < reach
        })
        .collect();
    avoid.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    avoid
}

pub struct RoadsPlugin;

impl Plugin for RoadsPlugin {
    fn build(&self, app: &mut App) {
        crate::gfx::follow::needed(app);
        app.init_resource::<SharedLayout>()
            .init_resource::<super::budget::SharedRemesh>()
            .add_systems(PreStartup, init_pools)
            .add_systems(Update, update_layout.after(GameSet::Sim).before(GameSet::Render))
            .add_systems(
                Update,
                rebuild_roads
                    .in_set(GameSet::Render)
                    .in_set(super::follow::Rebuild::Roads)
                    .after(super::buildings::BuildingsSync),
            );
    }
}

/// The road layout of the current roads (`road_geom::LiveLayout`: junction
/// shapes and arm cuts), brought up to date once per road edit for
/// everything drawn along the roads (roads, junction furniture, the
/// overlays, the quays), before `GameSet::Render`. Only what an edit changed
/// is laid out again; `change` says what that was, `serial` counts the
/// updates (a reader that missed one redoes everything).
#[derive(Resource, Default)]
pub struct SharedLayout {
    pub key: Option<(u64, u64)>,
    pub live: road_geom::LiveLayout,
    pub serial: u64,
    pub change: road_geom::LayoutChange,
}

impl SharedLayout {
    /// What changed since a reader saw update `seen`: `None` when it must
    /// redo everything (a new world, or it missed an update).
    pub fn change_since(&self, seen: Option<u64>) -> Option<&road_geom::LayoutChange> {
        match seen {
            Some(s) if s == self.serial => Some(&EMPTY_CHANGE),
            Some(s) if s + 1 == self.serial && !self.change.all => Some(&self.change),
            _ => None,
        }
    }
}

static EMPTY_CHANGE: std::sync::LazyLock<road_geom::LayoutChange> = std::sync::LazyLock::new(Default::default);

fn update_layout(sim: Res<SimWorld>, mut shared: ResMut<SharedLayout>) {
    let _t = crate::gfx::dev::systimes::time("roads::update_layout");
    let key = sim.key(sim.world.versions.roads);
    if shared.key == Some(key) {
        return;
    }
    if shared.key.is_none_or(|k| k.0 != key.0) {
        // Another world: laid out from nothing.
        shared.live = road_geom::LiveLayout::default();
    }
    shared.key = Some(key);
    let change = shared.live.update(&sim.world);
    shared.change = change;
    shared.serial += 1;
}

fn init_pools(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(LampPools {
        material: materials.add(StandardMaterial {
            base_color: Color::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Add,
            ..default()
        }),
    });
}

#[allow(clippy::too_many_arguments)]
fn rebuild_roads(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mut state: Local<RoadChunks>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Res<WorldMaterials>,
    pools: Res<LampPools>,
    (requested, applied): (Res<GraphicsQuality>, Option<Res<QualityApplied>>),
    mouths: Res<DrivewayMouths>,
    shared: Res<SharedLayout>,
    rebuild: Res<super::follow::RebuildBudget>,
    (mut remesh, frame): (
        ResMut<super::budget::SharedRemesh>,
        Option<Res<bevy::diagnostic::FrameCount>>,
    ),
) {
    let _t = crate::gfx::dev::systimes::time("roads::rebuild_roads");
    if shared.key != Some(sim.key(sim.world.versions.roads)) {
        return;
    }
    let live = &shared.live;
    let quality = drawn_quality(applied.as_deref(), *requested);
    let st = &mut *state;
    // Another world: everything at once (behind the loading card).
    let new_world = st.generation != Some(sim.generation);
    let mut all = new_world;
    if new_world {
        st.generation = Some(sim.generation);
    }
    // Chunks whose pieces the layout redid (where they were and are).
    if st.serial != Some(shared.serial) {
        match shared.change_since(st.serial) {
            Some(ch) => {
                for &a in &ch.anchors {
                    let c = chunk_of(a, CHUNK);
                    st.dirty.insert((c.y, c.x));
                }
            }
            None => all = true,
        }
        st.serial = Some(shared.serial);
    }
    // Chunks of the segments beside driveway mouths that came or went.
    if st.mouths != Some(mouths.version) {
        match st.mouths.and_then(|v| mouths.changed_since(v)) {
            Some(points) => {
                for p in points {
                    for s in live.segs_near(p) {
                        let c = chunk_of(road_geom::seg_anchor(s), CHUNK);
                        st.dirty.insert((c.y, c.x));
                    }
                }
            }
            None => all = true,
        }
        st.mouths = Some(mouths.version);
    }
    // Street furniture follows the quality: every chunk, a few a frame.
    if st.quality != Some(quality) {
        st.quality = Some(quality);
        all = true;
    }
    if all {
        for c in live.chunks().into_iter().chain(st.chunks.keys().copied()) {
            st.dirty.insert((c.y, c.x));
        }
    }
    if st.dirty.is_empty() {
        return;
    }
    let whole = new_world || st.chunks.is_empty();
    let furniture: f32 = match quality {
        GraphicsQuality::Low => 0.0,
        GraphicsQuality::Medium => 0.5,
        GraphicsQuality::High => 1.0,
    };
    let mut rebuilt = 0;
    // A quality switch shares the frame's re-mesh budget with the trees;
    // an edit's chunks share the frame's rebuild budget with the other
    // caches.
    let budget = remesh.begin(frame.as_deref(), QUALITY_REMESH_MS);
    let share = rebuild.share();
    let order: Vec<(i32, i32)> = st.dirty.iter().copied().collect();
    for (y, x) in order {
        let c = IVec2::new(x, y);
        let (nodes, segs) = live.chunk(c);
        if nodes.is_empty() && segs.is_empty() {
            // No roads there any more.
            st.dirty.remove(&(y, x));
            if let Some((_, e, g)) = st.chunks.remove(&c) {
                for e in e.into_iter().chain(g) {
                    commands.entity(e).despawn();
                }
            }
            continue;
        }
        // The chunk's pieces with their driveway mouths, hashed.
        let segs: Vec<SegLayout> = segs
            .into_iter()
            .map(|s| SegLayout {
                avoid: avoid_of(s, &mouths),
                ..s.clone()
            })
            .collect();
        let mut h = DefaultHasher::new();
        for n in &nodes {
            h.write_u8(1);
            road_geom::hash_node(n, &mut h);
        }
        for s in &segs {
            h.write_u8(2);
            road_geom::hash_seg(s, &mut h);
        }
        h.write_u32(furniture.to_bits());
        let hash = h.finish();
        if st.chunks.get(&c).is_some_and(|(h, _, _)| *h == hash) {
            st.dirty.remove(&(y, x));
            continue;
        }
        // A quality change or a road edit: a few chunks a frame (the rest
        // next frame; a plan built in parts appears piece by piece anyway).
        // A new world: all at once.
        if !whole && ((rebuilt > 0 && budget.spent()) || !share.may_start(rebuilt)) {
            break;
        }
        st.dirty.remove(&(y, x));
        let mut m = MeshBuilder::new();
        let mut glow = MeshBuilder::new();
        for n in &nodes {
            road_geom::mesh_node(&mut m, n);
            if let Some(r) = &n.ring {
                for (_, tip) in super::ring_geom::lamp_spots(n, r) {
                    road_geom::light_pool(&mut glow, tip, POOL_R, road_geom::WALK_Y + 0.025, Color::WHITE);
                }
            }
        }
        for s in &segs {
            road_geom::mesh_segment(&mut m, s);
            road_geom::road_detail(&mut m, s, furniture);
            for (_, tip) in road_geom::lamp_spots(s) {
                road_geom::light_pool(&mut glow, tip, POOL_R, road_geom::WALK_Y + 0.025, Color::WHITE);
            }
        }
        rebuilt += 1;
        let (h, e, g) = st.chunks.entry(c).or_insert((hash, None, None));
        *h = hash;
        // A chunk can hold a node without a surface of its own, and most
        // chunks hold no lamps: empty meshes get no entity at all.
        match (e.as_ref(), m.is_empty()) {
            (Some(&ent), false) => {
                commands.entity(ent).insert(Mesh3d(meshes.add(m.build())));
            }
            (None, false) => {
                *e = Some(
                    commands
                        .spawn((
                            Name::new(format!("Roads {c}")),
                            Mesh3d(meshes.add(m.build())),
                            MeshMaterial3d(mats.lit.clone()),
                            Transform::default(),
                        ))
                        .id(),
                );
            }
            (Some(&ent), true) => {
                commands.entity(ent).despawn();
                *e = None;
            }
            (None, true) => {}
        }
        match (g.as_ref(), glow.is_empty()) {
            (Some(&ent), false) => {
                commands.entity(ent).insert(Mesh3d(meshes.add(glow.build())));
            }
            (None, false) => {
                *g = Some(
                    commands
                        .spawn((
                            Name::new(format!("Lamp light {c}")),
                            LampPoolMesh,
                            Mesh3d(meshes.add(glow.build())),
                            MeshMaterial3d(pools.material.clone()),
                            Transform::default(),
                            Visibility::Hidden,
                            bevy::light::NotShadowCaster,
                        ))
                        .id(),
                );
            }
            (Some(&ent), true) => {
                commands.entity(ent).despawn();
                *g = None;
            }
            (None, true) => {}
        }
    }
    remesh.end(&budget);
    debug!("roads: rebuilt {rebuilt} of {} chunks", st.chunks.len());
}

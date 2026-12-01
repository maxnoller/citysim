//! Zoning on the ground.
//!
//! Zones are drawn only while they matter: in `OverlayMode::Zones` or while
//! a zoning tool is active (a 40 % fill and a bright outline round each
//! zoned area, on the edges where the neighbour's zone differs; with the
//! tool, faint outlines on the empty land that can be zoned). The rest of
//! the time the ground carries no zone colour at all.
//!
//! Drawn per zoning cell on whatever lattice it belongs to (rotated quads
//! along curved and rotated roads), each cell fitted clear of the drawn
//! roads. Chunked; a chunk is re-meshed only when its cells change while
//! the overlay is showing. Hiding it just hides the chunk entities.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use citysim_sim::{CellRef, Zone};

use super::follow::{DirtyChunks, WorldChanges};
use super::heights;
use super::land::{self, CellView, RoadEdges};
use super::mesh_util::MeshBuilder;
use super::palette::{self, lin};
use crate::shared::{ActiveTool, GameSet, OverlayMode, SimWorld};

/// Chunk size, metres.
const CHUNK_M: f32 = 256.0;

pub fn zone_color(zone: Zone) -> Color {
    match zone {
        Zone::Residential => palette::ZONE_RES,
        Zone::Commercial => palette::ZONE_COM,
        Zone::Industrial => palette::ZONE_IND,
        Zone::Mixed => palette::ZONE_MIX,
        Zone::Houses => palette::ZONE_HOUSES,
        Zone::Square => palette::ZONE_SQUARE,
    }
}

/// Whether the zone overlay is showing.
pub fn full_overlay(mode: OverlayMode, tool: ActiveTool) -> bool {
    mode == OverlayMode::Zones || matches!(tool, ActiveTool::Zone(_))
}

#[derive(Resource)]
struct ZoneMaterial(Handle<StandardMaterial>);

#[derive(Default)]
struct ZoneChunks {
    shown: bool,
    /// Whether the empty zoneable land is gathered too (a zone tool is on).
    land: Option<bool>,
    /// Each chunk's cells as drawn (`land::cells_by_chunk`), kept up to date
    /// from the change log, also while the overlay is hidden.
    cells: HashMap<IVec2, Vec<CellView>>,
    /// The zone of every gathered cell (outlines look at the neighbours').
    zones: HashMap<CellRef, Zone>,
    /// Chunks whose cells may be out of date, and whose meshes may be.
    stale: DirtyChunks,
    remesh: HashSet<IVec2>,
    chunks: HashMap<IVec2, (u64, Entity, bool)>,
}

/// Milliseconds a frame for gathering cells and meshing chunks while the
/// overlay shows (at least one piece a frame), and for keeping the cells
/// up to date while it is hidden. Its first showing in a big city gathered
/// and meshed every chunk in one frame (40-70 ms); now the cells are kept
/// as the city changes and the meshes fill in over a few frames, nearest the
/// camera first.
const ZONE_MS: f64 = 3.0;
const HIDDEN_MS: f64 = 0.5;
/// How far from a change a chunk's cells can change (their fit follows the
/// road edges near them; outlines look at the neighbours).
const REACH_M: f32 = 64.0;
/// Chunks gathered in one pass (each pass walks every cell once).
const BATCH: usize = 16;

pub struct ZonesPlugin;

impl Plugin for ZonesPlugin {
    fn build(&self, app: &mut App) {
        crate::gfx::follow::needed(app);
        app.add_systems(Startup, setup)
            .add_systems(Update, rebuild_zones.in_set(GameSet::Render).after(land::LandUpdate));
    }
}

fn setup(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(ZoneMaterial(materials.add(StandardMaterial {
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        fog_enabled: true,
        ..default()
    })));
}

/// Hash of a chunk's cells (their place and zone).
fn chunk_hash(cells: &[CellView], zones: &HashMap<CellRef, Zone>) -> u64 {
    let mut h = DefaultHasher::new();
    for c in cells {
        c.cell.hash(&mut h);
        c.zone.hash(&mut h);
        for p in &c.poly {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
        }
        // Outlines depend on the neighbours.
        for n in &c.edge_nbrs {
            n.and_then(|n| zones.get(&n)).hash(&mut h);
        }
    }
    h.finish()
}

fn chunk_mesh(cells: &[CellView], zones: &HashMap<CellRef, Zone>) -> Option<Mesh> {
    let mut m = MeshBuilder::new();
    let y = heights::ZONE;
    let (fill_a, line_a) = (0.4, 1.0);
    let line_w = 0.6;
    for c in cells {
        let n = c.poly.len();
        let centre = c.poly_center();
        let Some(z) = c.zone else {
            // Empty zoneable land (shown while zoning): a faint cell.
            let shrink = |p: Vec2| p + (centre - p).normalize_or_zero() * 0.45;
            let q: Vec<Vec2> = c.poly.iter().map(|&p| shrink(p)).collect();
            for k in 1..n - 1 {
                m.tri_up(
                    Vec3::new(q[0].x, y, q[0].y),
                    Vec3::new(q[k].x, y, q[k].y),
                    Vec3::new(q[k + 1].x, y, q[k + 1].y),
                    lin(Color::WHITE.with_alpha(0.07)),
                );
            }
            for k in 0..n {
                let (a, b) = (q[k], q[(k + 1) % n]);
                let inward = ((a + b) * 0.5 - centre).normalize_or_zero() * -0.22;
                m.quad_up(
                    [a, b, b + inward, a + inward].map(|p| Vec3::new(p.x, y + 0.005, p.y)),
                    lin(Color::WHITE.with_alpha(0.32)),
                );
            }
            continue;
        };
        let base = zone_color(z);
        let fill = lin(base.with_alpha(fill_a));
        let line = lin(palette::mix(base, Color::WHITE, 0.45).with_alpha(line_a));
        for k in 1..n - 1 {
            m.tri_up(
                Vec3::new(c.poly[0].x, y, c.poly[0].y),
                Vec3::new(c.poly[k].x, y, c.poly[k].y),
                Vec3::new(c.poly[k + 1].x, y, c.poly[k + 1].y),
                fill,
            );
        }
        // Outline on edges where the land beyond shows a different zone.
        for k in 0..n {
            if c.edge_nbrs[k].and_then(|nb| zones.get(&nb)) == Some(&z) {
                continue;
            }
            let (a, b) = (c.poly[k], c.poly[(k + 1) % n]);
            let inward = ((a + b) * 0.5 - centre).normalize_or_zero() * -line_w;
            m.quad_up(
                [a, b, b + inward, a + inward].map(|p| Vec3::new(p.x, y + 0.01, p.y)),
                line,
            );
        }
    }
    (!m.is_empty()).then(|| m.build())
}

#[allow(clippy::too_many_arguments)]
fn rebuild_zones(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mode: Res<OverlayMode>,
    tool: Res<ActiveTool>,
    mat: Res<ZoneMaterial>,
    mut state: Local<ZoneChunks>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut vis: Query<&mut Visibility>,
    edges: Res<RoadEdges>,
    mut fits: ResMut<land::FitCache>,
    changes: Res<WorldChanges>,
    cams: Query<&GlobalTransform, With<crate::shared::WorldCamera>>,
) {
    let _t = crate::gfx::dev::systimes::time("zones::rebuild_zones");
    use citysim_sim::changes::Kind;
    let st = &mut *state;
    let show = full_overlay(*mode, *tool);
    if show != st.shown {
        st.shown = show;
        let v = if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        for (_, e, has_mesh) in st.chunks.values() {
            if let Ok(mut vis) = vis.get_mut(*e) {
                vis.set_if_neq(if *has_mesh { v } else { Visibility::Hidden });
            }
        }
    }
    // While a zone tool is active the empty zoneable land shows too: every
    // chunk is gathered again.
    let land = matches!(*tool, ActiveTool::Zone(_));
    if st.land != Some(land) {
        st.land = Some(land);
        st.stale.all = true;
    }
    st.stale.mark(&changes, &[Kind::Grid, Kind::Roads], CHUNK_M, REACH_M);
    // The cells follow the drawn road edges: wait until they do.
    if st.stale.is_empty() && st.remesh.is_empty() || edges.key != Some(sim.key(sim.world.versions.roads)) {
        return;
    }
    if st.stale.all {
        st.stale.clear_all();
        let n = (citysim_sim::MAP_SIZE_M / CHUNK_M).ceil() as i32;
        for y in -1..=n {
            for x in -1..=n {
                st.stale.insert(IVec2::new(x, y));
            }
        }
    }
    let budget = super::budget::FrameBudget::start(if show { ZONE_MS } else { HIDDEN_MS });
    let eye = cams
        .single()
        .map_or(Vec2::ZERO, |t| Vec2::new(t.translation().x, t.translation().z));
    let near_first = |set: &mut Vec<IVec2>| {
        let d = |c: &IVec2| ((c.as_vec2() + 0.5) * CHUNK_M).distance_squared(eye);
        set.sort_by(|a, b| d(a).total_cmp(&d(b)));
    };
    // Gather the stale chunks' cells, a batch at a time.
    let world = &sim.world;
    let mut passes = 0;
    while !st.stale.is_empty() && (passes == 0 || !budget.spent()) {
        passes += 1;
        let mut todo: Vec<IVec2> = st.stale.chunks().collect();
        near_first(&mut todo);
        todo.truncate(BATCH);
        let batch: HashSet<IVec2> = todo.iter().copied().collect();
        let mut got = land::cells_by_chunk_where(
            world,
            &edges,
            &mut fits,
            CHUNK_M,
            |z| z.zone.is_some() || (land && z.building.is_none()),
            |k| batch.contains(&k),
        );
        for c in todo {
            st.stale.clear(c);
            for v in st.cells.remove(&c).into_iter().flatten() {
                st.zones.remove(&v.cell);
            }
            if let Some(list) = got.remove(&c) {
                for v in &list {
                    if let Some(z) = v.zone {
                        st.zones.insert(v.cell, z);
                    }
                }
                st.cells.insert(c, list);
            }
            // (Outlines look across into the chunks round it.)
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let n = c + IVec2::new(dx, dy);
                    if st.cells.contains_key(&n) || st.chunks.contains_key(&n) {
                        st.remesh.insert(n);
                    }
                }
            }
        }
    }
    // Mesh what changed, while the overlay shows.
    if !show {
        return;
    }
    let mut todo: Vec<IVec2> = st.remesh.iter().copied().collect();
    near_first(&mut todo);
    for (done, c) in todo.into_iter().enumerate() {
        if done > 0 && budget.spent() {
            break;
        }
        st.remesh.remove(&c);
        let cells = st.cells.get(&c).map(Vec::as_slice).unwrap_or(&[]);
        let hash = chunk_hash(cells, &st.zones);
        if st.chunks.get(&c).is_some_and(|(h, _, _)| *h == hash) {
            continue;
        }
        let mesh = chunk_mesh(cells, &st.zones);
        match (mesh, st.chunks.get_mut(&c)) {
            (Some(mesh), Some((h, e, has_mesh))) => {
                *h = hash;
                *has_mesh = true;
                commands
                    .entity(*e)
                    .insert((Mesh3d(meshes.add(mesh)), Visibility::Inherited));
            }
            (Some(mesh), None) => {
                let e = commands
                    .spawn((
                        Name::new("Zones"),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(mat.0.clone()),
                        Transform::default(),
                        Visibility::Inherited,
                        NotShadowCaster,
                    ))
                    .id();
                st.chunks.insert(c, (hash, e, true));
            }
            (None, Some((h, e, has_mesh))) => {
                *h = hash;
                *has_mesh = false;
                // Hide, never remove Mesh3d (see cursor.rs).
                commands.entity(*e).insert(Visibility::Hidden);
            }
            (None, None) => {}
        }
    }
}

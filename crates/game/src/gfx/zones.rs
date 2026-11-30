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

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use citysim_sim::{CellRef, Zone};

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

/// Grid and roads keys, and whether empty land shows.
type ChunkKey = ((u64, u64), (u64, u64), bool);

#[derive(Default)]
struct ZoneChunks {
    /// Grid and roads keys the chunks were last built for.
    key: Option<ChunkKey>,
    shown: bool,
    chunks: HashMap<IVec2, (u64, Entity, bool)>,
    /// Chunks the world's changes reached since they were last made (kept
    /// while the overlay is hidden), and the world and land setting the
    /// rest were made for.
    dirty: crate::gfx::follow::DirtyChunks,
    made_for: Option<(u64, bool)>,
}

/// How far from a change of the zoning or the roads a chunk's drawing can
/// change (the cells' fit, their land shapes, the neighbours across their
/// edges), metres.
const CHANGE_REACH_M: f32 = 24.0;

pub struct ZonesPlugin;

impl Plugin for ZonesPlugin {
    fn build(&self, app: &mut App) {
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
    changes: Option<Res<crate::gfx::follow::WorldChanges>>,
) {
    let _t = crate::gfx::dev::systimes::time("zones::rebuild_zones");
    use citysim_sim::changes::Kind;
    if let Some(ch) = &changes {
        state
            .dirty
            .mark(ch, &[Kind::Grid, Kind::Roads], CHUNK_M, CHANGE_REACH_M);
    }
    let show = full_overlay(*mode, *tool);
    if show != state.shown {
        state.shown = show;
        let v = if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        for (_, e, has_mesh) in state.chunks.values() {
            if let Ok(mut vis) = vis.get_mut(*e) {
                vis.set_if_neq(if *has_mesh { v } else { Visibility::Hidden });
            }
        }
    }
    // Re-mesh only while showing; a hidden overlay catches up when shown.
    // While a zone tool is active the empty zoneable land shows too.
    let land = matches!(*tool, ActiveTool::Zone(_));
    let key = (
        sim.key(sim.world.versions.grid),
        sim.key(sim.world.versions.roads),
        land,
    );
    if !show || state.key == Some(key) {
        return;
    }
    state.key = Some(key);
    let world = &sim.world;
    let keep = |z: &citysim_sim::zoning::ZoneCell| z.zone.is_some() || (land && z.building.is_none());
    // Only the chunks the changes reached (every chunk for another world,
    // another land setting, a change the log could not place, or without
    // the log).
    let made_for = (sim.generation, land);
    let full = changes.is_none() || state.made_for != Some(made_for) || state.dirty.all;
    state.made_for = Some(made_for);
    let (by_chunk, mut keys) = if full {
        let by_chunk = land::cells_by_chunk(world, &edges, &mut fits, CHUNK_M, keep);
        // Chunks that lost all their zones too.
        let mut keys: Vec<IVec2> = by_chunk.keys().copied().collect();
        keys.extend(state.chunks.keys().copied());
        (by_chunk, keys)
    } else {
        let only: Vec<IVec2> = state.dirty.chunks().collect();
        (
            land::cells_by_chunk_in(world, &edges, &mut fits, CHUNK_M, keep, &only),
            only,
        )
    };
    state.dirty.clear_all();
    let zones: HashMap<CellRef, Zone> = by_chunk
        .values()
        .flatten()
        .filter_map(|c| Some((c.cell, c.zone?)))
        .collect();
    keys.sort_by_key(|c| (c.x, c.y));
    keys.dedup();
    for c in keys {
        let cells = by_chunk.get(&c).map(Vec::as_slice).unwrap_or(&[]);
        {
            let hash = chunk_hash(cells, &zones);
            if state.chunks.get(&c).is_some_and(|(h, _, _)| *h == hash) {
                continue;
            }
            let mesh = chunk_mesh(cells, &zones);
            match (mesh, state.chunks.get_mut(&c)) {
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
                    state.chunks.insert(c, (hash, e, true));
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
}

//! Squares: the cells zoned `Zone::Square`, drawn as a paved public place
//! (stone setts in two shades, a few trees in planted squares, benches),
//! over the land and under the zone overlay. In chunks that follow the
//! world (`follow.rs`): an edit redoes the chunks it reached.

use std::collections::HashMap;

use bevy::prelude::*;
use citysim_sim::{CellRef, World, Zone};

use super::follow::{DirtyChunks, Rebuild, RebuildBudget, WorldChanges};
use super::mesh_util::MeshBuilder;
use super::noise;
use super::palette::{self, lin, shade};
use super::props;
use super::scene::WorldMaterials;
use crate::shared::{GameSet, SimWorld};

/// Height of the paving (over the land and lawns, under the lot markers).
const Y_PAVING: f32 = 0.04;
/// Side of a chunk (metres).
const CHUNK_M: f32 = 128.0;
/// How far a change can show in a square (a road beside it takes cells).
const REACH_M: f32 = 8.0;

#[derive(Default)]
struct SquareChunks {
    dirty: DirtyChunks,
    /// By chunk: its entity (hidden when it has no squares; the mesh stays).
    chunks: HashMap<IVec2, Entity>,
}

pub struct SquaresPlugin;

impl Plugin for SquaresPlugin {
    fn build(&self, app: &mut App) {
        super::follow::needed(app);
        app.add_systems(Update, update_squares.in_set(GameSet::Render).in_set(Rebuild::Squares));
    }
}

/// A square cell's ring and centre, and the chunk it is drawn in.
fn square_cell(world: &World, c: CellRef) -> Option<(Vec<Vec3>, Vec3, IVec2)> {
    let x = world.zoning.cell(c)?;
    if x.zone != Some(Zone::Square) || !x.usable() {
        return None;
    }
    let corners = world.zoning.cell_corners(c)?;
    let ring: Vec<Vec3> = corners.iter().map(|p| Vec3::new(p[0], Y_PAVING, p[1])).collect();
    let centre = ring.iter().copied().sum::<Vec3>() / ring.len() as f32;
    let chunk = IVec2::new((centre.x / CHUNK_M).floor() as i32, (centre.z / CHUNK_M).floor() as i32);
    Some((ring, centre, chunk))
}

/// The square cells drawn in chunk `c`.
fn cells_of_chunk(world: &World, c: IVec2) -> Vec<CellRef> {
    // A little wider than the chunk: a cell is drawn where its corners'
    // centre falls.
    let (x0, z0) = (c.x as f32 * CHUNK_M - REACH_M, c.y as f32 * CHUNK_M - REACH_M);
    let (x1, z1) = (x0 + CHUNK_M + 2.0 * REACH_M, z0 + CHUNK_M + 2.0 * REACH_M);
    citysim_sim::zoning::cells_in_quad(world, &[[x0, z0], [x1, z0], [x1, z1], [x0, z1]])
        .into_iter()
        .filter(|&cell| square_cell(world, cell).is_some_and(|(_, _, k)| k == c))
        .collect()
}

fn update_squares(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mats: Res<WorldMaterials>,
    mut state: Local<SquareChunks>,
    mut meshes: ResMut<Assets<Mesh>>,
    (changes, budget): (Res<WorldChanges>, Res<RebuildBudget>),
) {
    use citysim_sim::changes::Kind;
    let world = &sim.world;
    state.dirty.mark(&changes, &[Kind::Grid, Kind::Roads], CHUNK_M, REACH_M);
    if state.dirty.is_empty() {
        return;
    }
    let share = budget.share();
    let full = state.dirty.all;
    let mut by_chunk: HashMap<IVec2, Vec<CellRef>> = HashMap::new();
    let mut keys: Vec<IVec2> = if full {
        // Every square once (they are few), and every chunk drawn so far.
        for (c, x) in world.zoning.cells() {
            if x.zone == Some(Zone::Square)
                && let Some((_, _, k)) = square_cell(world, c)
            {
                by_chunk.entry(k).or_default().push(c);
            }
        }
        let keys: Vec<IVec2> = by_chunk.keys().chain(state.chunks.keys()).copied().collect();
        state.dirty.clear_all();
        for &c in &keys {
            state.dirty.insert(c);
        }
        keys
    } else {
        state.dirty.chunks().collect()
    };
    keys.sort_by_key(|c| (c.y, c.x));
    keys.dedup();
    for (done, c) in keys.into_iter().enumerate() {
        // As the frame's budget allows (the frame's first piece always).
        if !share.may_start(done) {
            break;
        }
        state.dirty.clear(c);
        let mut cells = if full {
            by_chunk.remove(&c).unwrap_or_default()
        } else {
            cells_of_chunk(world, c)
        };
        // In one order however they were found (the same mesh).
        cells.sort_unstable();
        let mesh = square_mesh(world, &cells);
        match (mesh, state.chunks.get(&c)) {
            (Some(mesh), Some(&e)) => {
                commands
                    .entity(e)
                    .insert((Mesh3d(meshes.add(mesh)), Visibility::Inherited));
            }
            (Some(mesh), None) => {
                let e = commands
                    .spawn((
                        Name::new("Squares"),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(mats.lit.clone()),
                        Transform::IDENTITY,
                        Visibility::Inherited,
                    ))
                    .id();
                state.chunks.insert(c, e);
            }
            // Hide, never remove Mesh3d (an entity re-given one is not drawn).
            (None, Some(&e)) => {
                commands.entity(e).insert(Visibility::Hidden);
            }
            (None, None) => {}
        }
    }
}

/// The paving, trees and benches of these square cells.
fn square_mesh(world: &World, cells: &[CellRef]) -> Option<Mesh> {
    let mut m = MeshBuilder::new();
    let stone = palette::PAVING;
    for &c in cells {
        let Some((ring, centre, _)) = square_cell(world, c) else {
            continue;
        };
        let h = noise::hash2(c.i, c.j, 0x5A0A);
        let tone = if (c.i + c.j).rem_euclid(2) == 0 { 1.0 } else { 0.94 };
        m.fan_up(centre, &ring, lin(shade(stone, tone)));
        // A tree in every third cell, a bench beside some of the others.
        let yaw = (h % 628) as f32 / 100.0;
        match (c.i * 2 + c.j).rem_euclid(3) {
            0 => props::round_tree(&mut m, centre.with_y(0.0), 0.9, palette::HEDGE, yaw),
            1 if h.is_multiple_of(2) => {
                m.box_yaw(
                    centre.with_y(0.0),
                    Vec3::new(1.6, 0.45, 0.5),
                    yaw,
                    palette::METAL_DARK,
                    shade(palette::STONE, 0.8),
                );
            }
            _ => {}
        }
    }
    (!m.is_empty()).then(|| m.build())
}

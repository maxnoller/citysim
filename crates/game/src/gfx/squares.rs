//! Squares: the cells zoned `Zone::Square`, drawn as a paved public place
//! (granite setts in arcs, trees in grates, benches, lanterns, cycle stands,
//! bollards along the roads, a fountain or a market cross in a larger one),
//! over the land and under the zone overlay. In chunks that follow the
//! world (`follow.rs`): an edit redoes the chunks it reached.

use std::collections::HashMap;

use bevy::prelude::*;
use citysim_sim::{CellRef, World, Zone};

use super::follow::{DirtyChunks, Rebuild, RebuildBudget, WorldChanges};
use super::mesh_util::{Glow, MeshBuilder};
use super::noise;
use super::palette::{self, lin, shade};
use super::props;
use super::road_geom;
use super::scene::WorldMaterials;
use crate::shared::{GameSet, SimWorld};

/// Height of the paving (over the land and lawns, under the lot markers).
const Y_PAVING: f32 = 0.04;
/// Side of a chunk (metres).
const CHUNK_M: f32 = 128.0;
/// How far a change can show in a square (a road beside it takes cells; a
/// square's middle, where its fountain stands, moves as cells join or go).
const REACH_M: f32 = 48.0;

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
        app.add_systems(
            Update,
            update_squares
                .in_set(GameSet::Render)
                .in_set(Rebuild::Squares)
                .after(super::land::LandUpdate),
        );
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
    const PAD: f32 = 8.0;
    let (x0, z0) = (c.x as f32 * CHUNK_M - PAD, c.y as f32 * CHUNK_M - PAD);
    let (x1, z1) = (x0 + CHUNK_M + 2.0 * PAD, z0 + CHUNK_M + 2.0 * PAD);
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
    edges: Res<super::land::RoadEdges>,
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
        let mesh = square_mesh(world, &edges, &cells);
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

/// A square of at least this many cells gets a market cross in the middle, of [`FOUNTAIN_CELLS`] or more a
/// fountain.
const FEATURE_CELLS: usize = 6;
const FOUNTAIN_CELLS: usize = 24;

/// The whole square `c` belongs to: the square cells joined to it side by side in its lattice (in any chunk).
pub(super) fn square_of(world: &World, c: CellRef) -> Vec<CellRef> {
    let is_square = |c: CellRef| {
        world
            .zoning
            .cell(c)
            .is_some_and(|x| x.zone == Some(Zone::Square) && x.usable())
    };
    let mut seen = std::collections::BTreeSet::from([c]);
    let mut todo = vec![c];
    while let Some(c) = todo.pop() {
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let n = c.offset(di, dj);
            // A town square is a few dozen cells at most; stop well beyond.
            if seen.len() < 4096 && !seen.contains(&n) && is_square(n) {
                seen.insert(n);
                todo.push(n);
            }
        }
    }
    seen.into_iter().collect()
}

/// Where a square's fountain or market cross stands: the cell nearest the middle of a square of at least
/// [`FEATURE_CELLS`] cells.
fn feature_cell(world: &World, square: &[CellRef]) -> Option<CellRef> {
    if square.len() < FEATURE_CELLS {
        return None;
    }
    let centres: Vec<(CellRef, Vec3)> = square
        .iter()
        .filter_map(|&c| square_cell(world, c).map(|(_, centre, _)| (c, centre)))
        .collect();
    let mid = centres.iter().map(|p| p.1).sum::<Vec3>() / centres.len().max(1) as f32;
    centres
        .iter()
        .min_by(|a, b| {
            a.1.distance_squared(mid)
                .total_cmp(&b.1.distance_squared(mid))
                .then(a.0.cmp(&b.0))
        })
        .map(|p| p.0)
}

/// The paving, trees, benches, lanterns and bollards of these square cells, and a fountain or a market cross in
/// the middle of a larger square.
fn square_mesh(world: &World, edges: &super::land::RoadEdges, cells: &[CellRef]) -> Option<Mesh> {
    use citysim_sim::Facing;
    let mut m = MeshBuilder::new();
    let stone = lin(palette::PAVING);
    let rings: Vec<(CellRef, Vec<Vec3>, Vec3)> = cells
        .iter()
        .filter_map(|&c| square_cell(world, c).map(|(ring, centre, _)| (c, ring, centre)))
        .collect();
    // Setts in world coordinates, so neighbouring cells and chunks join.
    m.glow(Glow::Setts, 0.0, |m| {
        for (_, ring, centre) in &rings {
            let v = |p: Vec3| (p, stone, [p.x, p.z]);
            for i in 0..ring.len() {
                m.tri_surf_up([v(*centre), v(ring[i]), v(ring[(i + 1) % ring.len()])]);
            }
        }
    });
    // The middle of each larger square (the whole square, wherever it
    // reaches; drawn by the chunk of its middle cell).
    let mut features: Vec<usize> = Vec::new();
    let mut done: std::collections::BTreeSet<CellRef> = std::collections::BTreeSet::new();
    for (c, _, _) in &rings {
        if done.contains(c) {
            continue;
        }
        let square = square_of(world, *c);
        done.extend(square.iter().copied());
        let Some(at) = feature_cell(world, &square) else {
            continue;
        };
        let Some(k) = rings.iter().position(|r| r.0 == at) else {
            continue;
        };
        features.push(k);
        let p = rings[k].2.with_y(Y_PAVING);
        if square.len() >= FOUNTAIN_CELLS {
            fountain(&mut m, p);
        } else {
            market_cross(&mut m, p);
        }
    }
    for (k, (c, ring, centre)) in rings.iter().enumerate() {
        let c = *c;
        let ground = centre.with_y(Y_PAVING);
        // Bollards along the edges that face a road, just clear of the drawn
        // pavement (the cell reaches under it).
        if let Some(cell) = world.zoning.cell(c) {
            for (f, (a, b)) in [
                (Facing::MinusY, (0, 1)),
                (Facing::PlusX, (1, 2)),
                (Facing::PlusY, (2, 3)),
                (Facing::MinusX, (3, 0)),
            ] {
                if !cell.fronts_on(f) {
                    continue;
                }
                let (a, b) = (ring[a], ring[b]);
                let mid = (a + b) * 0.5;
                let inward = (ground - mid).with_y(0.0).normalize_or_zero();
                let clear = edges.clearance(Vec2::new(mid.x, mid.z));
                let inset = 0.4 + (super::land::ROAD_CLEARANCE - clear).max(0.0);
                if inset > 5.0 {
                    continue;
                }
                let len = a.distance(b);
                let n = (len / 2.0).floor().max(1.0) as usize;
                for i in 0..n {
                    let q = a.lerp(b, (i as f32 + 0.5) / n as f32) + inward * inset;
                    road_geom::bollard(&mut m, q.with_y(Y_PAVING));
                }
            }
        }
        if features.contains(&k) {
            continue;
        }
        let h = noise::hash2(c.i, c.j, 0x5A0A);
        // A tree in a grate in every third cell; benches facing it, a
        // lantern, cycle stands or a bin in the others.
        let yaw = (h % 628) as f32 / 100.0;
        let face = Vec2::from_angle(yaw);
        // Cafés put their tables out on the square's cells away from the
        // roads (along the fronts of its buildings): tables, chairs and
        // parasols, about two cells in five of those.
        let by_road = world.zoning.cell(c).is_some_and(|cell| {
            [Facing::MinusY, Facing::PlusX, Facing::PlusY, Facing::MinusX]
                .into_iter()
                .any(|f| cell.fronts_on(f))
        });
        if !by_road && (c.i * 2 + c.j).rem_euclid(3) != 0 && h % 5 < 3 {
            cafe(&mut m, ground, h);
            continue;
        }
        match (c.i * 2 + c.j).rem_euclid(3) {
            0 => {
                road_geom::tree_grate(&mut m, Vec2::new(ground.x, ground.z), face);
                props::round_tree(&mut m, ground, 0.9, palette::HEDGE, yaw);
            }
            1 => match h % 4 {
                0 | 1 => {
                    road_geom::bench(&mut m, ground, face);
                    road_geom::litter_bin(&mut m, ground + Vec3::new(-face.y, 0.0, face.x) * 1.3);
                }
                2 => road_geom::lantern(&mut m, ground),
                _ => {}
            },
            _ => match h % 5 {
                0 => road_geom::bike_stands(&mut m, ground, face, 4),
                1 => road_geom::lantern(&mut m, ground),
                _ => {}
            },
        }
    }
    (!m.is_empty()).then(|| m.build())
}

/// Café tables out on a square cell at `ground`: two rows of tables with
/// chairs round them under square parasols in a muted colour (the near
/// furniture drawn at every distance: a square has one level of detail).
fn cafe(m: &mut MeshBuilder, ground: Vec3, h: u32) {
    const PARASOLS: [u32; 4] = [0xE9E1CC, 0x8E3B34, 0x3F5A46, 0x2F4A6B];
    let mut group = MeshBuilder::new();
    group.fine = true;
    let mut rng = noise::Stream::new(h);
    let color = Color::srgb_u32(PARASOLS[(h / 7) as usize % PARASOLS.len()]);
    super::lot_props::cafe_seating(&mut group, &mut rng, -3.4, 3.4, -2.3, color, true);
    m.append(&group, ground, 0.0, Vec3::ONE, [1.0; 4]);
}

/// A round stone fountain at `p`: a basin of water with a rim, a column with a bowl in the middle.
pub fn fountain(m: &mut MeshBuilder, p: Vec3) {
    let stone = palette::STONE;
    let ring = |r: f32, y: f32| -> Vec<Vec3> {
        (0..12)
            .map(|k| {
                let d = Vec2::from_angle(k as f32 / 12.0 * std::f32::consts::TAU);
                p + Vec3::new(d.x * r, y, d.y * r)
            })
            .collect()
    };
    m.cylinder(p, 2.6, 0.5, 12, shade(stone, 0.9), stone);
    // The water inside the rim: metres from the rim and the depth share for
    // the water shader.
    let water = lin(palette::WATER);
    let (inner, mid) = (ring(2.3, 0.52), p + Vec3::Y * 0.52);
    m.glow(Glow::Water, 0.0, |m| {
        for i in 0..inner.len() {
            let j = (i + 1) % inner.len();
            m.tri_surf_up([
                (mid, water, [2.3, 1.0]),
                (inner[i], water, [0.0, 0.0]),
                (inner[j], water, [0.0, 0.0]),
            ]);
        }
    });
    m.cylinder(p, 0.35, 1.6, 8, stone, stone);
    m.cylinder(p + Vec3::Y * 1.6, 0.9, 0.18, 8, shade(stone, 0.95), stone);
    m.cylinder(p + Vec3::Y * 1.78, 0.14, 0.9, 6, stone, stone);
    m.cone(p + Vec3::Y * 2.68, 0.22, 0.35, 6, shade(stone, 1.05), 0.0);
}

/// A market cross at `p`: three steps, a slim column and a small cross on top.
pub fn market_cross(m: &mut MeshBuilder, p: Vec3) {
    let stone = palette::STONE;
    for (k, w) in [2.6f32, 2.0, 1.4].into_iter().enumerate() {
        m.box_yaw(
            p + Vec3::Y * (k as f32 * 0.22),
            Vec3::new(w, 0.22, w),
            0.0,
            shade(stone, 0.9),
            stone,
        );
    }
    let top = p + Vec3::Y * 0.66;
    m.box_yaw(top, Vec3::new(0.6, 0.5, 0.6), 0.0, shade(stone, 0.95), stone);
    m.cylinder(top + Vec3::Y * 0.5, 0.17, 3.4, 8, stone, stone);
    let head = top + Vec3::Y * 3.9;
    m.box_yaw(head, Vec3::new(0.14, 1.0, 0.14), 0.0, stone, stone);
    m.box_yaw(head + Vec3::Y * 0.55, Vec3::new(0.62, 0.14, 0.14), 0.0, stone, stone);
}

/// The seats of square cell `c` as `square_mesh` furnishes it: (point on the
/// ground under the seat, the way a seated person looks), for the people out
/// on the square (`people::square_people`). A bench seats two; café tables
/// four each; other cells none.
pub(super) fn seats(world: &World, c: CellRef) -> Vec<(Vec2, Vec2)> {
    use citysim_sim::Facing;
    let Some((_, centre, _)) = square_cell(world, c) else {
        return Vec::new();
    };
    // Not the cell of a fountain or a market cross.
    let square = square_of(world, c);
    if feature_cell(world, &square) == Some(c) {
        return Vec::new();
    }
    let ground = Vec2::new(centre.x, centre.z);
    let h = noise::hash2(c.i, c.j, 0x5A0A);
    let face = Vec2::from_angle((h % 628) as f32 / 100.0);
    let by_road = world.zoning.cell(c).is_some_and(|cell| {
        [Facing::MinusY, Facing::PlusX, Facing::PlusY, Facing::MinusX]
            .into_iter()
            .any(|f| cell.fronts_on(f))
    });
    if !by_road && (c.i * 2 + c.j).rem_euclid(3) != 0 && h % 5 < 3 {
        // `cafe`: two rows of tables (`lot_props::cafe_seating`, open), four
        // chairs round each.
        let (x0, x1, z, step) = (-3.4f32, 3.4f32, -2.3f32, 2.3f32);
        let n = (((x1 - x0) - 0.6) / step).floor().max(1.0) as usize;
        let lead = (x1 - x0 - step * n as f32) * 0.5 + step * 0.5;
        let mut out = Vec::new();
        for (ri, dz) in [0.9f32, 2.4].into_iter().enumerate() {
            for k in 0..n {
                let x = x0 + lead + step * k as f32 + if ri == 1 { step * 0.15 } else { 0.0 };
                let table = ground + Vec2::new(x, z + dz);
                for q in 0..4 {
                    let d = Vec2::from_angle(q as f32 * std::f32::consts::FRAC_PI_2);
                    out.push((table + d * 0.62, -d));
                }
            }
        }
        return out;
    }
    if (c.i * 2 + c.j).rem_euclid(3) == 1 && h % 4 < 2 {
        let along = face.perp();
        return vec![(ground - along * 0.4, face), (ground + along * 0.4, face)];
    }
    Vec::new()
}

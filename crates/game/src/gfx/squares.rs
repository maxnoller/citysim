//! Squares: the cells zoned `Zone::Square`, drawn as a paved public place
//! (stone setts in two shades, a few trees in planted squares, benches),
//! over the land and under the zone overlay. One mesh, remade when the
//! zoning or the roads change (squares are few).

use bevy::prelude::*;
use citysim_sim::Zone;

use super::mesh_util::MeshBuilder;
use super::noise;
use super::palette::{self, lin, shade};
use super::props;
use super::scene::WorldMaterials;
use crate::shared::{GameSet, SimWorld};

/// Height of the paving (over the land and lawns, under the lot markers).
const Y_PAVING: f32 = 0.04;

#[derive(Default)]
struct SquareState {
    key: Option<(u64, u64, u64)>,
    entity: Option<Entity>,
}

pub struct SquaresPlugin;

impl Plugin for SquaresPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update_squares.in_set(GameSet::Render));
    }
}

fn update_squares(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mats: Res<WorldMaterials>,
    mut state: Local<SquareState>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let world = &sim.world;
    let key = (sim.generation, world.versions.grid, world.versions.roads);
    if state.key == Some(key) {
        return;
    }
    state.key = Some(key);
    if let Some(e) = state.entity.take() {
        commands.entity(e).despawn();
    }
    let mut m = MeshBuilder::new();
    let stone = palette::PAVING;
    for (c, x) in world.zoning.cells() {
        if x.zone != Some(Zone::Square) || !x.usable() {
            continue;
        }
        let Some(corners) = world.zoning.cell_corners(c) else {
            continue;
        };
        let ring: Vec<Vec3> = corners.iter().map(|p| Vec3::new(p[0], Y_PAVING, p[1])).collect();
        let centre = ring.iter().copied().sum::<Vec3>() / ring.len() as f32;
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
    if m.is_empty() {
        return;
    }
    state.entity = Some(
        commands
            .spawn((
                Name::new("Squares"),
                Mesh3d(meshes.add(m.build())),
                MeshMaterial3d(mats.lit.clone()),
                Transform::IDENTITY,
                Visibility::default(),
            ))
            .id(),
    );
}

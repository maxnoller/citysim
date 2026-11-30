//! Dev aid: a census of what the scene holds, by what owns it
//! (`CITYSIM_BENCH_CENSUS=1` with `CITYSIM_BENCH`). Every `SAMPLE_EVERY`
//! measured frames it counts, per group, the entities, the entities with a
//! mesh, those visible this frame, the triangles the world camera draws of
//! them and the shadow casters; at the end it adds the mesh assets each
//! group uses (counted once, for the first group that uses one) with their
//! triangles and memory, and writes `<out>.census.json`.
//!
//! A group is the entity's `Name` (digits and coordinates dropped) or a
//! marker component of its own, else the first of its ancestors that has
//! one ("Building / mid"); entities with neither are grouped by whether they
//! have a `VisibilityRange` and a parent. It runs in `Last`, after the
//! benchmark's main-thread clock has stopped, so it is not in the
//! main-thread figures (it is in the frame time of the frames it samples).

use std::any::TypeId;
use std::collections::{BTreeMap, HashMap};

use bevy::camera::visibility::{VisibilityRange, VisibleEntities};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::shared::WorldCamera;

/// Measured frames between two samples.
pub const SAMPLE_EVERY: u32 = 50;

/// The census is on (`CITYSIM_BENCH_CENSUS=1`).
pub fn on() -> bool {
    std::env::var("CITYSIM_BENCH_CENSUS").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// What the benchmark asks of the census this frame.
#[derive(Resource, Default)]
pub struct Census {
    /// Count this frame.
    pub sample: bool,
    /// Write the report to this path (the benchmark has finished).
    pub write: Option<String>,
    samples: u32,
    groups: BTreeMap<String, Group>,
}

#[derive(Default, Clone)]
struct Group {
    entities: f64,
    mesh_entities: f64,
    visible: f64,
    camera_tris: f64,
    casters: f64,
}

/// Marker components that name a group (searched on the entity, then its
/// ancestors) and the label of a child that carries one of them.
fn markers() -> Vec<(TypeId, &'static str)> {
    use crate::gfx::*;
    vec![
        (TypeId::of::<buildings::BuildingVisual>(), "Building"),
        (TypeId::of::<buildings::BuildingDetail>(), "mid"),
        (TypeId::of::<buildings::BuildingNear>(), "near"),
        (TypeId::of::<vehicles::VehicleVisual>(), "Vehicle"),
        (TypeId::of::<people::PersonVisual>(), "Person"),
        (TypeId::of::<signals::SignalHead>(), "Signal lens"),
        (TypeId::of::<smoke::Puff>(), "Smoke puff"),
        (TypeId::of::<fields::Haze>(), "Haze"),
        (TypeId::of::<fields::Stain>(), "Ground stain"),
        (TypeId::of::<fields::FieldMap>(), "Field map"),
        (TypeId::of::<water::Foul>(), "Foul river"),
        (TypeId::of::<parked::ParkedCar>(), "Parked car"),
    ]
}

/// A `Name` without the digits and coordinates that tell chunks apart.
fn base_name(n: &str) -> String {
    let cut = n
        .find(|c: char| c.is_ascii_digit() || c == '(' || c == '[')
        .unwrap_or(n.len());
    n[..cut].trim().to_string()
}

fn label_of(world: &World, e: Entity, markers: &[(TypeId, &'static str)]) -> Option<String> {
    let er = world.get_entity(e).ok()?;
    if let Some(n) = er.get::<Name>() {
        return Some(base_name(n.as_str()));
    }
    let arch = er.archetype();
    for (t, label) in markers {
        if let Some(id) = world.components().get_id(*t)
            && arch.contains(id)
        {
            return Some(label.to_string());
        }
    }
    None
}

fn group_of(world: &World, e: Entity, markers: &[(TypeId, &'static str)]) -> String {
    let own = label_of(world, e, markers);
    let mut parent = world.get::<ChildOf>(e).map(ChildOf::parent);
    let mut depth = 0;
    while let Some(p) = parent {
        if let Some(l) = label_of(world, p, markers) {
            return format!("{l} / {}", own.as_deref().unwrap_or("child"));
        }
        parent = world.get::<ChildOf>(p).map(ChildOf::parent);
        depth += 1;
        if depth > 8 {
            break;
        }
    }
    own.unwrap_or_else(|| {
        let vr = world.get::<VisibilityRange>(e).is_some();
        let child = world.get::<ChildOf>(e).is_some();
        format!(
            "(unnamed{}{})",
            if vr { ", visibility range" } else { "" },
            if child { ", child" } else { "" }
        )
    })
}

/// Triangles of a mesh asset (GPU-only ones from the registry).
fn tris(meshes: &Assets<Mesh>, id: AssetId<Mesh>) -> usize {
    meshes
        .get(id)
        .map_or(0, |m| crate::gfx::mesh_util::mesh_triangles(id, m))
}

/// Bytes of a mesh asset: its buffers, or for a GPU-only mesh what
/// `mesh_util` recorded when it was added.
fn bytes(meshes: &Assets<Mesh>, id: AssetId<Mesh>) -> usize {
    let Some(m) = meshes.get(id) else { return 0 };
    match m.try_indices_option() {
        Ok(i) => m.get_vertex_buffer_size() + i.map_or(0, |i| i.len() * 4),
        Err(_) => crate::gfx::mesh_util::mesh_bytes(id),
    }
}

/// Counts the scene (a sampled frame) and writes the report (the last).
pub fn census(world: &mut World) {
    let Some(mut c) = world.remove_resource::<Census>() else {
        return;
    };
    if c.sample || c.write.is_some() {
        let markers = markers();
        let visible_to_camera: std::collections::HashSet<Entity> = {
            let mut q = world.query_filtered::<&VisibleEntities, With<WorldCamera>>();
            q.iter(world)
                .flat_map(|v| v.get(TypeId::of::<Mesh3d>()).iter().copied())
                .collect()
        };
        let mut q = world.query::<(Entity, Option<&Mesh3d>, Option<&ViewVisibility>, Has<NotShadowCaster>)>();
        let rows: Vec<(Entity, Option<AssetId<Mesh>>, bool, bool)> = q
            .iter(world)
            .map(|(e, m, v, ns)| (e, m.map(|m| m.0.id()), v.is_some_and(|v| v.get()), !ns))
            .collect();
        let mut used: HashMap<AssetId<Mesh>, String> = HashMap::new();
        let mut frame: BTreeMap<String, Group> = BTreeMap::new();
        {
            let meshes = world.resource::<Assets<Mesh>>();
            for &(e, mesh, vis, caster) in &rows {
                let g = group_of(world, e, &markers);
                let s = frame.entry(g.clone()).or_default();
                s.entities += 1.0;
                if let Some(id) = mesh {
                    s.mesh_entities += 1.0;
                    if vis {
                        s.visible += 1.0;
                    }
                    if caster {
                        s.casters += 1.0;
                    }
                    if visible_to_camera.contains(&e) {
                        s.camera_tris += tris(meshes, id) as f64;
                    }
                    used.entry(id).or_insert(g);
                }
            }
        }
        if c.sample {
            c.samples += 1;
            for (g, s) in frame.iter() {
                let t = c.groups.entry(g.clone()).or_default();
                t.entities += s.entities;
                t.mesh_entities += s.mesh_entities;
                t.visible += s.visible;
                t.camera_tris += s.camera_tris;
                t.casters += s.casters;
            }
        }
        if let Some(path) = c.write.take() {
            let meshes = world.resource::<Assets<Mesh>>();
            // Mesh assets by the group that uses them; the rest are kept in
            // caches with no entity using them now.
            let mut assets: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
            for (id, _) in meshes.iter() {
                let g = used.get(&id).cloned().unwrap_or_else(|| "(cached, unused)".to_string());
                let a = assets.entry(g).or_default();
                a.0 += 1;
                a.1 += tris(meshes, id);
                a.2 += bytes(meshes, id);
            }
            let n = c.samples.max(1) as f64;
            let mut keys: Vec<&String> = c.groups.keys().chain(assets.keys()).collect();
            keys.sort();
            keys.dedup();
            let mut out = String::from("{\n  \"samples\": ");
            out.push_str(&format!("{},\n  \"groups\": {{\n", c.samples));
            let mut lines = Vec::new();
            for k in keys {
                let s = c.groups.get(k).cloned().unwrap_or_default();
                let a = assets.get(k).copied().unwrap_or_default();
                lines.push(format!(
                    "    \"{}\": {{ \"entities\": {:.0}, \"mesh_entities\": {:.0}, \"visible\": {:.0}, \
                     \"casters\": {:.0}, \"camera_tris_k\": {:.1}, \"mesh_assets\": {}, \"mesh_tris_k\": {:.1}, \
                     \"mesh_mb\": {:.2} }}",
                    k.replace('"', "'"),
                    s.entities / n,
                    s.mesh_entities / n,
                    s.visible / n,
                    s.casters / n,
                    s.camera_tris / n / 1e3,
                    a.0,
                    a.1 as f64 / 1e3,
                    a.2 as f64 / 1e6
                ));
            }
            out.push_str(&lines.join(",\n"));
            out.push_str("\n  }\n}\n");
            match std::fs::write(&path, out) {
                Ok(()) => info!("census: wrote {path}"),
                Err(e) => error!("census: cannot write {path}: {e}"),
            }
        }
        c.sample = false;
    }
    world.insert_resource(c);
}

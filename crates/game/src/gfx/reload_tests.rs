use bevy::prelude::*;
use citysim_sim::{Cell, Command, World, Zone};

use super::scene::WorldMaterials;
use crate::shared::{ActiveTool, GraphicsQuality, OverlayMode, SimWorld};

type Line = ((i32, i32), (i32, i32));

fn world(seed: u64, roads: &[Line], zone: (Cell, Cell), days: u32) -> World {
    let mut w = World::new(seed);
    w.economy.money = 1_000_000;
    for &(a, b) in roads {
        w.apply(Command::BuildRoad {
            from: Cell::new(a.0, a.1),
            to: Cell::new(b.0, b.1),
            kind: citysim_sim::RoadKind::Street,
        })
        .expect("road");
    }
    w.apply(Command::SetZone {
        min: zone.0,
        max: zone.1,
        zone: Some(Zone::Residential),
    })
    .expect("zone");
    for _ in 0..citysim_sim::balance::TICKS_PER_DAY * days {
        w.step();
    }
    w
}

fn app(w: World) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<super::city_material::CityMaterial>()
        .insert_resource(SimWorld {
            world: w,
            generation: 0,
        })
        .insert_resource(GraphicsQuality::Low)
        .insert_resource(OverlayMode::Zones)
        .insert_resource(ActiveTool::Inspect)
        // What the vehicles read to publish their drawn poses.
        .init_resource::<crate::shared::WorldHighlight>()
        .init_resource::<crate::shared::CameraFollow>()
        .init_resource::<crate::shared::RouteView>()
        .init_resource::<crate::shared::DrawnPoses>()
        .add_plugins((
            super::land::LandPlugin,
            super::roads::RoadsPlugin,
            super::zones::ZonesPlugin,
            super::buildings::BuildingsPlugin,
            super::vehicles::VehiclesPlugin,
            super::trees::TreesPlugin,
            super::greens::GreensPlugin,
            super::yards::YardsPlugin,
        ));
    let lit = app
        .world_mut()
        .resource_mut::<Assets<super::city_material::CityMaterial>>()
        .add(super::city_material::city_material(
            StandardMaterial::default(),
            Handle::default(),
        ));
    app.insert_resource(WorldMaterials {
        lit: lit.clone(),
        ground: lit,
        sky: Handle::default(),
        day: Handle::default(),
    });
    app
}

/// (road vertices, zone vertices, buildings, vehicles, trees) as drawn.
fn snapshot(app: &mut App) -> (usize, usize, usize, usize, usize) {
    let w = app.world_mut();
    let mut q = w.query::<(&Name, &Mesh3d, Option<&Visibility>)>();
    let meshes = w.resource::<Assets<Mesh>>();
    let (mut roads, mut zones) = (0, 0);
    // Hidden entities keep their last mesh (Mesh3d is never removed).
    for (name, mesh, _) in q.iter(w).filter(|(_, _, v)| v.is_none_or(|v| *v != Visibility::Hidden)) {
        let n = || meshes.get(&mesh.0).map_or(0, |m| m.count_vertices());
        if name.as_str().starts_with("Roads") {
            roads += n();
        } else if name.as_str() == "Zones" {
            zones += n();
        }
    }
    let buildings = w
        .query_filtered::<(), (
            With<super::buildings::BuildingVisual>,
            Without<super::buildings::Shrinking>,
        )>()
        .iter(w)
        .count();
    let vehicles = w
        .query_filtered::<(), With<super::vehicles::VehicleVisual>>()
        .iter(w)
        .count();
    let trees = w.resource::<super::trees::TreeCount>().0;
    (roads, zones, buildings, vehicles, trees)
}

fn settle(app: &mut App) {
    for _ in 0..3 {
        app.update();
    }
    // Removed buildings shrink out over a moment of real time.
    std::thread::sleep(std::time::Duration::from_millis(500));
    for _ in 0..2 {
        app.update();
    }
}

#[test]
fn loading_a_world_rebuilds_everything_like_a_fresh_start() {
    let a = world(
        1,
        &[((11, 128), (60, 128)), ((30, 110), (30, 150)), ((45, 128), (60, 113))],
        (Cell::new(31, 120), Cell::new(44, 140)),
        2,
    );
    let b = || {
        world(
            2,
            &[((11, 128), (40, 128)), ((20, 120), (20, 140))],
            (Cell::new(12, 129), Cell::new(19, 135)),
            1,
        )
    };
    let mut fresh = app(b());
    settle(&mut fresh);
    let want = snapshot(&mut fresh);
    assert!(want.0 > 0 && want.1 > 0 && want.2 > 0, "{want:?}");

    let mut loaded = app(a);
    settle(&mut loaded);
    let before = snapshot(&mut loaded);
    assert_ne!(before, want);
    loaded.world_mut().resource_mut::<SimWorld>().replace(b());
    settle(&mut loaded);
    assert_eq!(snapshot(&mut loaded), want);
}

/// Every drawn chunk's content (name, place and a hash of its vertices) and
/// each building's place, sorted: what the caches hold.
fn content(app: &mut App) -> (Vec<(String, u64)>, Vec<[u32; 4]>) {
    use std::hash::{Hash, Hasher};
    let w = app.world_mut();
    let mut q = w.query::<(&Name, &Mesh3d, &Transform, Option<&Visibility>)>();
    let meshes = w.resource::<Assets<Mesh>>();
    let mut chunks = Vec::new();
    for (name, mesh, tf, vis) in q.iter(w) {
        if vis.is_some_and(|v| *v == Visibility::Hidden) {
            continue;
        }
        let n = name.as_str();
        if !["Roads", "Lamp light", "Zones", "Yards", "Trees", "Green", "Lots"]
            .iter()
            .any(|p| n.starts_with(p))
        {
            continue;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        tf.translation.to_array().map(f32::to_bits).hash(&mut h);
        if let Some(m) = meshes.get(&mesh.0)
            && let Some(bevy::mesh::VertexAttributeValues::Float32x3(ps)) = m.attribute(Mesh::ATTRIBUTE_POSITION)
        {
            for p in ps {
                p.map(f32::to_bits).hash(&mut h);
            }
        }
        chunks.push((n.to_string(), h.finish()));
    }
    chunks.sort();
    let mut bq = w.query_filtered::<&Transform, (
        With<super::buildings::BuildingVisual>,
        Without<super::buildings::Shrinking>,
    )>();
    let mut places: Vec<[u32; 4]> = bq
        .iter(w)
        .map(|t| [t.translation.x, t.translation.z, t.rotation.y, t.rotation.w].map(f32::to_bits))
        .collect();
    places.sort();
    (chunks, places)
}

#[test]
fn caches_that_follow_edits_end_where_a_fresh_start_does() {
    let w = world(
        3,
        &[((11, 128), (70, 128)), ((30, 110), (30, 150)), ((50, 110), (50, 150))],
        (Cell::new(31, 113), Cell::new(49, 145)),
        2,
    );
    let mut followed = app(w);
    settle(&mut followed);
    // A street across the zoned land, a small grid beside the town, and a
    // corner of the town bulldozed, a few frames apart (each spread over
    // frames by the rebuild budget).
    let edits = [
        Command::Clearing(Box::new(Command::BuildRoad {
            from: Cell::new(40, 128),
            to: Cell::new(40, 150),
            kind: citysim_sim::RoadKind::Street,
        })),
        Command::BuildRoad {
            from: Cell::new(60, 128),
            to: Cell::new(60, 150),
            kind: citysim_sim::RoadKind::Street,
        },
        Command::BuildRoad {
            from: Cell::new(50, 140),
            to: Cell::new(70, 140),
            kind: citysim_sim::RoadKind::Street,
        },
        Command::Bulldoze {
            min: Cell::new(31, 129),
            max: Cell::new(38, 136),
        },
    ];
    for cmd in edits {
        let r = followed.world_mut().resource_mut::<SimWorld>().world.apply(cmd);
        assert!(r.is_ok(), "{r:?}");
        followed.update();
    }
    for _ in 0..40 {
        followed.update();
    }
    settle(&mut followed);
    let w = followed.world().resource::<SimWorld>().world.clone();
    let mut fresh = app(w);
    settle(&mut fresh);
    let (a, b) = (content(&mut followed), content(&mut fresh));
    assert!(
        a.0.len() > 10 && !a.1.is_empty(),
        "{} chunks, {} buildings",
        a.0.len(),
        a.1.len()
    );
    let only_a: Vec<_> = a.0.iter().filter(|x| !b.0.contains(x)).collect();
    let only_b: Vec<_> = b.0.iter().filter(|x| !a.0.contains(x)).collect();
    assert!(
        only_a.is_empty() && only_b.is_empty(),
        "followed only: {only_a:?}\nfresh only: {only_b:?}"
    );
    assert_eq!(a.1, b.1, "buildings placed differently");
}

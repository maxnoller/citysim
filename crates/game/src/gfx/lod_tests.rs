//! Buildings cross-fade between their near and middle models (issue 57): as
//! the camera comes within reach the near model is put in beside the middle
//! one, the two meeting in a dithered `VisibilityRange` band; far away it is
//! taken out again, and a quality change moves the band.

use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use citysim_sim::{Cell, Command, World, Zone};

use super::buildings::{BuildingDetail, BuildingNear, near_fade};
use super::scene::WorldMaterials;
use crate::shared::{GraphicsQuality, SimWorld, WorldCamera};

fn town() -> World {
    let mut w = World::new(5);
    w.economy.money = 1_000_000;
    for (a, b) in [((11, 128), (60, 128)), ((30, 110), (30, 150))] {
        w.apply(Command::BuildRoad {
            from: Cell::new(a.0, a.1),
            to: Cell::new(b.0, b.1),
            kind: citysim_sim::RoadKind::Street,
        })
        .expect("road");
    }
    w.apply(Command::SetZone {
        min: Cell::new(31, 120),
        max: Cell::new(44, 140),
        zone: Some(Zone::Residential),
    })
    .expect("zone");
    for _ in 0..citysim_sim::balance::TICKS_PER_DAY * 2 {
        w.step();
    }
    w
}

fn app(w: World, q: GraphicsQuality) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::transform::TransformPlugin))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<super::city_material::CityMaterial>()
        .insert_resource(SimWorld {
            world: w,
            generation: 0,
        })
        .insert_resource(q)
        .add_plugins((super::land::LandPlugin, super::buildings::BuildingsPlugin));
    let lit = app
        .world_mut()
        .resource_mut::<Assets<super::city_material::CityMaterial>>()
        .add(super::city_material::city_material(
            StandardMaterial::default(),
            Handle::default(),
        ));
    app.insert_resource(WorldMaterials {
        bands: None,
        lit: lit.clone(),
        ground: lit,
        sky: Handle::default(),
        day: Handle::default(),
    });
    app
}

/// Middle models with a near model beside them, and those without:
/// `(with, without)`, checking each pair's ranges meet in the fade band.
fn pairs(app: &mut App, fade: Option<std::ops::Range<f32>>) -> (usize, usize) {
    let w = app.world_mut();
    let nears: Vec<(Entity, VisibilityRange, Entity)> = w
        .query_filtered::<(Entity, &VisibilityRange, &ChildOf), With<BuildingNear>>()
        .iter(w)
        .map(|(e, r, c)| (e, r.clone(), c.parent()))
        .collect();
    let mut q = w.query::<(&BuildingDetail, &VisibilityRange, &ChildOf)>();
    let (mut with, mut without) = (0, 0);
    for (d, r, c) in q.iter(w) {
        match d.near_entity() {
            Some(n) => {
                let (_, nr, parent) = nears.iter().find(|x| x.0 == n).expect("the near model exists");
                assert_eq!(*parent, c.parent(), "near and middle models are siblings");
                let f = fade.clone().expect("a fade band");
                assert_eq!(r.start_margin, f, "the middle model fades in across the band");
                assert_eq!(nr.end_margin, f, "the near model fades out across the same band");
                assert!(f.end - f.start > 10.0);
                with += 1;
            }
            None => {
                assert_eq!(r.start_margin, 0.0..0.0, "alone, the middle model shows up close");
                without += 1;
            }
        }
    }
    assert_eq!(with, nears.len(), "no stray near models");
    (with, without)
}

fn camera_at(app: &mut App, p: Vec3) {
    let w = app.world_mut();
    let mut q = w.query_filtered::<&mut Transform, With<WorldCamera>>();
    if let Some(mut t) = q.iter_mut(w).next() {
        *t = Transform::from_translation(p);
    } else {
        w.spawn((
            WorldCamera,
            Transform::from_translation(p),
            GlobalTransform::from_translation(p),
        ));
    }
}

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.update();
    }
}

#[test]
fn near_and_middle_models_cross_fade_instead_of_swapping() {
    let w = town();
    let centre = w
        .buildings
        .values()
        .map(|b| Vec2::from(b.center()))
        .fold(Vec2::ZERO, |a, b| a + b)
        / w.buildings.len().max(1) as f32;
    let mut app = app(w, GraphicsQuality::High);
    // Further out (but in the band drawn as entities): middle models only.
    camera_at(&mut app, Vec3::new(centre.x + 400.0, 60.0, centre.y));
    settle(&mut app);
    let fade = near_fade(GraphicsQuality::High);
    let (with, without) = pairs(&mut app, fade.clone());
    assert_eq!(with, 0);
    assert!(without > 0);
    // Close: every building near the camera has both, meeting in the band
    // (the camera just outside it: nothing changes on screen yet).
    camera_at(&mut app, Vec3::new(centre.x, 30.0, centre.y));
    settle(&mut app);
    let (with, _) = pairs(&mut app, fade);
    assert!(with > 0, "near models put in ahead of the fade");
    // Medium moves the band; Low has no near models.
    *app.world_mut().resource_mut::<GraphicsQuality>() = GraphicsQuality::Medium;
    settle(&mut app);
    let (with, _) = pairs(&mut app, near_fade(GraphicsQuality::Medium));
    assert!(with > 0);
    *app.world_mut().resource_mut::<GraphicsQuality>() = GraphicsQuality::Low;
    settle(&mut app);
    assert_eq!(pairs(&mut app, None).0, 0);
    // Back further out at High: taken out again.
    *app.world_mut().resource_mut::<GraphicsQuality>() = GraphicsQuality::High;
    camera_at(&mut app, Vec3::new(centre.x + 400.0, 60.0, centre.y));
    settle(&mut app);
    assert_eq!(pairs(&mut app, near_fade(GraphicsQuality::High)).0, 0);
}

/// (Building entities drawn, merged chunk entities shown, their triangles.)
fn drawn(app: &mut App) -> (usize, usize, usize) {
    let w = app.world_mut();
    let buildings = w
        .query_filtered::<(), With<super::buildings::BuildingVisual>>()
        .iter(w)
        .count();
    let mut q = w.query_filtered::<(&Mesh3d, &Visibility), With<super::buildings::MergedBuildings>>();
    let meshes = w.resource::<Assets<Mesh>>();
    let (mut merged, mut tris) = (0, 0);
    for (m, v) in q.iter(w) {
        if *v != Visibility::Hidden {
            merged += 1;
            tris += meshes
                .get(&m.0)
                .map_or(0, |mesh| super::mesh_util::mesh_triangles(m.0.id(), mesh));
        }
    }
    (buildings, merged, tris)
}

#[test]
fn far_chunks_are_one_merged_mesh_of_the_distant_models_and_come_back_as_entities() {
    let w = town();
    let n = w.buildings.len();
    let centre = w
        .buildings
        .values()
        .map(|b| Vec2::from(b.center()))
        .fold(Vec2::ZERO, |a, b| a + b)
        / n.max(1) as f32;
    let mut app = app(w, GraphicsQuality::High);
    camera_at(&mut app, Vec3::new(centre.x, 60.0, centre.y));
    settle(&mut app);
    let (near, merged, _) = drawn(&mut app);
    assert_eq!((near, merged), (n, 0), "near the camera every building is an entity");
    // Far away: no building entity, the chunks merged, holding exactly the
    // distant models the entities would show.
    camera_at(&mut app, Vec3::new(centre.x + 1500.0, 300.0, centre.y));
    settle(&mut app);
    let (far, merged, tris) = drawn(&mut app);
    assert_eq!(far, 0);
    assert!(merged > 0);
    let want: usize = {
        let w = app.world_mut();
        let keys: Vec<_> = {
            let sim = w.resource::<SimWorld>();
            sim.world
                .buildings
                .values()
                .map(|b| super::buildings::model_key(&sim.world, b))
                .collect()
        };
        keys.into_iter()
            .map(|k| super::building_gen::generate(k, super::building_gen::Lod::Far).triangle_count())
            .sum()
    };
    assert_eq!(tris, want);
    // Back: entities again, the merged meshes hidden.
    camera_at(&mut app, Vec3::new(centre.x, 60.0, centre.y));
    settle(&mut app);
    assert_eq!(drawn(&mut app).0, n);
    assert_eq!(drawn(&mut app).1, 0);
}

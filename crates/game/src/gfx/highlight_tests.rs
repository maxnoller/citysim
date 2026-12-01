//! A highlighted building and a route's destination keep their glow when
//! the building is rebuilt: the glowing copy goes on the new building entity
//! in the same frame, never on the old one that is shrinking out (issue 72).

use bevy::prelude::*;
use citysim_sim::{BuildingId, Cell, Command, World, Zone};

use super::buildings::{BuildingEntities, Shrinking};
use super::guides::HighlightCopy;
use super::route::RouteGlow;
use super::scene::WorldMaterials;
use crate::shared::{
    ActiveTool, CameraFollow, DrawnPoses, GraphicsQuality, RouteEnd, RouteState, RouteView, SimWorld, ToolModes,
    WorldHighlight, WorldTarget,
};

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

fn app(w: World) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::transform::TransformPlugin))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<super::city_material::CityMaterial>()
        .init_asset::<bevy::shader::Shader>()
        .insert_resource(SimWorld {
            world: w,
            generation: 0,
        })
        .insert_resource(GraphicsQuality::Low)
        .insert_resource(ActiveTool::Inspect)
        .init_resource::<ToolModes>()
        .init_resource::<WorldHighlight>()
        .init_resource::<CameraFollow>()
        .init_resource::<RouteView>()
        .init_resource::<DrawnPoses>()
        .init_resource::<crate::shared::SnapFeedback>()
        .init_resource::<crate::shared::SceneReady>()
        .add_plugins((
            super::land::LandPlugin,
            super::buildings::BuildingsPlugin,
            super::vehicles::VehiclesPlugin,
            super::guides::GuidesPlugin,
            super::route::RoutePlugin,
        ));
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

/// The building entity a glowing copy hangs under, for every copy of kind `C`.
fn glow_parents<C: Component>(app: &mut App) -> Vec<Entity> {
    let w = app.world_mut();
    let mut q = w.query_filtered::<&ChildOf, With<C>>();
    q.iter(w).map(ChildOf::parent).collect()
}

fn drawn_entity(app: &App, id: BuildingId) -> Entity {
    app.world()
        .resource::<BuildingEntities>()
        .0
        .get(&id)
        .expect("building drawn")
        .entity
        .expect("drawn as an entity (no camera: every chunk is)")
}

#[test]
fn a_rebuilt_building_keeps_its_highlight_and_route_glow_in_the_same_frame() {
    let w = town();
    let (id, pos) = w
        .buildings
        .iter()
        .max_by_key(|(_, b)| b.created_tick)
        .map(|(id, b)| (id, b.center()))
        .expect("the town grew a building");
    let mut app = app(w);
    for _ in 0..3 {
        app.update();
    }
    app.world_mut().resource_mut::<WorldHighlight>().selected = Some(WorldTarget::Building(id));
    *app.world_mut().resource_mut::<RouteView>() = RouteView {
        state: RouteState::Planned,
        points: vec![[pos[0] - 30.0, pos[1]], pos],
        destination: Some(RouteEnd {
            pos,
            building: Some(id),
        }),
        ..default()
    };
    app.update();
    app.update();
    let before = drawn_entity(&app, id);
    assert_eq!(glow_parents::<HighlightCopy>(&mut app), vec![before]);
    assert_eq!(glow_parents::<RouteGlow>(&mut app), vec![before]);

    for round in 0..4 {
        // The building levels up: `BuildingsSync` replaces its entity this
        // frame, and both glows must follow at once.
        {
            let mut sim = app.world_mut().resource_mut::<SimWorld>();
            let b = sim.world.buildings.get_mut(id).expect("building");
            b.level = if b.level >= 3 { 1 } else { b.level + 1 };
            sim.world.versions.buildings += 1;
        }
        app.update();
        let now = drawn_entity(&app, id);
        assert_ne!(now, before, "round {round}: the building was not rebuilt");
        assert!(app.world().get::<Shrinking>(now).is_none());
        assert_eq!(
            glow_parents::<HighlightCopy>(&mut app),
            vec![now],
            "round {round}: highlight"
        );
        assert_eq!(
            glow_parents::<RouteGlow>(&mut app),
            vec![now],
            "round {round}: route glow"
        );
    }
}

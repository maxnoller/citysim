//! GFX: everything drawn in 3D, and the camera. Talks to the rest of the
//! game only through `crate::shared` (never import from `crate::ui`).

mod budget;
mod building_civic;
mod building_com;
mod building_facade;
mod building_gen;
mod building_house;
mod building_ind;
mod building_res;
mod building_school;
mod building_slab;
mod building_svc;
mod building_town;
mod building_waste;
mod building_work;
mod buildings;
mod bus_gen;
mod camera;
mod city_material;
mod cursor;
mod daynight;
mod dev;
mod emergency;
mod fields;
mod follow;
mod follow_way;
mod glyphs;
mod greens;
mod guides;
mod land;
mod loading;
mod lorry_gen;
mod lot_props;
mod lots;
mod mesh_util;
mod motion;
mod names;
mod noise;
mod overlay;
mod palette;
mod parked;
mod people;
mod perf;
mod person_gen;
mod props;
mod refuse;
mod ring_geom;
mod road_geom;
mod road_tool;
mod roads;
mod route;
mod scene;
mod service_gen;
mod signals;
mod smoke;
mod squares;
mod track;
mod tram_gen;
mod transit;
mod trees;
mod vehicle_gen;
mod vehicles;
mod water;
mod yards;
mod zones;

use bevy::prelude::*;

/// Heights above the ground for flat overlays, to avoid z-fighting.
pub(crate) mod heights {
    pub const ZONE: f32 = 0.045;
    pub const GHOST: f32 = 0.24;
    pub const HIGHLIGHT: f32 = 0.27;
}

pub struct GfxPlugin;

impl Plugin for GfxPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((squares::SquaresPlugin, fields::FieldsPlugin));
        app.add_plugins((
            city_material::CityMaterialPlugin,
            scene::ScenePlugin,
            daynight::DayNightPlugin,
            camera::CameraPlugin,
            roads::RoadsPlugin,
            zones::ZonesPlugin,
            buildings::BuildingsPlugin,
            vehicles::VehiclesPlugin,
            parked::ParkedPlugin,
            cursor::CursorPlugin,
            overlay::OverlayPlugin,
            trees::TreesPlugin,
            dev::stats::StatsPlugin,
        ));
        app.add_plugins((
            signals::SignalsPlugin,
            lots::LotsPlugin,
            guides::GuidesPlugin,
            smoke::SmokePlugin,
            loading::LoadingPlugin,
            land::LandPlugin,
            road_tool::RoadToolPlugin,
            dev::bench::BenchPlugin,
            perf::PerfPlugin,
            dev::record::RecordPlugin,
            route::RoutePlugin,
            yards::YardsPlugin,
            greens::GreensPlugin,
            dev::model_sheet::ModelSheetPlugin,
            people::PeoplePlugin,
        ));
        app.add_plugins((
            water::WaterPlugin,
            transit::TransitGfxPlugin,
            track::TrackGfxPlugin,
            emergency::EmergencyPlugin,
            refuse::RefusePlugin,
            dev::civic_showcase::CivicShowcasePlugin,
        ));
    }
}

#[cfg(test)]
mod reload_tests;

#[cfg(test)]
mod follow_tests;

#[cfg(test)]
mod highlight_tests;

#[cfg(test)]
mod lod_tests;

#[cfg(test)]
mod edge_tests;

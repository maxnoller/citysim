//! `CITYSIM_DEMO=models`: draws the model sheet — every generated model
//! lined up on the grass of an empty map, at the places `dev::sheet` lays
//! out (and names camera views for): each building kind at each level and
//! lot size in several seeds, once per level of detail; every vehicle
//! (detailed and distant, some braking); trees and bushes; yard and street
//! props; building sites; the street furniture. The models come straight
//! from the generators, without `VisibilityRange`, so every level of detail
//! shows at any distance.

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use citysim_sim::Zone;

use crate::dev::sheet;
use crate::gfx::building_gen::{self, ModelKey};
use crate::gfx::city_material::{TAG_BRAKE, TAG_SIREN};
use crate::gfx::lot_props;
use crate::gfx::mesh_util::MeshBuilder;
use crate::gfx::noise::Stream;
use crate::gfx::palette;
use crate::gfx::props;
use crate::gfx::road_geom::{self, LampStyle, WALK_Y, signs};
use crate::gfx::scene::WorldMaterials;
use crate::gfx::signals;
use crate::gfx::squares;
use crate::gfx::trees;
use crate::gfx::vehicle_gen;

/// The model sheet is on (`CITYSIM_DEMO=models`). Read once: tree placement
/// asks for every candidate tree.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("CITYSIM_DEMO").is_ok_and(|v| v == "models"))
}

/// `p` (sim metres) lies on the sheet (scattered trees keep out).
pub fn covers(p: Vec2) -> bool {
    enabled() && p.cmpge(sheet::AREA.0).all() && p.cmple(sheet::AREA.1).all()
}

pub struct ModelSheetPlugin;

impl Plugin for ModelSheetPlugin {
    fn build(&self, app: &mut App) {
        if enabled() {
            app.add_systems(Update, spawn_sheet);
        }
    }
}

/// Where the stations of fire, police and health stand on the sheet (their fronts towards `+z`; the middle and
/// distant models 50 and 100 m further north), the ruins east of them. No named view: `CITYSIM_GFX_POSE`, e.g.
/// `1520,880,0.3,0.5,110`.
const CIVIC: Vec2 = Vec2::new(1420.0, 860.0);
const CIVIC_STATIONS: [citysim_sim::Facility; 5] = [
    citysim_sim::Facility::FireStation,
    citysim_sim::Facility::FireHq,
    citysim_sim::Facility::PoliceStation,
    citysim_sim::Facility::Clinic,
    citysim_sim::Facility::Hospital,
];

/// Where the refuse service's buildings stand (fronts towards `+z`; the middle and distant models 50 and 100 m further
/// south), a landfill's mound at three fills beside them, bins and piles at every stage before them. No named view:
/// `CITYSIM_GFX_POSE`, e.g. `1560,1060,0.3,0.5,120`.
const WASTE: Vec2 = Vec2::new(1460.0, 1020.0);
const WASTE_BUILDINGS: [citysim_sim::Facility; 4] = [
    citysim_sim::Facility::WasteDepot,
    citysim_sim::Facility::RecyclingYard,
    citysim_sim::Facility::Incinerator,
    citysim_sim::Facility::Landfill,
];

/// Where the schools stand (fronts towards `+z`; the middle and distant models 60 and 120 m further south, three more
/// seeds near from 180 m south, 50 m apart). No named view: `CITYSIM_GFX_POSE`, e.g. `1520,1240,0.3,0.45,110`.
const SCHOOLS: Vec2 = Vec2::new(1460.0, 1220.0);
const SCHOOL_BUILDINGS: [citysim_sim::Facility; 3] = [
    citysim_sim::Facility::PrimarySchool,
    citysim_sim::Facility::SecondarySchool,
    citysim_sim::Facility::College,
];

fn at(p: Vec2) -> Transform {
    Transform::from_xyz(p.x, 0.0, p.y)
}

fn spawn_sheet(
    mut commands: Commands,
    mut done: Local<bool>,
    mats: Option<Res<WorldMaterials>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Some(mats) = mats else { return };
    if *done {
        return;
    }
    *done = true;
    let mut put = |m: MeshBuilder, tf: Transform, tag: u32| {
        if m.is_empty() {
            return;
        }
        commands.spawn((
            Mesh3d(meshes.add(m.build())),
            MeshMaterial3d(mats.lit.clone()),
            MeshTag::new(tag),
            tf,
        ));
    };
    // Buildings: kinds side by side, levels of detail one below the other.
    for kind in crate::dev::sheet::KINDS {
        for (r, &(level, cells)) in sheet::rows(kind).iter().enumerate() {
            for seed in 0..sheet::SEEDS {
                let key = ModelKey::of(kind, cells, level, seed);
                for lod in 0..sheet::LODS {
                    if let Some(m) = building_gen::generate_lod(key, lod) {
                        put(m, at(sheet::slot(kind, r, seed, lod)), 0);
                    }
                }
            }
        }
    }
    // The town streets: rows of joined buildings facing each other, corners
    // at the ends.
    for k in 0..sheet::TOWN_STREETS.len() {
        for side in 0..2 {
            for lod in 0..sheet::LODS {
                for l in sheet::street_lots(k, side, lod) {
                    let flags = if l.left { building_gen::CORNER_LEFT } else { 0 }
                        | if l.open { building_gen::OPEN_FRONT } else { 0 };
                    let ends = if l.free[0] { building_gen::END_LEFT } else { 0 }
                        | if l.free[1] { building_gen::END_RIGHT } else { 0 };
                    let key = ModelKey {
                        form: l.form,
                        ends,
                        ..ModelKey::of(l.kind, l.cells, l.level, l.variant | flags)
                    };
                    if let Some(m) = building_gen::generate_lod(key, lod) {
                        let turn = if l.turned { std::f32::consts::PI } else { 0.0 };
                        put(m, at(l.at).with_rotation(Quat::from_rotation_y(turn)), 0);
                    }
                }
            }
        }
    }
    // The edge of town's models by form.
    for (r, &(_, kind, form, level, cells)) in sheet::EDGE_ROWS.iter().enumerate() {
        for seed in 0..sheet::SEEDS {
            let key = ModelKey {
                form,
                ..ModelKey::of(kind, cells, level, seed)
            };
            for lod in 0..sheet::LODS {
                if let Some(m) = building_gen::generate_lod(key, lod) {
                    put(m, at(sheet::edge_slot(r, seed, lod)), 0);
                }
            }
        }
    }
    // Vehicles: one row per body, detailed then distant; every other one
    // with its brake lights on.
    for (row, models) in vehicle_gen::sheet_models().into_iter().enumerate() {
        for (i, lods) in models.into_iter().enumerate() {
            let p = sheet::VEHICLES + Vec2::new(i as f32 * sheet::VEH_COL, row as f32 * sheet::VEH_ROW);
            let brake = if i % 2 == 1 { TAG_BRAKE } else { 0 };
            // Noses towards +z (the views look from there).
            let yaw = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2);
            for (l, m) in lods.into_iter().enumerate() {
                put(
                    m,
                    at(p + Vec2::X * sheet::VEH_FAR_DX * l as f32).with_rotation(yaw),
                    brake,
                );
            }
        }
    }
    // The services' vehicles again, apart, near models with their blue lights flashing: fronts towards +z, then
    // turned round beside them (backs towards +z).
    let services = vehicle_gen::sheet_models().pop().unwrap_or_default();
    for (i, [near, _, _]) in services.into_iter().enumerate() {
        let p = sheet::VEHICLES + Vec2::new(i as f32 * 5.0, 11.0 * sheet::VEH_ROW);
        for (k, turn) in [(0.0, -std::f32::consts::FRAC_PI_2), (25.0, std::f32::consts::FRAC_PI_2)] {
            put(
                near.clone(),
                at(p + Vec2::new(k, 0.0)).with_rotation(Quat::from_rotation_y(turn)),
                TAG_SIREN,
            );
        }
    }
    // The stations of fire, police and health (`CIVIC`), levels of detail one behind the other, and burnt-out
    // ruins and a flame beside them.
    for (i, f) in CIVIC_STATIONS.into_iter().enumerate() {
        let [w, d] = f.spec().size;
        let key = ModelKey {
            facility: Some(f),
            ..ModelKey::of(Zone::Commercial, (w, d), 1, 0)
        };
        for lod in 0..sheet::LODS {
            if let Some(m) = building_gen::generate_lod(key, lod) {
                put(m, at(CIVIC + Vec2::new(i as f32 * 50.0, -(lod as f32) * 50.0)), 0);
            }
        }
    }
    // The refuse service's buildings (`WASTE`), the landfill's mound in the near one and at two more fills beside it,
    // bins and piles before them.
    for (i, f) in WASTE_BUILDINGS.into_iter().enumerate() {
        let [w, d] = f.spec().size;
        let key = ModelKey {
            facility: Some(f),
            ..ModelKey::of(Zone::Industrial, (w, d), 1, 0)
        };
        let p = WASTE + Vec2::new(i as f32 * 50.0, 0.0);
        for lod in 0..sheet::LODS {
            if let Some(m) = building_gen::generate_lod(key, lod) {
                put(m, at(p + Vec2::new(0.0, lod as f32 * 50.0)), 0);
            }
        }
        if f == citysim_sim::Facility::Landfill {
            let lot = |x: f32| x * citysim_sim::CELL_SIZE * 0.5;
            for (k, fill) in [0.6f32, 0.0, 1.0].into_iter().enumerate() {
                let m = crate::gfx::refuse::sheet_mound(lot(w as f32), lot(d as f32), fill);
                put(m, at(p + Vec2::new(k as f32 * 50.0, 0.0)), 0);
                if k > 0 {
                    // (The landfill's own model under the other fills too.)
                    if let Some(m) = building_gen::generate_lod(key, 0) {
                        put(m, at(p + Vec2::new(k as f32 * 50.0, 0.0)), 0);
                    }
                }
            }
        }
    }
    put(crate::gfx::refuse::sheet_piles(), at(WASTE + Vec2::new(0.0, -30.0)), 0);
    // The schools (`SCHOOLS`), levels of detail one behind the other.
    for (i, f) in SCHOOL_BUILDINGS.into_iter().enumerate() {
        let [w, d] = f.spec().size;
        let key = ModelKey {
            facility: Some(f),
            ..ModelKey::of(Zone::Commercial, (w, d), 1, 0)
        };
        for lod in 0..sheet::LODS {
            if let Some(m) = building_gen::generate_lod(key, lod) {
                put(m, at(SCHOOLS + Vec2::new(i as f32 * 60.0, lod as f32 * 60.0)), 0);
            }
        }
        // Three more seeds (near) south of them.
        for v in 1..4u8 {
            let key = ModelKey { variant: v, ..key };
            if let Some(m) = building_gen::generate_lod(key, 0) {
                put(m, at(SCHOOLS + Vec2::new(i as f32 * 60.0, 130.0 + v as f32 * 50.0)), 0);
            }
        }
    }
    for (k, (w, level)) in [(8.0, 1u8), (12.0, 2), (16.0, 3)].into_iter().enumerate() {
        let m = crate::gfx::emergency::ruin(Vec2::new(w, 8.0), level, k as u32 * 77 + 5);
        put(m, at(CIVIC + Vec2::new(250.0 + k as f32 * 40.0, 0.0)), 0);
    }
    put(
        crate::gfx::emergency::flame_mesh(),
        at(CIVIC + Vec2::new(250.0, 30.0)),
        0,
    );
    // Trees and green.
    for (i, (near, far)) in trees::sheet_models().into_iter().enumerate() {
        let p = sheet::GREEN + Vec2::new((i % 12) as f32 * 7.0, (i / 12) as f32 * 16.0);
        put(near, at(p), 0);
        put(far, at(p + Vec2::new(0.0, 8.0)), 0);
    }
    // Props.
    let mut rng = Stream::new(7);
    let mut slot = 0;
    let mut next = |m: MeshBuilder| {
        let p = sheet::PROPS + Vec2::new((slot % 10) as f32 * 7.0, (slot / 10) as f32 * 8.0);
        slot += 1;
        (m, at(p))
    };
    let mut items: Vec<(MeshBuilder, Transform)> = Vec::new();
    for k in 0..4 {
        let mut m = MeshBuilder::with_ground_ao(0.25);
        lot_props::shed(&mut m, &mut rng, Vec2::ZERO, if k % 2 == 0 { 1.0 } else { -1.0 });
        items.push(next(m));
    }
    for _ in 0..2 {
        let mut m = MeshBuilder::new();
        lot_props::patio(&mut m, &mut rng, -1.5, -1.2, 1.5, 1.2);
        items.push(next(m));
    }
    {
        let mut m = MeshBuilder::new();
        lot_props::washing_line(&mut m, &mut rng, Vec2::new(-2.5, 0.0), Vec2::new(2.5, 0.4));
        items.push(next(m));
        let mut m = MeshBuilder::new();
        lot_props::veg_beds(&mut m, &mut rng, -1.5, -1.2, 1.5, 1.2);
        items.push(next(m));
        let mut m = MeshBuilder::new();
        lot_props::flower_bed(&mut m, &mut rng, -1.5, 1.5, -0.3, 0.3);
        items.push(next(m));
        let mut m = MeshBuilder::new();
        lot_props::bins(&mut m, &mut rng, Vec2::ZERO);
        items.push(next(m));
    }
    for _ in 0..2 {
        let mut m = MeshBuilder::new();
        lot_props::pallets(&mut m, &mut rng, Vec2::ZERO);
        items.push(next(m));
    }
    {
        let mut m = MeshBuilder::new();
        lot_props::cafe_seating(&mut m, &mut rng, -3.0, 3.0, 0.0, palette::AWNINGS[3], true);
        items.push(next(m));
        let mut m = MeshBuilder::new();
        lot_props::solar_panels(
            &mut m,
            Vec3::new(-1.5, 0.3, 0.0),
            Vec3::X * 3.0,
            Vec3::new(0.0, 1.2, -1.2),
            Vec3::new(0.0, 0.7, 0.7).normalize(),
        );
        items.push(next(m));
        let mut m = MeshBuilder::new();
        lot_props::parked_car(&mut m, &mut rng, Vec3::ZERO, 0.0);
        items.push(next(m));
        let mut m = MeshBuilder::new();
        for k in 0..3 {
            props::crate_box(&mut m, Vec3::new(k as f32 * 1.0 - 1.0, 0.0, 0.0), 0.85, 0.1 * k as f32);
        }
        items.push(next(m));
    }
    items.extend(lot_props::sheet_extras().into_iter().map(&mut next));
    for (m, tf) in items {
        put(m, tf, 0);
    }
    // Building sites: foundations and frame of a few lots.
    let sites = [
        (Zone::Residential, (1, 2), 1),
        (Zone::Residential, (2, 2), 3),
        (Zone::Commercial, (1, 2), 3),
        (Zone::Commercial, (2, 2), 3),
        (Zone::Industrial, (2, 2), 2),
    ];
    for (i, &(kind, cells, level)) in sites.iter().enumerate() {
        for stage in 0..2u8 {
            let key = ModelKey::of(kind, cells, level, i as u8);
            let p = sheet::SITES + Vec2::new(i as f32 * 24.0, stage as f32 * 26.0);
            put(building_gen::site(key, stage), at(p), 0);
        }
    }
    // Street furniture on a strip of pavement.
    let len = sheet::furniture_len();
    let mut slab = MeshBuilder::new();
    slab.cuboid2(
        Vec3::new(sheet::FURNITURE.x - 1.0, 0.0, sheet::FURNITURE.y - 3.0),
        Vec3::new(sheet::FURNITURE.x + len + 1.0, WALK_Y, sheet::FURNITURE.y + 3.0),
        palette::KERB,
        palette::SIDEWALK,
    );
    put(slab, Transform::default(), 0);
    for (name, _, _) in sheet::FURNITURE_ITEMS {
        if let Some(p) = sheet::furniture_slot(name) {
            put(furniture_piece(name), at(p), 0);
        }
    }
    info!("model sheet: spawned");
}

/// One piece of the sheet's street furniture in its own frame: standing at the origin on the pavement
/// (`WALK_Y`), facing `+z`.
fn furniture_piece(name: &str) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let foot = Vec3::Y * WALK_Y;
    let face = Vec2::Y;
    match name {
        "give-way" => signs::on_pole(&mut m, foot, face, signs::give_way),
        "priority" => signs::on_pole(&mut m, foot, face, signs::priority_road),
        "zone-30" => signs::on_pole(&mut m, foot, face, signs::zone_30),
        "pedestrian-zone" => signs::on_pole(&mut m, foot, face, signs::pedestrian_zone),
        "parking" => signs::on_pole(&mut m, foot, face, signs::parking),
        "signal" => m = signals::sheet_signal(),
        "mast" => {
            road_geom::lamp_mast(&mut m, Vec2::ZERO, WALK_Y, LampStyle::Tall);
            for x in [-2.4f32, 2.4] {
                road_geom::lamp_arm(&mut m, Vec2::ZERO, Vec2::new(x, 0.0), LampStyle::Tall);
            }
        }
        "arm-lamp" => {
            road_geom::lamp_mast(&mut m, Vec2::new(-0.8, 0.0), WALK_Y, LampStyle::Arm);
            road_geom::lamp_arm(&mut m, Vec2::new(-0.8, 0.0), Vec2::new(1.2, 0.0), LampStyle::Arm);
        }
        "lantern" => road_geom::lantern(&mut m, foot),
        "bollards" => {
            for x in [-1.0f32, 0.0, 1.0] {
                road_geom::bollard(&mut m, foot + Vec3::X * x);
            }
        }
        "bike-stands" => road_geom::bike_stands(&mut m, foot, Vec2::X, 3),
        "bench" => {
            road_geom::bench(&mut m, foot, face);
            road_geom::litter_bin(&mut m, foot + Vec3::X * 1.4);
        }
        "tree-grate" => {
            road_geom::tree_grate(&mut m, Vec2::ZERO, Vec2::X);
            props::round_tree(&mut m, foot, 0.6, palette::CANOPIES[0], 0.0);
        }
        "bus-stop" => {
            road_geom::shelter(&mut m, Vec2::new(-1.3, -0.8), Vec2::X, face);
            signs::on_pole(&mut m, foot + Vec3::new(2.1, 0.0, 1.0), face, signs::bus_stop);
        }
        "fountain" => squares::fountain(&mut m, foot),
        "market-cross" => squares::market_cross(&mut m, foot),
        _ => {}
    }
    m
}

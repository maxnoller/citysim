//! Models of the buildings the player places (`citysim_sim::services`): power stations, wind turbines and solar
//! fields, the waterworks, sewage works and outfall, car parks and garages. Plain shapes in the town's palette:
//! brick and render with red tiled roofs where a continental town would build them so (pumping stations, water
//! towers, works buildings), steel and concrete where it would not (turbines, tanks, decks). The stations of fire,
//! police and health are `building_civic`'s, the refuse service's buildings `building_waste`'s, the schools
//! `building_school`'s.
//!
//! The same frame and levels of detail as every building (`building_gen`): the lot centred on the origin, the front
//! towards `+z`; the whole lot is the model's (no yard behind). Every level draws the same random numbers.

use bevy::prelude::*;
use citysim_sim::Facility;

use super::building_gen::{Face, Rect, body, flat_patch, flat_roof, lot_ground, pitched_roof, spread};
use super::mesh_util::{Glow, MeshBuilder, SOIL_GRAVEL};
use super::noise::Stream;
use super::palette::{self, mix, shade};

const CONCRETE: Color = Color::srgb(0.70, 0.69, 0.66);
const CONCRETE_DARK: Color = Color::srgb(0.55, 0.55, 0.53);
const STEEL: Color = Color::srgb(0.62, 0.66, 0.69);
const WHITE_PAINT: Color = Color::srgb(0.93, 0.93, 0.91);
const STACK_RED: Color = Color::srgb(0.72, 0.20, 0.17);
const PANEL: Color = Color::srgb(0.13, 0.20, 0.33);
const PANEL_FRAME: Color = Color::srgb(0.74, 0.76, 0.78);
const COAL: Color = Color::srgb(0.12, 0.12, 0.13);
const WATER: Color = Color::srgb(0.24, 0.38, 0.40);
const SLUDGE: Color = Color::srgb(0.38, 0.36, 0.26);
const SIGN_BLUE: Color = Color::srgb(0.12, 0.31, 0.61);

/// The model of `facility` on `lot` (variant `rng`).
pub(super) fn model(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, facility: Facility) {
    let spec = facility.spec();
    let drive = lot.x0 + spec.access * lot.w();
    let door = lot.x0 + spec.door * lot.w();
    match facility {
        Facility::GasPlant => gas_plant(m, rng, lot, drive),
        Facility::WindTurbine => wind_turbine(m, rng, lot),
        Facility::SolarField => solar_field(m, rng, lot, drive),
        Facility::CoalPlant => coal_plant(m, rng, lot, drive),
        Facility::WaterPump => pump_house(m, rng, lot, door),
        Facility::Well => well(m, rng, lot),
        Facility::WaterTower => water_tower(m, rng, lot),
        Facility::TreatmentWorks => treatment_works(m, rng, lot, drive),
        Facility::Outfall => outfall(m, rng, lot),
        Facility::CarPark => car_park(m, rng, lot, drive),
        Facility::Garage => garage(m, rng, lot, drive, spec.storeys),
        Facility::BusDepot => bus_depot(m, rng, lot, drive),
        Facility::TramDepot => tram_depot(m, rng, lot),
        Facility::WasteDepot | Facility::Landfill | Facility::RecyclingYard | Facility::Incinerator => {
            super::building_waste::model(m, rng, lot, facility, drive, door)
        }
        Facility::PrimarySchool | Facility::SecondarySchool | Facility::College => {
            super::building_school::model(m, rng, lot, facility, drive, door)
        }
        // (Models of their own: `building_civic`.)
        _ => super::building_civic::model(m, rng, lot, facility, drive, door),
    }
}

/// Gravel ground over the lot, a concrete drive from the road at `drive`.
pub(super) fn works_ground(m: &mut MeshBuilder, lot: Rect, drive: f32) {
    m.glow(Glow::Soil, SOIL_GRAVEL, |m| lot_ground(m, lot, palette::GRAVEL));
    flat_patch(
        m,
        Rect {
            x0: drive - 2.2,
            x1: drive + 2.2,
            z0: lot.z1 - 7.0,
            z1: lot.z1,
        },
        0.05,
        palette::YARD_CONCRETE,
    );
}

/// A palisade fence round the lot, open for the drive.
pub(super) fn palisade(m: &mut MeshBuilder, lot: Rect, drive: f32, h: f32) {
    let r = lot.inset(0.25);
    let post = shade(STEEL, 0.75);
    let rail = |m: &mut MeshBuilder, a: Vec2, b: Vec2| {
        let len = a.distance(b);
        let n = (len / 2.4).ceil().max(1.0) as usize;
        for i in 0..=n {
            let p = a.lerp(b, i as f32 / n as f32);
            m.cuboid(
                Vec3::new(p.x - 0.05, 0.0, p.y - 0.05),
                Vec3::new(p.x + 0.05, h, p.y + 0.05),
                post,
            );
        }
        m.detail_only(|m| {
            for y in [0.35, h - 0.15] {
                let (lo, hi) = (a.min(b), a.max(b));
                m.cuboid(
                    Vec3::new(lo.x - 0.03, y, lo.y - 0.03),
                    Vec3::new(hi.x + 0.03, y + 0.06, hi.y + 0.03),
                    post,
                );
            }
            // Palings, near only.
            m.fine_only(|m| {
                let k = (len / 0.25) as usize;
                for i in 0..k {
                    let p = a.lerp(b, (i as f32 + 0.5) / k as f32);
                    m.cuboid(
                        Vec3::new(p.x - 0.02, 0.1, p.y - 0.02),
                        Vec3::new(p.x + 0.02, h + 0.1, p.y + 0.02),
                        STEEL,
                    );
                }
            });
        });
    };
    let (gl, gr) = (drive - 3.0, drive + 3.0);
    rail(m, Vec2::new(r.x0, r.z1), Vec2::new(gl.max(r.x0), r.z1));
    rail(m, Vec2::new(gr.min(r.x1), r.z1), Vec2::new(r.x1, r.z1));
    rail(m, Vec2::new(r.x1, r.z1), Vec2::new(r.x1, r.z0));
    rail(m, Vec2::new(r.x1, r.z0), Vec2::new(r.x0, r.z0));
    rail(m, Vec2::new(r.x0, r.z0), Vec2::new(r.x0, r.z1));
}

/// A brick building with a tiled roof (pump houses, works offices): `r` its walls, `eave` its height.
fn brick_house(m: &mut MeshBuilder, rng: &mut Stream, r: Rect, eave: f32, door_x: f32) {
    let brick = rng.pick(&palette::BRICKS);
    let roof = rng.pick(&palette::TOWN_ROOFS);
    body(m, r, 0.0, eave, brick, brick, Some(Glow::Brick));
    let along_x = r.w() >= r.d();
    pitched_roof(
        m,
        r,
        eave,
        (r.w().min(r.d()) * 0.45).min(4.5),
        along_x,
        false,
        0.35,
        roof,
        brick,
    );
    let faces = Face::of(r, 0.0);
    // Tall arched-looking windows on every side, a door on the front.
    for (k, f) in faces.iter().enumerate() {
        let n = ((f.width / 2.6).floor() as usize).max(1);
        for a in spread(f.width, n) {
            let x = f.at(a, 0.0, 0.0).x;
            if k == 0 && (x - door_x).abs() < 1.2 {
                continue;
            }
            f.lit_rect(
                m,
                Glow::Window,
                a - 0.45,
                a + 0.45,
                1.0,
                eave - 0.8,
                0.03,
                palette::WINDOW,
            );
            m.detail_only(|m| f.rect(m, a - 0.6, a + 0.6, eave - 0.8, eave - 0.55, 0.04, palette::STONE));
        }
    }
    let f = faces[0];
    let a = (door_x - r.x0).clamp(0.8, r.w() - 0.8);
    f.door(
        m,
        a,
        0.0,
        1.2,
        2.3,
        palette::STONE,
        rng.pick(&palette::DOORS),
        palette::STONE,
    );
}

fn gas_plant(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32) {
    works_ground(m, lot, drive);
    palisade(m, lot, drive, 2.2);
    let clad = mix(rng.pick(&palette::CLADDING), STEEL, 0.4);
    // The turbine hall at the back, the steam generators beside it, two stacks.
    let hall = Rect {
        x0: lot.x0 + 2.0,
        x1: lot.x0 + 2.0 + lot.w() * 0.5,
        z0: lot.z0 + 2.0,
        z1: lot.z0 + 2.0 + lot.d() * 0.42,
    };
    body(m, hall, 0.0, 10.0, clad, palette::INDUSTRY_ROOF, Some(Glow::Cladding));
    let f = Face::of(hall, 0.0)[0];
    f.rect(m, 0.0, f.width, 8.6, 9.1, 0.03, palette::INDUSTRY_STRIPE);
    for a in spread(f.width, 4) {
        f.lit_rect(m, Glow::Window, a - 0.9, a + 0.9, 6.4, 7.8, 0.03, palette::WINDOW);
    }
    f.rect(
        m,
        f.width * 0.15,
        f.width * 0.15 + 3.2,
        0.0,
        4.0,
        0.03,
        shade(clad, 0.7),
    );
    let hrsg = Rect {
        x0: hall.x1 + 1.0,
        x1: lot.x1 - 2.5,
        z0: lot.z0 + 2.5,
        z1: lot.z0 + 2.5 + lot.d() * 0.32,
    };
    body(
        m,
        hrsg,
        0.0,
        14.0,
        shade(clad, 0.92),
        palette::INDUSTRY_ROOF,
        Some(Glow::Cladding),
    );
    for (i, x) in [hrsg.x0 + 2.0, hrsg.x1 - 2.0].into_iter().enumerate() {
        let c = Vec3::new(x, 0.0, hrsg.z0 + 2.2 + i as f32 * 0.4);
        m.cylinder(c, 1.1, 24.0, 12, WHITE_PAINT, shade(STEEL, 0.5));
        m.emitters.push(c + Vec3::Y * 24.2);
        for y in [19.5, 22.0] {
            m.cylinder(c + Vec3::Y * y, 1.14, 1.0, 12, STACK_RED, STACK_RED);
        }
        m.fine_only(|m| m.cylinder(c + Vec3::Y * 15.0, 1.3, 0.3, 12, STEEL, STEEL));
    }
    // The transformer yard by the road, pipes on racks.
    for i in 0..2 {
        let x = lot.x0 + 3.5 + i as f32 * 4.0;
        let z = lot.z1 - 6.0;
        m.cuboid2(
            Vec3::new(x - 1.2, 0.0, z - 1.0),
            Vec3::new(x + 1.2, 2.4, z + 1.0),
            shade(STEEL, 0.6),
            STEEL,
        );
        m.detail_only(|m| {
            for k in 0..3 {
                let p = Vec3::new(x - 0.7 + k as f32 * 0.7, 2.4, z);
                m.cylinder(p, 0.12, 1.1, 6, palette::STONE, palette::STONE);
            }
        });
    }
    m.detail_only(|m| {
        let z = hall.z1 + 2.5;
        m.cuboid(
            Vec3::new(hall.x0, 2.6, z - 0.3),
            Vec3::new(lot.x1 - 3.0, 3.1, z + 0.3),
            palette::INDUSTRY_STRIPE,
        );
        for x in spread(lot.w() - 6.0, 5) {
            let x = lot.x0 + 3.0 + x;
            m.cuboid(
                Vec3::new(x - 0.1, 0.0, z - 0.1),
                Vec3::new(x + 0.1, 2.6, z + 0.1),
                STEEL,
            );
        }
    });
}

fn wind_turbine(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect) {
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    let c = Vec3::new(lot.cx(), 0.0, lot.cz() - 1.0);
    // Foundation, a tapering tower in sections, the nacelle, three blades.
    m.cylinder(c, 3.2, 0.4, 16, CONCRETE, CONCRETE);
    let h = 52.0;
    let sections = 6;
    for k in 0..sections {
        let t = k as f32 / sections as f32;
        let r = 1.9 - 0.9 * t;
        m.cylinder(
            c + Vec3::Y * (0.4 + h * t),
            r,
            h / sections as f32 + 0.05,
            12,
            WHITE_PAINT,
            WHITE_PAINT,
        );
    }
    let hub = c + Vec3::Y * (h + 0.6);
    let yaw = rng.range(0.0, std::f32::consts::TAU);
    let dir = Vec3::new(yaw.cos(), 0.0, yaw.sin());
    m.box_yaw(
        hub - dir * 2.5 - Vec3::Y * 1.2,
        Vec3::new(7.0, 2.6, 2.6),
        -yaw,
        WHITE_PAINT,
        WHITE_PAINT,
    );
    let nose = hub + dir * 1.2;
    m.cylinder(nose - Vec3::Y * 0.9, 0.9, 1.8, 10, WHITE_PAINT, WHITE_PAINT);
    let side = Vec3::new(-dir.z, 0.0, dir.x);
    let spin = rng.range(0.0, std::f32::consts::TAU);
    for b in 0..3 {
        let a = spin + b as f32 * std::f32::consts::TAU / 3.0;
        let out = side * a.cos() + Vec3::Y * a.sin();
        let across = side * (-a.sin()) + Vec3::Y * a.cos();
        let len = 24.0;
        let root = nose + dir * 0.3;
        let tip = root + out * len;
        let w0 = across * 1.1;
        let w1 = across * 0.25;
        // Both faces, so the blade shows from either side.
        m.quad(root - w0, tip - w1, tip + w1, root + w0, WHITE_PAINT);
        m.quad(root + w0, tip + w1, tip - w1, root - w0, shade(WHITE_PAINT, 0.9));
        m.fine_only(|m| {
            let t0 = root + out * (len - 3.0);
            m.quad(t0 - w1 * 1.2, tip - w1, tip + w1, t0 + w1 * 1.2, STACK_RED);
        });
    }
    // The transformer at its foot.
    m.cuboid2(
        Vec3::new(c.x + 3.0, 0.0, c.z + 2.0),
        Vec3::new(c.x + 5.0, 2.4, c.z + 3.6),
        palette::CLADDING[1],
        CONCRETE_DARK,
    );
}

fn solar_field(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32) {
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS));
    palisade(m, lot, drive, 2.0);
    let rows = ((lot.d() - 6.0) / 4.2).floor() as usize;
    let tilt = 0.55;
    for k in 0..rows {
        let z = lot.z0 + 2.5 + k as f32 * 4.2;
        let (x0, x1) = (lot.x0 + 2.0, lot.x1 - 2.0);
        let (lo, hi) = (0.6, 0.6 + 2.6 * tilt);
        let a = Vec3::new(x0, lo, z + 2.4);
        let b = Vec3::new(x1, lo, z + 2.4);
        let c = Vec3::new(x1, hi, z);
        let d = Vec3::new(x0, hi, z);
        m.quad(a, b, c, d, PANEL);
        m.quad(b, a, d, c, shade(PANEL_FRAME, 0.7));
        m.detail_only(|m| {
            for x in spread(x1 - x0, 6) {
                let x = x0 + x;
                m.cuboid(
                    Vec3::new(x - 0.06, 0.0, z + 1.6),
                    Vec3::new(x + 0.06, hi - 0.2, z + 1.72),
                    PANEL_FRAME,
                );
            }
            m.fine_only(|m| {
                for x in spread(x1 - x0, 16) {
                    let x = x0 + x;
                    m.quad(
                        Vec3::new(x - 0.02, lo + 0.01, z + 2.4),
                        Vec3::new(x + 0.02, lo + 0.01, z + 2.4),
                        Vec3::new(x + 0.02, hi + 0.01, z),
                        Vec3::new(x - 0.02, hi + 0.01, z),
                        PANEL_FRAME,
                    );
                }
            });
        });
    }
    // The inverter cabin by the gate.
    let x = (drive + 5.0).min(lot.x1 - 3.0);
    m.cuboid2(
        Vec3::new(x - 1.5, 0.0, lot.z1 - 4.5),
        Vec3::new(x + 1.5, 2.6, lot.z1 - 2.5),
        rng.pick(&palette::CLADDING),
        CONCRETE_DARK,
    );
}

fn coal_plant(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32) {
    works_ground(m, lot, drive);
    palisade(m, lot, drive, 2.4);
    let brick = rng.pick(&palette::BRICKS);
    // Boiler house and turbine hall in brick, a tall chimney, a cooling tower, the coal heap.
    let boiler = Rect {
        x0: lot.x0 + 3.0,
        x1: lot.x0 + 3.0 + lot.w() * 0.32,
        z0: lot.z0 + 3.0,
        z1: lot.z0 + 3.0 + lot.d() * 0.38,
    };
    body(m, boiler, 0.0, 22.0, brick, palette::INDUSTRY_ROOF, Some(Glow::Brick));
    let hall = Rect {
        x0: boiler.x0,
        x1: boiler.x1 + 8.0,
        z0: boiler.z1,
        z1: boiler.z1 + lot.d() * 0.22,
    };
    body(
        m,
        hall,
        0.0,
        12.0,
        shade(brick, 0.95),
        shade(brick, 0.95),
        Some(Glow::Brick),
    );
    pitched_roof(m, hall, 12.0, 3.0, true, false, 0.3, palette::INDUSTRY_ROOF, brick);
    for f in Face::of(boiler, 0.0) {
        for a in spread(f.width, 3) {
            f.lit_rect(m, Glow::Window, a - 0.8, a + 0.8, 4.0, 18.0, 0.03, palette::WINDOW);
        }
    }
    for a in spread(hall.w(), 6) {
        Face::of(hall, 0.0)[0].lit_rect(m, Glow::Window, a - 1.0, a + 1.0, 3.0, 9.5, 0.03, palette::WINDOW);
    }
    let ch = Vec3::new(boiler.x1 + 3.0, 0.0, boiler.z0 + 3.0);
    m.cylinder(ch, 2.4, 4.0, 14, CONCRETE_DARK, CONCRETE_DARK);
    for k in 0..6 {
        let r = 2.0 - k as f32 * 0.18;
        m.cylinder(ch + Vec3::Y * (4.0 + k as f32 * 8.0), r, 8.05, 14, CONCRETE, CONCRETE);
    }
    m.cylinder(ch + Vec3::Y * 50.0, 1.2, 1.2, 14, STACK_RED, COAL);
    m.emitters.push(ch + Vec3::Y * 51.4);
    // The cooling tower: a waisted shell of rings.
    let ct = Vec3::new(lot.x1 - 11.0, 0.0, lot.z0 + 11.0);
    let profile = [
        (9.5, 0.0),
        (8.2, 6.0),
        (7.0, 13.0),
        (6.4, 20.0),
        (6.6, 25.0),
        (7.2, 30.0),
    ];
    for w in profile.windows(2) {
        let ((r0, y0), (r1, y1)) = (w[0], w[1]);
        let sides = 20;
        for i in 0..sides {
            let a0 = i as f32 / sides as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / sides as f32 * std::f32::consts::TAU;
            let p = |r: f32, y: f32, a: f32| ct + Vec3::new(r * a.cos(), y, r * a.sin());
            m.quad(p(r0, y0, a1), p(r0, y0, a0), p(r1, y1, a0), p(r1, y1, a1), CONCRETE);
            m.quad(
                p(r0, y0, a0),
                p(r0, y0, a1),
                p(r1, y1, a1),
                p(r1, y1, a0),
                shade(CONCRETE, 0.7),
            );
        }
    }
    // Coal heap and its conveyor.
    let heap = Vec3::new(lot.x1 - 9.0, 0.0, lot.z1 - 9.0);
    m.cone(heap, 6.0, 4.0, 10, COAL, rng.range(0.0, 1.0));
    m.detail_only(|m| {
        let a = heap + Vec3::new(-2.0, 3.0, -2.0);
        let b = Vec3::new(boiler.x1, 14.0, boiler.cz());
        let n = (b - a).normalize();
        let side = Vec3::new(-n.z, 0.0, n.x) * 0.7;
        m.quad(a - side, b - side, b + side, a + side, STEEL);
        m.quad(a + side, b + side, b - side, a - side, shade(STEEL, 0.6));
    });
}

fn pump_house(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, door: f32) {
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    let r = Rect {
        x0: lot.x0 + 2.0,
        x1: lot.x1 - 2.0,
        z0: lot.z0 + 3.0,
        z1: lot.z1 - 3.5,
    };
    brick_house(m, rng, r, 5.2, door);
    flat_patch(
        m,
        Rect {
            x0: door - 1.2,
            x1: door + 1.2,
            z0: r.z1,
            z1: lot.z1,
        },
        0.05,
        palette::PATH,
    );
    // The intake main to the river behind it.
    m.cuboid(
        Vec3::new(lot.cx() - 0.45, 0.0, lot.z0),
        Vec3::new(lot.cx() + 0.45, 0.8, r.z0),
        shade(STEEL, 0.55),
    );
    m.detail_only(|m| {
        super::building_gen::hedge(
            m,
            Vec2::new(lot.x0 + 0.4, lot.z1 - 0.4),
            Vec2::new(door - 1.5, lot.z1 - 0.4),
            1.0,
        )
    });
}

fn well(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect) {
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    let r = Rect {
        x0: lot.x0 + 1.4,
        x1: lot.x1 - 1.4,
        z0: lot.z0 + 1.6,
        z1: lot.z0 + 5.2,
    };
    brick_house(m, rng, r, 2.6, lot.cx());
    m.cylinder(
        Vec3::new(lot.cx() + 2.2, 0.0, lot.z1 - 1.8),
        0.6,
        0.7,
        10,
        CONCRETE,
        CONCRETE_DARK,
    );
}

fn water_tower(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect) {
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    let brick = rng.pick(&palette::BRICKS);
    let roof = rng.pick(&palette::TOWN_ROOFS);
    let c = Vec3::new(lot.cx(), 0.0, lot.cz());
    // A brick shaft, the wider tank on a stone band, a cone roof with a lantern.
    m.surface(Glow::Brick, |m| m.cylinder(c, 2.6, 20.0, 12, brick, brick));
    m.cylinder(c + Vec3::Y * 20.0, 3.2, 0.5, 12, palette::STONE, palette::STONE);
    m.surface(Glow::Brick, |m| {
        m.cylinder(c + Vec3::Y * 20.5, 3.9, 6.5, 14, shade(brick, 1.05), brick)
    });
    m.cylinder(c + Vec3::Y * 26.9, 4.1, 0.35, 14, palette::STONE, palette::STONE);
    m.cone(c + Vec3::Y * 27.2, 4.2, 4.0, 14, roof, 0.0);
    m.detail_only(|m| {
        m.cylinder(c + Vec3::Y * 31.0, 0.5, 1.2, 8, palette::WINDOW_FRAME, roof);
        // Windows up the shaft and round the tank.
        for k in 0..4 {
            let a = k as f32 * std::f32::consts::FRAC_PI_2 + 0.4;
            for (y, h) in [(4.0, 1.6), (11.0, 1.6), (22.5, 1.4)] {
                let rad = if y > 20.0 { 3.95 } else { 2.65 };
                let n = Vec3::new(a.cos(), 0.0, a.sin());
                let t = Vec3::new(-n.z, 0.0, n.x) * 0.4;
                let p = c + n * rad + Vec3::Y * y;
                m.glow(Glow::Window, super::building_gen::wrand(p), |m| {
                    m.quad(p - t, p + t, p + t + Vec3::Y * h, p - t + Vec3::Y * h, palette::WINDOW)
                });
            }
        }
    });
    let f = Face::of(
        Rect {
            x0: c.x - 0.9,
            x1: c.x + 0.9,
            z0: c.z,
            z1: c.z + 2.6,
        },
        0.0,
    )[0];
    f.door(
        m,
        0.9,
        0.0,
        1.1,
        2.2,
        palette::STONE,
        rng.pick(&palette::DOORS),
        palette::STONE,
    );
}

fn treatment_works(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32) {
    works_ground(m, lot, drive);
    palisade(m, lot, drive, 2.0);
    // Two round clarifiers, a long aeration basin, the works building by the gate.
    for (i, x) in [lot.x0 + 7.0, lot.x0 + 18.0].into_iter().enumerate() {
        let c = Vec3::new(x, 0.0, lot.z0 + 7.0);
        m.cylinder(c, 5.2, 1.4, 20, CONCRETE, CONCRETE);
        m.cylinder(
            c + Vec3::Y * 1.4,
            4.9,
            0.02,
            20,
            if i == 0 { WATER } else { SLUDGE },
            WATER,
        );
        m.detail_only(|m| {
            m.cuboid(c + Vec3::new(-4.9, 1.45, -0.25), c + Vec3::new(0.0, 1.9, 0.25), STEEL);
            m.cylinder(c + Vec3::Y * 1.4, 0.6, 0.8, 8, STEEL, STEEL);
        });
    }
    let basin = Rect {
        x0: lot.x0 + 2.5,
        x1: lot.x1 - 9.0,
        z0: lot.z0 + 13.5,
        z1: lot.z0 + 18.0,
    };
    flat_roof(m, basin, 1.0, CONCRETE, WATER, 0.3);
    m.cuboid(
        Vec3::new(basin.x0, 0.0, basin.z0),
        Vec3::new(basin.x1, 1.0, basin.z1),
        CONCRETE_DARK,
    );
    m.detail_only(|m| {
        for x in spread(basin.w(), 6) {
            let x = basin.x0 + x;
            m.cuboid(
                Vec3::new(x - 0.05, 1.3, basin.z0),
                Vec3::new(x + 0.05, 1.35, basin.z1),
                STEEL,
            );
        }
    });
    let house = Rect {
        x0: lot.x1 - 8.0,
        x1: lot.x1 - 2.0,
        z0: lot.z0 + 10.0,
        z1: lot.z0 + 17.0,
    };
    brick_house(m, rng, house, 4.0, house.cx());
}

fn outfall(m: &mut MeshBuilder, _rng: &mut Stream, lot: Rect) {
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_DARK));
    // A manhole and its control kiosk; the pipe runs off to the river behind.
    m.cylinder(
        Vec3::new(lot.cx(), 0.0, lot.cz()),
        1.0,
        0.25,
        12,
        CONCRETE,
        CONCRETE_DARK,
    );
    m.cuboid2(
        Vec3::new(lot.cx() + 1.6, 0.0, lot.cz() + 1.0),
        Vec3::new(lot.cx() + 2.8, 1.6, lot.cz() + 1.9),
        palette::CLADDING[2],
        CONCRETE_DARK,
    );
    m.cuboid(
        Vec3::new(lot.cx() - 0.4, 0.0, lot.z0),
        Vec3::new(lot.cx() + 0.4, 0.5, lot.cz() - 0.9),
        shade(STEEL, 0.5),
    );
}

/// Bay lines across the lot, as the sim lays its spaces out (`parking::car_park_spots`: a row along the front,
/// then rows back to back with an aisle between each pair), on a deck at `y`.
fn bay_lines(m: &mut MeshBuilder, lot: Rect, y: f32) {
    use citysim_sim::balance::{LOT_AISLE_M, LOT_BAY_W_M, LOT_ROW_M};
    let n = ((lot.w() - 1.0) / LOT_BAY_W_M).floor() as usize;
    let mut z = 1.0;
    let mut k = 0;
    while z + LOT_ROW_M <= lot.d() - 0.5 {
        // `z` metres back from the front edge (+z).
        let (zf, zb) = (lot.z1 - z, lot.z1 - z - LOT_ROW_M);
        for i in 0..=n {
            let x = lot.x0 + 0.5 + i as f32 * LOT_BAY_W_M;
            flat_patch(
                m,
                Rect {
                    x0: x - 0.06,
                    x1: x + 0.06,
                    z0: zb + 0.3,
                    z1: zf - 0.3,
                },
                y,
                palette::MARKING,
            );
        }
        z += LOT_ROW_M;
        if k % 2 == 0 {
            z += LOT_AISLE_M;
        }
        k += 1;
    }
}

fn car_park(m: &mut MeshBuilder, _rng: &mut Stream, lot: Rect, drive: f32) {
    m.glow(Glow::Asphalt, 0.0, |m| lot_ground(m, lot, palette::ASPHALT));
    m.detail_only(|m| bay_lines(m, lot, 0.06));
    // Low hedges round it but for the drive, lamp posts, the pay machine by the footpath.
    m.detail_only(|m| {
        let r = lot.inset(0.3);
        super::building_gen::hedge(m, Vec2::new(r.x0, r.z0), Vec2::new(r.x1, r.z0), 0.9);
        super::building_gen::hedge(m, Vec2::new(r.x0, r.z0), Vec2::new(r.x0, r.z1), 0.9);
        super::building_gen::hedge(m, Vec2::new(r.x1, r.z0), Vec2::new(r.x1, r.z1), 0.9);
    });
    for x in [lot.x0 + 1.0, lot.x1 - 1.0] {
        let p = Vec3::new(x, 0.0, lot.cz());
        m.cylinder(p, 0.08, 5.5, 6, palette::LAMP, palette::LAMP);
        m.glow(Glow::Lamp, 0.0, |m| {
            m.cuboid(
                p + Vec3::new(-0.25, 5.4, -0.15),
                p + Vec3::new(0.25, 5.6, 0.15),
                palette::LAMP_GLASS,
            )
        });
    }
    let sign = Vec3::new((drive - 3.0).max(lot.x0 + 0.8), 0.0, lot.z1 - 0.8);
    m.cylinder(sign, 0.06, 2.4, 6, palette::LAMP, palette::LAMP);
    m.cuboid(
        sign + Vec3::new(-0.45, 2.0, -0.04),
        sign + Vec3::new(0.45, 2.9, 0.04),
        SIGN_BLUE,
    );
    m.fine_only(|m| {
        m.cuboid(
            sign + Vec3::new(-0.2, 2.2, 0.04),
            sign + Vec3::new(0.2, 2.7, 0.06),
            WHITE_PAINT,
        )
    });
}

fn garage(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, decks: u8) {
    m.glow(Glow::Asphalt, 0.0, |m| lot_ground(m, lot, palette::ASPHALT));
    let deck_h = 3.0;
    let r = lot.inset(0.4);
    let band = mix(CONCRETE, rng.pick(&palette::TOWN_RENDERS), 0.35);
    // Decks on columns, a parapet band each floor, the stair tower with its sign.
    for k in 1..decks {
        let y = k as f32 * deck_h;
        m.cuboid2(
            Vec3::new(r.x0, y - 0.3, r.z0),
            Vec3::new(r.x1, y, r.z1),
            CONCRETE_DARK,
            palette::ASPHALT,
        );
        for f in Face::of(r, 0.0) {
            f.slab_out(m, 0.0, f.width, y, y + 1.0, 0.0, 0.15, band);
        }
        m.detail_only(|m| bay_lines(m, lot, y + 0.02));
    }
    let top = decks as f32 * deck_h - 2.0;
    for x in spread(r.w(), 4) {
        for z in spread(r.d(), 3) {
            let p = Vec3::new(r.x0 + x, 0.0, r.z0 + z);
            m.cuboid(p - Vec3::new(0.25, 0.0, 0.25), p + Vec3::new(0.25, top, 0.25), CONCRETE);
        }
    }
    m.detail_only(|m| bay_lines(m, lot, 0.06));
    let core = Rect {
        x0: r.x1 - 4.0,
        x1: r.x1,
        z0: r.z1 - 4.0,
        z1: r.z1,
    };
    body(
        m,
        core,
        0.0,
        decks as f32 * deck_h + 1.5,
        band,
        CONCRETE_DARK,
        Some(Glow::Siding),
    );
    let f = Face::of(core, 0.0)[0];
    f.lit_rect(m, Glow::Shop, 1.0, 3.0, 0.0, 2.4, 0.03, palette::GLASS);
    let y = decks as f32 * deck_h - 0.4;
    f.rect(m, 0.6, 3.4, y, y + 1.6, 0.06, SIGN_BLUE);
    m.detail_only(|m| f.rect(m, 1.4, 2.6, y + 0.2, y + 1.4, 0.08, WHITE_PAINT));
    // The way in.
    let _ = drive;
}

/// The bus depot: a long hall at the back of the lot with four tall doors onto the yard, a two-storey office by
/// the gate with the transport company's sign, and buses standing in the yard in the town's livery.
fn bus_depot(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32) {
    m.glow(Glow::Asphalt, 0.0, |m| lot_ground(m, lot, palette::ASPHALT));
    let r = lot.inset(0.4);
    // The hall: brick in the town's way, a shallow roof of profiled metal.
    let hall = Rect {
        x0: r.x0,
        x1: r.x1,
        z0: r.z0,
        z1: r.z0 + 15.0,
    };
    let brick = rng.pick(&palette::BRICKS);
    body(m, hall, 0.0, 6.5, brick, CONCRETE_DARK, Some(Glow::Brick));
    m.cuboid2(
        Vec3::new(hall.x0 - 0.3, 6.5, hall.z0 - 0.3),
        Vec3::new(hall.x1 + 0.3, 6.8, hall.z1 + 0.3),
        CONCRETE_DARK,
        STEEL,
    );
    let f = Face::of(hall, 0.0)[0];
    // Four doors on the yard, a lit strip of windows above them.
    let n = 4;
    let gap = hall.w() / n as f32;
    for k in 0..n {
        let x = gap * (k as f32 + 0.5);
        f.rect(m, x - 1.9, x + 1.9, 0.0, 4.6, 0.04, shade(CONCRETE_DARK, 0.75));
        m.detail_only(|m| {
            for j in 0..5 {
                let y = 0.4 + j as f32 * 0.85;
                f.rect(m, x - 1.85, x + 1.85, y, y + 0.06, 0.05, shade(CONCRETE_DARK, 0.6));
            }
        });
    }
    f.lit_rect(m, Glow::Shop, 0.6, hall.w() - 0.6, 5.1, 5.9, 0.03, palette::GLASS);
    // The office by the gate.
    let office = Rect {
        x0: r.x1 - 8.0,
        x1: r.x1,
        z0: r.z1 - 6.5,
        z1: r.z1,
    };
    let render = rng.pick(&palette::TOWN_RENDERS);
    body(m, office, 0.0, 6.2, render, CONCRETE_DARK, Some(Glow::Siding));
    let fo = Face::of(office, 0.0)[0];
    for x in [1.2f32, 3.4, 5.6] {
        fo.lit_rect(m, Glow::Window, x, x + 1.3, 0.9, 2.3, 0.03, palette::GLASS);
        fo.lit_rect(m, Glow::Window, x, x + 1.3, 3.7, 5.1, 0.03, palette::GLASS);
    }
    fo.rect(m, 0.5, 7.5, 5.4, 6.1, 0.06, super::bus_gen::GREEN);
    m.detail_only(|m| fo.rect(m, 0.9, 7.1, 5.55, 5.95, 0.08, super::bus_gen::IVORY));
    // Buses standing in the yard, side by side facing the doors.
    let buses = (r.w() / 4.2).floor().clamp(1.0, 6.0) as usize;
    let yard_z = (hall.z1 + office.z0) * 0.5;
    m.detail_only(|m| {
        let model = super::bus_gen::bus_model(false, 0, super::building_gen::Lod::Mid);
        for k in 0..buses.min(4) {
            let x = r.x0 + 2.4 + k as f32 * 4.0;
            if x > office.x0 - 2.0 {
                break;
            }
            m.append(
                &model,
                Vec3::new(x, 0.0, yard_z + 1.0),
                std::f32::consts::FRAC_PI_2,
                Vec3::ONE,
                [1.0; 4],
            );
        }
    });
    let _ = drive;
}

/// The tram depot: a long brick shed with a saw-tooth roof at the back of the lot, three tracks out of it across the
/// yard, two trams standing on them (`tram_gen`).
fn tram_depot(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect) {
    m.glow(Glow::Asphalt, 0.0, |m| lot_ground(m, lot, palette::ASPHALT));
    let r = lot.inset(0.4);
    let hall = Rect {
        x0: r.x0,
        x1: r.x1,
        z0: r.z0,
        z1: r.z0 + 13.0,
    };
    let brick = rng.pick(&palette::BRICKS);
    body(m, hall, 0.0, 6.0, brick, CONCRETE_DARK, Some(Glow::Brick));
    // The saw-tooth roof: north lights along the shed.
    let teeth = (hall.d() / 4.3).floor().max(1.0) as usize;
    let tw = hall.d() / teeth as f32;
    for k in 0..teeth {
        let z0 = hall.z0 + k as f32 * tw;
        m.quad_facing(
            [
                Vec3::new(hall.x0, 6.0, z0),
                Vec3::new(hall.x1, 6.0, z0),
                Vec3::new(hall.x1, 7.6, z0 + tw * 0.8),
                Vec3::new(hall.x0, 7.6, z0 + tw * 0.8),
            ],
            Vec3::new(0.0, 0.7, -0.7),
            STEEL,
        );
        m.quad_facing(
            [
                Vec3::new(hall.x0, 7.6, z0 + tw * 0.8),
                Vec3::new(hall.x1, 7.6, z0 + tw * 0.8),
                Vec3::new(hall.x1, 6.0, z0 + tw),
                Vec3::new(hall.x0, 6.0, z0 + tw),
            ],
            Vec3::new(0.0, 0.5, 0.8),
            palette::GLASS,
        );
    }
    // The shed's end doors, the company's band along the front.
    let f = Face::of(hall, 0.0)[0];
    f.rect(m, 0.4, hall.w() - 0.4, 4.9, 5.6, 0.05, super::bus_gen::GREEN);
    m.detail_only(|m| f.rect(m, 0.8, hall.w() - 0.8, 5.05, 5.45, 0.07, super::bus_gen::IVORY));
    // Tracks across the yard, along the shed, and two trams on them.
    let yard = (hall.z1 + 1.5, r.z1 - 1.5);
    let lanes = 3usize;
    let step = ((yard.1 - yard.0) / lanes as f32).max(3.4);
    let model = super::tram_gen::tram_model(0, super::building_gen::Lod::Mid);
    for k in 0..lanes {
        let z = yard.0 + step * (k as f32 + 0.5);
        if z > yard.1 {
            break;
        }
        for g in [-0.75f32, 0.75] {
            m.cuboid(
                Vec3::new(r.x0, 0.0, z + g - 0.04),
                Vec3::new(r.x1, 0.05, z + g + 0.04),
                Color::srgb(0.52, 0.53, 0.55),
            );
        }
        if k < 2 && r.w() > 31.0 {
            let x = (r.x0 + r.x1) * 0.5;
            m.detail_only(|m| m.append(&model, Vec3::new(x, 0.0, z), 0.0, Vec3::ONE, [1.0; 4]));
        }
    }
}

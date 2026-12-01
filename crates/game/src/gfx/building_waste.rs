//! Models of the refuse service's buildings (`citysim_sim::services::waste`), in the look of a continental town's
//! municipal works: profiled metal halls and rendered offices, the service's green with the lorries' orange as
//! accents, an invented emblem (a three-leaved sign in a ring), no words.
//!
//! * Refuse depot (`WasteDepot`): the lorries' hall across the back of the lot, sectional doors between piers under
//!   a green fascia with an orange line, keep-clear hatching before them on the yard, a one-storey office on the
//!   door's side with the emblem, a fuel point and stocks of new bins, a palisade round the lot.
//! * Landfill (`Landfill`): the lined cell inside an earth bund, a gravel haul road from the gate, a weighbridge and
//!   the gatehouse cabin by it, a lined leachate pond and a gas flare, the palisade. What has been tipped is not in
//!   this model: the terraced mound that rises with the fill and the compactor working on it are
//!   [`landfill_mound`], drawn by `refuse` over the model when the fill changes.
//! * Recycling yard (`RecyclingYard`): open containers by material in a row along the back below a raised walkway,
//!   bottle banks by the street, skips, a shelter for old appliances, the office cabin at the door, a board with
//!   the materials' colours at the gate.
//! * Waste incinerator (`Incinerator`): the tipping hall at the drive, the tall bunker behind it with the emblem,
//!   the boiler house, the flue gas treatment with its silos, a tall chimney (a smoke emitter: `smoke` sends smoke
//!   up while there is refuse in the bunker to burn) and the three-storey offices at the door.
//!
//! The same frame and levels of detail as `building_svc`: the lot centred on the origin, the front towards `+z`, the
//! whole lot the model's; every level draws the same random numbers (all at the start of each model).

use bevy::prelude::*;
use citysim_sim::Facility;

use super::building_civic::{
    bay_door, canopy, disc, glass_entrance, hatching, plain, ribbon, roof_plant, sign_panel, window_row,
};
use super::building_gen::{Face, Rect, body, flat_patch, flat_roof, hedge, lot_ground, spread};
use super::building_svc::palisade;
use super::mesh_util::{Glow, MeshBuilder, SOIL_EARTH, SOIL_GRAVEL};
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};

const fn c(hex: u32) -> Color {
    Color::srgb_u32(hex)
}

/// The refuse service's green and the lorries' orange (`service_gen`'s municipal orange).
pub(super) const WASTE_GREEN: Color = c(0x2E6B45);
pub(super) const WASTE_ORANGE: Color = c(0xE07A2A);
const WHITE: Color = c(0xF1F1EC);
const CONCRETE: Color = c(0xB4B0A6);
/// Light profiled cladding of the halls.
const HALL_CLADDING: [Color; 3] = [c(0xCDD0CC), c(0xC3CACC), c(0xD3CFC5)];
/// Renders of the offices.
const OFFICE_RENDERS: [Color; 4] = [c(0xEEEBE3), c(0xE4E2DA), c(0xE9E1CF), c(0xDCE0DC)];
const DOOR_GREY: Color = c(0x8E979C);
/// The liner of a landfill cell (black sheeting) and its gravel drainage layer.
const LINER: Color = c(0x2B2D2E);
/// Earth of a bund and of freshly covered refuse; capped and grassed slopes.
const SPOIL: Color = c(0x8C7656);
const CAPPED: Color = c(0x6E8A4A);
const LEACHATE: Color = c(0x4A4A36);
/// The compactor's paint.
const MACHINE_YELLOW: Color = c(0xD9A72A);
const STEEL: Color = c(0x8D959B);
/// Containers of a recycling yard by material: (the container's paint, what is in it).
const MATERIALS: [(Color, Color); 5] = [
    (c(0x2F6FB5), c(0xD9D6CC)), // paper and card
    (c(0xD8B92E), c(0xC9C2A4)), // packaging
    (c(0x7A7F84), c(0x55504A)), // scrap metal
    (c(0x7A5236), c(0x9A7550)), // wood
    (c(0x3F8A5A), c(0x5F7F3A)), // garden waste
];
/// Bottle banks: white, green and brown glass.
const BOTTLE_BANKS: [Color; 3] = [c(0xE8E8E2), c(0x3F7F4F), c(0x7A5230)];

/// The models of the refuse service (`building_svc::model` sends them here).
pub(super) fn model(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, facility: Facility, drive: f32, door: f32) {
    match facility {
        Facility::WasteDepot => depot(m, rng, lot, drive, door),
        Facility::Landfill => landfill(m, rng, lot, drive, door),
        Facility::RecyclingYard => recycling_yard(m, rng, lot, drive, door),
        Facility::Incinerator => incinerator(m, rng, lot, drive, door),
        _ => super::building_civic::model(m, rng, lot, facility, drive, door),
    }
}

/// The service's invented emblem on face `f` at `(a, b)`, `r` across: a green disc in a white ring, a white leaf
/// leaning over its middle with an orange vein (the leaf near and in the middle model only).
fn emblem(m: &mut MeshBuilder, f: &Face, a: f32, b: f32, r: f32, off: f32) {
    disc(m, f, a, b, r, off, 12, WHITE);
    disc(m, f, a, b, r * 0.84, off + 0.01, 12, WASTE_GREEN);
    if m.lod {
        return;
    }
    // The leaf: a pointed oval from its stalk (lower left) to its tip (upper right).
    let t = std::f32::consts::FRAC_PI_4;
    let (d, s) = (Vec2::new(t.cos(), t.sin()), Vec2::new(-t.sin(), t.cos()));
    let p = |x: f32, y: f32, o: f32| {
        let q = d * x + s * y;
        f.at(a + q.x * r, b + q.y * r, off + o)
    };
    let n = 6;
    let edge = |k: usize, side: f32| {
        let u = k as f32 / n as f32;
        let x = -0.62 + 1.24 * u;
        (x, side * 0.46 * (u * std::f32::consts::PI).sin().max(0.0).powf(0.8))
    };
    for k in 0..n {
        for side in [1.0, -1.0] {
            let (x0, y0) = edge(k, side);
            let (x1, y1) = edge(k + 1, side);
            m.tri_facing(p(x0, 0.0, 0.02), p(x1, 0.0, 0.02), p(x1, y1, 0.02), f.n, WHITE);
            m.tri_facing(p(x0, 0.0, 0.02), p(x1, y1, 0.02), p(x0, y0, 0.02), f.n, WHITE);
        }
    }
    // The vein and the stalk.
    let w = 0.03;
    m.quad_facing(
        [p(-0.7, -w, 0.03), p(0.32, -w, 0.03), p(0.32, w, 0.03), p(-0.7, w, 0.03)],
        f.n,
        WASTE_ORANGE,
    );
}

/// The four sloping faces between two concentric rectangles: `lo` at height `y0` and `hi` at `y1` (a bund's
/// slope, a terrace). Faces outwards when `hi` lies inside `lo`, inwards otherwise.
fn slope_ring(m: &mut MeshBuilder, lo: Rect, y0: f32, hi: Rect, y1: f32, col: Color) {
    let corners = |r: Rect, y: f32| {
        [
            Vec3::new(r.x0, y, r.z1),
            Vec3::new(r.x1, y, r.z1),
            Vec3::new(r.x1, y, r.z0),
            Vec3::new(r.x0, y, r.z0),
        ]
    };
    let (a, b) = (corners(lo, y0), corners(hi, y1));
    let inward = if hi.w() < lo.w() { 1.0 } else { -1.0 };
    let out = [Vec3::Z, Vec3::X, Vec3::NEG_Z, Vec3::NEG_X];
    for k in 0..4 {
        let j = (k + 1) % 4;
        let n = Vec3::Y * 0.5 + out[k] * inward;
        // Lit as a slope: a little darker on the sides away from the sun's usual quarter.
        let col = shade(col, if k == 1 || k == 2 { 0.9 } else { 1.0 });
        m.quad_facing([a[k], a[j], b[j], b[k]], n, col);
    }
}

/// A flat ring at height `y` between rectangle `outer` and rectangle `inner` inside it (a terrace's bench).
fn flat_ring(m: &mut MeshBuilder, outer: Rect, inner: Rect, y: f32, col: Color) {
    let c = lin(col);
    let p = |x: f32, z: f32| Vec3::new(x, y, z);
    m.quad_up(
        [
            p(outer.x0, inner.z1),
            p(outer.x1, inner.z1),
            p(outer.x1, outer.z1),
            p(outer.x0, outer.z1),
        ],
        c,
    );
    m.quad_up(
        [
            p(outer.x0, outer.z0),
            p(outer.x1, outer.z0),
            p(outer.x1, inner.z0),
            p(outer.x0, inner.z0),
        ],
        c,
    );
    m.quad_up(
        [
            p(outer.x0, inner.z0),
            p(inner.x0, inner.z0),
            p(inner.x0, inner.z1),
            p(outer.x0, inner.z1),
        ],
        c,
    );
    m.quad_up(
        [
            p(inner.x1, inner.z0),
            p(outer.x1, inner.z0),
            p(outer.x1, inner.z1),
            p(inner.x1, inner.z1),
        ],
        c,
    );
}

/// A drum lying along the horizontal `axis` (a wheel, a roller): `r` its radius, `w` its width, `n` facets.
fn drum(m: &mut MeshBuilder, c: Vec3, axis: Vec3, r: f32, w: f32, n: usize, col: Color) {
    let side = axis.cross(Vec3::Y).normalize_or(Vec3::X);
    let ring: Vec<Vec3> = (0..n)
        .map(|i| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            (Vec3::Y * t.cos() + side * t.sin()) * r
        })
        .collect();
    let (e0, e1) = (c - axis * w * 0.5, c + axis * w * 0.5);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        m.quad_facing([e0 + a, e0 + b, e1 + b, e1 + a], a + b, col);
        m.tri_facing(e0, e0 + a, e0 + b, -axis, shade(col, 0.8));
        m.tri_facing(e1, e1 + a, e1 + b, axis, shade(col, 0.8));
    }
}

/// A box of size `size` (along, up, across) whose bottom middle is at `p`, its length along `dir` (horizontal).
fn box_along(m: &mut MeshBuilder, p: Vec3, dir: Vec3, size: Vec3, sides: Color, top: Color) {
    let yaw = (-dir.z).atan2(dir.x);
    m.box_yaw(p, size, yaw, sides, top);
}

// ------------------------------------------------------------------------------------------------ refuse depot

fn depot(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let clad = rng.pick(&HALL_CLADDING);
    let render = rng.pick(&OFFICE_RENDERS);
    let frame = if rng.chance(0.5) {
        palette::ANTHRACITE
    } else {
        palette::WINDOW_FRAME
    };
    let pump_left = rng.chance(0.5);
    let bins_n = 3 + rng.below(4);
    lot_ground(m, lot, palette::PAVING);
    // The office on the door's side, reaching forward of the hall; the hall the rest of the back.
    let office_w = (lot.w() * 0.27).clamp(5.5, 8.0);
    let left = door < lot.cx();
    let back = lot.z0 + 1.0;
    let hall_d = (lot.d() * 0.52).clamp(10.0, 14.0);
    let office = if left {
        Rect {
            x0: lot.x0 + 1.0,
            x1: lot.x0 + 1.0 + office_w,
            z0: back,
            z1: (lot.z1 - 8.0).max(back + hall_d + 1.0),
        }
    } else {
        Rect {
            x0: lot.x1 - 1.0 - office_w,
            x1: lot.x1 - 1.0,
            z0: back,
            z1: (lot.z1 - 8.0).max(back + hall_d + 1.0),
        }
    };
    let hall = Rect {
        x0: if left { office.x1 } else { lot.x0 + 1.0 },
        x1: if left { lot.x1 - 1.0 } else { office.x0 },
        z0: back,
        z1: back + hall_d,
    };
    // The yard before the hall: asphalt.
    m.glow(Glow::Asphalt, 0.0, |m| {
        flat_patch(
            m,
            Rect {
                x0: hall.x0,
                x1: hall.x1,
                z0: hall.z1,
                z1: lot.z1,
            },
            0.04,
            palette::ASPHALT,
        )
    });
    // The hall: profiled metal over a concrete plinth, flat roof.
    let hall_h = 6.6;
    body(m, hall, 0.0, hall_h, clad, palette::INDUSTRY_ROOF, Some(Glow::Cladding));
    flat_roof(m, hall, hall_h, clad, palette::INDUSTRY_ROOF, 0.4);
    let f = Face::of(hall, 0.0)[0];
    let (bay_w, pier) = (4.2, 0.7);
    let bays = (((hall.w() - pier) / (bay_w + pier)).floor() as usize).clamp(1, 4);
    let door_h = 4.3;
    for a in spread(hall.w(), bays) {
        bay_door(m, &f, a, bay_w, door_h, DOOR_GREY);
        let x = hall.x0 + a;
        hatching(
            m,
            Rect {
                x0: x - bay_w * 0.45,
                x1: x + bay_w * 0.45,
                z0: hall.z1 + 0.5,
                z1: hall.z1 + 4.5,
            },
        );
    }
    // The plinth, the green fascia with its orange line.
    for hf in Face::of(hall, 0.0) {
        let skip_front = hf.n.z > 0.5;
        if !skip_front {
            hf.rect(m, -0.01, hf.width + 0.01, 0.0, 0.9, 0.02, CONCRETE);
        }
        hf.rect(m, -0.02, hf.width + 0.02, hall_h - 1.3, hall_h - 0.2, 0.03, WASTE_GREEN);
        m.detail_only(|m| {
            hf.rect(
                m,
                -0.02,
                hf.width + 0.02,
                hall_h - 1.12,
                hall_h - 0.98,
                0.035,
                WASTE_ORANGE,
            )
        });
    }
    // A band of windows high on the hall's back and sides.
    for side in [1usize, 2, 3] {
        let sf = Face::of(hall, 0.0)[side];
        let st = plain(frame);
        window_row(m, &sf, (1.0, sf.width - 1.0), 3.4, (1.8, 0.8), 3.2, &st, &|_| false);
    }
    // Roof lights along the hall (not far).
    m.detail_only(|m| {
        let n = ((hall.w() - 2.0) / 4.0).floor().max(1.0) as usize;
        for a in spread(hall.w() - 2.0, n) {
            let x = hall.x0 + 1.0 + a;
            m.cuboid2(
                Vec3::new(x - 0.8, hall_h, hall.z0 + 2.0),
                Vec3::new(x + 0.8, hall_h + 0.45, hall.z1 - 2.0),
                palette::METAL_DARK,
                mix(palette::GLASS, palette::ROOF_FLAT, 0.4),
            );
        }
    });
    // The office: one storey of render on a dark plinth, its door at the sim's, the emblem on its front.
    let oh = 3.8;
    body(m, office, 0.0, oh, render, palette::ROOF_FLAT, None);
    flat_roof(m, office, oh, render, palette::ROOF_FLAT, 0.5);
    let faces = Face::of(office, 0.0);
    for of in &faces {
        of.rect(m, -0.01, of.width + 0.01, 0.0, 0.5, 0.02, palette::ANTHRACITE);
        of.rect(m, -0.02, of.width + 0.02, oh - 0.45, oh - 0.3, 0.025, WASTE_GREEN);
    }
    let of = faces[0];
    let da = (door - office.x0).clamp(1.0, office.w() - 1.0);
    glass_entrance(m, &of, da, 1.4, 2.3);
    canopy(m, &of, (da - 1.2, da + 1.2), 2.6, 1.1, palette::ANTHRACITE, false);
    for (i, wf) in faces.iter().enumerate() {
        if i == 0 && wf.n.z > 0.5 {
            let skip = |a: f32| (a - da).abs() < 1.6;
            window_row(
                m,
                wf,
                (0.4, wf.width - 0.4),
                0.95,
                (1.3, 1.4),
                2.2,
                &plain(frame),
                &skip,
            );
        } else if wf.n.x.abs() > 0.5 || wf.n.z < -0.5 {
            window_row(
                m,
                wf,
                (0.4, wf.width - 0.4),
                0.95,
                (1.3, 1.4),
                2.6,
                &plain(frame),
                &|_| false,
            );
        }
    }
    let ea = if da < of.width * 0.5 {
        (da + of.width) * 0.5
    } else {
        da * 0.5
    };
    emblem(m, &of, ea.clamp(0.8, of.width - 0.8), oh - 1.25, 0.55, 0.05);
    roof_plant(m, office.inset(0.8), oh);
    // A sign by the gate: a green panel on two posts, the emblem on it.
    let sx = (drive + if drive > lot.cx() { -3.2 } else { 3.2 }).clamp(lot.x0 + 1.0, lot.x1 - 1.0);
    let sp = Rect {
        x0: sx - 0.9,
        x1: sx + 0.9,
        z0: lot.z1 - 1.0,
        z1: lot.z1 - 0.85,
    };
    for x in [sp.x0 + 0.1, sp.x1 - 0.1] {
        m.cuboid(
            Vec3::new(x - 0.05, 0.0, sp.z0),
            Vec3::new(x + 0.05, 1.4, sp.z1),
            palette::GUARDRAIL,
        );
    }
    body(
        m,
        Rect { z0: sp.z0 - 0.02, ..sp },
        1.4,
        2.6,
        WASTE_GREEN,
        WASTE_GREEN,
        None,
    );
    let sf = Face::of(Rect { z0: sp.z0 - 0.02, ..sp }, 0.0)[0];
    emblem(m, &sf, 0.9, 2.05, 0.42, 0.02);
    m.detail_only(|m| sf.rect(m, 0.0, 1.8, 1.45, 1.55, 0.02, WASTE_ORANGE));
    // A fuel point beside the yard, new bins in a row by the office (not far).
    m.detail_only(|m| {
        let px = if pump_left { hall.x0 + 1.2 } else { hall.x1 - 1.2 };
        let pz = hall.z1 + 6.0;
        if pz + 1.0 < lot.z1 - 1.0 {
            flat_patch(
                m,
                Rect {
                    x0: px - 0.9,
                    x1: px + 0.9,
                    z0: pz - 1.2,
                    z1: pz + 1.2,
                },
                0.08,
                CONCRETE,
            );
            m.cuboid2(
                Vec3::new(px - 0.35, 0.08, pz - 0.25),
                Vec3::new(px + 0.35, 1.7, pz + 0.25),
                WASTE_GREEN,
                shade(WASTE_GREEN, 1.1),
            );
            m.fine_only(|m| {
                m.cuboid(
                    Vec3::new(px - 0.3, 1.1, pz + 0.25),
                    Vec3::new(px + 0.3, 1.5, pz + 0.27),
                    palette::GLASS,
                );
                for k in 0..2 {
                    let x = px - 0.75 + k as f32 * 1.5;
                    m.cylinder(Vec3::new(x, 0.08, pz), 0.12, 0.9, 6, HATCH, HATCH);
                }
            });
        }
        let bx = if left { office.x1 - 0.6 } else { office.x0 + 0.6 };
        let bz = office.z1 + 0.6;
        for k in 0..bins_n {
            let z = bz + k as f32 * 0.75;
            if z + 0.4 > lot.z1 - 1.0 {
                break;
            }
            let lid = [c(0x3F4A55), c(0x2F6FB5), c(0x6B4A2E), c(0xD8B92E)][k as usize % 4];
            m.cuboid2(
                Vec3::new(bx - 0.3, 0.0, z - 0.34),
                Vec3::new(bx + 0.3, 1.0, z + 0.34),
                c(0x3A3F44),
                lid,
            );
        }
    });
    palisade(m, lot, drive, 2.0);
}

/// Yellow of bollards and hatching.
const HATCH: Color = c(0xE2B630);

// ------------------------------------------------------------------------------------------------ landfill

/// The landfill's cell (inside its bund) on `lot`, and the floor the mound stands on.
pub(super) fn landfill_cell(lot: Rect) -> (Rect, Rect) {
    let cell = Rect {
        x0: lot.x0 + lot.w() * 0.27,
        x1: lot.x1 - 2.5,
        z0: lot.z0 + 2.5,
        z1: lot.z1 - lot.d() * 0.2,
    };
    (cell, cell.inset(2.6))
}

/// The landfill's road: x from, x to (the gate at the drive, clear of the bund's foot).
fn haul_road(lot: Rect, drive: f32) -> (f32, f32) {
    let cell = landfill_cell(lot).0;
    let x1 = (drive + 2.0).min(cell.x0 - 2.8);
    ((x1 - 4.5).max(lot.x0 + 1.0), x1)
}

fn landfill(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let cabin_col = rng.pick(&[c(0xE4E2DA), c(0xD5DAD6), c(0xE2DCCB)]);
    let flare_right = rng.chance(0.5);
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS));
    let (cell, floor) = landfill_cell(lot);
    // The bund: earth sloping up to a crest, grassed outside, and down inside to the liner.
    let crest = 1.6;
    let toe = Rect {
        x0: cell.x0 - 2.0,
        x1: cell.x1 + 2.0,
        z0: cell.z0 - 2.0,
        z1: cell.z1 + 2.0,
    };
    let top_out = cell.inset(-0.6);
    let top_in = cell.inset(0.6);
    slope_ring(m, toe, 0.03, top_out, crest, mix(palette::GRASS, CAPPED, 0.5));
    flat_ring(m, top_out, top_in, crest, mix(SPOIL, palette::GRAVEL, 0.4));
    slope_ring(m, floor, 0.06, top_in, crest, shade(LINER, 1.4));
    m.glow(Glow::Soil, SOIL_GRAVEL, |m| flat_patch(m, floor, 0.06, LINER));
    // The haul road: gravel from the gate along the cell, a ramp over the bund into it.
    let (rx0, rx1) = haul_road(lot, drive);
    m.glow(Glow::Soil, SOIL_GRAVEL, |m| {
        flat_patch(
            m,
            Rect {
                x0: rx0,
                x1: rx1,
                z0: cell.z0 + 2.0,
                z1: lot.z1,
            },
            0.05,
            palette::GRAVEL,
        );
        flat_patch(
            m,
            Rect {
                x0: rx1,
                x1: toe.x0 + 0.5,
                z0: cell.cz() - 2.5,
                z1: cell.cz() + 2.5,
            },
            0.05,
            palette::GRAVEL,
        );
    });
    {
        // The ramp: up the outer slope, over the crest, down onto the floor.
        let (z0, z1) = (cell.cz() - 2.4, cell.cz() + 2.4);
        let g = palette::GRAVEL;
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        m.quad_facing(
            [
                p(toe.x0, 0.07, z0),
                p(top_out.x0, crest + 0.04, z0),
                p(top_out.x0, crest + 0.04, z1),
                p(toe.x0, 0.07, z1),
            ],
            Vec3::Y,
            g,
        );
        m.quad_facing(
            [
                p(top_out.x0, crest + 0.04, z0),
                p(top_in.x0, crest + 0.04, z0),
                p(top_in.x0, crest + 0.04, z1),
                p(top_out.x0, crest + 0.04, z1),
            ],
            Vec3::Y,
            g,
        );
        m.quad_facing(
            [
                p(top_in.x0, crest + 0.04, z0),
                p(floor.x0 + 0.5, 0.09, z0),
                p(floor.x0 + 0.5, 0.09, z1),
                p(top_in.x0, crest + 0.04, z1),
            ],
            Vec3::Y,
            shade(g, 0.95),
        );
    }
    // The weighbridge in the road by the gate: a steel deck in a concrete frame, yellow ends.
    let wb = Rect {
        x0: rx0 + 0.9,
        x1: rx1 - 0.9,
        z0: lot.z1 - 13.0,
        z1: lot.z1 - 4.0,
    };
    m.cuboid2(
        Vec3::new(wb.x0 - 0.3, 0.0, wb.z0 - 0.3),
        Vec3::new(wb.x1 + 0.3, 0.12, wb.z1 + 0.3),
        CONCRETE,
        CONCRETE,
    );
    m.cuboid2(
        Vec3::new(wb.x0, 0.0, wb.z0),
        Vec3::new(wb.x1, 0.16, wb.z1),
        STEEL,
        shade(STEEL, 0.9),
    );
    m.detail_only(|m| {
        for z in [wb.z0, wb.z1 - 0.3] {
            flat_patch(
                m,
                Rect {
                    x0: wb.x0,
                    x1: wb.x1,
                    z0: z,
                    z1: z + 0.3,
                },
                0.17,
                HATCH,
            );
        }
    });
    // The gatehouse: a cabin beside the weighbridge on the door's side, its window to the deck.
    // (Before the bund's foot, on the side of the road with room.)
    let cw = 4.0;
    let (cz0, cz1) = (cell.z1 + 2.6, cell.z1 + 5.2);
    let cabin = if rx0 - lot.x0 > cw + 1.5 {
        Rect {
            x0: rx0 - 0.6 - cw,
            x1: rx0 - 0.6,
            z0: cz0,
            z1: cz1,
        }
    } else {
        Rect {
            x0: rx1 + 0.6,
            x1: rx1 + 0.6 + cw,
            z0: cz0,
            z1: cz1,
        }
    };
    let ch = 2.8;
    m.surface(Glow::Cladding, |m| {
        m.cuboid2(
            Vec3::new(cabin.x0, 0.0, cabin.z0),
            Vec3::new(cabin.x1, ch, cabin.z1),
            cabin_col,
            shade(cabin_col, 0.85),
        )
    });
    let faces = Face::of(cabin, 0.0);
    let da = (door - cabin.x0).clamp(0.6, cabin.w() - 0.6);
    faces[0].door(m, da, 0.0, 0.9, 2.1, palette::ANTHRACITE, WASTE_GREEN, CONCRETE);
    for (i, f) in faces.iter().enumerate() {
        let a = if i == 0 {
            if da > f.width * 0.5 {
                da * 0.45
            } else {
                (da + f.width) * 0.5 + 0.3
            }
        } else {
            f.width * 0.5
        };
        if i == 0 && (a - da).abs() < 1.0 {
            continue;
        }
        f.lit_rect(m, Glow::Window, a - 0.6, a + 0.6, 1.0, 2.0, 0.03, palette::WINDOW);
    }
    faces[0].rect(m, 0.0, cabin.w(), ch - 0.3, ch - 0.15, 0.02, WASTE_GREEN);
    // The barrier at the gate (red and white, near), a lamp.
    m.detail_only(|m| {
        let z = lot.z1 - 2.0;
        m.cuboid(
            Vec3::new(rx0 - 0.5, 0.0, z - 0.2),
            Vec3::new(rx0 - 0.1, 1.0, z + 0.2),
            WHITE,
        );
        let n = 4;
        let l = (rx1 - rx0) / n as f32;
        for k in 0..n {
            let x = rx0 - 0.1 + k as f32 * l;
            let col = if k % 2 == 0 { palette::SIGN_RED } else { WHITE };
            m.cuboid(Vec3::new(x, 0.88, z - 0.05), Vec3::new(x + l, 0.98, z + 0.05), col);
        }
    });
    // The leachate pond: a lined basin with dark water before the cell.
    let pond = Rect {
        x0: cell.x0 + 2.0,
        x1: (cell.x0 + 2.0 + cell.w() * 0.45).min(cell.x1 - 1.0),
        z0: toe.z1 + 1.0,
        z1: (lot.z1 - 1.5).min(toe.z1 + 1.0 + (lot.z1 - toe.z1) * 0.7),
    };
    let pond = Rect {
        x0: pond.x0.max(cabin.x1 + 1.5),
        ..pond
    };
    if pond.d() > 2.5 && pond.w() > 3.0 {
        slope_ring(
            m,
            pond.inset(-1.3),
            0.03,
            pond.inset(-0.5),
            0.5,
            mix(palette::GRASS, CAPPED, 0.5),
        );
        slope_ring(m, pond, 0.04, pond.inset(-0.5), 0.5, shade(LINER, 1.3));
        flat_patch(m, pond.inset(0.4), 0.16, LEACHATE);
        // The gas flare: a white stack on a plinth beside the pond (not far).
        let fx = if flare_right { pond.x1 + 2.0 } else { pond.x0 - 2.0 };
        if fx + 1.0 < lot.x1 && fx - 1.0 > rx1 {
            let p = Vec3::new(fx, 0.0, pond.cz());
            m.cuboid(p - Vec3::new(0.9, 0.0, 0.9), p + Vec3::new(0.9, 0.3, 0.9), CONCRETE);
            m.cylinder(p + Vec3::Y * 0.3, 0.35, 5.5, 8, WHITE, palette::METAL_DARK);
            m.detail_only(|m| {
                m.cylinder(p + Vec3::Y * 4.6, 0.38, 0.25, 8, palette::SIGN_RED, palette::SIGN_RED);
                m.cuboid(p + Vec3::new(0.4, 0.3, -0.15), p + Vec3::new(1.6, 1.3, 0.15), STEEL);
            });
        }
    }
    palisade(m, lot, drive, 2.2);
}

/// Height of one terrace of a landfill's mound, and its most terraces.
const TERRACE_H: f32 = 3.0;
const TERRACES: usize = 3;

/// What has been tipped at a landfill whose lot is `lot` (the model's frame), filled to `fill` (0..1): a terraced
/// mound on the cell's floor, its finished terraces capped and grassed, the one being filled bare earth with a
/// working face of fresh refuse on top, and the compactor at work there (on the liner while it is empty). One level
/// of detail (it is a few hundred triangles).
pub(super) fn landfill_mound(lot: Rect, fill: f32, seed: u32) -> MeshBuilder {
    let mut m = MeshBuilder::with_ground_ao(0.25);
    let mut rng = Stream::new(seed ^ 0x7A11_F111);
    let (_, floor) = landfill_cell(lot);
    let fill = fill.clamp(0.0, 1.0);
    let h = fill * TERRACE_H * TERRACES as f32;
    // The step in of each terrace: its slope's run and the bench before the next (a top of 6 m or more left).
    let step = ((floor.w().min(floor.d()) - 6.0) / (2.0 * TERRACES as f32)).clamp(0.5, 3.2);
    let (run, bench) = (step * 0.62, step * 0.38);
    let mut top = floor;
    let mut top_y = 0.06;
    for k in 0..TERRACES {
        let y0 = k as f32 * TERRACE_H;
        if h <= y0 + 0.05 {
            break;
        }
        let y1 = h.min(y0 + TERRACE_H);
        let base = floor.inset(k as f32 * (run + bench));
        let up = base.inset(run * (y1 - y0) / TERRACE_H);
        // Finished terraces (a whole one above them) are capped and grassed; the rest is bare.
        let done = h >= y1 + TERRACE_H;
        let col = if done { CAPPED } else { SPOIL };
        m.glow(Glow::Soil, SOIL_EARTH, |m| slope_ring(m, base, y0 + 0.06, up, y1, col));
        top = up;
        top_y = y1;
        if y1 < h - 0.01 {
            // A bench before the next terrace.
            let next = floor.inset((k + 1) as f32 * (run + bench));
            let bc = if h >= y1 + TERRACE_H * 1.5 { CAPPED } else { SPOIL };
            m.glow(Glow::Soil, SOIL_EARTH, |m| {
                flat_ring(m, up, next, y1, mix(bc, palette::GRAVEL, 0.15))
            });
            top = next;
        }
    }
    let y = top_y + 0.02;
    if h > 0.05 {
        // The top: covered earth, and the working face of fresh refuse in one part of it.
        m.glow(Glow::Soil, SOIL_EARTH, |m| flat_patch(m, top, y, SPOIL));
        let face = Rect {
            x0: top.x0 + top.w() * 0.12,
            x1: top.x0 + top.w() * 0.62,
            z0: top.z0 + top.d() * 0.2,
            z1: top.z0 + top.d() * 0.75,
        };
        flat_patch(&mut m, face, y + 0.03, c(0x5C564C));
        // Litter of what was tipped: bags, paper, plastic.
        let bits = [
            c(0xEDEBE4),
            c(0x2F3134),
            c(0xD8B92E),
            c(0x6F9CC9),
            c(0xB8432F),
            c(0xCFC2A4),
        ];
        let n = ((face.w() * face.d()) / 6.0).clamp(4.0, 40.0) as usize;
        for _ in 0..n {
            let p = Vec3::new(
                rng.range(face.x0 + 0.4, face.x1 - 0.4),
                y + 0.05,
                rng.range(face.z0 + 0.4, face.z1 - 0.4),
            );
            let col = rng.pick(&bits);
            let s = rng.range(0.25, 0.6);
            let yaw = rng.range(0.0, std::f32::consts::TAU);
            if rng.chance(0.5) {
                super::props::octa_blob(&mut m, p, Vec3::new(s, s * 0.6, s * 0.8), col, yaw);
            } else {
                m.box_yaw(p, Vec3::new(s * 1.4, 0.06, s), yaw, col, col);
            }
        }
        // A few gas wells on the finished terraces (posts with a cap).
        if h > TERRACE_H * 2.0 {
            for k in 0..4 {
                let a = floor.inset(run + 0.6);
                let p = match k {
                    0 => Vec3::new(a.x0, TERRACE_H, a.cz()),
                    1 => Vec3::new(a.x1, TERRACE_H, a.cz()),
                    2 => Vec3::new(a.cx(), TERRACE_H, a.z0),
                    _ => Vec3::new(a.cx(), TERRACE_H, a.z1),
                };
                m.cylinder(p, 0.16, 1.1, 6, WHITE, palette::METAL_DARK);
            }
        }
    }
    // The compactor on the working face (or on the liner), heading across it.
    let base = if h > 0.05 { top } else { floor };
    let p = Vec3::new(
        base.x0 + base.w() * rng.range(0.3, 0.55),
        y,
        base.z0 + base.d() * rng.range(0.35, 0.6),
    );
    let yaw = rng.range(0.0, std::f32::consts::TAU);
    compactor(&mut m, p, Vec3::new(yaw.cos(), 0.0, yaw.sin()));
    m
}

/// A landfill compactor: a yellow body on four steel wheels with feet, the cab, a blade in front; `dir` its front.
fn compactor(m: &mut MeshBuilder, p: Vec3, dir: Vec3) {
    let side = Vec3::new(-dir.z, 0.0, dir.x);
    let r = 0.85;
    for (a, s) in [(1.5, 1.0), (1.5, -1.0), (-1.5, 1.0), (-1.5, -1.0)] {
        let c = p + dir * a + side * s * 1.05 + Vec3::Y * r;
        drum(m, c, side, r, 0.7, 8, STEEL);
        // The feet round the drum (as studs on the rim).
        for k in 0..8 {
            let t = (k as f32 + 0.5) / 8.0 * std::f32::consts::TAU;
            let q = c + (Vec3::Y * t.cos() + dir * t.sin()) * (r + 0.08);
            m.box_yaw(
                q - Vec3::Y * 0.08,
                Vec3::new(0.16, 0.16, 0.6),
                (-dir.z).atan2(dir.x),
                shade(STEEL, 0.8),
                STEEL,
            );
        }
    }
    box_along(
        m,
        p + Vec3::Y * 0.9,
        dir,
        Vec3::new(4.2, 1.3, 1.5),
        MACHINE_YELLOW,
        shade(MACHINE_YELLOW, 1.05),
    );
    box_along(
        m,
        p - dir * 1.2 + Vec3::Y * 2.2,
        dir,
        Vec3::new(1.4, 0.6, 1.4),
        shade(MACHINE_YELLOW, 0.9),
        palette::METAL_DARK,
    );
    // The cab: glass on a frame, a roof.
    box_along(
        m,
        p + dir * 0.2 + Vec3::Y * 2.2,
        dir,
        Vec3::new(1.4, 1.35, 1.3),
        mix(palette::GLASS, palette::METAL_DARK, 0.35),
        MACHINE_YELLOW,
    );
    box_along(
        m,
        p + dir * 0.2 + Vec3::Y * 3.55,
        dir,
        Vec3::new(1.6, 0.12, 1.5),
        MACHINE_YELLOW,
        MACHINE_YELLOW,
    );
    // The blade before the front wheels, and an amber beacon on the cab.
    box_along(
        m,
        p + dir * 2.75 + Vec3::Y * 0.15,
        dir,
        Vec3::new(0.25, 1.3, 3.4),
        shade(MACHINE_YELLOW, 0.85),
        MACHINE_YELLOW,
    );
    m.glow(Glow::Sign, 0.0, |m| {
        m.cylinder(p + dir * 0.2 + Vec3::Y * 3.67, 0.1, 0.16, 6, c(0xE89A2C), c(0xE89A2C))
    });
}

// ------------------------------------------------------------------------------------------------ recycling yard

fn recycling_yard(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let cabin_col = rng.pick(&[c(0xE4E2DA), c(0xD5DAD6), c(0xE2DCCB)]);
    let order = rng.below(MATERIALS.len() as u32) as usize;
    let banks_right = drive < lot.cx() || rng.chance(0.3);
    m.glow(Glow::Ground, 0.0, |m| lot_ground(m, lot, palette::GRASS_LIGHT));
    let yard = lot.inset(0.8);
    m.glow(Glow::Asphalt, 0.0, |m| flat_patch(m, yard, 0.04, palette::ASPHALT));
    // The containers along the back, below a raised walkway with a railing and steps.
    let row = Rect {
        x0: yard.x0 + 0.4,
        x1: yard.x1 - 0.4,
        z0: yard.z0 + 0.3,
        z1: yard.z0 + 0.3 + 6.8,
    };
    let n = n_containers(row);
    let cw = 2.4;
    for (k, a) in spread(row.w(), n).into_iter().enumerate() {
        let (paint, load) = MATERIALS[(k + order) % MATERIALS.len()];
        let x = row.x0 + a;
        let r = Rect {
            x0: x - cw * 0.5,
            x1: x + cw * 0.5,
            z0: row.z0,
            z1: row.z1,
        };
        open_container(m, r, 1.7, paint, load);
    }
    let walk = Rect {
        x0: row.x0,
        x1: row.x1,
        z0: row.z1 + 0.2,
        z1: row.z1 + 2.2,
    };
    let wy = 1.3;
    m.cuboid2(
        Vec3::new(walk.x0, 0.0, walk.z0),
        Vec3::new(walk.x1, wy, walk.z1),
        CONCRETE,
        shade(CONCRETE, 1.05),
    );
    m.detail_only(|m| {
        // The railing on the containers' side, steps at both ends.
        for x in [walk.x0, walk.x1 - 1.2] {
            for s in 0..4 {
                let y = wy * (s as f32 + 1.0) / 4.0;
                let z = walk.z1 + 1.2 - s as f32 * 0.3;
                m.cuboid2(
                    Vec3::new(x, 0.0, walk.z1),
                    Vec3::new(x + 1.2, y, z),
                    shade(CONCRETE, 0.95),
                    CONCRETE,
                );
            }
        }
        let n = ((walk.w()) / 1.6).floor().max(1.0) as usize;
        for k in 0..=n {
            let x = walk.x0 + walk.w() * k as f32 / n as f32;
            m.cuboid(
                Vec3::new(x - 0.03, wy, walk.z0 + 0.05),
                Vec3::new(x + 0.03, wy + 1.0, walk.z0 + 0.11),
                WASTE_GREEN,
            );
        }
        m.cuboid(
            Vec3::new(walk.x0, wy + 0.95, walk.z0 + 0.04),
            Vec3::new(walk.x1, wy + 1.02, walk.z0 + 0.12),
            WASTE_GREEN,
        );
        // Signs over the containers: a white plate with the material's colour.
        m.fine_only(|m| {
            for (k, a) in spread(row.w(), n_containers(row)).into_iter().enumerate() {
                let (paint, _) = MATERIALS[(k + order) % MATERIALS.len()];
                let x = row.x0 + a;
                m.cuboid(
                    Vec3::new(x - 0.03, wy, walk.z0 + 0.2),
                    Vec3::new(x + 0.03, wy + 2.0, walk.z0 + 0.26),
                    palette::GUARDRAIL,
                );
                m.cuboid(
                    Vec3::new(x - 0.45, wy + 1.6, walk.z0 + 0.26),
                    Vec3::new(x + 0.45, wy + 2.2, walk.z0 + 0.3),
                    WHITE,
                );
                m.cuboid(
                    Vec3::new(x - 0.25, wy + 1.7, walk.z0 + 0.3),
                    Vec3::new(x + 0.25, wy + 2.1, walk.z0 + 0.32),
                    paint,
                );
            }
        });
    });
    // The office cabin at the door, by the street.
    let cw = 5.6;
    let cx0 = (door - cw * 0.5).clamp(yard.x0 + 0.3, yard.x1 - 0.3 - cw);
    let cabin = Rect {
        x0: cx0,
        x1: cx0 + cw,
        z0: yard.z1 - 6.5,
        z1: yard.z1 - 3.8,
    };
    // (Off the drive: it stands beside it.)
    let cabin = if (cabin.x0 - 0.5..cabin.x1 + 0.5).contains(&drive) {
        if drive > cabin.cx() {
            Rect {
                x0: drive - 3.0 - cw,
                x1: drive - 3.0,
                ..cabin
            }
        } else {
            Rect {
                x0: drive + 3.0,
                x1: drive + 3.0 + cw,
                ..cabin
            }
        }
    } else {
        cabin
    };
    let ch = 2.9;
    m.surface(Glow::Cladding, |m| {
        m.cuboid2(
            Vec3::new(cabin.x0, 0.0, cabin.z0),
            Vec3::new(cabin.x1, ch, cabin.z1),
            cabin_col,
            shade(cabin_col, 0.85),
        )
    });
    let faces = Face::of(cabin, 0.0);
    let da = (door - cabin.x0).clamp(0.6, cabin.w() - 0.6);
    faces[0].door(m, da, 0.0, 0.95, 2.1, palette::ANTHRACITE, WASTE_GREEN, CONCRETE);
    let wa = if da > cabin.w() * 0.5 { da - 2.0 } else { da + 2.0 };
    faces[0].lit_rect(m, Glow::Window, wa - 0.9, wa + 0.9, 1.0, 2.1, 0.03, palette::WINDOW);
    faces[0].rect(m, -0.01, cabin.w() + 0.01, ch - 0.35, ch - 0.15, 0.02, WASTE_GREEN);
    canopy(
        m,
        &faces[0],
        (da - 0.9, da + 0.9),
        2.35,
        0.9,
        palette::ANTHRACITE,
        false,
    );
    // The bottle banks by the street (white, green, brown glass), on the side away from the drive.
    let bx = if banks_right { yard.x1 - 1.2 } else { yard.x0 + 1.2 };
    for (k, col) in BOTTLE_BANKS.into_iter().enumerate() {
        let p = Vec3::new(bx, 0.0, yard.z1 - 1.3 - k as f32 * 2.0);
        if (p.x - drive).abs() < 3.0 {
            continue;
        }
        m.cylinder(p, 0.75, 1.15, 8, col, col);
        m.cone(p + Vec3::Y * 1.15, 0.75, 0.45, 8, shade(col, 1.05), 0.0);
        m.detail_only(|m| m.cylinder(p + Vec3::Y * 1.55, 0.08, 0.3, 5, STEEL, STEEL));
    }
    // Skips along the side away from the bottle banks: rubble and bulky refuse.
    let sx = if banks_right { yard.x0 + 1.2 } else { yard.x1 - 1.2 };
    for (k, load) in [c(0x9A958A), c(0x7A6A58)].into_iter().enumerate() {
        let z = walk.z1 + 2.3 + k as f32 * 4.2;
        if z + 2.0 > cabin.z0 - 0.5 && (sx - cabin.cx()).abs() < cw * 0.5 + 1.5 {
            break;
        }
        skip(m, Vec3::new(sx, 0.0, z + 1.8), WASTE_ORANGE, load);
    }
    // A shelter for old appliances beside the cabin (not far): a roof on posts, white boxes under it.
    m.detail_only(|m| {
        let x0 = if cabin.cx() < lot.cx() {
            cabin.x1 + 0.8
        } else {
            cabin.x0 - 4.3
        };
        let r = Rect {
            x0,
            x1: x0 + 3.5,
            z0: cabin.z0 - 3.0,
            z1: cabin.z0 - 0.4,
        };
        if (r.x0 - 0.5..r.x1 + 0.5).contains(&drive) || r.x0 < yard.x0 || r.x1 > yard.x1 {
            return;
        }
        for (x, z) in [(r.x0, r.z0), (r.x1, r.z0), (r.x0, r.z1), (r.x1, r.z1)] {
            m.cuboid(
                Vec3::new(x - 0.06, 0.0, z - 0.06),
                Vec3::new(x + 0.06, 2.5, z + 0.06),
                palette::METAL_DARK,
            );
        }
        m.cuboid2(
            Vec3::new(r.x0 - 0.2, 2.5, r.z0 - 0.2),
            Vec3::new(r.x1 + 0.2, 2.65, r.z1 + 0.2),
            WASTE_GREEN,
            palette::INDUSTRY_ROOF,
        );
        m.fine_only(|m| {
            for k in 0..3 {
                let x = r.x0 + 0.5 + k as f32 * 1.0;
                m.cuboid2(
                    Vec3::new(x, 0.0, r.z0 + 0.4),
                    Vec3::new(x + 0.7, 0.85 + 0.3 * (k % 2) as f32, r.z0 + 1.1),
                    WHITE,
                    shade(WHITE, 0.95),
                );
            }
        });
    });
    // A board at the gate with the materials' colours, the emblem; hedges along the street, a fence round the rest.
    let gx = (drive + if drive > lot.cx() { -3.0 } else { 3.0 }).clamp(lot.x0 + 1.0, lot.x1 - 1.0);
    let board = Rect {
        x0: gx - 1.0,
        x1: gx + 1.0,
        z0: lot.z1 - 0.7,
        z1: lot.z1 - 0.6,
    };
    for x in [board.x0 + 0.1, board.x1 - 0.1] {
        m.cuboid(
            Vec3::new(x - 0.05, 0.0, board.z0),
            Vec3::new(x + 0.05, 1.2, board.z1),
            palette::GUARDRAIL,
        );
    }
    body(m, board, 1.2, 2.5, WASTE_GREEN, WASTE_GREEN, None);
    let bf = Face::of(board, 0.0)[0];
    emblem(m, &bf, 0.5, 1.95, 0.38, 0.02);
    m.detail_only(|m| {
        for (k, (paint, _)) in MATERIALS.into_iter().enumerate() {
            let a = 1.0 + k as f32 * 0.19;
            bf.rect(m, a, a + 0.15, 1.45, 1.6, 0.02, paint);
        }
    });
    let z = lot.z1 - 0.45;
    let (g0, g1) = (drive - 3.0, drive + 3.0);
    if g0 > lot.x0 + 1.0 {
        hedge(
            m,
            Vec2::new(lot.x0 + 0.5, z),
            Vec2::new(g0.min(board.x0 - 0.3).max(lot.x0 + 0.8), z),
            1.2,
        );
    }
    if g1 < lot.x1 - 1.0 {
        hedge(
            m,
            Vec2::new(g1.max(board.x1 + 0.3).min(lot.x1 - 0.8), z),
            Vec2::new(lot.x1 - 0.5, z),
            1.2,
        );
    }
    m.detail_only(|m| {
        let r = lot.inset(0.25);
        for (a, b) in [
            (Vec2::new(r.x0, r.z0), Vec2::new(r.x1, r.z0)),
            (Vec2::new(r.x0, r.z0), Vec2::new(r.x0, r.z1 - 0.6)),
            (Vec2::new(r.x1, r.z0), Vec2::new(r.x1, r.z1 - 0.6)),
        ] {
            super::building_gen::fence(m, a, b);
        }
    });
}

/// How many containers stand in `row` (as `recycling_yard` spreads them).
fn n_containers(row: Rect) -> usize {
    ((row.w() + 0.9) / 3.3).floor().clamp(2.0, 6.0) as usize
}

/// An open roll-off container over `r` (its length along z), `h` high, painted `paint`, filled near the brim with
/// `load`; ribs on its sides near.
fn open_container(m: &mut MeshBuilder, r: Rect, h: f32, paint: Color, load: Color) {
    let t = 0.1;
    // The walls as four slabs, so the top is open.
    for (x0, x1, z0, z1) in [
        (r.x0, r.x1, r.z0, r.z0 + t),
        (r.x0, r.x1, r.z1 - t, r.z1),
        (r.x0, r.x0 + t, r.z0 + t, r.z1 - t),
        (r.x1 - t, r.x1, r.z0 + t, r.z1 - t),
    ] {
        m.cuboid2(Vec3::new(x0, 0.1, z0), Vec3::new(x1, h, z1), paint, shade(paint, 1.1));
    }
    // The runners under it.
    m.cuboid(
        Vec3::new(r.x0 + 0.3, 0.0, r.z0),
        Vec3::new(r.x1 - 0.3, 0.1, r.z1),
        palette::METAL_DARK,
    );
    // The load: a heap a little under the brim.
    flat_patch(m, r.inset(t), h - 0.25, load);
    m.detail_only(|m| {
        m.cone(
            Vec3::new(r.cx(), h - 0.25, r.cz()),
            (r.w() * 0.45).min(1.0),
            0.45,
            6,
            shade(load, 1.05),
            0.1,
        );
    });
    m.fine_only(|m| {
        let n = (r.d() / 0.9).floor() as usize;
        for k in 1..n {
            let z = r.z0 + r.d() * k as f32 / n as f32;
            for x in [r.x0 - 0.04, r.x1] {
                m.cuboid(
                    Vec3::new(x, 0.15, z - 0.05),
                    Vec3::new(x + 0.04, h - 0.1, z + 0.05),
                    shade(paint, 0.85),
                );
            }
        }
    });
}

/// A skip (a tapered open container) centred at `p`, its length along z, painted `paint`, filled with `load`.
fn skip(m: &mut MeshBuilder, p: Vec3, paint: Color, load: Color) {
    let (bl, bw, tl, tw, h) = (1.6, 0.85, 2.0, 0.95, 1.2);
    let lo = |x: f32, z: f32| p + Vec3::new(x * bw, 0.1, z * bl);
    let hi = |x: f32, z: f32| p + Vec3::new(x * tw, h, z * tl);
    let corners = [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let n = Vec3::new(a.0 + b.0, 0.0, a.1 + b.1);
        m.quad_facing([lo(a.0, a.1), lo(b.0, b.1), hi(b.0, b.1), hi(a.0, a.1)], n, paint);
    }
    m.quad_up(
        [
            lo(-1.0, -1.0) + Vec3::Y * 0.6,
            lo(1.0, -1.0) + Vec3::Y * 0.6,
            lo(1.0, 1.0) + Vec3::Y * 0.6,
            lo(-1.0, 1.0) + Vec3::Y * 0.6,
        ]
        .map(|q| p + (q - p) * Vec3::new(1.08, 1.0, 1.15)),
        lin(load),
    );
    m.cuboid(
        p + Vec3::new(-bw * 0.8, 0.0, -bl * 0.9),
        p + Vec3::new(bw * 0.8, 0.1, bl * 0.9),
        palette::METAL_DARK,
    );
    m.detail_only(|m| {
        m.cone(p + Vec3::Y * 0.7, 0.7, 0.55, 5, shade(load, 1.08), 0.3);
    });
}

// ------------------------------------------------------------------------------------------------ incinerator

/// Height of the incinerator's chimney.
pub(super) const CHIMNEY_H: f32 = 46.0;

fn incinerator(m: &mut MeshBuilder, rng: &mut Stream, lot: Rect, drive: f32, door: f32) {
    let clad = rng.pick(&HALL_CLADDING);
    let accent = rng.pick(&[c(0x9DB0BC), c(0xA9B9A4), c(0xB9AFA0)]);
    let render = rng.pick(&OFFICE_RENDERS);
    let frame = palette::ANTHRACITE;
    lot_ground(m, lot, palette::PAVING);
    let s = lot.w().min(lot.d()) / 32.0;
    // Offices at the door, the tipping hall at the drive (on the other side), the bunker behind the hall, the
    // boiler house behind the offices, the flue gas treatment and the chimney at the back.
    let left = door < drive;
    let side = |x0: f32, x1: f32| -> (f32, f32) { if left { (x0, x1) } else { (-x1, -x0) } };
    let (ox0, ox1) = side(lot.x0 + 1.0, lot.x0 + lot.w() * 0.38);
    let office = Rect {
        x0: ox0,
        x1: ox1,
        z0: lot.z1 - 10.0 * s,
        z1: lot.z1 - 2.0,
    };
    let (hx0, hx1) = side(lot.x0 + lot.w() * 0.5, lot.x1 - 1.0);
    let hall = Rect {
        x0: hx0,
        x1: hx1,
        z0: lot.z1 - 14.0 * s,
        z1: lot.z1 - 3.5 * s,
    };
    let bunker = Rect {
        x0: hall.x0,
        x1: hall.x1,
        z0: lot.z0 + 8.0 * s,
        z1: hall.z0,
    };
    let (bx0, bx1) = side(lot.x0 + 1.0, lot.x0 + lot.w() * 0.47);
    let boiler = Rect {
        x0: bx0,
        x1: bx1,
        z0: lot.z0 + 5.2 * s,
        z1: office.z0,
    };
    let flue = Rect {
        x0: if left { bunker.x0 } else { bunker.x0 + 3.5 },
        x1: if left { bunker.x1 - 3.5 } else { bunker.x1 },
        z0: lot.z0 + 1.0,
        z1: bunker.z0,
    };
    // The tipping hall: profiled metal, two doors at the drive, an apron before them.
    let hh = 9.0;
    body(m, hall, 0.0, hh, clad, palette::INDUSTRY_ROOF, Some(Glow::Cladding));
    flat_roof(m, hall, hh, clad, palette::INDUSTRY_ROOF, 0.4);
    let hf = Face::of(hall, 0.0)[0];
    let da = (drive - hall.x0).clamp(3.0, hall.w() - 3.0);
    for a in [da - 2.6, da + 2.6] {
        let a = a.clamp(2.3, hall.w() - 2.3);
        bay_door(m, &hf, a, 4.2, 5.2, DOOR_GREY);
    }
    flat_patch(
        m,
        Rect {
            x0: hall.x0,
            x1: hall.x1,
            z0: hall.z1,
            z1: lot.z1,
        },
        0.045,
        CONCRETE,
    );
    hatching(
        m,
        Rect {
            x0: hall.x0 + da - 5.0,
            x1: hall.x0 + da + 5.0,
            z0: hall.z1 + 0.5,
            z1: lot.z1 - 0.5,
        },
    );
    for f in Face::of(hall, 0.0) {
        f.rect(m, -0.02, f.width + 0.02, hh - 1.0, hh - 0.3, 0.03, WASTE_GREEN);
    }
    // The bunker: tall, concrete below and metal above, a band of glass under the roof (the crane's hall), the
    // emblem on its front over the hall.
    let bh = 24.0;
    body(m, bunker, 0.0, bh, accent, palette::INDUSTRY_ROOF, Some(Glow::Cladding));
    flat_roof(m, bunker, bh, accent, palette::INDUSTRY_ROOF, 0.5);
    for f in Face::of(bunker, 0.0) {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 6.0, 0.02, CONCRETE);
        ribbon(
            m,
            &f,
            (0.8, f.width - 0.8),
            (bh - 3.2, bh - 1.4),
            palette::WINDOW,
            frame,
        );
    }
    let bf = Face::of(bunker, 0.0)[0];
    bf.rect(m, 0.0, bf.width, bh - 6.2, bh - 4.0, 0.03, WASTE_GREEN);
    m.detail_only(|m| bf.rect(m, 0.0, bf.width, bh - 6.45, bh - 6.2, 0.035, WASTE_ORANGE));
    emblem(m, &bf, bf.width * 0.5, (hh + bh - 6.2) * 0.5, 2.2, 0.05);
    // The boiler house: the tallest block, tall slit windows lit at night.
    let boh = 30.0;
    body(m, boiler, 0.0, boh, clad, palette::INDUSTRY_ROOF, Some(Glow::Cladding));
    flat_roof(m, boiler, boh, clad, palette::INDUSTRY_ROOF, 0.5);
    for f in Face::of(boiler, 0.0) {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 4.0, 0.02, CONCRETE);
        let n = ((f.width - 2.0) / 3.0).floor().max(1.0) as usize;
        for a in spread(f.width - 2.0, n) {
            f.lit_rect(
                m,
                Glow::Window,
                1.0 + a - 0.35,
                1.0 + a + 0.35,
                6.0,
                boh - 4.0,
                0.03,
                palette::WINDOW,
            );
        }
        f.rect(m, -0.02, f.width + 0.02, boh - 1.6, boh - 0.6, 0.03, accent);
    }
    roof_plant(m, boiler.inset(1.5), boh);
    // The flue gas treatment: a lower block, two silos and a duct to the chimney.
    let fh = 16.0;
    if flue.w() > 3.0 && flue.d() > 3.0 {
        body(m, flue, 0.0, fh, clad, palette::INDUSTRY_ROOF, Some(Glow::Cladding));
        flat_roof(m, flue, fh, clad, palette::INDUSTRY_ROOF, 0.4);
        for f in Face::of(flue, 0.0) {
            f.rect(m, -0.01, f.width + 0.01, 0.0, 3.0, 0.02, CONCRETE);
        }
    }
    let silo_x = if left { bunker.x1 - 1.7 } else { bunker.x0 + 1.7 };
    for k in 0..2 {
        let p = Vec3::new(silo_x, 0.0, lot.z0 + 2.0 + k as f32 * 3.4);
        m.cylinder(p, 1.5, 17.0, 10, palette::TANK, shade(palette::TANK, 1.05));
        m.cone(p + Vec3::Y * 17.0, 1.5, 0.8, 10, palette::TANK, 0.0);
    }
    // The chimney at the back corner: a slender concrete stack, a steel band and platform at its top.
    let chx = if left { lot.x0 + 3.0 } else { lot.x1 - 3.0 };
    let ch = Vec3::new(chx, 0.0, lot.z0 + 2.5);
    m.cylinder(ch, 2.0, 3.0, 12, CONCRETE, CONCRETE);
    let segs = 5;
    for k in 0..segs {
        let r = 1.7 - k as f32 * 0.12;
        let y = 3.0 + k as f32 * (CHIMNEY_H - 3.0) / segs as f32;
        m.cylinder(
            ch + Vec3::Y * y,
            r,
            (CHIMNEY_H - 3.0) / segs as f32 + 0.05,
            12,
            mix(CONCRETE, WHITE, 0.3),
            CONCRETE,
        );
    }
    m.cylinder(
        ch + Vec3::Y * (CHIMNEY_H - 2.0),
        1.25,
        2.0,
        12,
        STEEL,
        palette::METAL_DARK,
    );
    m.detail_only(|m| {
        m.cylinder(ch + Vec3::Y * (CHIMNEY_H - 6.0), 1.9, 0.25, 12, STEEL, STEEL);
        // Red lights for aircraft at the top.
        m.glow(Glow::TailLight, 0.0, |m| {
            for a in [0.0f32, std::f32::consts::PI] {
                let p = ch + Vec3::new(a.cos() * 1.3, CHIMNEY_H - 0.6, a.sin() * 1.3);
                m.cuboid(p - Vec3::splat(0.12), p + Vec3::splat(0.12), palette::SIGN_RED);
            }
        });
    });
    m.emitters.push(ch + Vec3::Y * (CHIMNEY_H + 0.3));
    // The flue duct from the back of the boiler house into the chimney.
    let duct_y = (fh + 2.0).min(boh - 4.0);
    m.cuboid2(
        Vec3::new(ch.x - 0.8, duct_y, ch.z),
        Vec3::new(ch.x + 0.8, duct_y + 1.7, boiler.z0 + 0.05),
        STEEL,
        shade(STEEL, 1.05),
    );
    // The offices: three storeys of render with ribbon windows, a glass entrance at the door under a canopy.
    let oh = 3.0 * 3.3 + 0.4;
    body(m, office, 0.0, oh, render, palette::ROOF_FLAT, None);
    flat_roof(m, office, oh, render, palette::ROOF_FLAT, 0.5);
    let faces = Face::of(office, 0.0);
    let ea = (door - office.x0).clamp(1.2, office.w() - 1.2);
    for (i, f) in faces.iter().enumerate() {
        f.rect(m, -0.01, f.width + 0.01, 0.0, 0.6, 0.02, palette::ANTHRACITE);
        for st in 0..3 {
            let b0 = 1.0 + st as f32 * 3.3;
            if i == 0 && st == 0 {
                let (l, r) = (ea - 1.6, ea + 1.6);
                if l > 1.0 {
                    ribbon(m, f, (0.5, l), (b0, b0 + 1.5), palette::WINDOW, frame);
                }
                if r < f.width - 1.0 {
                    ribbon(m, f, (r, f.width - 0.5), (b0, b0 + 1.5), palette::WINDOW, frame);
                }
            } else {
                ribbon(m, f, (0.5, f.width - 0.5), (b0, b0 + 1.5), palette::WINDOW, frame);
            }
        }
        f.rect(m, -0.02, f.width + 0.02, oh - 0.55, oh - 0.35, 0.025, WASTE_GREEN);
    }
    glass_entrance(m, &faces[0], ea, 2.2, 2.6);
    canopy(m, &faces[0], (ea - 1.8, ea + 1.8), 2.9, 1.6, palette::ANTHRACITE, true);
    sign_panel(
        m,
        &faces[0],
        (ea + 2.0, ea + 3.2),
        (2.2, 3.0),
        0.08,
        WASTE_GREEN,
        |m, off| {
            emblem(m, &faces[0], ea + 2.6, 2.6, 0.34, off);
        },
    );
    // A lawn and a few bushes before the offices (not far).
    let lawn = Rect {
        x0: office.x0,
        x1: office.x1,
        z0: office.z1 + 0.3,
        z1: lot.z1 - 0.3,
    };
    if lawn.d() > 0.8 {
        m.glow(Glow::Ground, super::mesh_util::GROUND_MOWN, |m| {
            flat_patch(m, lawn, 0.05, palette::GRASS_LIGHT)
        });
        let path = Rect {
            x0: office.x0 + ea - 1.0,
            x1: office.x0 + ea + 1.0,
            ..lawn
        };
        flat_patch(m, path, 0.07, palette::PAVING);
    }
    palisade(m, lot, drive, 2.2);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::building_gen::{Lod, ModelKey, generate};
    use citysim_sim::Zone;

    const WASTE: [Facility; 4] = [
        Facility::WasteDepot,
        Facility::Landfill,
        Facility::RecyclingYard,
        Facility::Incinerator,
    ];

    fn key(f: Facility, variant: u8) -> ModelKey {
        let [w, d] = f.spec().size;
        ModelKey {
            facility: Some(f),
            ..ModelKey::of(Zone::Industrial, (w, d), 1, variant)
        }
    }

    fn lot_of(f: Facility) -> Rect {
        let [w, d] = f.spec().size;
        let (w, d) = (w as f32 * citysim_sim::CELL_SIZE, d as f32 * citysim_sim::CELL_SIZE);
        Rect {
            x0: -w * 0.5,
            x1: w * 0.5,
            z0: -d * 0.5,
            z1: d * 0.5,
        }
    }

    /// Every refuse building stays on its lot, stands on the ground, records a door near the sim's, and each level
    /// of detail is lighter than the one before; the incinerator has its chimney's smoke.
    #[test]
    fn refuse_buildings_stay_on_their_lots_with_their_doors() {
        for f in WASTE {
            let spec = f.spec();
            let lot = lot_of(f);
            for variant in 0..8 {
                let mut tris = Vec::new();
                for lod in Lod::ALL {
                    let m = generate(key(f, variant), lod);
                    let mut top: f32 = 0.0;
                    for p in &m.pos {
                        assert!(p.iter().all(|v| v.is_finite()), "{f:?}");
                        assert!(
                            p[0].abs() <= lot.x1 + 0.3 && p[2].abs() <= lot.z1 + 0.3,
                            "{f:?} {lod:?} {p:?}"
                        );
                        assert!(p[1] >= -0.01, "{f:?} {lod:?} {p:?}");
                        top = top.max(p[1]);
                    }
                    let (lo, hi) = match f {
                        Facility::Incinerator => (CHIMNEY_H - 1.0, CHIMNEY_H + 2.0),
                        Facility::Landfill => (2.0, 8.0),
                        _ => (2.5, 9.0),
                    };
                    assert!(top > lo && top < hi, "{f:?} {lod:?} {top}");
                    let door = lot.x0 + spec.door * lot.w();
                    assert!(
                        m.doors.iter().any(|p| (p.x - door).abs() < 3.5 && p.z > 0.0),
                        "{f:?} {lod:?} {:?} (door at {door})",
                        m.doors
                    );
                    assert_eq!(m.emitters.len(), usize::from(f == Facility::Incinerator), "{f:?}");
                    tris.push(m.triangle_count());
                }
                assert!(tris[0] > tris[1] && tris[1] > tris[2], "{f:?} {tris:?}");
                if variant == 0 {
                    println!("{f:?}: {tris:?} triangles");
                }
            }
        }
    }

    /// The landfill's mound stays inside its cell, rises with the fill to its terraces' height, and keeps the
    /// compactor on top.
    #[test]
    fn the_mound_rises_with_the_fill_inside_the_cell() {
        let lot = lot_of(Facility::Landfill);
        let (cell, _) = landfill_cell(lot);
        let mut last = 0.0;
        for k in 0..=10 {
            let fill = k as f32 / 10.0;
            let m = landfill_mound(lot, fill, 7);
            assert!(!m.is_empty());
            let mut top: f32 = 0.0;
            for p in &m.pos {
                assert!(
                    p[0] >= cell.x0 - 0.01
                        && p[0] <= cell.x1 + 0.01
                        && p[2] >= cell.z0 - 0.01
                        && p[2] <= cell.z1 + 0.01,
                    "{fill} {p:?}"
                );
                top = top.max(p[1]);
            }
            assert!(top >= last - 0.01, "{fill}: {top} after {last}");
            assert!(top < TERRACE_H * TERRACES as f32 + 5.0, "{fill}: {top}");
            last = top;
            if k == 10 {
                println!("full mound: {} triangles, {top:.1} m", m.triangle_count());
            }
        }
    }
}

//! `CITYSIM_DEMO=models`: the model sheet. An empty map with a small road
//! junction (an avenue crossing an avenue with signals and a street, so
//! lamps, signals and road furniture show) and, drawn by gfx
//! (`gfx/dev/model_sheet.rs`), every generated model lined up on the grass:
//! each building kind at each level and lot size in several seeds (three
//! blocks of rows, one per level of detail), every vehicle, trees, props,
//! building sites and the street furniture.
//!
//! This module is the layout both sides follow (pure data) and the named
//! camera views `CITYSIM_STILLS_LIST` accepts (`sheet`, `res`, `com`, `ind`,
//! `r1`..`i2`, `cars`, `green`, `props`, `sites`, `junction`, `furniture`
//! and `fur-NAME` for each piece of street furniture, the `-far` / `-mid`
//! variants of the building views, ...): see [`view`].

// The layout is read by gfx: a ui-only build uses only the views.
#![cfg_attr(not(feature = "gfx"), allow(dead_code))]

use bevy::prelude::*;
use citysim_sim::{Cell, Command, Form, RoadKind, World, Zone, scenarios};

use crate::shared::CameraPose;

/// Seeds shown per row (model variants `0..SEEDS`).
pub const SEEDS: u8 = 8;
/// Spacing of the slots along a row (metres, slot centre to centre).
pub const COL: f32 = 26.0;
/// Spacing of the rows (metres).
pub const ROW: f32 = 30.0;
/// Where the rows of the detailed models start (centre of the first slot).
pub const ORIGIN: Vec2 = Vec2::new(420.0, 330.0);
/// The kinds' blocks side by side (x offset per kind).
pub const KIND_DX: f32 = 236.0;
/// The levels of detail one below the other (z offset per level; the
/// detailed models first).
pub const LOD_DZ: f32 = 260.0;
/// The zones whose models the sheet lines up (houses draw housing's
/// detached houses and pairs).
pub const KINDS: [Zone; 4] = [Zone::Residential, Zone::Commercial, Zone::Industrial, Zone::Mixed];

/// One side of a town street: kind, form, level, lot cells.
pub type StreetSide = (Zone, Form, u8, (u8, u8));

/// The town fabric as streets, west of the other blocks: each street two
/// rows of joined buildings facing each other (the first side's fronts
/// towards +z, the second's towards -z), a corner building at both ends of
/// a side of rows: (kind, form, level, lot cells) per side. Town centre and
/// shop streets front a pedestrian street (a café's tables out).
pub const TOWN_STREETS: [[StreetSide; 2]; 6] = [
    [
        (Zone::Residential, Form::Terrace, 1, (1, 2)),
        (Zone::Residential, Form::Terrace, 2, (1, 2)),
    ],
    [
        (Zone::Residential, Form::Terrace, 3, (1, 2)),
        (Zone::Residential, Form::Row, 3, (1, 2)),
    ],
    [
        (Zone::Residential, Form::Row, 3, (2, 2)),
        (Zone::Mixed, Form::Row, 1, (1, 2)),
    ],
    [(Zone::Mixed, Form::Row, 2, (1, 2)), (Zone::Mixed, Form::Row, 3, (1, 2))],
    [
        (Zone::Commercial, Form::Row, 1, (1, 2)),
        (Zone::Commercial, Form::Row, 2, (1, 2)),
    ],
    [
        (Zone::Residential, Form::Row, 1, (1, 2)),
        (Zone::Commercial, Form::Detached, 2, (1, 2)),
    ],
];
/// Where the town streets start (the first side's west end, its lots'
/// centre line), the distance between a street's two sides' lot centres
/// and between streets.
pub const TOWN: Vec2 = Vec2::new(166.0, 330.0);
pub const STREET_W: f32 = 26.0;
pub const STREET_DZ: f32 = 52.0;
/// Buildings per side of a town street (between its corners).
pub const STREET_LOTS: usize = 5;

/// One building of a town street.
#[derive(Debug, Clone, Copy)]
pub struct StreetLot {
    pub kind: Zone,
    pub form: Form,
    pub level: u8,
    pub cells: (u8, u8),
    pub variant: u8,
    /// Its side street is on its left (a corner).
    pub left: bool,
    /// Fronts a pedestrian street.
    pub open: bool,
    /// Lot centre (sim metres).
    pub at: Vec2,
    /// Faces -z (turned half round).
    pub turned: bool,
    /// Its party walls (left, right) stand free: the ends of a terrace.
    pub free: [bool; 2],
}

/// The buildings of town street `k`'s side `side` at level of detail `lod`.
pub fn street_lots(k: usize, side: usize, lod: usize) -> Vec<StreetLot> {
    let (kind, form, level, cells) = TOWN_STREETS[k][side];
    let turned = side == 1;
    let z = TOWN.y + k as f32 * STREET_DZ + side as f32 * STREET_W + lod as f32 * LOD_DZ;
    let open = matches!(kind, Zone::Mixed | Zone::Commercial);
    // Rows and town centre houses have corners at both ends; terraces end
    // in their own end houses.
    let corners = form == Form::Row;
    let mut out = Vec::new();
    let mut x = TOWN.x;
    let n = STREET_LOTS + if corners { 2 } else { 0 };
    for i in 0..n {
        let end = corners && (i == 0 || i == n - 1);
        let c = if end { (1, cells.1) } else { cells };
        let w = c.0 as f32 * 8.0;
        // The west end's side street is on the building's left when it
        // faces +z, on its right when it is turned.
        let west = i == 0;
        let (w_end, e_end) = (!corners && i == 0, !corners && i == n - 1);
        out.push(StreetLot {
            kind,
            form: if end { Form::Corner } else { form },
            level,
            cells: c,
            variant: (i as u8 * 5 + k as u8 * 3 + side as u8) % 32,
            left: end && (west != turned),
            open,
            at: Vec2::new(x + w * 0.5, z),
            turned,
            free: if turned { [e_end, w_end] } else { [w_end, e_end] },
        });
        x += w;
    }
    out
}

/// Where the camera looks along town street `k` at level of detail `lod`.
pub fn street_centre(k: usize, lod: usize) -> Vec2 {
    Vec2::new(
        TOWN.x + 30.0,
        TOWN.y + k as f32 * STREET_DZ + STREET_W * 0.5 + lod as f32 * LOD_DZ,
    )
}

/// Number of levels of detail shown.
pub const LODS: usize = 3;

/// Rows of buildings per kind: (level, lot cells across and deep).
pub fn rows(kind: Zone) -> &'static [(u8, (u8, u8))] {
    match kind {
        Zone::Residential | Zone::Commercial | Zone::Mixed | Zone::Houses | Zone::Square => &[
            (1, (1, 1)),
            (1, (1, 2)),
            (1, (2, 2)),
            (2, (1, 2)),
            (2, (2, 2)),
            (3, (1, 2)),
            (3, (2, 2)),
        ],
        Zone::Industrial => &[(1, (1, 2)), (1, (2, 2)), (2, (1, 2)), (2, (2, 2))],
    }
}

fn kind_index(kind: Zone) -> usize {
    match kind {
        Zone::Residential => 0,
        Zone::Commercial => 1,
        Zone::Industrial => 2,
        Zone::Mixed => 3,
        Zone::Houses => 4,
        Zone::Square => 5,
    }
}

/// Centre of a building slot (the lot's centre; fronts face +z).
pub fn slot(kind: Zone, row: usize, seed: u8, lod: usize) -> Vec2 {
    ORIGIN
        + Vec2::new(
            kind_index(kind) as f32 * KIND_DX + seed as f32 * COL,
            row as f32 * ROW + lod as f32 * LOD_DZ,
        )
}

/// The vehicles, green and props, sites: to the right of the buildings
/// (clear of the fourth kind's block, which ends near x = 1340).
pub const VEHICLES: Vec2 = Vec2::new(1400.0, 330.0);
/// Spacing of vehicles along a row and of the rows.
pub const VEH_COL: f32 = 3.2;
pub const VEH_ROW: f32 = 7.5;
/// The distant models of the vehicles: this far to the right.
pub const VEH_FAR_DX: f32 = 40.0;
/// Trees, bushes, hedges.
pub const GREEN: Vec2 = Vec2::new(1400.0, 470.0);
/// Yard and street props.
pub const PROPS: Vec2 = Vec2::new(1400.0, 560.0);
/// Building sites (stage 0 and 1 of a few lots).
pub const SITES: Vec2 = Vec2::new(1400.0, 650.0);

/// Street furniture: one row on a strip of pavement, each piece facing `+z`.
pub const FURNITURE: Vec2 = Vec2::new(1400.0, 740.0);
/// The pieces of street furniture in their row, the width each takes and its height (metres): signs, a near-side signal,
/// lamps by road kind, small furniture, a tree in a grate, the bus stop, a square's fountain and market cross.
pub const FURNITURE_ITEMS: [(&str, f32, f32); 16] = [
    ("give-way", 4.0, 2.8),
    ("priority", 4.0, 2.8),
    ("zone-30", 4.0, 2.8),
    ("pedestrian-zone", 4.0, 2.8),
    ("parking", 4.0, 2.8),
    ("signal", 4.0, 3.8),
    ("mast", 7.0, 9.0),
    ("arm-lamp", 6.0, 6.0),
    ("lantern", 4.0, 3.9),
    ("bollards", 4.0, 1.2),
    ("bike-stands", 5.0, 1.2),
    ("bench", 5.0, 1.2),
    ("tree-grate", 5.0, 4.5),
    ("bus-stop", 8.0, 2.8),
    ("fountain", 8.0, 3.0),
    ("market-cross", 6.0, 5.6),
];

/// Where a piece of street furniture stands (sim metres).
pub fn furniture_slot(name: &str) -> Option<Vec2> {
    let mut x = 0.0;
    for (n, w, _) in FURNITURE_ITEMS {
        if n == name {
            return Some(FURNITURE + Vec2::new(x + w * 0.5, 0.0));
        }
        x += w;
    }
    None
}

/// Length of the furniture row.
pub fn furniture_len() -> f32 {
    FURNITURE_ITEMS.iter().map(|i| i.1).sum()
}

/// The junction's centre (sim metres): avenues along row 30 and column 70,
/// a street crossing the row-30 avenue at column 55.
pub const JUNCTION: Vec2 = Vec2::new(70.5 * 8.0, 30.5 * 8.0);

/// Area the sheet covers (gfx keeps scattered trees out of it).
pub const AREA: (Vec2, Vec2) = (Vec2::new(150.0, 120.0), Vec2::new(1720.0, 1680.0));

/// A row of the edge block: (view name, zone, form, level, lot cells).
pub type EdgeRow = (&'static str, Zone, Form, u8, (u8, u8));

/// The edge of town's models by form (houses detached and in pairs at
/// every level, the slab block in green space), in a block of their own
/// south of the kinds' blocks, the levels of detail side by side: (view
/// name, zone, form, level, lot cells).
pub const EDGE_ROWS: [EdgeRow; 15] = [
    ("h1s", Zone::Houses, Form::Detached, 1, (1, 1)),
    ("h1", Zone::Houses, Form::Detached, 1, (1, 2)),
    ("h2", Zone::Houses, Form::Detached, 2, (1, 2)),
    ("h2w", Zone::Houses, Form::Detached, 2, (2, 2)),
    ("h3", Zone::Houses, Form::Detached, 3, (1, 2)),
    ("h3w", Zone::Houses, Form::Detached, 3, (2, 2)),
    ("s1", Zone::Houses, Form::Semi, 1, (1, 2)),
    ("s1w", Zone::Houses, Form::Semi, 1, (2, 2)),
    ("s2", Zone::Houses, Form::Semi, 2, (1, 2)),
    ("s2w", Zone::Houses, Form::Semi, 2, (2, 2)),
    ("s3", Zone::Houses, Form::Semi, 3, (1, 2)),
    ("s3w", Zone::Houses, Form::Semi, 3, (2, 2)),
    ("slab", Zone::Residential, Form::Detached, 3, (1, 2)),
    ("slabw", Zone::Residential, Form::Detached, 3, (2, 2)),
    ("h3s", Zone::Houses, Form::Detached, 3, (1, 1)),
];
/// Centre of the first slot of the edge block.
pub const EDGE: Vec2 = Vec2::new(420.0, 1220.0);
/// The edge block's levels of detail side by side (x offset per level).
pub const EDGE_LOD_DX: f32 = 250.0;

/// Centre of a slot of the edge block.
pub fn edge_slot(row: usize, seed: u8, lod: usize) -> Vec2 {
    EDGE + Vec2::new(lod as f32 * EDGE_LOD_DX + seed as f32 * COL, row as f32 * ROW)
}

/// The sheet's world: empty land and the road junction, money as a new game.
pub fn world(seed: u64) -> World {
    let mut w = World::new(seed);
    scenarios::prebuilt(&mut w, |w| {
        let cmds = [
            Command::BuildRoad {
                from: Cell::new(40, 30),
                to: Cell::new(100, 30),
                kind: RoadKind::Avenue,
            },
            Command::BuildRoad {
                from: Cell::new(70, 16),
                to: Cell::new(70, 38),
                kind: RoadKind::Avenue,
            },
            Command::BuildRoad {
                from: Cell::new(55, 18),
                to: Cell::new(55, 38),
                kind: RoadKind::Street,
            },
        ];
        for c in cmds {
            if let Err(e) = w.apply(c.clone()) {
                warn!("model sheet: refused {c:?}: {e}");
            }
        }
    });
    w
}

fn pose(x: f32, z: f32, yaw: f32, pitch: f32, distance: f32) -> CameraPose {
    CameraPose {
        focus: Vec3::new(x, 0.0, z),
        yaw,
        pitch,
        distance,
    }
}

/// A named camera view of the sheet. `NAME-mid` / `NAME-far` show the
/// same buildings in the middle / distant level of detail (seen from the
/// same distance, to compare).
pub fn view(name: &str) -> Option<CameraPose> {
    let (base, lod) = match name.rsplit_once('-') {
        Some((b, "mid")) => (b, 1),
        Some((b, "far")) => (b, 2),
        _ => (name, 0),
    };
    let dz = lod as f32 * LOD_DZ;
    let block = |kind: Zone| {
        let n = rows(kind).len();
        let c = (slot(kind, 0, 0, lod) + slot(kind, n - 1, SEEDS - 1, lod)) * 0.5;
        pose(c.x, c.y + 10.0, 0.32, 0.62, 300.0)
    };
    let row = |kind: Zone, level: u8, cells: (u8, u8)| {
        let r = rows(kind).iter().position(|&x| x == (level, cells))?;
        let a = slot(kind, r, 0, lod);
        let b = slot(kind, r, 3, lod);
        Some(pose((a.x + b.x) * 0.5, a.y + 2.0, 0.42, 0.42, 72.0))
    };
    let street = |k: usize| {
        let c = street_centre(k, lod);
        if lod == 0 {
            pose(c.x, c.y, 1.3, 0.3, 70.0)
        } else {
            pose(c.x, c.y, 1.0, 0.6, 180.0)
        }
    };
    if let Some(r) = EDGE_ROWS.iter().position(|e| e.0 == base) {
        let (a, b) = (edge_slot(r, 0, lod), edge_slot(r, 3, lod));
        return Some(pose((a.x + b.x) * 0.5, a.y + 2.0, 0.42, 0.42, 72.0));
    }
    Some(match base {
        "sheet" => pose(830.0, 640.0, 0.2, 0.95, 820.0),
        "town" => {
            let c = (street_centre(0, lod) + street_centre(TOWN_STREETS.len() - 1, lod)) * 0.5;
            pose(c.x, c.y, 0.32, 0.62, 260.0)
        }
        "t1" => street(0),
        "t2" => street(1),
        "t3" => street(2),
        "t4" => street(3),
        "t5" => street(4),
        "t6" => street(5),
        "m1" => row(Zone::Mixed, 1, (1, 2))?,
        "m1w" => row(Zone::Mixed, 1, (2, 2))?,
        "m2" => row(Zone::Mixed, 2, (1, 2))?,
        "m2w" => row(Zone::Mixed, 2, (2, 2))?,
        "m3" => row(Zone::Mixed, 3, (1, 2))?,
        "m3w" => row(Zone::Mixed, 3, (2, 2))?,
        "res" => block(Zone::Residential),
        "com" => block(Zone::Commercial),
        "ind" => block(Zone::Industrial),
        "edge" => {
            let c = (edge_slot(0, 0, lod) + edge_slot(EDGE_ROWS.len() - 1, SEEDS - 1, lod)) * 0.5;
            pose(c.x, c.y + 10.0, 0.32, 0.62, 330.0)
        }
        "r1" => row(Zone::Residential, 1, (1, 2))?,
        "r1w" => row(Zone::Residential, 1, (2, 2))?,
        "r2" => row(Zone::Residential, 2, (1, 2))?,
        "r2w" => row(Zone::Residential, 2, (2, 2))?,
        "r3" => row(Zone::Residential, 3, (1, 2))?,
        "r3w" => row(Zone::Residential, 3, (2, 2))?,
        "c1" => row(Zone::Commercial, 1, (1, 2))?,
        "c1w" => row(Zone::Commercial, 1, (2, 2))?,
        "c2" => row(Zone::Commercial, 2, (1, 2))?,
        "c2w" => row(Zone::Commercial, 2, (2, 2))?,
        "c3" => row(Zone::Commercial, 3, (1, 2))?,
        "c3w" => row(Zone::Commercial, 3, (2, 2))?,
        "i1" => row(Zone::Industrial, 1, (1, 2))?,
        "i1w" => row(Zone::Industrial, 1, (2, 2))?,
        "i2" => row(Zone::Industrial, 2, (1, 2))?,
        "i2w" => row(Zone::Industrial, 2, (2, 2))?,
        "cars" => pose(
            VEHICLES.x + 9.0 + dz / LOD_DZ * VEH_FAR_DX * 0.5,
            VEHICLES.y + 22.0,
            0.3,
            0.5,
            48.0,
        ),
        "cars-close" => pose(VEHICLES.x + 5.0, VEHICLES.y + 4.0, 0.45, 0.32, 16.0),
        "trucks" => pose(
            VEHICLES.x + 9.0 + dz / LOD_DZ * VEH_FAR_DX * 0.5,
            VEHICLES.y + 7.0 * VEH_ROW,
            0.45,
            0.45,
            30.0,
        ),
        "green" => pose(GREEN.x + 30.0, GREEN.y + 10.0, 0.35, 0.5, 70.0),
        "props" => pose(PROPS.x + 30.0, PROPS.y + 8.0, 0.35, 0.55, 60.0),
        "sites" => pose(SITES.x + 40.0, SITES.y + 10.0, 0.35, 0.6, 110.0),
        "junction" => pose(JUNCTION.x - 10.0, JUNCTION.y + 6.0, 0.6, 0.42, 60.0),
        "street" => pose(JUNCTION.x - 120.0, JUNCTION.y, 0.9, 0.3, 50.0),
        "furniture" => pose(FURNITURE.x + furniture_len() * 0.5, FURNITURE.y, 0.0, 0.3, 75.0),
        _ => {
            // `fur-NAME`: a close view of one piece of street furniture, straight at its face, near enough for
            // its height to fill most of the picture, the focus behind it so the line of sight meets the piece
            // high up (the view looks down a little).
            let name = base.strip_prefix("fur-")?;
            let p = furniture_slot(name)?;
            let (_, _, h) = FURNITURE_ITEMS.iter().find(|i| i.0 == name)?;
            let (yaw, pitch) = (0.0f32, 0.15f32);
            let near = 1.3 * h + 1.5;
            let dist = (h * 0.6 + near * pitch.tan()) / pitch.sin();
            let back = dist * pitch.cos() - near;
            pose(p.x - yaw.sin() * back, p.y - yaw.cos() * back, yaw, pitch, dist)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_view_resolves_and_slots_stay_in_the_sheet() {
        for v in [
            "sheet",
            "res",
            "com-mid",
            "ind-far",
            "r1",
            "c3w-far",
            "i2",
            "cars",
            "junction",
            "furniture",
        ] {
            assert!(view(v).is_some(), "{v}");
        }
        assert!(view("nope").is_none());
        for (name, _, _) in FURNITURE_ITEMS {
            assert!(view(&format!("fur-{name}")).is_some(), "{name}");
        }
        assert!(view("fur-nope").is_none());
        let end = FURNITURE + Vec2::new(furniture_len(), 0.0);
        assert!(end.cmple(AREA.1).all() && FURNITURE.cmpge(AREA.0).all());
        for kind in crate::dev::sheet::KINDS {
            for r in 0..rows(kind).len() {
                for lod in 0..LODS {
                    let p = slot(kind, r, SEEDS - 1, lod);
                    assert!(p.cmpge(AREA.0).all() && p.cmple(AREA.1).all(), "{kind:?} {r} {lod} {p}");
                }
            }
        }
        let first = slot(Zone::Residential, 0, 0, 0).x - COL * 0.5;
        for k in 0..TOWN_STREETS.len() {
            for side in 0..2 {
                for lod in 0..LODS {
                    for l in street_lots(k, side, lod) {
                        let p = l.at;
                        assert!(
                            p.cmpge(AREA.0).all() && p.cmple(AREA.1).all(),
                            "town {k} {side} {lod} {p}"
                        );
                        // Clear of the first kind's block.
                        assert!(p.x + l.cells.0 as f32 * 4.0 < first, "{p}");
                    }
                }
            }
        }
        assert!(view("t6-far").is_some() && view("town").is_some() && view("m3w").is_some());
        for r in 0..EDGE_ROWS.len() {
            for lod in 0..LODS {
                let p = edge_slot(r, SEEDS - 1, lod);
                assert!(p.cmpge(AREA.0).all() && p.cmple(AREA.1).all(), "edge {r} {lod} {p}");
            }
        }
        assert!(view("h3w-mid").is_some() && view("edge-far").is_some());
        let w = world(1);
        assert!(w.roads.segments.len() >= 5, "{}", w.roads.segments.len());
    }
}

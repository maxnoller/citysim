//! Where a placed building may stand (`plot`), where the placing tool snaps
//! it (`snap`), and putting it there (`Command::Place`).

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{Facility, Placed, Site};
use crate::blocks::opposite;
use crate::zoning::CellRef;
use crate::{Building, BuildingId, BuildingMeta, Facing, Footprint, World, Zone};

/// Why a building cannot be placed there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PlaceProblem {
    /// The city is too small for it yet: it needs this many residents.
    Locked { needs: u32 },
    /// No building land there (a road, the edge of a block, outside any
    /// block).
    NoLand { at: [f32; 2] },
    /// Its front must face a road.
    NotFacingRoad { at: [f32; 2] },
    /// A building stands on its lot.
    InTheWay { at: [f32; 2], building: BuildingId },
    /// It must stand by the river (the west edge of the map).
    AwayFromRiver { at: [f32; 2] },
    /// Not a placed building (funding).
    NotPlaced,
    /// Funding outside `FUNDING_MIN..=FUNDING_MAX`.
    BadFunding,
    /// A square is laid out there (de-zone it first).
    OnSquare { at: [f32; 2] },
}

impl PlaceProblem {
    /// Where, when it has a place.
    pub fn at(&self) -> Option<[f32; 2]> {
        match *self {
            PlaceProblem::NoLand { at }
            | PlaceProblem::NotFacingRoad { at }
            | PlaceProblem::InTheWay { at, .. }
            | PlaceProblem::AwayFromRiver { at }
            | PlaceProblem::OnSquare { at } => Some(at),
            _ => None,
        }
    }
}

impl fmt::Display for PlaceProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlaceProblem::Locked { needs } => write!(f, "unlocks at {needs} residents"),
            PlaceProblem::NoLand { .. } => write!(f, "no building land here"),
            PlaceProblem::NotFacingRoad { .. } => write!(f, "its front must face a road"),
            PlaceProblem::InTheWay { .. } => write!(f, "a building is in the way"),
            PlaceProblem::AwayFromRiver { .. } => write!(f, "it must stand by the river (the west edge)"),
            PlaceProblem::NotPlaced => write!(f, "not a placed building"),
            PlaceProblem::BadFunding => write!(f, "funding out of range"),
            PlaceProblem::OnSquare { .. } => write!(f, "a square is laid out there"),
        }
    }
}

/// A lot a facility can stand on: its cells and footprint.
#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    pub facility: Facility,
    /// The front cell the lot is laid out from (the middle of its front,
    /// rounded to the left) and the side its front faces.
    pub cell: CellRef,
    pub facing: Facing,
    pub cells: Vec<CellRef>,
    pub footprint: Footprint,
}

/// The two sideways directions of a facing, left then right as seen from
/// the road looking at the lot.
fn sideways(f: Facing) -> [Facing; 2] {
    match f {
        Facing::PlusX => [Facing::PlusY, Facing::MinusY],
        Facing::MinusX => [Facing::MinusY, Facing::PlusY],
        Facing::PlusY => [Facing::MinusX, Facing::PlusX],
        Facing::MinusY => [Facing::PlusX, Facing::MinusX],
    }
}

fn step_n(c: CellRef, f: Facing, n: i32) -> CellRef {
    let (g, n) = if n < 0 { (opposite(f), -n) } else { (f, n) };
    (0..n).fold(c, |c, _| c.step(g))
}

/// The cells of `facility`'s lot laid out from front cell `cell` facing
/// `facing`: its width centred on `cell` along the front, its depth behind.
fn cells_of(facility: Facility, cell: CellRef, facing: Facing) -> Vec<CellRef> {
    let [w, d] = facility.spec().size;
    let right = sideways(facing)[1];
    let left_of = -((w as i32 - 1) / 2);
    let back = opposite(facing);
    let mut out = Vec::with_capacity(w as usize * d as usize);
    for r in 0..d as i32 {
        for k in 0..w as i32 {
            out.push(step_n(step_n(cell, right, left_of + k), back, r));
        }
    }
    out
}

/// Can `facility` stand on the lot laid out from front cell `cell` facing
/// `facing`? Its cells must be free building land of one lattice (zoned or
/// not), its front cells must face a road on that side, river sites must be
/// by the river, and the city must be big enough.
pub fn plot(world: &World, facility: Facility, cell: CellRef, facing: Facing) -> Result<Plot, PlaceProblem> {
    let spec = facility.spec();
    if world.stats.population < spec.unlock {
        return Err(PlaceProblem::Locked { needs: spec.unlock });
    }
    let at = |c: CellRef| world.zoning.cell_center(c).unwrap_or([0.0, 0.0]);
    let Some(l) = world.zoning.lattice(cell.lattice) else {
        return Err(PlaceProblem::NoLand { at: [0.0, 0.0] });
    };
    let cells = cells_of(facility, cell, facing);
    let w = spec.size[0] as usize;
    for (k, &c) in cells.iter().enumerate() {
        let Some(x) = world.zoning.cell(c) else {
            return Err(PlaceProblem::NoLand {
                at: l.world_at(c.i as f32 + 0.5, c.j as f32 + 0.5),
            });
        };
        if !x.usable() {
            return Err(PlaceProblem::NoLand { at: at(c) });
        }
        if x.zone == Some(Zone::Square) {
            return Err(PlaceProblem::OnSquare { at: at(c) });
        }
        if let Some(b) = x.building {
            return Err(PlaceProblem::InTheWay { at: at(c), building: b });
        }
        if k < w && !x.fronts_on(facing) {
            return Err(PlaceProblem::NotFacingRoad { at: at(c) });
        }
    }
    let (mut lo, mut hi) = ([cells[0].i, cells[0].j], [cells[0].i, cells[0].j]);
    for c in &cells {
        lo = [lo[0].min(c.i), lo[1].min(c.j)];
        hi = [hi[0].max(c.i), hi[1].max(c.j)];
    }
    let footprint = crate::lots::placed(world, Footprint::new(cell.lattice, l, lo, hi, facing));
    if spec.site == Site::River && footprint.center[0] > super::RIVER_SITE_M {
        return Err(PlaceProblem::AwayFromRiver { at: footprint.center });
    }
    Ok(Plot {
        facility,
        cell,
        facing,
        cells,
        footprint,
    })
}

/// The footprint `facility` would have laid out from front cell `cell`
/// facing `facing`, whether or not it may stand there (the tool's ghost).
pub fn layout(world: &World, facility: Facility, cell: CellRef, facing: Facing) -> Option<Footprint> {
    let l = world.zoning.lattice(cell.lattice)?;
    let cells = cells_of(facility, cell, facing);
    let (mut lo, mut hi) = ([cells[0].i, cells[0].j], [cells[0].i, cells[0].j]);
    for c in &cells {
        lo = [lo[0].min(c.i), lo[1].min(c.j)];
        hi = [hi[0].max(c.i), hi[1].max(c.j)];
    }
    Some(crate::lots::placed(
        world,
        Footprint::new(cell.lattice, l, lo, hi, facing),
    ))
}

/// The buildings standing on the lot `facility` would take, in id order.
pub fn in_the_way(world: &World, facility: Facility, cell: CellRef, facing: Facing) -> Vec<BuildingId> {
    let mut out: Vec<BuildingId> = cells_of(facility, cell, facing)
        .into_iter()
        .filter_map(|c| world.zoning.cell(c).and_then(|x| x.building))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// How far from the pointer the middle of a lot [`snap`] gives may lie.
pub(crate) fn snap_reach(facility: Facility) -> f32 {
    let [w, d] = facility.spec().size;
    16.0 + 8.0 * w.max(d) as f32
}

/// Where the placing tool puts `facility` for the pointer at `pos`: the lot
/// (front cell and facing) whose middle is nearest `pos` among the front
/// rows of the roads within reach. `turn` picks another road side or corner
/// facing (the tool's rotate key), in order of distance. `None` with no road
/// side within reach.
pub fn snap(world: &World, facility: Facility, pos: [f32; 2], turn: u8) -> Option<(CellRef, Facing)> {
    let [w, d] = facility.spec().size;
    let reach = snap_reach(facility);
    let quad = [
        [pos[0] - reach, pos[1] - reach],
        [pos[0] + reach, pos[1] - reach],
        [pos[0] + reach, pos[1] + reach],
        [pos[0] - reach, pos[1] + reach],
    ];
    // Per lattice and facing: the nearest lot.
    let mut best: std::collections::BTreeMap<(u16, u8), (f32, CellRef)> = Default::default();
    for c in crate::zoning::cells_in_quad(world, &quad) {
        let Some(x) = world.zoning.cell(c) else { continue };
        if !x.usable() || x.fronts == 0 {
            continue;
        }
        let Some(l) = world.zoning.lattice(c.lattice) else {
            continue;
        };
        for f in Facing::ALL {
            if !x.fronts_on(f) {
                continue;
            }
            // The lot's middle: half its width along, half its depth back.
            let right = sideways(f)[1];
            let (ri, rj) = right.offset();
            let (bi, bj) = opposite(f).offset();
            let along = (-((w as i32 - 1) / 2)) as f32 + (w as f32 - 1.0) * 0.5;
            let back = (d as f32 - 1.0) * 0.5;
            let mid = l.world_at(
                c.i as f32 + 0.5 + ri as f32 * along + bi as f32 * back,
                c.j as f32 + 0.5 + rj as f32 * along + bj as f32 * back,
            );
            let dist = crate::geom::dist(mid, pos);
            let key = (c.lattice.0, f as u8);
            if best.get(&key).is_none_or(|b| (dist, c) < (b.0, b.1)) {
                best.insert(key, (dist, c));
            }
        }
    }
    let mut options: Vec<(f32, CellRef, Facing)> = best
        .into_iter()
        .map(|((_, f), (d, c))| (d, c, Facing::ALL[f as usize]))
        .filter(|o| o.0 <= reach)
        .collect();
    options.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    // Only sides about as near as the nearest (a lot across the street is
    // another choice, a far one is not).
    let near = options.first()?.0 + 8.0 * d as f32;
    options.retain(|o| o.0 <= near);
    let o = options[turn as usize % options.len()];
    Some((o.1, o.2))
}

/// `Command::Place`: checked.
pub(crate) fn plan_place(
    world: &World,
    facility: Facility,
    cell: CellRef,
    facing: Facing,
) -> Result<Plot, crate::CommandError> {
    let p = plot(world, facility, cell, facing).map_err(crate::CommandError::CannotPlace)?;
    crate::command::afford(world, facility.spec().price)?;
    Ok(p)
}

/// Put the building on its plot and pay for it.
pub(crate) fn place(world: &mut World, plot: &Plot) -> BuildingId {
    let spec = plot.facility.spec();
    // (A seed from where and when, not the random stream: the planner's
    // scratch copy gives the same building.)
    let seed = crate::people::hash(
        (plot.cell.i as u64) << 40
            ^ (plot.cell.j as u64 & 0xff_ffff) << 16
            ^ (plot.cell.lattice.0 as u64) << 4
            ^ plot.facility.index() as u64
            ^ world.time.tick.rotate_left(29),
    ) as u32;
    let b = Building {
        zone: Zone::Square,
        footprint: plot.footprint,
        level: 1,
        uses: super::staff_uses(Placed::new(plot.facility)),
        facing: plot.facing,
        seed,
        created_tick: world.time.tick,
        form: crate::Form::Detached,
        placed: Some(Placed::new(plot.facility)),
    };
    let id = world.buildings.insert(b);
    world.cache.buildings_ix.touch(crate::idmap::key_index(id));
    world.growth.meta.insert(id, BuildingMeta::default());
    world.versions.buildings += 1;
    crate::changes::note(
        world,
        crate::changes::Kind::Buildings,
        crate::changes::footprint_area(&plot.footprint),
    );
    crate::lots::claim(world, plot.cells.iter().copied(), Some(id));
    crate::lots::refresh_around(world, &[plot.footprint]);
    world.economy.money -= spec.price;
    id
}

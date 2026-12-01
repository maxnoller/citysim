//! Zoning that follows the roads: 8 m cells in rectangular *blocks* along
//! each side of every road segment, on *lattices* that roads share where
//! they line up.
//!
//! # Model
//!
//! * A [`Lattice`] is an infinite grid of `CELL_SIZE` cells with an origin
//!   (the corner of cell `(0, 0)`) and a unit direction `u` of its `+i`
//!   axis; `+j` runs along `v = (-u.y, u.x)`. Lattice 0
//!   ([`LatticeId::WORLD`]) is the map's own grid: its cell `(i, j)` is
//!   [`crate::Cell`] `(i, j)`.
//! * A [`Block`] belongs to one side of one road segment: a rectangle of
//!   cells of one lattice whose front row runs along the kerb
//!   (`balance::BLOCK_DEPTH` cells deep). A straight segment has one block
//!   per side; a curved one a strip lattice per side bent along the kerb
//!   ([`Strip`], `blocks/strip.rs`). Land enclosed by straight roads shares
//!   one grid fitted between its kerbs (`faces`).
//! * Blocks of different roads whose lattices coincide (parallel or
//!   perpendicular within `LATTICE_ANGLE_TOL_DEG`, offset a whole number of
//!   cells within `LATTICE_OFFSET_TOL`) use the same lattice and *share*
//!   cells: a right-angle grid city is one lattice, its corner cells front
//!   either road. Where blocks of different lattices overlap, the cell
//!   fewer rows from its own road keeps the land, then the older road's
//!   (lower `RoadSegment::serial`); the other overlapping cells are blocked. Cells under roads or
//!   under another lattice's buildings are blocked.
//! * A [`ZoneCell`] holds the zone and the building on it. It stays when
//!   its blocks go away while it holds a zone or a building (it is then
//!   not `covered`: not zoneable and not drawn as zoned land), so zoning
//!   survives road edits; new cells take the zone of an uncovered cell of
//!   another lattice at the same place.
//!
//! Lots and buildings live in one lattice: see `growth` and
//! [`crate::Footprint`].
//!
//! Renderers key on `world.versions.grid` (any cell or block changed).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::curve::{right_of, unit};
use crate::geom::{self, Cell};
use crate::roads::{NodeId, SegmentId};
use crate::{BuildingId, CELL_SIZE, Facing, World};

mod check;
mod frontage;
mod query;
mod shape;
mod strip;
pub(crate) use check::*;
pub use frontage::*;
pub use query::*;
pub use shape::*;
pub use strip::*;

/// Zone type of a cell: the palette of a European town, five zones the
/// player paints. `Houses` is low-density housing (detached and
/// semi-detached houses with gardens; it stays so however full it gets),
/// `Residential` town housing (terraces, then perimeter-block rows of flats,
/// built to the pavement), `Mixed` the town centre (shops, cafés and
/// offices on the ground floor, flats above), `Commercial` shops and
/// offices, `Industrial` workshops and industry. Variants are only ever
/// appended. In the save's body `Mixed` and `Houses` are written as
/// `Residential` (an older build reads them as housing); the extension
/// block keeps which cells and buildings they are. The single housing zone
/// of older saves is town housing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "ZoneBody", into = "ZoneBody")]
pub enum Zone {
    Residential,
    Commercial,
    Industrial,
    Mixed,
    /// Low-density housing: detached and semi-detached houses.
    Houses,
    /// A square: a paved public place; nothing grows on it, shops and cafés
    /// facing it draw more customers.
    Square,
}

impl Zone {
    pub const ALL: [Zone; 6] = [
        Zone::Residential,
        Zone::Commercial,
        Zone::Industrial,
        Zone::Mixed,
        Zone::Houses,
        Zone::Square,
    ];
    /// The zones buildings grow on.
    pub const GROWING: [Zone; 5] = [
        Zone::Residential,
        Zone::Commercial,
        Zone::Industrial,
        Zone::Mixed,
        Zone::Houses,
    ];

    /// Housing of either density.
    pub fn housing(self) -> bool {
        matches!(self, Zone::Residential | Zone::Houses)
    }
    /// The three zones of the first saves (residential, commercial,
    /// industrial apart).
    pub const APART: [Zone; 3] = [Zone::Residential, Zone::Commercial, Zone::Industrial];
}

/// A zone as the save's body stores it (the variants of every format).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ZoneBody {
    Residential,
    Commercial,
    Industrial,
}

impl From<ZoneBody> for Zone {
    fn from(z: ZoneBody) -> Zone {
        match z {
            ZoneBody::Residential => Zone::Residential,
            ZoneBody::Commercial => Zone::Commercial,
            ZoneBody::Industrial => Zone::Industrial,
        }
    }
}

impl From<Zone> for ZoneBody {
    fn from(z: Zone) -> ZoneBody {
        match z {
            Zone::Residential | Zone::Mixed | Zone::Houses | Zone::Square => ZoneBody::Residential,
            Zone::Commercial => ZoneBody::Commercial,
            Zone::Industrial => ZoneBody::Industrial,
        }
    }
}

/// Index into `Zoning::lattices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct LatticeId(pub u16);

impl LatticeId {
    /// The map's own grid (cell `(i, j)` is `Cell (i, j)`).
    pub const WORLD: LatticeId = LatticeId(0);
}

/// One zone cell: lattice and integer cell coordinates in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellRef {
    pub lattice: LatticeId,
    pub i: i32,
    pub j: i32,
}

impl CellRef {
    pub const fn new(lattice: LatticeId, i: i32, j: i32) -> CellRef {
        CellRef { lattice, i, j }
    }

    /// The world-grid cell `c` (lattice 0).
    pub const fn world(c: Cell) -> CellRef {
        CellRef::new(LatticeId::WORLD, c.x, c.y)
    }

    /// The neighbour one cell towards `f` (lattice axes: `PlusX` = `+i`,
    /// `PlusY` = `+j`).
    pub fn step(self, f: Facing) -> CellRef {
        let (di, dj) = f.offset();
        CellRef::new(self.lattice, self.i + di, self.j + dj)
    }

    pub fn offset(self, di: i32, dj: i32) -> CellRef {
        CellRef::new(self.lattice, self.i + di, self.j + dj)
    }
}

/// A grid of cells: either an infinite straight grid at some position and
/// angle, or a [`Strip`] bent along a curved kerb.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lattice {
    /// Corner of cell `(0, 0)`, sim metres (a strip: its first kerb point).
    pub origin: [f32; 2],
    /// Unit direction of `+i`. `+j` is [`Lattice::v`]. A strip's direction
    /// changes along it: use [`Lattice::axes_at`] / [`Lattice::dir_at`].
    pub u: [f32; 2],
    /// Cells that exist (covered by a block, or holding a zone or
    /// building), by `(i, j)`.
    pub cells: BTreeMap<(i32, i32), ZoneCell>,
    /// The bent form (saved in the save file's extension block).
    #[serde(skip)]
    pub strip: Option<Strip>,
}

impl Lattice {
    pub fn new(origin: [f32; 2], u: [f32; 2]) -> Lattice {
        Lattice {
            origin,
            u,
            cells: BTreeMap::new(),
            strip: None,
        }
    }

    /// A lattice bent along a kerb (see [`Strip`]).
    pub fn bent(strip: Strip) -> Lattice {
        let (o0, _) = strip.frames[0];
        let u = unit(geom::sub(strip.frames[1].0, o0));
        Lattice {
            origin: o0,
            u,
            cells: BTreeMap::new(),
            strip: Some(strip),
        }
    }

    /// Is this a strip bent along a curve?
    pub fn is_strip(&self) -> bool {
        self.strip.is_some()
    }

    /// Directions of `+i` and `+j` at lattice coordinate `x` (the same
    /// everywhere on a straight lattice).
    pub fn axes_at(&self, x: f32) -> ([f32; 2], [f32; 2]) {
        match &self.strip {
            Some(s) => s.axes(x),
            None => (self.u, self.v()),
        }
    }

    /// World direction of a lattice-relative facing at lattice coordinate
    /// `x`.
    pub fn dir_at(&self, x: f32, f: Facing) -> [f32; 2] {
        let (di, dj) = f.offset();
        let (u, v) = self.axes_at(x);
        [u[0] * di as f32 + v[0] * dj as f32, u[1] * di as f32 + v[1] * dj as f32]
    }

    /// The map's grid.
    pub fn world() -> Lattice {
        Lattice::new([0.0, 0.0], [1.0, 0.0])
    }

    /// Unit direction of `+j`.
    pub fn v(&self) -> [f32; 2] {
        right_of(self.u)
    }

    /// Angle of `+i`, radians (`atan2` in sim axes).
    pub fn angle(&self) -> f32 {
        libm::atan2f(self.u[1], self.u[0])
    }

    /// World direction of a lattice-relative facing (a strip: along its
    /// first column; see [`Lattice::dir_at`]).
    pub fn dir(&self, f: Facing) -> [f32; 2] {
        let (di, dj) = f.offset();
        let v = self.v();
        [
            self.u[0] * di as f32 + v[0] * dj as f32,
            self.u[1] * di as f32 + v[1] * dj as f32,
        ]
    }

    /// Lattice coordinates (in cells, fractional) of a world point. Far
    /// from a strip (beyond any cell it can hold) the answer is a point no
    /// cell is at.
    pub fn local(&self, p: [f32; 2]) -> [f32; 2] {
        if let Some(s) = &self.strip {
            return s.local(p).unwrap_or([-1.0e7, -1.0e7]);
        }
        let d = geom::sub(p, self.origin);
        [geom::dot(d, self.u) / CELL_SIZE, geom::dot(d, self.v()) / CELL_SIZE]
    }

    /// World point at lattice coordinates (in cells).
    pub fn world_at(&self, x: f32, y: f32) -> [f32; 2] {
        if let Some(s) = &self.strip {
            return s.at(x, y);
        }
        let v = self.v();
        [
            self.origin[0] + (self.u[0] * x + v[0] * y) * CELL_SIZE,
            self.origin[1] + (self.u[1] * x + v[1] * y) * CELL_SIZE,
        ]
    }

    /// The cell containing a world point.
    pub fn cell_of(&self, p: [f32; 2]) -> (i32, i32) {
        let l = self.local(p);
        (libm::floorf(l[0]) as i32, libm::floorf(l[1]) as i32)
    }

    /// Centre of cell `(i, j)`.
    pub fn cell_center(&self, i: i32, j: i32) -> [f32; 2] {
        self.world_at(i as f32 + 0.5, j as f32 + 0.5)
    }

    /// Corners of cell `(i, j)`, counter-clockwise in lattice axes:
    /// `(i, j)`, `(i+1, j)`, `(i+1, j+1)`, `(i, j+1)`.
    pub fn cell_corners(&self, i: i32, j: i32) -> [[f32; 2]; 4] {
        let (x, y) = (i as f32, j as f32);
        [
            self.world_at(x, y),
            self.world_at(x + 1.0, y),
            self.world_at(x + 1.0, y + 1.0),
            self.world_at(x, y + 1.0),
        ]
    }
}

/// Why a cell of a block cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Blocked {
    /// A road runs over it.
    Road,
    /// It overlaps a cell of another lattice that keeps the land: one
    /// fewer rows from its own road, or as near and of an older road.
    Contested,
    /// It overlaps a building standing in another lattice.
    Building,
}

/// State of one zone cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ZoneCell {
    pub zone: Option<Zone>,
    pub building: Option<BuildingId>,
    /// Inside at least one block.
    pub covered: bool,
    /// Set when the cell cannot be used (only meaningful while `covered`).
    pub blocked: Option<Blocked>,
    /// Bit `1 << (facing as u8)` for each lattice side with a road right in
    /// front (the cell is in the front row of a block on that side). Corner
    /// cells of a shared lattice front two roads.
    pub fronts: u8,
}

impl ZoneCell {
    /// Usable zone land: covered, not blocked.
    pub fn usable(&self) -> bool {
        self.covered && self.blocked.is_none()
    }

    /// Usable and empty (no building).
    pub fn free(&self) -> bool {
        self.usable() && self.building.is_none()
    }

    /// Is there a road in front on side `f`?
    pub fn fronts_on(&self, f: Facing) -> bool {
        self.fronts & facing_bit(f) != 0
    }
}

/// Bit of a facing in `ZoneCell::fronts`.
pub fn facing_bit(f: Facing) -> u8 {
    1 << (f as u8)
}

/// Side of a road segment, seen travelling from its `a` node to `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

/// A rectangle of cells along one side of a road segment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub segment: SegmentId,
    pub side: Side,
    pub lattice: LatticeId,
    /// Inclusive cell rectangle in the lattice.
    pub min: [i32; 2],
    pub max: [i32; 2],
    /// Lattice side of the block that faces the road.
    pub front: Facing,
    /// Overlap priority: lower wins (`(segment serial, index along the
    /// segment)`).
    pub priority: (u64, u32),
}

impl Block {
    pub fn contains(&self, c: CellRef) -> bool {
        c.lattice == self.lattice
            && (self.min[0]..=self.max[0]).contains(&c.i)
            && (self.min[1]..=self.max[1]).contains(&c.j)
    }

    /// All cells, row by row.
    pub fn cells(&self) -> impl Iterator<Item = CellRef> + '_ {
        (self.min[1]..=self.max[1])
            .flat_map(move |j| (self.min[0]..=self.max[0]).map(move |i| CellRef::new(self.lattice, i, j)))
    }

    /// Is `c` in the row along the road?
    pub fn in_front_row(&self, c: CellRef) -> bool {
        self.contains(c)
            && match self.front {
                Facing::PlusX => c.i == self.max[0],
                Facing::MinusX => c.i == self.min[0],
                Facing::PlusY => c.j == self.max[1],
                Facing::MinusY => c.j == self.min[1],
            }
    }

    /// Cells counted from the road (0 = front row).
    pub fn depth_of(&self, c: CellRef) -> i32 {
        match self.front {
            Facing::PlusX => self.max[0] - c.i,
            Facing::MinusX => c.i - self.min[0],
            Facing::PlusY => self.max[1] - c.j,
            Facing::MinusY => c.j - self.min[1],
        }
    }
}

/// All blocks, lattices and cells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zoning {
    /// By `LatticeId`; `None` for a freed slot (reused lowest first).
    /// Slot 0 is always the world grid.
    pub lattices: Vec<Option<Lattice>>,
    /// Every block, sorted by segment, side, then position along it.
    pub blocks: Vec<Block>,
    /// The centre line and serial each segment's blocks were made for.
    pub(crate) built_for: BTreeMap<SegmentId, (crate::Curve, u64)>,
    /// `versions.roads` the blocks were made for.
    pub(crate) roads_version: u64,
    /// Bumped whenever any cell's zone changes (not when buildings come
    /// and go): growth's candidate lists follow it.
    pub(crate) zones_version: u64,
    /// Strips that grid a whole block of land enclosed by straight roads
    /// (see `faces`; saved in extension block 18, found from the blocks
    /// when loading an older save).
    #[serde(skip)]
    pub(crate) face_lattices: BTreeSet<LatticeId>,
    /// How the bands of one block's grid join (saved like
    /// `face_lattices`).
    #[serde(skip)]
    pub(crate) band_links: BTreeMap<LatticeId, BandLink>,
    /// Lattices by where their cells can be (`spatial::lattices`; derived,
    /// cleared wherever a lattice is made or gains a cell).
    #[serde(skip)]
    pub(crate) index: crate::spatial::Quiet,
}

/// Where one band of a block's grid meets the next: an L-shaped block's
/// grid is two bands of rows, the second starting where the first ends,
/// column for column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BandLink {
    /// The band before (its last row meets this band's row 0).
    pub prev: Option<LatticeId>,
    /// The band after (its row 0 meets this band's last row).
    pub next: Option<LatticeId>,
    /// Rows of this band.
    pub rows: i32,
}

impl Default for Zoning {
    fn default() -> Self {
        Zoning {
            lattices: vec![Some(Lattice::world())],
            blocks: Vec::new(),
            built_for: BTreeMap::new(),
            roads_version: 0,
            zones_version: 0,
            face_lattices: BTreeSet::new(),
            band_links: BTreeMap::new(),
            index: Default::default(),
        }
    }
}

impl Zoning {
    /// Is this lattice the grid of a whole block of land enclosed by
    /// straight roads (one strip per band of rows between two of its
    /// kerbs; see `faces`)? Its columns run from kerb to kerb across the
    /// block, its rows are stretched or squeezed to whole cells.
    pub fn is_block_grid(&self, id: LatticeId) -> bool {
        self.face_lattices.contains(&id)
    }

    /// The cell next to `c` towards `f` (lattice axes): the same
    /// lattice's neighbour, or across the boundary of two bands of one
    /// block's grid the cell of the next band (see [`BandLink`]).
    pub fn cell_across(&self, c: CellRef, f: Facing) -> CellRef {
        let n = c.step(f);
        if let Some(link) = self.band_links.get(&c.lattice) {
            if n.j < 0
                && let Some(p) = link.prev
                && let Some(pl) = self.band_links.get(&p)
            {
                return CellRef::new(p, n.i, pl.rows - 1);
            }
            if n.j >= link.rows
                && let Some(x) = link.next
            {
                return CellRef::new(x, n.i, 0);
            }
        }
        n
    }

    pub fn lattice(&self, id: LatticeId) -> Option<&Lattice> {
        self.lattices.get(id.0 as usize).and_then(|l| l.as_ref())
    }

    pub(crate) fn lattice_mut(&mut self, id: LatticeId) -> Option<&mut Lattice> {
        self.lattices.get_mut(id.0 as usize).and_then(|l| l.as_mut())
    }

    /// The world grid, then the other lattices that may have a cell at
    /// `pos`, by id: every lattice that has one is among them.
    pub(crate) fn lattices_at(&self, pos: [f32; 2]) -> impl Iterator<Item = (LatticeId, &Lattice)> + '_ {
        let mut ids = Vec::new();
        crate::spatial::lattices(self).query(pos, pos, &mut ids);
        let world = self.lattice(LatticeId::WORLD).map(|l| (LatticeId::WORLD, l));
        world.into_iter().chain(ids.into_iter().filter_map(move |k| {
            let id = LatticeId(k as u16);
            self.lattice(id).map(|l| (id, l))
        }))
    }

    /// Which parts of two zonings differ (for tests' failure messages).
    #[doc(hidden)]
    pub fn differences(&self, o: &Zoning) -> Vec<String> {
        let mut out = Vec::new();
        if self.lattices.len() != o.lattices.len() {
            out.push(format!("lattice slots {} / {}", self.lattices.len(), o.lattices.len()));
        }
        for (k, (a, b)) in self.lattices.iter().zip(&o.lattices).enumerate() {
            if a != b {
                let cell = match (a, b) {
                    (Some(a), Some(b)) => a
                        .cells
                        .iter()
                        .find(|(ij, x)| b.cells.get(ij) != Some(x))
                        .map(|(ij, x)| format!("{ij:?} {x:?} / {:?}", b.cells.get(ij))),
                    _ => None,
                };
                out.push(format!("lattice {k}: {cell:?}"));
            }
        }
        if self.blocks != o.blocks {
            out.push("blocks".into());
        }
        if self.built_for != o.built_for {
            out.push("built_for".into());
        }
        if (self.roads_version, self.zones_version) != (o.roads_version, o.zones_version) {
            out.push("versions".into());
        }
        if self.face_lattices != o.face_lattices {
            out.push(format!(
                "face lattices {:?} / {:?}",
                self.face_lattices, o.face_lattices
            ));
        }
        if self.band_links != o.band_links {
            out.push(format!("band links {:?} / {:?}", self.band_links, o.band_links));
        }
        out.truncate(8);
        out
    }

    /// Live lattices with their ids.
    pub fn lattices(&self) -> impl Iterator<Item = (LatticeId, &Lattice)> + '_ {
        self.lattices
            .iter()
            .enumerate()
            .filter_map(|(k, l)| l.as_ref().map(|l| (LatticeId(k as u16), l)))
    }

    pub fn cell(&self, c: CellRef) -> Option<&ZoneCell> {
        self.lattice(c.lattice)?.cells.get(&(c.i, c.j))
    }

    pub(crate) fn cell_mut(&mut self, c: CellRef) -> Option<&mut ZoneCell> {
        self.lattice_mut(c.lattice)?.cells.get_mut(&(c.i, c.j))
    }

    /// Every existing cell, lattice by lattice, `(i, j)` order within one.
    pub fn cells(&self) -> impl Iterator<Item = (CellRef, &ZoneCell)> + '_ {
        self.lattices()
            .flat_map(|(id, l)| l.cells.iter().map(move |(&(i, j), c)| (CellRef::new(id, i, j), c)))
    }

    /// Centre of a cell (it need not exist).
    pub fn cell_center(&self, c: CellRef) -> Option<[f32; 2]> {
        Some(self.lattice(c.lattice)?.cell_center(c.i, c.j))
    }

    /// Corners of a cell (see [`Lattice::cell_corners`]).
    pub fn cell_corners(&self, c: CellRef) -> Option<[[f32; 2]; 4]> {
        Some(self.lattice(c.lattice)?.cell_corners(c.i, c.j))
    }

    /// The cell under a world position: a usable one if any lattice has
    /// one there, else any existing cell; lower lattice ids first.
    pub fn cell_at(&self, pos: [f32; 2]) -> Option<CellRef> {
        let r = self.cell_at_in(pos, self.lattices_at(pos));
        debug_assert_eq!(r, self.cell_at_in(pos, self.lattices()), "lattice index at {pos:?}");
        r
    }

    fn cell_at_in<'a>(
        &'a self,
        pos: [f32; 2],
        lattices: impl Iterator<Item = (LatticeId, &'a Lattice)>,
    ) -> Option<CellRef> {
        let mut fallback = None;
        for (id, l) in lattices {
            let (i, j) = l.cell_of(pos);
            if let Some(c) = l.cells.get(&(i, j)) {
                let r = CellRef::new(id, i, j);
                if c.usable() {
                    return Some(r);
                }
                fallback = fallback.or(Some(r));
            }
        }
        fallback
    }

    /// Blocks of one segment (both sides).
    pub fn blocks_of(&self, s: SegmentId) -> impl Iterator<Item = &Block> + '_ {
        self.blocks.iter().filter(move |b| b.segment == s)
    }

    /// [`Zoning::blocks_of`] found by halving, for when the blocks are in
    /// segment order (as they are between edits; not while `blocks::sync`
    /// lays new ones).
    pub(crate) fn blocks_of_sorted(&self, s: SegmentId) -> &[Block] {
        let a = self.blocks.partition_point(|b| b.segment < s);
        let e = a + self.blocks[a..].partition_point(|b| b.segment <= s);
        &self.blocks[a..e]
    }

    /// Outline of a block in world metres: along its `min[1]` edge from
    /// `min[0]` to `max[0] + 1`, then back along its far edge (4 corners on
    /// a straight lattice, every column boundary on a strip).
    pub fn block_outline(&self, b: &Block) -> Option<Vec<[f32; 2]>> {
        self.rect_outline(b.lattice, b.min, b.max)
    }

    /// Outline of the cell rectangle `min..=max` of a lattice (see
    /// [`Zoning::block_outline`]).
    pub fn rect_outline(&self, lattice: LatticeId, min: [i32; 2], max: [i32; 2]) -> Option<Vec<[f32; 2]>> {
        let l = self.lattice(lattice)?;
        let (y0, y1) = (min[1] as f32, (max[1] + 1) as f32);
        let xs: Vec<f32> = if l.is_strip() {
            (min[0]..=max[0] + 1).map(|x| x as f32).collect()
        } else {
            vec![min[0] as f32, (max[0] + 1) as f32]
        };
        let mut out: Vec<[f32; 2]> = xs.iter().map(|&x| l.world_at(x, y0)).collect();
        out.extend(xs.iter().rev().map(|&x| l.world_at(x, y1)));
        Some(out)
    }

    /// The quadrilateral a building's lot covers (its cell rectangle's four
    /// corners; on a strip the lot narrows or widens with the bend).
    /// Front-left, front-right, back-right, back-left seen from the road.
    pub fn lot_quad(&self, fp: &crate::Footprint) -> Option<[[f32; 2]; 4]> {
        let l = self.lattice(fp.lattice)?;
        let (x0, y0, x1, y1) = (
            fp.min[0] as f32,
            fp.min[1] as f32,
            (fp.max[0] + 1) as f32,
            (fp.max[1] + 1) as f32,
        );
        let c = [
            l.world_at(x0, y0),
            l.world_at(x1, y0),
            l.world_at(x1, y1),
            l.world_at(x0, y1),
        ];
        // Order the corners by the front direction.
        let f = [libm::cosf(fp.rotation), libm::sinf(fp.rotation)];
        let r = [-f[1], f[0]];
        let ctr = [(c[0][0] + c[2][0]) * 0.5, (c[0][1] + c[2][1]) * 0.5];
        let key = |p: [f32; 2]| {
            let d = geom::sub(p, ctr);
            (geom::dot(d, f) > 0.0, geom::dot(d, r) > 0.0)
        };
        let pick = |front: bool, right: bool| c.iter().copied().find(|p| key(*p) == (front, right)).unwrap_or(ctr);
        Some([
            pick(true, false),
            pick(true, true),
            pick(false, true),
            pick(false, false),
        ])
    }

    /// World corners of a block (same order as cell corners; on a strip
    /// only its four corners: see [`Zoning::block_outline`]).
    pub fn block_corners(&self, b: &Block) -> Option<[[f32; 2]; 4]> {
        let l = self.lattice(b.lattice)?;
        let (x0, y0, x1, y1) = (
            b.min[0] as f32,
            b.min[1] as f32,
            (b.max[0] + 1) as f32,
            (b.max[1] + 1) as f32,
        );
        Some([
            l.world_at(x0, y0),
            l.world_at(x1, y0),
            l.world_at(x1, y1),
            l.world_at(x0, y1),
        ])
    }
}

// ------------------------------------------------------------- invariants ----

/// After loading an older save: zones and buildings of its world grid move
/// onto the blocks of their roads (the world lattice; a zoned cell no block
/// covers stays as an uncovered cell, so zoning survives).
pub(crate) fn adopt_grid(world: &mut World, zones: &[(Cell, Zone)]) {
    world.zoning = Zoning::default();
    // (Nothing stands under a road in a sound save; a damaged one's buildings
    // there go, as any building under a road does.)
    let doomed = crate::blocks::sync(world);
    if !doomed.is_empty() {
        crate::growth::remove_buildings(world, &doomed);
    }
    for &(c, zone) in zones {
        let l = world.zoning.lattice_mut(LatticeId::WORLD).expect("world lattice");
        let e = l.cells.entry((c.x, c.y)).or_default();
        if e.blocked != Some(Blocked::Road) {
            e.zone = Some(zone);
        }
    }
    let ids: Vec<BuildingId> = world.buildings.keys().collect();
    for id in ids {
        let cells: Vec<CellRef> = world.buildings[id].footprint.cells().collect();
        crate::lots::claim(world, cells.into_iter(), Some(id));
    }
    // Other lattices (diagonal roads) give way to the buildings.
    if world.zoning.lattices().nth(1).is_some() {
        let doomed = crate::blocks::refresh_boxes(world, &[([0.0, 0.0], [world.map.size_m(), world.map.size_m()])]);
        if !doomed.is_empty() {
            crate::growth::remove_buildings(world, &doomed);
        }
    }
    world.zoning.zones_version += 1;
    world.versions.grid += 1;
}

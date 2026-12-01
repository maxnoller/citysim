//! Buildings grown on zoned land.
//!
//! A building stands on a rectangle of cells of one zoning lattice
//! ([`Footprint`]): its centre in metres, its rotation, its size in cells
//! and the cells it occupies. Its front faces the road it was grown for.

use serde::{Deserialize, Serialize};
use slotmap::new_key_type;

use crate::zoning::{CellRef, Lattice, LatticeId};
use crate::{CELL_SIZE, CellRect, Zone};

new_key_type! {
    /// Stable id of a [`Building`].
    pub struct BuildingId;
}

/// What one part of a building is for. A building holds one or more uses
/// ([`Uses`]), each with its own capacity and occupancy; the rules ask a
/// building what it has (homes, a shop floor, offices, a workshop), never
/// what kind of building it is. Variants are only ever appended (saves
/// store the index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum Use {
    /// Flats or houses: `capacity` residents.
    #[default]
    Homes,
    /// Shops, cafés and restaurants: jobs, customers (shopping, nights
    /// out, lunch), goods on the shelves delivered by truck.
    Shops,
    /// Offices: jobs only.
    Offices,
    /// Workshops and factories: jobs, the goods shops sell, exports.
    Industry,
    /// The city's own staff in a building the player placed (a power
    /// station, a fire station, a clinic): jobs that pay no business tax.
    /// (Saves keep it in the extension block only.)
    Public,
}

impl Use {
    pub const ALL: [Use; 5] = [Use::Homes, Use::Shops, Use::Offices, Use::Industry, Use::Public];

    /// Is this use a workplace (its capacity counts jobs)?
    pub fn is_work(self) -> bool {
        self != Use::Homes
    }

    /// Do customers come here (shopping, leisure, lunch)?
    pub fn serves_customers(self) -> bool {
        self == Use::Shops
    }

    /// Does this use make the goods shops sell (and export)?
    pub fn makes_goods(self) -> bool {
        self == Use::Industry
    }

    /// The tax line its jobs pay into: commercial (shops, offices) or
    /// industrial. `None` for homes (residents pay from their wages).
    pub fn business(self) -> Option<Business> {
        match self {
            Use::Homes | Use::Public => None,
            Use::Shops | Use::Offices => Some(Business::Commercial),
            Use::Industry => Some(Business::Industrial),
        }
    }

    /// Stable index (`Use::ALL` order).
    pub fn index(self) -> usize {
        self as usize
    }
}

/// How a building stands on its lot and meets its neighbours. Chosen when
/// it grows (`growth`), from its zone, level and surroundings; it sets the
/// homes per metre of street and how it is drawn. Variants are only ever
/// appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum Form {
    /// Free-standing with garden all round (the edge of town; at the top
    /// level a block of flats standing in green space).
    #[default]
    Detached,
    /// One of a pair joined on one side, at the edge of town.
    Semi,
    /// A terraced house: the full width of its narrow lot, at the front,
    /// joined to its neighbours, the garden behind.
    Terrace,
    /// A row building of a perimeter block: four or five storeys at the
    /// front of its lot, joined to its neighbours, the courtyard behind.
    Row,
    /// A row building on a corner lot, turning the corner (fronts on both
    /// roads).
    Corner,
}

impl Form {
    pub const ALL: [Form; 5] = [Form::Detached, Form::Semi, Form::Terrace, Form::Row, Form::Corner];

    /// The form a building of `zone` at `level` has when nothing says
    /// otherwise.
    pub fn default_for(zone: Zone, level: u8) -> Form {
        default_form(zone, level)
    }

    /// Joined to its neighbours at the front of its lot (narrow frontage:
    /// its lot is never widened).
    pub fn joined(self) -> bool {
        matches!(self, Form::Terrace | Form::Row | Form::Corner)
    }

    /// Stable index (declaration order).
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The form a building of `zone` at `level` has when nothing says
/// otherwise (buildings from saves before forms: their housing is town
/// housing, terraces and rows of flats).
pub fn default_form(zone: Zone, level: u8) -> Form {
    match (zone, level) {
        (Zone::Residential, 0..=2) => Form::Terrace,
        (Zone::Residential, _) => Form::Row,
        (Zone::Commercial | Zone::Mixed, _) => Form::Row,
        (Zone::Industrial | Zone::Houses | Zone::Square, _) => Form::Detached,
    }
}

/// The two business tax lines (`economy::Budget::commercial_tax` and
/// `industrial_tax`) and the two kinds of job demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Business {
    Commercial,
    Industrial,
}

/// One use of a building: how many it holds and how many are there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UseSlot {
    pub kind: Use,
    /// Residents (homes) or job places (workplaces).
    pub capacity: u32,
    /// Residents or workers there now.
    pub occupied: u32,
}

impl UseSlot {
    pub fn new(kind: Use, capacity: u32) -> UseSlot {
        UseSlot {
            kind,
            capacity,
            occupied: 0,
        }
    }

    /// Places still free.
    pub fn free(&self) -> u32 {
        self.capacity.saturating_sub(self.occupied)
    }
}

/// Most uses one building holds (a shop floor, offices, flats).
pub const MAX_USES: usize = 3;

/// The uses of a building, from the street up (the ground floor's first):
/// at most [`MAX_USES`], each use at most once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Uses {
    slots: [UseSlot; MAX_USES],
    len: u8,
}

impl Uses {
    /// A building of one use.
    pub fn one(kind: Use, capacity: u32) -> Uses {
        Uses::of(&[UseSlot::new(kind, capacity)])
    }

    /// Uses from the street up. Extra slots beyond [`MAX_USES`] and repeated
    /// uses are dropped.
    pub fn of(slots: &[UseSlot]) -> Uses {
        let mut u = Uses::default();
        for &s in slots {
            if (u.len as usize) < MAX_USES && !u.has(s.kind) {
                u.slots[u.len as usize] = s;
                u.len += 1;
            }
        }
        u
    }

    pub fn iter(&self) -> impl Iterator<Item = &UseSlot> + '_ {
        self.slots[..self.len()].iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut UseSlot> + '_ {
        let n = self.len();
        self.slots[..n].iter_mut()
    }

    pub fn len(&self) -> usize {
        // (A damaged save's count is held to the slots there are.)
        (self.len as usize).min(MAX_USES)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn has(&self, kind: Use) -> bool {
        self.iter().any(|s| s.kind == kind)
    }

    pub fn get(&self, kind: Use) -> Option<&UseSlot> {
        self.iter().find(|s| s.kind == kind)
    }

    pub fn get_mut(&mut self, kind: Use) -> Option<&mut UseSlot> {
        self.iter_mut().find(|s| s.kind == kind)
    }

    /// The ground floor's use.
    pub fn first(&self) -> Option<&UseSlot> {
        self.iter().next()
    }

    /// Capacity of `kind` (0 without it).
    pub fn capacity(&self, kind: Use) -> u32 {
        self.get(kind).map_or(0, |s| s.capacity)
    }

    /// Occupancy of `kind` (0 without it).
    pub fn occupied(&self, kind: Use) -> u32 {
        self.get(kind).map_or(0, |s| s.occupied)
    }

    /// Places for residents.
    pub fn homes(&self) -> u32 {
        self.capacity(Use::Homes)
    }

    /// Residents living here.
    pub fn residents(&self) -> u32 {
        self.occupied(Use::Homes)
    }

    /// The workplace uses, from the street up.
    pub fn work(&self) -> impl Iterator<Item = &UseSlot> + '_ {
        self.iter().filter(|s| s.kind.is_work())
    }

    /// Job places of every workplace use.
    pub fn jobs(&self) -> u32 {
        self.work().map(|s| s.capacity).sum()
    }

    /// Workers employed here, every workplace use.
    pub fn workers(&self) -> u32 {
        self.work().map(|s| s.occupied).sum()
    }

    /// Job places of the uses paying into `line`.
    pub fn jobs_in(&self, line: Business) -> u32 {
        self.work()
            .filter(|s| s.kind.business() == Some(line))
            .map(|s| s.capacity)
            .sum()
    }

    /// Workers of the uses paying into `line`.
    pub fn workers_in(&self, line: Business) -> u32 {
        self.work()
            .filter(|s| s.kind.business() == Some(line))
            .map(|s| s.occupied)
            .sum()
    }

    /// The first workplace use with a free place.
    pub fn vacancy(&self) -> Option<&UseSlot> {
        self.work().find(|s| s.occupied < s.capacity)
    }

    /// Everyone living or working here.
    pub fn occupants(&self) -> u32 {
        self.iter().map(|s| s.occupied).sum()
    }

    /// Nobody lives or works here.
    pub fn empty(&self) -> bool {
        self.occupants() == 0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "BuildingBody", into = "BuildingBody")]
pub struct Building {
    /// Zone the building was grown for (the land rule: a building stands
    /// on land of its zone). What it holds is in `uses`.
    pub zone: Zone,
    /// Where it stands: lattice cells, centre, rotation, size.
    pub footprint: Footprint,
    /// Density level, 1 = smallest. Renderer derives height from it.
    pub level: u8,
    /// What it holds, from the street up: homes, a shop floor, offices,
    /// a workshop, each with its own capacity and occupancy. (The save's
    /// body keeps the use of its zone as the building's capacity; the rest
    /// travels in the extension block.)
    pub uses: Uses,
    /// Which side of the footprint faces the road it is accessed from, in
    /// its lattice's axes (`PlusX` = the lattice's `+i`). The world angle of
    /// the front is `footprint.rotation`.
    pub facing: Facing,
    /// Stable random number for purely visual variation (model, colour...).
    pub seed: u32,
    /// `world.time.tick` when the building appeared (for grow-in animations).
    pub created_tick: u64,
    /// How it stands on its lot and meets its neighbours (saved in the
    /// extension block).
    pub form: Form,
    /// A building the player placed by hand (`services`): which one, and
    /// its funding. `None` for buildings grown on zoned land. (Saved in
    /// extension block 16.)
    pub placed: Option<crate::services::Placed>,
}

/// A building as the save's body stores it (the layout of every format
/// since 6): one kind, one capacity, one occupancy. A building of several
/// uses is written here with the use of its zone (its homes on residential
/// land) and all its uses in the extension block (`save`), so older builds
/// read it as a building of that one use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BuildingBody {
    pub kind: Zone,
    pub footprint: Footprint,
    pub level: u8,
    pub capacity: u32,
    pub occupied: u32,
    #[serde(default)]
    pub facing: Facing,
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub created_tick: u64,
}

/// The use a building of zone `z` has when the body alone describes it.
pub(crate) fn body_use(z: Zone) -> Use {
    match z {
        Zone::Residential | Zone::Mixed | Zone::Houses | Zone::Square => Use::Homes,
        Zone::Commercial => Use::Shops,
        Zone::Industrial => Use::Industry,
    }
}

impl From<BuildingBody> for Building {
    fn from(b: BuildingBody) -> Building {
        Building {
            zone: b.kind,
            footprint: b.footprint,
            level: b.level,
            uses: Uses::of(&[UseSlot {
                kind: body_use(b.kind),
                capacity: b.capacity,
                occupied: b.occupied,
            }]),
            facing: b.facing,
            seed: b.seed,
            created_tick: b.created_tick,
            form: default_form(b.kind, b.level),
            placed: None,
        }
    }
}

impl From<Building> for BuildingBody {
    fn from(b: Building) -> BuildingBody {
        // The use of its zone (the one an older build expects), else the
        // ground floor's.
        // (A placed building is empty in the body: its staff's places travel
        // in the extension blocks, and a reader without them drops it.)
        let first = if b.placed.is_some() {
            UseSlot::default()
        } else {
            b.uses
                .get(body_use(b.zone))
                .or(b.uses.first())
                .copied()
                .unwrap_or_default()
        };
        BuildingBody {
            kind: b.zone,
            footprint: b.footprint,
            level: b.level,
            capacity: first.capacity,
            occupied: first.occupied,
            facing: b.facing,
            seed: b.seed,
            created_tick: b.created_tick,
        }
    }
}

/// Is a building of zone `zone` and `form` a house, one household's home
/// (houses on land zoned for houses, terraced houses in town housing)?
pub fn one_household(zone: Zone, form: Form) -> bool {
    zone == Zone::Houses || (zone == Zone::Residential && form == Form::Terrace)
}

impl Building {
    /// Residents living here (0 without homes).
    pub fn residents(&self) -> u32 {
        self.uses.residents()
    }

    /// Places for residents (0 without homes).
    pub fn home_capacity(&self) -> u32 {
        self.uses.homes()
    }

    /// Is it a house, one household's home ([`one_household`])? Newcomers
    /// and movers take only an empty one; the household in it grows into its
    /// spare places.
    pub fn one_household(&self) -> bool {
        one_household(self.zone, self.form)
    }

    /// Does it have homes with room for `n` more residents?
    pub fn room_for(&self, n: u32) -> bool {
        self.uses.get(Use::Homes).is_some_and(|h| h.capacity >= h.occupied + n)
    }

    /// Does it have homes?
    pub fn has_homes(&self) -> bool {
        self.uses.has(Use::Homes)
    }

    /// Is any of it a workplace?
    pub fn has_jobs(&self) -> bool {
        self.uses.work().next().is_some()
    }

    /// Do customers come here (a shop floor)?
    pub fn has_customers(&self) -> bool {
        self.uses.has(Use::Shops)
    }

    /// Does it make goods (a workshop or factory)?
    pub fn makes_goods(&self) -> bool {
        self.uses.has(Use::Industry)
    }

    /// `n` residents move into its homes.
    pub(crate) fn enter_home(&mut self, n: u32) {
        if let Some(h) = self.uses.get_mut(Use::Homes) {
            h.occupied += n;
        }
    }

    /// `n` residents leave its homes.
    pub(crate) fn leave_home(&mut self, n: u32) {
        if let Some(h) = self.uses.get_mut(Use::Homes) {
            h.occupied = h.occupied.saturating_sub(n);
        }
    }

    /// The use `kind`, mutable.
    pub fn slot_mut(&mut self, kind: Use) -> Option<&mut UseSlot> {
        self.uses.get_mut(kind)
    }

    /// The uses this building has beyond what the save's body records
    /// (`None` when the body alone describes it).
    pub(crate) fn uses_beyond_body(&self) -> Option<Uses> {
        let body = Building::from(BuildingBody::from(self.clone()));
        (body.uses != self.uses).then_some(self.uses)
    }

    /// Size in cells `(width along the front, depth away from the road)`.
    pub fn size(&self) -> (i32, i32) {
        (self.footprint.size[0] as i32, self.footprint.size[1] as i32)
    }

    /// Does the building make way for a road drawn through its lot? A road
    /// that clears its way (`Command::Clearing`) takes such buildings down
    /// as the bulldozer would; any other building in the way refuses the
    /// road (`CommandError::BuildingInTheWay`). Every building grown by
    /// itself on zoned land gives way; buildings the player placed by hand
    /// (`placed`) do not.
    pub fn gives_way_to_roads(&self) -> bool {
        self.placed.is_none()
    }

    /// Placed by the player (a power station, a car park, ...)?
    pub fn is_placed(&self) -> bool {
        self.placed.is_some()
    }

    /// Centre in sim metres.
    pub fn center(&self) -> [f32; 2] {
        self.footprint.center
    }

    /// World direction the front faces, radians (`atan2` in sim axes).
    pub fn rotation(&self) -> f32 {
        self.footprint.rotation
    }

    /// Unit vector the front faces.
    pub fn front_dir(&self) -> [f32; 2] {
        [libm::cosf(self.footprint.rotation), libm::sinf(self.footprint.rotation)]
    }

    /// Corners in sim metres: front-left, front-right, back-right,
    /// back-left (left / right seen from inside looking out of the front).
    pub fn corners(&self) -> [[f32; 2]; 4] {
        self.footprint.corners()
    }

    /// The cells it stands on.
    pub fn cells(&self) -> impl Iterator<Item = CellRef> + '_ {
        self.footprint.cells()
    }
}

/// Where a building stands. All its cells are in one lattice.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub lattice: LatticeId,
    /// Inclusive cell rectangle in the lattice.
    pub min: [i32; 2],
    pub max: [i32; 2],
    /// Centre, sim metres.
    pub center: [f32; 2],
    /// Direction the front faces, radians (`atan2` in sim axes).
    pub rotation: f32,
    /// `[width along the front, depth]` in cells.
    pub size: [u8; 2],
}

impl Footprint {
    /// The footprint of cells `min..=max` of `lattice` (whose geometry is
    /// `l`) with its front towards `facing`.
    pub fn new(lattice: LatticeId, l: &Lattice, min: [i32; 2], max: [i32; 2], facing: Facing) -> Footprint {
        let cx = (min[0] + max[0] + 1) as f32 * 0.5;
        let center = l.world_at(cx, (min[1] + max[1] + 1) as f32 * 0.5);
        let d = l.dir_at(cx, facing);
        let (w, h) = ((max[0] - min[0] + 1) as u8, (max[1] - min[1] + 1) as u8);
        let size = match facing {
            Facing::PlusX | Facing::MinusX => [h, w],
            Facing::PlusY | Facing::MinusY => [w, h],
        };
        Footprint {
            lattice,
            min,
            max,
            center,
            rotation: libm::atan2f(d[1], d[0]),
            size,
        }
    }

    /// A footprint on the world grid (lattice 0).
    pub fn world(r: CellRect, facing: Facing) -> Footprint {
        Footprint::new(
            LatticeId::WORLD,
            &Lattice::world(),
            [r.min.x, r.min.y],
            [r.max.x, r.max.y],
            facing,
        )
    }

    /// The cell rectangle in lattice coordinates (a world-grid rectangle
    /// for lattice 0).
    pub fn rect(&self) -> CellRect {
        CellRect::from_corners(
            crate::Cell::new(self.min[0], self.min[1]),
            crate::Cell::new(self.max[0], self.max[1]),
        )
    }

    pub fn contains(&self, c: CellRef) -> bool {
        c.lattice == self.lattice
            && (self.min[0]..=self.max[0]).contains(&c.i)
            && (self.min[1]..=self.max[1]).contains(&c.j)
    }

    /// Cells, row by row.
    pub fn cells(&self) -> impl Iterator<Item = CellRef> + '_ {
        (self.min[1]..=self.max[1])
            .flat_map(move |j| (self.min[0]..=self.max[0]).map(move |i| CellRef::new(self.lattice, i, j)))
    }

    /// Number of cells.
    pub fn area(&self) -> u32 {
        self.size[0] as u32 * self.size[1] as u32
    }

    /// Cells the building itself stands on: its front
    /// `balance::BUILT_DEPTH` rows (deeper rows are its yard).
    pub fn built_area(&self) -> u32 {
        self.size[0] as u32 * self.size[1].min(crate::balance::BUILT_DEPTH) as u32
    }

    /// Rows of yard behind the building.
    pub fn yard_depth(&self) -> u8 {
        self.size[1].saturating_sub(crate::balance::BUILT_DEPTH)
    }

    /// Corners in sim metres: front-left, front-right, back-right,
    /// back-left.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let f = [libm::cosf(self.rotation), libm::sinf(self.rotation)];
        // Right of the front direction, seen from inside: (-f.y, f.x) is
        // the right of travel *towards* the front.
        let r = [-f[1], f[0]];
        let hw = self.size[0] as f32 * CELL_SIZE * 0.5;
        let hd = self.size[1] as f32 * CELL_SIZE * 0.5;
        let c = self.center;
        let at = |a: f32, b: f32| [c[0] + f[0] * a + r[0] * b, c[1] + f[1] * a + r[1] * b];
        [at(hd, -hw), at(hd, hw), at(-hd, hw), at(-hd, -hw)]
    }
}

/// One of the four sides of a cell or footprint, in sim axes
/// (sim `+y` is Bevy `+z`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Facing {
    /// Front faces `+x`.
    PlusX,
    /// Front faces `+y`.
    #[default]
    PlusY,
    /// Front faces `-x`.
    MinusX,
    /// Front faces `-y`.
    MinusY,
}

impl Facing {
    pub const ALL: [Facing; 4] = [Facing::PlusX, Facing::PlusY, Facing::MinusX, Facing::MinusY];

    /// Unit cell offset towards the front.
    pub fn offset(self) -> (i32, i32) {
        match self {
            Facing::PlusX => (1, 0),
            Facing::PlusY => (0, 1),
            Facing::MinusX => (-1, 0),
            Facing::MinusY => (0, -1),
        }
    }

    /// Direction of the front in sim space, radians, `atan2(dy, dx)`.
    pub fn angle(self) -> f32 {
        let (dx, dy) = self.offset();
        libm::atan2f(dy as f32, dx as f32)
    }
}

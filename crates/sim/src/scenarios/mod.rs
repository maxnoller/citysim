//! Scripted cities, built only through [`Command`]s. Used by tests, by the
//! `headless` example for balancing, and usable by dev tooling.
//!
//! The highway stub ends at cell `(11, 128)`. All layouts here grow east of
//! it around the avenue `y = 128`. On a larger map the highway enters at the
//! middle of the west edge: the cell layouts ([`road`], [`zone`], the
//! [`GridPlayer`]) are moved north-south with it ([`layout_offset`]); the
//! towns drawn with curves ([`organic`], [`european`], [`rings`]) are made
//! for the standard map only.

mod rings;
pub mod transit;
mod utilities;
pub use rings::rings;
pub use utilities::{
    keep_civic, keep_schools, keep_services, keep_waste, place_near, place_near_highway, place_toward, power_wanted,
    saving_for_services, supply_for_layout,
};

use crate::{Cell, Command, RoadKind, World, Zone};

/// Cells the cell layouts lie further south on this world's map than on the
/// standard map (they are laid out about the highway, which enters at the
/// middle of the west edge): 0 on the standard map.
pub fn layout_offset(w: &World) -> i32 {
    (w.map.cells() - crate::MAP_CELLS) / 2
}

/// Cell `(x, y)` of a cell layout on this world's map.
fn on(w: &World, x: i32, y: i32) -> Cell {
    Cell::new(x, y + layout_offset(w))
}

/// Build a straight street; returns false if it failed (money, obstacles).
pub fn road(w: &mut World, a: (i32, i32), b: (i32, i32)) -> bool {
    road_of(w, a, b, RoadKind::Street)
}

/// Build (or upgrade to) a straight avenue.
pub fn avenue(w: &mut World, a: (i32, i32), b: (i32, i32)) -> bool {
    road_of(w, a, b, RoadKind::Avenue)
}

/// Build a straight road of `kind`.
pub fn road_of(w: &mut World, a: (i32, i32), b: (i32, i32), kind: RoadKind) -> bool {
    w.apply(Command::BuildRoad {
        from: on(w, a.0, a.1),
        to: on(w, b.0, b.1),
        kind,
    })
    .is_ok()
}

/// Zone a rectangle (only eligible cells change).
pub fn zone(w: &mut World, a: (i32, i32), b: (i32, i32), z: Zone) {
    let _ = w.apply(Command::SetZone {
        min: on(w, a.0, a.1),
        max: on(w, b.0, b.1),
        zone: Some(z),
    });
}

/// A benchmark shortcut: one more round of growth events now (what the
/// step runs every `GROWTH_INTERVAL_TICKS`). The scale yardstick runs extra
/// rounds on a large map so a city of a million grows in hours, not days of
/// computing; nothing in play calls it.
#[doc(hidden)]
pub fn grow_more(w: &mut World) {
    crate::growth::round(w);
}

/// Run a scripted layout with its construction paid for: money is the same
/// afterwards as before. The static layouts ([`two_districts`]) build a
/// whole town at once, which costs more than a new game starts with; use
/// this to compare them on traffic and running costs.
pub fn prebuilt(w: &mut World, build: impl FnOnce(&mut World)) {
    let money = w.economy.money;
    w.economy.money = i64::MAX / 4;
    build(w);
    // The services such a town needs, as a player would build them.
    supply_for_layout(w);
    w.economy.money = money;
}

/// Rows (y) of the east-west streets of the static district layout.
const NORTH_RIBS: [i32; 5] = [123, 118, 113, 108, 103];
const SOUTH_RIBS: [i32; 5] = [133, 138, 143, 148, 153];
const WEST_X: i32 = 20;
const EAST_X: i32 = 80;

/// A two-district city: housing north of the avenue, shops and industry
/// south of it. Every street hangs off a spine at `x = 20`.
///
/// * `grid = true`: north-south streets every 10 cells cross both districts
///   and the avenue — a sensible grid with many alternatives.
/// * `grid = false`: the spines are the only links, so all commuter traffic
///   passes the single junction `(20, 128)` — a deliberately bad layout.
///
/// Zoning is identical up to the few cells the extra grid streets occupy.
/// The roads cost more than `STARTING_MONEY`: build it inside [`prebuilt`]
/// unless the world has the money.
pub fn two_districts(w: &mut World, grid: bool) {
    road(w, (11, 128), (EAST_X + 5, 128));
    road(w, (WEST_X, NORTH_RIBS[4]), (WEST_X, SOUTH_RIBS[4]));
    for y in NORTH_RIBS.into_iter().chain(SOUTH_RIBS) {
        road(w, (WEST_X, y), (EAST_X, y));
    }
    if grid {
        for x in (WEST_X + 10..=EAST_X).step_by(10) {
            road(w, (x, NORTH_RIBS[4]), (x, SOUTH_RIBS[4]));
        }
    }
    zone(w, (WEST_X - 2, NORTH_RIBS[4] - 2), (EAST_X + 2, 126), Zone::Residential);
    zone(w, (WEST_X - 2, 130), (EAST_X + 2, 137), Zone::Commercial);
    zone(w, (WEST_X - 2, 139), (EAST_X + 2, SOUTH_RIBS[4] + 2), Zone::Industrial);
    if !grid {
        // Keep the cells the grid streets would use free (and unzoned), so
        // both layouts have exactly the same zoning and the fix can be built.
        for x in (WEST_X + 10..=EAST_X).step_by(10) {
            let _ = w.apply(Command::SetZone {
                min: on(w, x, NORTH_RIBS[4]),
                max: on(w, x, SOUTH_RIBS[4]),
                zone: None,
            });
        }
    }
}

/// The grid town of [`two_districts`] (good roads) zoned with far too
/// little industry: housing and shops as there, industrial land only in the
/// first two columns of the southern rows (about a tenth). Build it inside
/// [`prebuilt`]. Its jobless rate stays high while industry demand shows
/// what is missing; [`add_industry_land`] is the fix.
pub fn short_of_industry(w: &mut World) {
    two_districts(w, true);
    // Industry on a strip.
    let _ = w.apply(Command::SetZone {
        min: on(w, WEST_X + 4, 139),
        max: on(w, EAST_X + 2, SOUTH_RIBS[4] + 2),
        zone: None,
    });
}

/// Zone the rest of [`short_of_industry`]'s southern rows for industry, as
/// [`two_districts`] does.
pub fn add_industry_land(w: &mut World) {
    zone(w, (WEST_X + 4, 139), (EAST_X + 2, SOUTH_RIBS[4] + 2), Zone::Industrial);
}

/// Fix for the bad layout: link the far ends of all streets and add a
/// middle north-south street, giving traffic alternatives to the one
/// junction.
pub fn add_connections(w: &mut World) {
    // Through what grew beside the line (a street is wider than the row of
    // cells the line was kept clear by).
    for x in [EAST_X, 50] {
        let _ = w.apply(Command::Clearing(Box::new(Command::BuildRoad {
            from: on(w, x, NORTH_RIBS[4]),
            to: on(w, x, SOUTH_RIBS[4]),
            kind: RoadKind::Street,
        })));
    }
}

/// Rescue a streets-only grid city: upgrade the built streets on the lines
/// the [`Layout::Hierarchy`] player makes avenues (the trunk `y = 128` and
/// every second block row, every second block column) to avenues, piece by
/// piece, as far as the money goes. Pieces a building stands in the way of
/// stay streets. Returns `(pieces upgraded, pieces refused, money spent)`.
pub fn upgrade_to_hierarchy(w: &mut World) -> (u32, u32, i64) {
    let before = w.economy.money;
    let mut pieces: Vec<(Cell, Cell)> = Vec::new();
    for (_, seg) in w.roads.segments.iter() {
        if seg.kind != RoadKind::Street || !seg.curve.is_straight() {
            continue;
        }
        let (a, b) = (Cell::from_pos(seg.curve.start()), Cell::from_pos(seg.curve.end()));
        let row = a.y == b.y && hierarchy_row(a.y - layout_offset(w)) && a.x >= 11;
        let col = a.x == b.x && (a.x - 20).rem_euclid(20) == 0 && a.x >= 20;
        if row || col {
            pieces.push(if a <= b { (a, b) } else { (b, a) });
        }
    }
    pieces.sort();
    let (mut ok, mut refused) = (0, 0);
    for (a, b) in pieces {
        if a == b {
            continue;
        }
        match w.apply(Command::BuildRoad {
            from: a,
            to: b,
            kind: RoadKind::Avenue,
        }) {
            Ok(_) => ok += 1,
            Err(_) => refused += 1,
        }
    }
    (ok, refused, before - w.economy.money)
}

/// A second fix a player would try for a jammed [`GridPlayer`] city: a
/// parallel route around its worst junction, the first crossing behind the
/// highway gateway (`(20, 128)`), where every car from the highway queues
/// today. Two relief roads of `kind` leave the highway stub at `(5, 128)`
/// and run diagonally into the grid's west edge at `(20, 118)` and
/// `(20, 138)`, so traffic from the highway reaches the north and the south
/// of the city without that junction. Returns `(roads built, money spent)`.
pub fn add_gateway_bypass(w: &mut World, kind: RoadKind) -> (u32, i64) {
    let before = w.economy.money;
    let start = on(w, 5, 128).center();
    let mut built = 0;
    for y in [118, 138] {
        let end = on(w, 20, y).center();
        if curve_road(w, crate::Curve::straight(start, end), kind) {
            built += 1;
        }
    }
    (built, before - w.economy.money)
}

/// Money a [`GridPlayer`] keeps in hand beyond the price of its next block:
/// it builds only with more (a sensible player keeps about a hundred road
/// cells' worth for repairs and the night's bills).
const PLAYER_RESERVE: i64 = 5_000;

/// A [`GridPlayer`] lays out a new block of a zone type when that type has
/// fewer free front-row cells than this (where lots start: about an hour of
/// growth at full demand), up to `BLOCKS_PER_HOUR` blocks a type an in-game
/// hour.
const FREE_LAND_CELLS: u32 = 40;
const BLOCKS_PER_HOUR: usize = 2;

/// How a [`GridPlayer`] lays out its roads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Layout {
    /// Streets only.
    Streets,
    /// A road hierarchy: the trunk `y = 128` and every second block row
    /// boundary ([`hierarchy_row`]), and every second block column (`x = 20,
    /// 40, 60, ...`) are avenues; the streets inside the blocks connect to
    /// them.
    Hierarchy,
    /// Everything hangs off one spine at `x = 20`: block rows are linked
    /// only through it (no north-south streets elsewhere), so all traffic
    /// funnels through the junction `(20, 128)`.
    SingleArtery,
}

impl Layout {
    fn horizontal(self, avenue: bool) -> RoadKind {
        match self {
            Layout::Hierarchy if avenue => RoadKind::Avenue,
            _ => RoadKind::Street,
        }
    }

    fn vertical(self, x: i32) -> Option<RoadKind> {
        match self {
            Layout::Streets => Some(RoadKind::Street),
            Layout::Hierarchy if (x - 20) % 20 == 0 => Some(RoadKind::Avenue),
            Layout::Hierarchy => Some(RoadKind::Street),
            Layout::SingleArtery => (x == 20).then_some(RoadKind::Street),
        }
    }
}

/// Block rows of the progressive grid on each side of the trunk `y = 128`.
pub const GRID_ROWS: i32 = 12;
/// The first `TOWN_ROWS` rows from the trunk are town blocks `TOWN_ROW_H`
/// cells deep (centre line to centre line: 80 m x 64 m blocks, lots three or
/// four rows deep, so a perimeter block has its courtyard); the rows beyond
/// are `HOUSE_ROW_H` deep (lots five or six rows deep: houses in their
/// gardens).
pub const TOWN_ROWS: i32 = 5;
pub const TOWN_ROW_H: i32 = 8;
pub const HOUSE_ROW_H: i32 = 12;
/// Block columns of the progressive grid, 10 cells wide from `x = 20`.
pub const GRID_COLS: i32 = 22;

/// Depth (cells) of block row `k` of the progressive grid.
pub fn row_depth(k: i32) -> i32 {
    if k < TOWN_ROWS { TOWN_ROW_H } else { HOUSE_ROW_H }
}

/// Distance (cells) from the trunk to the near edge of block row `k`.
pub fn row_offset(k: i32) -> i32 {
    (0..k).map(row_depth).sum()
}

/// Is the east-west road at `y` an avenue of the progressive grid's
/// hierarchy: the trunk and every second row boundary from it.
pub fn hierarchy_row(y: i32) -> bool {
    let d = (y - 128).abs();
    (0..=GRID_ROWS).any(|k| k % 2 == 0 && row_offset(k) == d)
}

/// A block of the progressive grid: `x0..=x0+10`, `y0..=y0+h` (cells),
/// roads on its border, the inside zoned.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Block {
    x0: i32,
    y0: i32,
    /// Depth, cells.
    h: i32,
    /// Housing here is houses (the outer rows: a dense core of town
    /// housing with low-density housing round it).
    houses: bool,
    /// The edges at `y0` and `y0 + h` are avenues in a road hierarchy.
    avenue: [bool; 2],
}

impl Block {
    fn zone_for(&self, z: Zone) -> Zone {
        if z == Zone::Residential && self.houses {
            Zone::Houses
        } else {
            z
        }
    }

    fn build(&self, w: &mut World, z: Zone, layout: Layout) -> bool {
        let z = self.zone_for(z);
        let (x0, y0, x1, y1) = (self.x0, self.y0, self.x0 + 10, self.y0 + self.h);
        // A block away from the trunk is reached along the first column's
        // spine (x = 20) even before the blocks in between are built.
        if x0 == 20 && (y0 > 128 || y1 < 128) {
            let (a, b) = if y0 > 128 { (128, y0) } else { (y1, 128) };
            if let Some(k) = layout.vertical(20) {
                road_of(w, (20, a), (20, b), k);
            }
        }
        let mut ok = road_of(w, (x0, y0), (x1, y0), layout.horizontal(self.avenue[0]))
            && road_of(w, (x0, y1), (x1, y1), layout.horizontal(self.avenue[1]));
        for x in [x0, x1] {
            if let Some(k) = layout.vertical(x) {
                ok = ok && road_of(w, (x, y0), (x, y1), k);
            }
        }
        if ok {
            zone(w, (x0 + 1, y0 + 1), (x1 - 1, y1 - 1), z);
        }
        ok
    }

    /// Rough cost if nothing were built yet.
    fn max_cost(&self, layout: Layout) -> i64 {
        let cells = 20 + 2 * self.h as i64;
        match layout {
            Layout::Hierarchy => cells * crate::balance::AVENUE_COST_PER_CELL,
            _ => cells * crate::balance::ROAD_COST_PER_CELL,
        }
    }
}

/// A scripted "sensible player": grows a grid of blocks east of the
/// highway, following the demand bars: town blocks of 10 x 8 cells (80 m x
/// 64 m between centre lines) in the five rows on each side of the trunk,
/// blocks of houses 10 x 12 beyond ([`row_depth`]), 22 columns. Each in-game
/// hour, for every zone type whose demand is clearly positive and that has
/// little free zoned land left, it builds and zones the next block for that
/// type (if it can afford it). Rows of housing, shops and industry alternate
/// on both sides of the avenue so every neighbourhood has jobs nearby; the
/// blocks are handed out nearest the highway first, so the town grows
/// outwards from its gateway.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GridPlayer {
    /// Next block index per zone (`derived::zone_index` order).
    next: [usize; 6],
    lists: [Vec<Block>; 6],
    /// Zone types this player uses.
    pub zones: Vec<Zone>,
    /// Road layout.
    pub layout: Layout,
    /// Blocks built so far.
    pub blocks_built: u32,
    /// Ticks during which the player wanted to build its next block but
    /// could not afford it (summed over all such stretches).
    pub money_wait_ticks: u64,
    /// Longest single stretch of such waiting, ticks.
    pub longest_money_wait_ticks: u64,
    /// Start of the current stretch of waiting for money, if any.
    waiting_since: Option<u64>,
    /// Builds no city services (power stations...): the town shows what
    /// going without does.
    #[serde(default)]
    pub no_services: bool,
}

impl GridPlayer {
    pub fn new(zones: &[Zone]) -> GridPlayer {
        use Zone::{Commercial as C, Industrial as I, Residential as R};
        // The zone of each block row, from the trunk outwards: housing next
        // to a row of jobs everywhere.
        // (The two outermost rows, houses, came with roads of their real
        // width (#138): the ten before them no longer hold 20,000.)
        const NORTH: [Zone; GRID_ROWS as usize] = [R, I, R, R, C, R, R, I, R, C, R, R];
        const SOUTH: [Zone; GRID_ROWS as usize] = [R, C, R, I, I, R, I, C, R, I, R, R];
        let mut lists: [Vec<(i64, Block)>; 6] = Default::default();
        for j in 0..GRID_COLS {
            for row in 0..GRID_ROWS {
                for north in [true, false] {
                    let x0 = 20 + 10 * j;
                    let h = row_depth(row);
                    let off = row_offset(row);
                    let y0 = if north { 128 - off - h } else { 128 + off };
                    let z = if north {
                        NORTH[row as usize]
                    } else {
                        SOUTH[row as usize]
                    };
                    let block = Block {
                        x0,
                        y0,
                        h,
                        houses: row >= TOWN_ROWS,
                        avenue: [hierarchy_row(y0), hierarchy_row(y0 + h)],
                    };
                    // Doubled block centre against the trunk's start: the
                    // town grows outwards from the gateway.
                    let (dx, dy) = ((2 * x0 + 10 - 40) as i64, (2 * y0 + h - 256) as i64);
                    lists[crate::derived::zone_index(z)].push((dx * dx + dy * dy, block));
                }
            }
        }
        let lists = lists.map(|mut l| {
            l.sort_by_key(|(d, b)| (*d, b.x0, b.y0));
            l.into_iter().map(|(_, b)| b).collect()
        });
        GridPlayer {
            next: [0; 6],
            lists,
            zones: zones.to_vec(),
            layout: Layout::Streets,
            blocks_built: 0,
            money_wait_ticks: 0,
            longest_money_wait_ticks: 0,
            waiting_since: None,
            no_services: false,
        }
    }

    /// The sensible player with a road hierarchy (avenues as arterials,
    /// streets inside the blocks), all zone types.
    pub fn hierarchy() -> GridPlayer {
        GridPlayer {
            layout: Layout::Hierarchy,
            ..GridPlayer::new(&Zone::APART)
        }
    }

    /// A hierarchy player's blocks over the whole map: 23 columns and 24
    /// rows of 10 x 5 cells on each side of the trunk (1,104 blocks, every
    /// cell of land zoned, all housing town housing, avenues every third
    /// row), handed out nearest the highway first so the city grows outwards
    /// as a compact half-disc. Industry is zoned apart, in the four columns
    /// furthest from the highway (downwind, east): works next to homes keep
    /// their land too poor for the top level (`land::level_allowed`), the
    /// lesson the player learns. The other columns are housing with a row of
    /// shops in eight. The scale benchmark's city (`examples/scale.rs`): as
    /// dense as the map holds.
    pub fn dense_map() -> GridPlayer {
        GridPlayer::dense_map_on(crate::MapSize::STANDARD)
    }

    /// [`GridPlayer::dense_map`] over a map of size `map`: as many columns
    /// and rows as it holds (on the standard map the 23 x 24 of
    /// `dense_map`), in the cell layouts' frame ([`layout_offset`]).
    pub fn dense_map_on(map: crate::MapSize) -> GridPlayer {
        use Zone::{Commercial as C, Industrial as I, Residential as R};
        const NORTH: [Zone; 8] = [R, R, C, R, R, R, R, R];
        const SOUTH: [Zone; 8] = [R, R, R, R, R, C, R, R];
        let cols = (map.cells() - 26) / 10;
        let rows = (map.cells() / 2 - 8) / 5;
        // (Works east of column 19 of the standard map's 23: the same share
        // of a larger map.)
        let works_from_column = cols * 19 / 23;
        let mut lists: [Vec<(i64, Block)>; 6] = Default::default();
        for j in 0..cols {
            for row in 0..rows {
                for north in [true, false] {
                    let x0 = 20 + 10 * j;
                    let y0 = if north { 128 - 5 * (row + 1) } else { 128 + 5 * row };
                    let z = if j >= works_from_column {
                        I
                    } else if north {
                        NORTH[row as usize % 8]
                    } else {
                        SOUTH[row as usize % 8]
                    };
                    // Doubled block centre against the trunk's start.
                    let (dx, dy) = ((2 * x0 + 10 - 40) as i64, (2 * y0 + 5 - 256) as i64);
                    // Every row town housing (the benchmark's city is as
                    // dense as the map holds); avenues every third row.
                    let block = Block {
                        x0,
                        y0,
                        h: 5,
                        houses: false,
                        avenue: [(y0 - 128).rem_euclid(15) == 0, (y0 + 5 - 128).rem_euclid(15) == 0],
                    };
                    lists[crate::derived::zone_index(z)].push((dx * dx + dy * dy, block));
                }
            }
        }
        let lists = lists.map(|mut l| {
            l.sort_by_key(|(d, b)| (*d, b.x0, b.y0));
            l.into_iter().map(|(_, b)| b).collect()
        });
        GridPlayer {
            lists,
            layout: Layout::Hierarchy,
            ..GridPlayer::new(&Zone::APART)
        }
    }

    /// Blocks of each zone type `[R, C, I]` this player has built and has
    /// still to build.
    pub fn blocks_left(&self) -> [usize; 3] {
        [0, 1, 2].map(|z| self.lists[z].len() - self.next[z])
    }

    /// Same blocks, but every row hangs off one spine (all zone types).
    pub fn single_artery() -> GridPlayer {
        GridPlayer {
            layout: Layout::SingleArtery,
            ..GridPlayer::new(&Zone::APART)
        }
    }

    /// The road from the highway stub to the first block (re-laid if it
    /// was bulldozed; costs nothing when it is there).
    fn link(&self, w: &mut World) {
        road_of(w, (11, 128), (20, 128), self.layout.horizontal(true));
    }

    /// Free zoned, empty front-row cells per zone (where lots can start).
    fn free_cells(w: &World) -> [u32; 6] {
        let mut n = [0; 6];
        for (_, cd) in w.zoning.cells() {
            if cd.free()
                && cd.fronts != 0
                && let Some(z) = cd.zone
            {
                n[crate::derived::zone_index(z)] += 1;
            }
        }
        n
    }

    /// The roads of the blocks it has not built yet, as boxes in metres
    /// (the block's edges, a road's width either side).
    fn planned_roads(&self) -> Vec<([f32; 2], [f32; 2])> {
        let m = |c: i32| c as f32 * crate::CELL_SIZE;
        let pad = 1.5 * crate::CELL_SIZE;
        let mut out = Vec::new();
        for (zi, list) in self.lists.iter().enumerate() {
            for b in list.iter().skip(self.next[zi]) {
                let (x0, y0, x1, y1) = (m(b.x0), m(b.y0), m(b.x0 + 10), m(b.y0 + b.h));
                out.push((
                    [x0 - pad, y0 - pad],
                    [x0 + pad + crate::CELL_SIZE, y1 + pad + crate::CELL_SIZE],
                ));
                out.push((
                    [x1 - pad, y0 - pad],
                    [x1 + pad + crate::CELL_SIZE, y1 + pad + crate::CELL_SIZE],
                ));
                out.push((
                    [x0 - pad, y0 - pad],
                    [x1 + pad + crate::CELL_SIZE, y0 + pad + crate::CELL_SIZE],
                ));
                out.push((
                    [x0 - pad, y1 - pad],
                    [x1 + pad + crate::CELL_SIZE, y1 + pad + crate::CELL_SIZE],
                ));
            }
        }
        out
    }

    /// [`keep_services`] with the facilities kept clear of the roads this
    /// player still means to build (as [`Self::act`] keeps them; for players
    /// driven from outside, `examples/scale.rs`).
    pub fn keep_services(&self, w: &mut World, reserve: i64) -> u32 {
        utilities::with_plans(self.planned_roads(), || keep_services(w, reserve))
    }

    /// Call every tick; acts once per in-game hour.
    pub fn act(&mut self, w: &mut World) {
        if !w.time.tick.is_multiple_of(crate::balance::TICKS_PER_HOUR as u64) {
            return;
        }
        // Power before new blocks: while a power station is wanted and cannot
        // be paid for yet, the money is saved for it.
        let saving = !self.no_services && {
            // (Its facilities clear of the roads it still means to build.)
            utilities::with_plans(self.planned_roads(), || {
                keep_services(w, PLAYER_RESERVE + PLAYER_RESERVE / 5)
            });
            saving_for_services(w)
        };
        self.link(w);
        let mut free = Self::free_cells(w);
        // Houses are the outer rows of the same housing.
        free[0] += free[crate::derived::zone_index(Zone::Houses)];
        let d = Zone::ALL.map(|z| w.demand.of(z));
        debug_assert_eq!(d.len(), self.lists.len());
        let mut short_of_money = false;
        for z in self.zones.clone() {
            let zi = crate::derived::zone_index(z);
            // Always keep a little land of each used type available early on.
            let want = d[zi] > 0.1 || (free[zi] == 0 && self.next[zi] == 0);
            // Up to `BLOCKS_PER_HOUR` blocks while the land left is short
            // of `FREE_LAND_CELLS`.
            for _ in 0..BLOCKS_PER_HOUR {
                let Some(b) = self.lists[zi].get(self.next[zi]).copied() else {
                    break;
                };
                if !want || free[zi] >= FREE_LAND_CELLS {
                    break;
                }
                if saving || w.economy.money <= b.max_cost(self.layout) + PLAYER_RESERVE {
                    short_of_money = true;
                    break;
                }
                if !b.build(w, z, self.layout) {
                    break;
                }
                self.next[zi] += 1;
                self.blocks_built += 1;
                free[zi] += 2 * (9 + b.h as u32 - 1);
            }
        }
        let now = w.time.tick;
        match (short_of_money, self.waiting_since) {
            (true, None) => self.waiting_since = Some(now),
            (false, Some(t0)) => {
                self.waiting_since = None;
                self.money_wait_ticks += now - t0;
            }
            _ => {}
        }
        if let Some(t0) = self.waiting_since {
            self.longest_money_wait_ticks = self.longest_money_wait_ticks.max(now - t0);
        }
    }

    /// Lay out the next `blocks[z]` blocks of each zone type `[R, C, I]`
    /// right now, paying for them (a player who builds a whole district on
    /// day one instead of following demand). Stops at the first block it
    /// cannot afford; returns the number built. `act` then carries on from
    /// there.
    pub fn build_ahead(&mut self, w: &mut World, blocks: [usize; 3]) -> u32 {
        let mut built = 0;
        self.link(w);
        // Interleave the zone types so a short budget still gives a mix.
        for round in 0..blocks.into_iter().max().unwrap_or(0) {
            for z in self.zones.clone() {
                let zi = crate::derived::zone_index(z);
                if round >= blocks.get(zi).copied().unwrap_or(0) {
                    continue;
                }
                let Some(b) = self.lists[zi].get(self.next[zi]).copied() else {
                    continue;
                };
                if !b.build(w, z, self.layout) {
                    return built;
                }
                self.next[zi] += 1;
                self.blocks_built += 1;
                built += 1;
            }
        }
        built
    }
}

/// An over-eager builder: lays a dense mesh of roads far beyond what the
/// city needs, then zones a little housing. Paying for it, it stops when
/// the money runs out (a few hundred cells); inside [`prebuilt`] it lays
/// the whole ~9,000-cell mesh, whose upkeep the town can never carry.
pub fn overbuilt(w: &mut World) {
    road(w, (11, 128), (200, 128));
    for x in (20..=200).step_by(6) {
        road(w, (x, 40), (x, 216));
    }
    for y in (40..=216).step_by(8) {
        road(w, (20, y), (200, y));
    }
    zone(w, (20, 118), (60, 138), Zone::Residential);
    zone(w, (61, 118), (80, 138), Zone::Commercial);
    zone(w, (81, 118), (100, 138), Zone::Industrial);
}

// ------------------------------------------------------------ town centre ----

/// A compact grid town of 10 x 5 blocks east of the highway (pre-built):
/// a main road (an avenue) along `y = 128`, streets elsewhere, a column of
/// workshops at its east end. With `mixed` every other block is town centre
/// (`Zone::Mixed`: shops below, flats above); without, the same blocks are
/// zoned apart, two rows of housing to one of shops. The pair measures what
/// living above the shop does to how people travel.
pub fn town_centre(w: &mut World, mixed: bool) {
    let streets = |_: (i32, i32), _: (i32, i32)| RoadKind::Street;
    grid_town(w, streets, |col, row| {
        if col == 5 {
            Zone::Industrial
        } else if mixed {
            Zone::Mixed
        } else if row % 3 == 1 {
            Zone::Commercial
        } else {
            Zone::Residential
        }
    });
}

// --------------------------------------------------------------- european ----

/// The middle of the European town's old core (sim metres): on the line of
/// the highway, 44 cells east of its end.
pub const OLD_TOWN: [f32; 2] = [440.0, 1028.0];

/// The line of the old town wall, which the ring road follows: its distance
/// from [`OLD_TOWN`] every 45°, from the east (sim angles: 90° is south).
/// Not a circle: a wall followed the lie of the land.
const WALL_R: [f32; 8] = [118.0, 104.0, 96.0, 104.0, 122.0, 108.0, 92.0, 106.0];

/// Depth of the 19th-century blocks outside the ring (ring to the outer
/// street, centre lines).
const BELT_M: f32 = 72.0;

/// How far the houses' loops reach out beyond the outer avenue.
const LOOP_M: f32 = 48.0;

/// Where a point of the European town's drawing (`OLD_TOWN`, ...) lies on
/// the map (the town is laid out `EUROPEAN_SCALE` times as large about the
/// highway's end).
pub fn european_at(p: [f32; 2]) -> [f32; 2] {
    let start = crate::MapSize::STANDARD
        .highway_entry_cell()
        .offset(crate::balance::HIGHWAY_STUB_CELLS - 1, 0)
        .center();
    add(start, crate::geom::sub(p, start), EUROPEAN_SCALE)
}

/// The European town is laid out this many times the size it is drawn at
/// (about the highway's end): a town of about 10,000 at European densities
/// (#101).
pub const EUROPEAN_SCALE: f32 = 2.4;

/// The wall's distance from the middle at `deg`, between its knots.
fn wall_r(deg: f32) -> f32 {
    let t = deg.rem_euclid(360.0) / 45.0;
    let k = t.floor();
    let f = t - k;
    let k = k as usize % 8;
    WALL_R[k] * (1.0 - f) + WALL_R[(k + 1) % 8] * f
}

/// The point `r` metres from the old town's middle at `deg`.
fn polar(deg: f32, r: f32) -> [f32; 2] {
    add(OLD_TOWN, dir_deg(deg), r)
}

/// Angle (degrees, 0..360) and distance of `p` from the old town's middle.
fn polar_of(p: [f32; 2]) -> (f32, f32) {
    let d = crate::geom::sub(p, OLD_TOWN);
    let deg = libm::atan2f(d[1], d[0]).to_degrees().rem_euclid(360.0);
    (deg, libm::sqrtf(d[0] * d[0] + d[1] * d[1]))
}

/// A smooth line through `pts[1..n-1]` (Catmull-Rom; the first and last
/// points only steer the ends), one curve per stretch between points.
fn spline(pts: &[[f32; 2]]) -> Vec<crate::Curve> {
    (1..pts.len().saturating_sub(2))
        .map(|i| {
            let (p0, p1, p2, p3) = (pts[i - 1], pts[i], pts[i + 1], pts[i + 2]);
            let t1 = crate::geom::sub(p2, p0);
            let t2 = crate::geom::sub(p3, p1);
            crate::Curve::new(p1, add(p1, t1, 1.0 / 6.0), add(p2, t2, -1.0 / 6.0), p2)
        })
        .collect()
}

/// A curve from `a` leaving at heading `da` (degrees) to `b`, arriving at
/// heading `db`, its handles a third of the way.
fn bend(a: [f32; 2], da: f32, b: [f32; 2], db: f32) -> crate::Curve {
    let d = crate::geom::sub(b, a);
    let l = libm::sqrtf(d[0] * d[0] + d[1] * d[1]) / 3.0;
    crate::Curve::new(a, add(a, dir_deg(da), l), add(b, dir_deg(db), -l), b)
}

/// The point `share` of the way along `c`.
fn along(c: &crate::Curve, share: f32) -> [f32; 2] {
    c.point_at(c.length() * share, 0.0)
}

/// Zone every usable empty cell whose centre (through `at`, from the map to
/// the drawing) `keep` accepts.
fn zone_where(w: &mut World, at: &impl Fn([f32; 2]) -> [f32; 2], z: Zone, keep: impl Fn([f32; 2]) -> bool) {
    let cells: Vec<crate::CellRef> = w
        .zoning
        .cells()
        .filter(|(_, cd)| cd.usable() && cd.building.is_none())
        .map(|(c, _)| c)
        .filter(|&c| w.zoning.cell_center(c).is_some_and(|p| keep(at(p))))
        .collect();
    let _ = w.apply(Command::ZoneCells { cells, zone: Some(z) });
}

/// A European town (pre-built), grown round an old core like a German
/// town. The old town inside a ring road (an avenue) on the line of its
/// wall: a curved main street from the west gate to the east gate, a
/// market square where five streets meet at odd angles, a pedestrian
/// shopping street from the ring in the south-east to it, lanes to the
/// gates, all of it town centre (shops below, flats above). Outside the
/// ring to the north and east, 19th-century blocks of town housing between
/// the ring and a curved outer avenue, on streets running out from the
/// gates, the town centre along the ring; to the south and beyond the
/// outer avenue north and south, houses on curving narrow streets. The
/// road from the highway runs straight to the west gate; where the town
/// begins, avenues branch north and south to the outer avenue. Workshops
/// lie between them by the highway on a grid of streets (shops below flats
/// along the main road through them) and beyond the outer avenue in the
/// east; shops and offices outside the west gate. At European densities it
/// is laid out `EUROPEAN_SCALE` times the size it is drawn at, all of the
/// belt between the ring and the outer avenue town housing (houses in the
/// loops beyond), roundabouts at the market, the west and east gates and the
/// foot of the road in:
/// a town of about 10,000 in eight days. The demo
/// `CITYSIM_DEMO=european` and the headless scenario `european`. Returns
/// the road commands that were refused, with why (empty when the layout
/// is sound).
pub fn european(w: &mut World) -> Vec<(crate::Curve, crate::CommandError)> {
    use crate::Curve;
    // The layout is drawn at the size of a town of the old densities and
    // laid out `EUROPEAN_SCALE` times as large about the highway's end
    // (`fwd`; the zones are chosen on the drawing, `inv`).
    let start = crate::MapSize::STANDARD
        .highway_entry_cell()
        .offset(crate::balance::HIGHWAY_STUB_CELLS - 1, 0)
        .center();
    let fwd = european_at;
    let inv = move |p: [f32; 2]| add(start, crate::geom::sub(p, start), 1.0 / EUROPEAN_SCALE);
    let mut refused = Vec::new();
    let mut road = |w: &mut World, c: Curve, k: RoadKind| {
        let c = Curve { p: c.p.map(fwd) };
        if let Err(e) = w.apply(Command::BuildCurve { curve: c, kind: k }) {
            refused.push((c, e));
        }
    };
    let (av, st, nar, ped) = (
        RoadKind::Avenue,
        RoadKind::Street,
        RoadKind::Narrow,
        RoadKind::Pedestrian,
    );
    let gate = |k: usize| polar(45.0 * (k % 8) as f32, WALL_R[k % 8]);

    // The ring road on the wall line, an avenue; gate k at 45k°. `ring[k]`
    // runs from gate k to gate k + 1.
    let knots: Vec<[f32; 2]> = (0..11).map(|k| gate(k + 7)).collect();
    let ring = spline(&knots);
    for c in &ring {
        road(w, *c, av);
    }

    // The old town: a curved main street from the west gate to the east
    // gate through the market; the shopping street up to the market from
    // the ring in the south-east; lanes from the market to the north and
    // north-east gates (with a lane from the north-west gate joining the
    // first), and from the south gate to the main street. Five streets
    // meet at the market. The lanes are streets: as narrow streets they
    // jammed and cars gave up.
    let market = add(OLD_TOWN, [-6.0, -10.0], 1.0);
    let main_w = bend(gate(4), 8.0, market, -10.0);
    let main_e = bend(market, -10.0, gate(0), 20.0);
    road(w, main_w, st);
    road(w, main_e, st);
    let shopping = bend(along(&ring[1], 0.28), 245.0, market, 230.0);
    road(w, shopping, ped);
    let n_lane = bend(market, 264.0, gate(6), 284.0);
    road(w, n_lane, st);
    road(w, bend(gate(5), 45.0, along(&n_lane, 0.5), 5.0), st);
    road(w, bend(gate(2), 250.0, along(&main_w, 0.55), 290.0), st);
    road(w, bend(gate(7), 150.0, market, 120.0), st);

    // From the highway: the main road to the west gate, and at the edge of
    // the town avenues north and south to the outer avenue. The workshops
    // between them on straight streets (the east street stops short of the
    // main road: a junction there would be too near the gate); their cross
    // streets go on to the ring, two more ways in beside the west gate.
    let y0 = start[1];
    let (x0, x1, x2) = (164.0, 224.0, 284.0);
    let foot = [x0, y0];
    road(w, Curve::straight(start, foot), av);
    road(w, Curve::straight(foot, gate(4)), av);
    for dy in [-80.0f32, 80.0] {
        road(w, Curve::straight(foot, [x0, y0 + dy]), av);
        road(w, Curve::straight([x0, y0 + dy], [x2, y0 + dy]), av);
        road(w, Curve::straight([x0, y0 + dy / 2.0], [x2, y0 + dy / 2.0]), st);
        road(w, Curve::straight([x2, y0 + dy / 2.0], [x2, y0 + dy]), st);
    }
    road(w, Curve::straight([x1, y0 - 80.0], [x1, y0 + 80.0]), st);
    for dy in [-40.0f32, 40.0] {
        if let Some(q) = first_hit(w, fwd([x2, y0 + dy]), [1.0, 0.0], 120.0 * EUROPEAN_SCALE).map(inv) {
            road(w, Curve::straight([x2, y0 + dy], q), st);
        }
    }

    // The outer avenue round the town, from the north avenue where the
    // workshops' east street meets it, the belt's depth outside the ring,
    // round to the south avenue. `outer[j]` (0 < j < 7) runs from
    // 180 + 45j° to 225 + 45j°.
    let mut outer_knots = vec![[x2, y0], [x2, y0 - 80.0]];
    outer_knots.extend((0..7).map(|j| {
        let deg = 225.0 + 45.0 * j as f32;
        polar(deg, wall_r(deg) + BELT_M)
    }));
    outer_knots.extend([[x2, y0 + 80.0], [x2, y0]]);
    let outer = spline(&outer_knots);
    for c in &outer {
        road(w, *c, av);
    }

    // The 19th-century blocks north and east of the ring: streets from the
    // gates and from between them out to the outer avenue, those between
    // a little askew.
    let mut belt_ends = Vec::new();
    for (j, skew) in [0.08f32, -0.06, 0.05, -0.08].into_iter().enumerate() {
        let b = along(&outer[j + 1], 0.5 + skew);
        road(w, Curve::straight(along(&ring[(5 + j) % 8], 0.5), b), st);
        road(w, Curve::straight(gate(6 + j), outer[j + 1].end()), st);
        belt_ends.extend([b, outer[j + 1].end()]);
    }
    // Houses to the south between the ring and the avenue, on narrow
    // streets bending out from the ring.
    let south = [along(&outer[5], 0.4), outer[5].end(), along(&outer[6], 0.6)];
    road(w, bend(along(&ring[1], 0.5), 79.5, south[0], 55.5), nar);
    road(w, bend(gate(2), 100.0, south[1], 80.0), nar);
    road(w, bend(along(&ring[2], 0.5), 124.5, south[2], 100.5), nar);
    // Beyond the avenue to the north and south: houses on a narrow loop
    // out from the streets.
    let out = |p: [f32; 2], m: f32| {
        let (deg, r) = polar_of(p);
        polar(deg, r + m)
    };
    let north = [belt_ends[0], belt_ends[1], belt_ends[2]];
    for (spokes, (d0, d1)) in [(north, (225.0f32, 315.0f32)), (south, (45.0, 135.0))] {
        let tips = spokes.map(|p| out(p, LOOP_M));
        let mid = out(spokes[1], LOOP_M + 10.0);
        for (p, q) in spokes.iter().zip([tips[0], mid, tips[2]]) {
            road(w, Curve::straight(*p, q), nar);
        }
        let ends = [d0, d1].map(|deg| polar(deg, wall_r(deg) + BELT_M + LOOP_M));
        for c in spline(&[ends[0], tips[0], mid, tips[2], ends[1]]) {
            road(w, c, nar);
        }
    }
    // Workshops to the east, beyond the avenue on the main street's line,
    // on straight streets.
    let east = outer[4].start();
    let x3 = east[0] + 96.0;
    road(w, Curve::straight(east, [x3, y0]), st);
    for dy in [-48.0f32, 48.0] {
        if let Some(q) = first_hit(w, fwd([x3, y0 + dy]), [-1.0, 0.0], 200.0 * EUROPEAN_SCALE).map(inv) {
            road(w, Curve::straight(q, [x3, y0 + dy]), st);
        }
    }
    road(w, Curve::straight([x3, y0 - 48.0], [x3, y0 + 48.0]), st);

    // Five streets meet at the market: a roundabout there, the smallest
    // that fits (a signal with five arms stopped the old town at the rush).
    let m = fwd(market);
    if let Some(node) = w
        .roads
        .nodes
        .iter()
        .filter(|(_, n)| n.segments.len() >= 4)
        .min_by(|a, b| crate::geom::dist(a.1.pos, m).total_cmp(&crate::geom::dist(b.1.pos, m)))
        .map(|(id, _)| id)
    {
        use crate::roundabout::RoundaboutSize as R;
        for size in [R::Small, R::Compact, R::Medium, R::Mini] {
            if w.apply(Command::SetRoundabout { node, size: Some(size) }).is_ok() {
                break;
            }
        }
    }
    // The west and east gates, where the main road meets the ring, and the
    // foot of the road in from the highway, where the avenues round the
    // workshops leave it: big roundabouts (the signals there held the town
    // at the rush).
    for g in [foot, gate(4), gate(0)] {
        let p = fwd(g);
        if let Some(node) = w
            .roads
            .nodes
            .iter()
            .filter(|(_, n)| n.segments.len() >= 3)
            .min_by(|a, b| crate::geom::dist(a.1.pos, p).total_cmp(&crate::geom::dist(b.1.pos, p)))
            .map(|(id, _)| id)
        {
            use crate::roundabout::RoundaboutSize as R;
            for size in [R::Large, R::Medium] {
                if w.apply(Command::SetRoundabout { node, size: Some(size) }).is_ok() {
                    break;
                }
            }
        }
    }

    // Zoning, broadest first (later zones take over the cells they name).
    let beyond = |p: [f32; 2]| {
        let (deg, r) = polar_of(p);
        (deg, r - wall_r(deg))
    };
    let north_east = |deg: f32| !(45.0..225.0).contains(&deg);
    // Houses: the loops beyond the outer avenue (town housing takes the
    // south inside it below).
    zone_where(w, &inv, Zone::Houses, |p| {
        let (deg, d) = beyond(p);
        let lobe = [247.5f32, 67.5].iter().any(|&a| (deg - a).rem_euclid(360.0) <= 45.0);
        let limit = if lobe {
            BELT_M + LOOP_M
        } else if (45.0..=135.0).contains(&deg) {
            BELT_M
        } else {
            0.0
        };
        p[0] > x2 && d > 0.0 && d < limit
    });
    // Town housing in the blocks all round the ring (at European densities
    // the houses are the loops beyond the outer avenue).
    zone_where(w, &inv, Zone::Residential, |p| {
        let (_, d) = beyond(p);
        p[0] > x2 && d > 0.0 && d < BELT_M
    });
    // Outside the west gate shops and offices north of the main road, the
    // town centre south of it; workshops west and east.
    let west_gate = |p: [f32; 2]| (p[1] - y0).abs() < 84.0 && p[0] > x2 && p[0] < OLD_TOWN[0] && beyond(p).1 > 0.0;
    zone_where(w, &inv, Zone::Commercial, |p| west_gate(p) && p[1] < y0);
    zone_where(w, &inv, Zone::Mixed, |p| west_gate(p) && p[1] > y0);
    zone_where(w, &inv, Zone::Industrial, |p| {
        let dy = (p[1] - y0).abs();
        (dy < 84.0 && p[0] > x0 && p[0] < x2) || (dy < 72.0 && p[0] > east[0] && p[0] < x3 + 28.0)
    });
    // Shops below flats along the main road through the workshops, corner
    // buildings where the workshops' street crosses it.
    zone_where(w, &inv, Zone::Mixed, |p| {
        (p[1] - y0).abs() < 22.0 && p[0] > x0 && p[0] < x2
    });
    // The town centre: the old town, and the ring's outer side to the north
    // and east (shops along the ring spread the jobs among the homes).
    zone_where(w, &inv, Zone::Mixed, |p| {
        let (deg, d) = beyond(p);
        d < 0.0 || (p[0] > x2 && north_east(deg) && d < 26.0)
    });
    // The market square, in the wedge between the main street and the
    // shopping street.
    let sq = [
        market,
        along(&main_w, 0.62),
        add(market, dir_deg(105.0), 52.0),
        along(&shopping, 0.66),
    ];
    zone_quad(w, sq.map(fwd), Zone::Square);
    refused
}

/// The same town with its works upwind or downwind of the homes (pre-built):
/// the grid of [`town_centre`] on streets (avenues along the middle and
/// round the edge), town housing in the four middle columns with a square
/// and a block of shops among them, and one column of works at the west
/// end (`works_upwind`: the prevailing wind blows from the west) or the
/// east end, shops in the other. The `land` example's and the pictures'
/// town, and `tests/land.rs`.
pub fn works_and_homes(w: &mut World, works_upwind: bool) {
    let kind = |a: (i32, i32), b: (i32, i32)| {
        let edge = (a.0 == b.0 && (a.0 == 20 || a.0 == 80)) || (a.1 == b.1 && (a.1 == 113 || a.1 == 143));
        if edge { RoadKind::Avenue } else { RoadKind::Street }
    };
    let (works, shops) = if works_upwind { (0, 5) } else { (5, 0) };
    grid_town(w, kind, |col, row| match (col, row) {
        (c, _) if c == works => Zone::Industrial,
        (c, _) if c == shops => Zone::Commercial,
        (2, 2) => Zone::Square,
        (3, 3) => Zone::Commercial,
        _ => Zone::Residential,
    });
}

/// The grid of 6 x 6 blocks (10 x 5 cells) from `x = 20`, `y = 113`, the
/// avenue along `y = 128` to the highway; the other block edges of
/// `kind_of(from, to)`; block `(col, row)` zoned `zone(col, row)`.
fn grid_town(
    w: &mut World,
    kind_of: impl Fn((i32, i32), (i32, i32)) -> RoadKind,
    zone_of: impl Fn(usize, usize) -> Zone,
) {
    let xs: Vec<i32> = (0..=6).map(|k| 20 + 10 * k).collect();
    let ys: Vec<i32> = (0..=6).map(|k| 113 + 5 * k).collect();
    road_of(w, (11, 128), (20, 128), RoadKind::Avenue);
    for &y in &ys {
        for p in xs.windows(2) {
            let (a, b) = ((p[0], y), (p[1], y));
            let kind = if y == 128 { RoadKind::Avenue } else { kind_of(a, b) };
            road_of(w, a, b, kind);
        }
    }
    for &x in &xs {
        for p in ys.windows(2) {
            let (a, b) = ((x, p[0]), (x, p[1]));
            road_of(w, a, b, kind_of(a, b));
        }
    }
    for (col, &x0) in xs[..6].iter().enumerate() {
        for (row, &y0) in ys[..6].iter().enumerate() {
            zone(w, (x0 + 1, y0 + 1), (x0 + 9, y0 + 4), zone_of(col, row));
        }
    }
}

// ---------------------------------------------------------------- organic ----

/// Build a road along `c`; returns false if it was refused.
pub fn curve_road(w: &mut World, c: crate::Curve, kind: RoadKind) -> bool {
    w.apply(Command::BuildCurve { curve: c, kind }).is_ok()
}

/// Zone the eligible cells inside a convex quad.
pub fn zone_quad(w: &mut World, quad: [[f32; 2]; 4], z: Zone) {
    let _ = w.apply(Command::ZoneArea { quad, zone: Some(z) });
}

fn add(a: [f32; 2], b: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

fn dir_deg(deg: f32) -> [f32; 2] {
    let r = deg.to_radians();
    [libm::cosf(r), libm::sinf(r)]
}

/// Where a straight probe from `p` along `d` first meets an existing road
/// (within `reach` metres), if anywhere.
pub fn first_hit(w: &World, p: [f32; 2], d: [f32; 2], reach: f32) -> Option<[f32; 2]> {
    let probe = crate::Curve::straight(add(p, d, 0.5), add(p, d, reach));
    let mut best: Option<(f32, [f32; 2])> = None;
    for seg in w.roads.segments.values() {
        for (dp, _, q) in probe.intersections(&seg.curve) {
            if best.is_none_or(|b| dp < b.0) {
                best = Some((dp, q));
            }
        }
    }
    best.map(|b| b.1)
}

/// A town laid out only with world-space commands: a curved main avenue
/// from the highway, a district on a street grid turned by 17° hanging off
/// it, a ring road with streets across it, a cul-de-sac estate on curved
/// streets, and an industrial quarter by the highway. Zoned for about
/// 4,000 residents with their jobs. The roads cost more than a new game's
/// money: build it inside [`prebuilt`]. Returns the road commands that
/// were refused, with why (empty when the layout is sound).
pub fn organic(w: &mut World) -> Vec<(crate::Curve, crate::CommandError)> {
    use crate::Curve;
    let mut refused = Vec::new();
    let mut road = |w: &mut World, c: Curve, k: RoadKind| {
        if let Err(e) = w.apply(Command::BuildCurve { curve: c, kind: k }) {
            refused.push((c, e));
        }
    };
    let av = RoadKind::Avenue;
    let st = RoadKind::Street;
    let start = crate::MapSize::STANDARD
        .highway_entry_cell()
        .offset(crate::balance::HIGHWAY_STUB_CELLS - 1, 0)
        .center();
    let y0 = start[1];
    // The main avenue: straight off the highway, then a long S.
    let p1 = [236.0, y0];
    road(w, Curve::straight(start, p1), av);
    let p2 = [540.0, y0 - 76.0];
    let d2 = dir_deg(-20.0);
    road(w, Curve::from_tangents(p1, [1.0, 0.0], p2, d2).expect("S part 1"), av);
    let p3 = [860.0, y0 - 76.0];
    let d3 = dir_deg(20.0);
    road(w, Curve::from_tangents(p2, d2, p3, d3).expect("S part 2"), av);
    let p4 = [1160.0, y0 + 6.0];
    road(w, Curve::from_tangents(p3, d3, p4, [1.0, 0.0]).expect("S part 3"), av);
    road(w, Curve::straight(p4, [1400.0, y0 + 6.0]), av);

    // The turned grid north of the avenue: rows along u, columns along v.
    let th = 17.0f32;
    let (u, v) = (dir_deg(th), dir_deg(th + 90.0));
    let o = [380.0, 560.0];
    let (cols, rows) = (5, 6);
    let (bw, bh) = (80.0, 40.0);
    for m in 0..rows {
        let a = add(o, v, m as f32 * bh);
        road(w, Curve::straight(a, add(a, u, (cols - 1) as f32 * bw)), st);
    }
    for k in 0..cols {
        let a = add(o, u, k as f32 * bw);
        let b = add(a, v, (rows - 1) as f32 * bh);
        road(w, Curve::straight(a, b), st);
        // On down to the avenue (a T at an odd angle).
        if let Some(q) = first_hit(w, b, v, 400.0) {
            road(w, Curve::straight(b, q), st);
        }
    }

    // The ring south-east of the avenue, with streets across it.
    let rc = [660.0, 1170.0];
    let r = 110.0;
    let ring_pt = |deg: f32| add(rc, dir_deg(deg), r);
    for q in 0..4 {
        let (a0, a1) = (q as f32 * 90.0, (q + 1) as f32 * 90.0);
        let c = Curve::from_tangents(ring_pt(a0), dir_deg(a0 + 90.0), ring_pt(a1), dir_deg(a1 + 90.0))
            .expect("ring quarter");
        road(w, c, st);
    }
    road(w, Curve::straight(ring_pt(270.0), ring_pt(90.0)), st);
    road(w, Curve::straight(ring_pt(180.0), ring_pt(0.0)), st);
    // Up from the ring to the avenue, and out to the east.
    if let Some(q) = first_hit(w, ring_pt(270.0), [0.0, -1.0], 600.0) {
        road(w, Curve::straight(ring_pt(270.0), q), av);
    }
    // East of the ring: a works quarter on two streets off the avenue.
    let e0 = [ring_pt(0.0)[0] + 150.0, rc[1]];
    road(w, Curve::straight(ring_pt(0.0), e0), st);
    for x in [e0[0], e0[0] + 110.0] {
        let b = [x, rc[1] + 60.0];
        if let Some(q) = first_hit(w, b, [0.0, -1.0], 600.0) {
            road(w, Curve::straight(b, q), st);
        }
    }
    road(
        w,
        Curve::straight([e0[0], rc[1] + 60.0], [e0[0] + 110.0, rc[1] + 60.0]),
        st,
    );

    // The cul-de-sac estate: a curved collector south off the avenue, with
    // curved dead-end closes either side.
    let c0 = [180.0, y0];
    let c1 = [380.0, y0 + 230.0];
    let collector = Curve::from_tangents(c0, [0.0, 1.0], c1, [1.0, 0.0]).expect("collector");
    road(w, collector, st);
    road(w, Curve::continuing(c1, [1.0, 0.0], [520.0, y0 + 300.0]), st);
    let len = collector.length();
    for (k, &d) in [50.0f32, 130.0, 210.0].iter().enumerate() {
        let pose = collector.pose_at(d.min(len - 10.0), 0.0);
        let right = [-pose.dir[1], pose.dir[0]];
        for side in [1.0f32, -1.0] {
            // A close: out sideways, bending gently, ending in a dead end.
            let lean = if (k % 2 == 0) == (side > 0.0) { 20.0 } else { -20.0 };
            let end = add(add(pose.pos, right, side * 64.0), pose.dir, lean);
            road(
                w,
                Curve::continuing(pose.pos, [right[0] * side, right[1] * side], end),
                st,
            );
        }
    }

    // The estate's end runs on to the ring: both get a second way out.
    let est_end = [520.0, y0 + 300.0];
    road(w, Curve::straight(est_end, ring_pt(135.0)), st);

    // Industry by the highway: straight streets on the world grid north of
    // the avenue.
    let n0 = [140.0, y0 - 200.0];
    road(w, Curve::straight([140.0, y0], n0), st);
    road(w, Curve::straight(n0, [268.0, y0 - 200.0]), st);
    road(w, Curve::straight([140.0, y0 - 100.0], [244.0, y0 - 100.0]), st);

    // Zoning.
    let quad = |a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]| [a, b, c, d];
    let g = |k: f32, m: f32| add(add(o, u, k * bw), v, m * bh);
    // The turned grid: rows of housing with rows of shops and workshops
    // between them, so most people work a few streets from home.
    let rows_zone = [
        Zone::Residential,
        Zone::Commercial,
        Zone::Residential,
        Zone::Industrial,
        Zone::Residential,
    ];
    for (m, &z) in rows_zone.iter().enumerate() {
        let (m0, m1) = (m as f32 - if m == 0 { 0.5 } else { 0.0 }, m as f32 + 1.0);
        zone_quad(w, quad(g(-0.5, m0), g(4.5, m0), g(4.5, m1), g(-0.5, m1)), z);
    }
    // Housing on the long streets down to the avenue.
    zone_quad(
        w,
        quad(g(-0.5, 5.0), g(4.5, 5.0), g(4.5, 12.0), g(-0.5, 12.0)),
        Zone::Residential,
    );
    // Shops along the avenue (both sides).
    zone_quad(
        w,
        quad(
            [236.0, y0 - 120.0],
            [1400.0, y0 - 120.0],
            [1400.0, y0 + 30.0],
            [236.0, y0 + 30.0],
        ),
        Zone::Commercial,
    );
    // The ring: shops inside, housing outside.
    zone_quad(
        w,
        quad(
            add(rc, [-1.0, -1.0], 80.0),
            add(rc, [1.0, -1.0], 80.0),
            add(rc, [1.0, 1.0], 80.0),
            add(rc, [-1.0, 1.0], 80.0),
        ),
        Zone::Commercial,
    );
    zone_quad(
        w,
        quad(
            add(rc, [-1.0, -1.0], 150.0),
            add(rc, [1.0, -1.0], 150.0),
            add(rc, [1.0, 1.0], 150.0),
            add(rc, [-1.0, 1.0], 150.0),
        ),
        Zone::Residential,
    );
    // The estate.
    zone_quad(
        w,
        quad(
            [60.0, y0 + 20.0],
            [560.0, y0 + 20.0],
            [560.0, y0 + 360.0],
            [60.0, y0 + 360.0],
        ),
        Zone::Residential,
    );
    // Industry, and a strip of it east of the ring.
    zone_quad(
        w,
        quad(
            [100.0, y0 - 240.0],
            [330.0, y0 - 240.0],
            [330.0, y0 - 8.0],
            [100.0, y0 - 8.0],
        ),
        Zone::Industrial,
    );
    zone_quad(
        w,
        quad(
            [1000.0, y0 + 60.0],
            [1120.0, y0 + 60.0],
            [1120.0, 1300.0],
            [1000.0, 1300.0],
        ),
        Zone::Industrial,
    );
    refused
}

/// A scripted player's roundabouts: every junction that is not one yet
/// (and, with `avenues_only`, where an avenue meets) becomes the biggest
/// roundabout that fits it, as long as `reserve` stays in hand (a player
/// who keeps building the city first). Where an avenue meets: two-lane
/// rings only. Returns the roundabouts built and what they cost. Call it
/// as the city grows (new junctions get theirs).
pub fn add_roundabouts(w: &mut World, avenues_only: bool, reserve: i64) -> (u32, i64) {
    use crate::roundabout::RoundaboutSize as R;
    if avenues_only {
        add_roundabouts_of(w, &[R::Large, R::Medium], &[], reserve)
    } else {
        add_roundabouts_of(w, &[R::Large, R::Medium], &[R::Small, R::Mini], reserve)
    }
}

/// [`add_roundabouts`] with the sizes to try, biggest first, where an
/// avenue meets and where streets alone meet (an empty list: none there).
pub fn add_roundabouts_of(
    w: &mut World,
    avenue: &[crate::roundabout::RoundaboutSize],
    street: &[crate::roundabout::RoundaboutSize],
    reserve: i64,
) -> (u32, i64) {
    let nodes: Vec<crate::NodeId> = crate::junction::junction_nodes(w).collect();
    let (mut built, mut spent) = (0, 0);
    for n in nodes {
        if crate::roundabout::roundabout(w, n).is_some() {
            continue;
        }
        let kinds: Vec<RoadKind> = w.roads.nodes[n]
            .segments
            .iter()
            .map(|&s| w.roads.segments[s].kind)
            .collect();
        // Where the highway meets: only a grand ring (when it is asked for).
        let grand = [crate::roundabout::RoundaboutSize::Grand];
        let sizes: &[crate::roundabout::RoundaboutSize] = if kinds.contains(&RoadKind::Highway) {
            if !avenue.contains(&grand[0]) {
                continue;
            }
            &grand
        } else if kinds.contains(&RoadKind::Avenue) {
            avenue
        } else {
            street
        };
        for &size in sizes {
            let cmd = Command::SetRoundabout {
                node: n,
                size: Some(size),
            };
            let Ok(p) = w.preview(&cmd) else { continue };
            if w.economy.money - p.cost < reserve.max(PLAYER_RESERVE) {
                break;
            }
            if w.apply(cmd).is_ok() {
                built += 1;
                spent += p.cost;
            }
            break;
        }
    }
    (built, spent)
}

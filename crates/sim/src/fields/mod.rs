//! Fields over the map: air, noise and ground pollution, and land value.
//!
//! # The grid
//!
//! Cells of [`FIELD_M`] (16 m), grouped in pieces of [`PIECE`] x [`PIECE`]
//! cells (512 m, the pieces `docs/scale.md` plans the map in). A piece is
//! made the first time anything is put into it or next to it (a road, a
//! building, a car) and is never dropped; land far from everything has no
//! piece and costs nothing, so the cost follows the built city, not the map.
//!
//! # A cycle
//!
//! Every cell is updated once every [`balance::FIELD_CYCLE_TICKS`] (10 real
//! seconds), a slice of the cells each tick in a fixed order (piece by
//! piece, row by row). What feeds a cycle was gathered during the one
//! before ([`Sources`], double-buffered): a slice of the buildings each tick
//! (works on shift, shops and bars at night, workplaces, how much of each
//! cell is built), the cars on the road every
//! [`balance::FIELD_TRAFFIC_SAMPLE_TICKS`] (by class and speed), and once a
//! cycle the squares, greens and pedestrian streets.
//!
//! Each cell then works out, from its sources and its neighbours:
//! * **air**: carried by the wind (a semi-Lagrangian step: the air that now
//!   arrives was upwind one cycle ago), mixed a little with the neighbours,
//!   settling out; double-buffered so a sweep does not carry it further
//!   than the wind would;
//! * **noise**: the loudest of what is made in the cell and what arrives
//!   from a neighbour (less for the distance), less again for the buildings
//!   in the cell (a row of buildings screens what is behind it);
//! * **ground**: builds up under works, leaves very slowly;
//! * the **day's** air and noise (what the rules read), following the live
//!   ones slowly;
//! * what is **near**: parks and squares, shops, work, the town centre, a
//!   works, each the best of the cell's own and a neighbour's less the
//!   distance (so it reaches its `REACH_*` metres);
//! * **land value** from all of these (`land::value`), following them slowly,
//!   and its slow mean (a district whose value falls below it is declining).
//!
//! Everything is integer-quantised on the way in (`u16` layers), visited in
//! a fixed order and computed with `libm`, so a saved world continues
//! exactly (`save`, extension block 15).

use serde::{Deserialize, Serialize};

use crate::{MAP_SIZE_M, TICKS_PER_SECOND, World, balance};

mod sources;

pub(crate) use sources::Static;
pub use sources::{ClassEmission, class_emission};

/// Edge of a field cell, metres.
pub const FIELD_M: f32 = 16.0;
/// Cells per side of a piece (512 m).
pub const PIECE: usize = 32;
/// Cells in a piece.
pub const PIECE_CELLS: usize = PIECE * PIECE;
/// Real seconds in a cycle.
pub const CYCLE_S: f32 = balance::FIELD_CYCLE_TICKS as f32 / TICKS_PER_SECOND as f32;

/// What a field holds, per cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layer {
    /// Air pollution now (index points).
    Air,
    /// Noise now (dB(A), 0 where nothing is heard above the town's hum).
    Noise,
    /// The day's air and noise: what homes and their people live with.
    AirDay,
    NoiseDay,
    /// Ground pollution (points).
    Ground,
    /// Land value (0..1) and its slow mean.
    Value,
    ValueSlow,
    /// How near (1 here, 0 out of reach) parks, squares and greens; shops,
    /// cafés and bars; workplaces; the town centre and pedestrian streets;
    /// a works.
    Green,
    Shops,
    Work,
    Centre,
    Works,
}

impl Layer {
    pub const ALL: [Layer; 12] = [
        Layer::Air,
        Layer::Noise,
        Layer::AirDay,
        Layer::NoiseDay,
        Layer::Ground,
        Layer::Value,
        Layer::ValueSlow,
        Layer::Green,
        Layer::Shops,
        Layer::Work,
        Layer::Centre,
        Layer::Works,
    ];
    const COUNT: usize = 12;

    fn index(self) -> usize {
        self as usize
    }

    /// Stored units per unit of the value.
    fn scale(self) -> f32 {
        match self {
            Layer::Air | Layer::AirDay => 100.0,
            Layer::Noise | Layer::NoiseDay | Layer::Ground => 400.0,
            _ => 60_000.0,
        }
    }
}

/// Number of amenity layers (`Green` .. `Works`) and the first of them.
const AMENITIES: usize = 5;
const FIRST_AMENITY: usize = Layer::Green as usize;

/// What feeds one cycle of a piece's cells (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sources {
    /// Air emitted, index points per real second (cycle mean).
    pub(crate) air: Vec<f32>,
    /// Sound energy made in the cell (`10^(dB/10)`, cycle mean).
    pub(crate) noise: Vec<f32>,
    /// Ground pollution put down this cycle (points).
    pub(crate) ground: Vec<f32>,
    /// Share of the cell built on, and the amenities found in it (0..255):
    /// `[built, green, shops, work, centre, works]`.
    pub(crate) marks: Vec<[u8; 6]>,
}

impl Sources {
    fn new() -> Sources {
        Sources {
            air: vec![0.0; PIECE_CELLS],
            noise: vec![0.0; PIECE_CELLS],
            ground: vec![0.0; PIECE_CELLS],
            marks: vec![[0; 6]; PIECE_CELLS],
        }
    }

    fn clear(&mut self) {
        self.air.iter_mut().for_each(|v| *v = 0.0);
        self.noise.iter_mut().for_each(|v| *v = 0.0);
        self.ground.iter_mut().for_each(|v| *v = 0.0);
        self.marks.iter_mut().for_each(|v| *v = [0; 6]);
    }

    fn any(&self) -> bool {
        self.marks.iter().any(|m| m.iter().any(|&v| v > 0))
            || self.air.iter().any(|&v| v > 0.0)
            || self.noise.iter().any(|&v| v > 0.0)
            || self.ground.iter().any(|&v| v > 0.0)
    }

    /// Valid numbers (a damaged save).
    pub(crate) fn sane(&self) -> bool {
        let n = PIECE_CELLS;
        self.air.len() == n
            && self.noise.len() == n
            && self.ground.len() == n
            && self.marks.len() == n
            && self
                .air
                .iter()
                .chain(&self.noise)
                .chain(&self.ground)
                .all(|v| v.is_finite() && *v >= 0.0 && *v < 1.0e12)
    }
}

/// One piece of the fields: every layer of its cells, the air being made
/// for the next cycle, and the sources of this cycle and the next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Piece {
    /// `Layer::COUNT` layers of `PIECE_CELLS`, layer by layer.
    pub(crate) layers: Vec<u16>,
    pub(crate) air_next: Vec<u16>,
    pub(crate) src: Sources,
    pub(crate) src_next: Sources,
}

impl Piece {
    fn new() -> Piece {
        let mut layers = vec![0u16; Layer::COUNT * PIECE_CELLS];
        let v = quantise(Layer::Value, balance::VALUE_UNKNOWN);
        for l in [Layer::Value, Layer::ValueSlow] {
            layers[l.index() * PIECE_CELLS..(l.index() + 1) * PIECE_CELLS].fill(v);
        }
        Piece {
            layers,
            air_next: vec![0; PIECE_CELLS],
            src: Sources::new(),
            src_next: Sources::new(),
        }
    }

    #[inline]
    fn raw(&self, l: usize, i: usize) -> u16 {
        self.layers[l * PIECE_CELLS + i]
    }

    pub(crate) fn sane(&self) -> bool {
        self.layers.len() == Layer::COUNT * PIECE_CELLS
            && self.air_next.len() == PIECE_CELLS
            && self.src.sane()
            && self.src_next.sane()
    }
}

fn quantise(l: Layer, v: f32) -> u16 {
    let q = libm::roundf(v * l.scale());
    if q.is_nan() { 0 } else { q.clamp(0.0, 65_535.0) as u16 }
}

fn dequantise(l: Layer, q: u16) -> f32 {
    q as f32 / l.scale()
}

/// The fields of a world (see the module docs). Saved in extension block
/// 15; a world from an older save starts with none and makes them as it
/// runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Fields {
    /// Pieces per side (0 until the first tick sets the grid up).
    pub(crate) side: u32,
    /// By piece, row by row; `None` where nothing has been yet.
    pub(crate) pieces: Vec<Option<Piece>>,
}

/// Pieces per side of the map.
fn pieces_per_side() -> u32 {
    libm::ceilf(MAP_SIZE_M / (FIELD_M * PIECE as f32)) as u32
}

impl Fields {
    /// Cells per side.
    pub fn cells_per_side(&self) -> u32 {
        self.side * PIECE as u32
    }

    fn ready(&mut self) {
        if self.side == 0 {
            self.side = pieces_per_side();
            self.pieces = vec![None; (self.side * self.side) as usize];
        }
    }

    /// The piece and cell of global cell `(x, y)`, if on the grid.
    #[inline]
    fn locate(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let n = self.cells_per_side() as i32;
        if x < 0 || y < 0 || x >= n || y >= n {
            return None;
        }
        let (px, py) = (x as usize / PIECE, y as usize / PIECE);
        let (lx, ly) = (x as usize % PIECE, y as usize % PIECE);
        Some((py * self.side as usize + px, ly * PIECE + lx))
    }

    /// The cell `(x, y)` under a position (metres), if on the grid.
    pub fn cell_of(&self, pos: [f32; 2]) -> Option<(i32, i32)> {
        let (x, y) = (libm::floorf(pos[0] / FIELD_M), libm::floorf(pos[1] / FIELD_M));
        if !(x.is_finite() && y.is_finite()) {
            return None;
        }
        let (x, y) = (x as i32, y as i32);
        self.locate(x, y).map(|_| (x, y))
    }

    #[inline]
    fn raw(&self, l: usize, x: i32, y: i32) -> u16 {
        match self.locate(x, y) {
            Some((p, i)) => self.pieces[p].as_ref().map_or(0, |pc| pc.raw(l, i)),
            None => 0,
        }
    }

    /// Layer `l` at cell `(x, y)`; 0 off the grid or where nothing has
    /// been (land value: [`balance::VALUE_UNKNOWN`]).
    pub fn get(&self, l: Layer, x: i32, y: i32) -> f32 {
        match self.locate(x, y) {
            Some((p, i)) => match &self.pieces[p] {
                Some(pc) => dequantise(l, pc.raw(l.index(), i)),
                None => unknown(l),
            },
            None => unknown(l),
        }
    }

    /// Layer `l` at a position (the cell it is in).
    pub fn at(&self, l: Layer, pos: [f32; 2]) -> f32 {
        match self.cell_of(pos) {
            Some((x, y)) => self.get(l, x, y),
            None => unknown(l),
        }
    }

    /// Is there a piece at cell `(x, y)` (anything has been near)?
    pub fn has(&self, x: i32, y: i32) -> bool {
        self.locate(x, y).is_some_and(|(p, _)| self.pieces[p].is_some())
    }

    /// The pieces that exist, as `(x0, y0)` of their first cell.
    pub fn pieces(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        let side = self.side as usize;
        self.pieces
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_some())
            .map(move |(k, _)| (((k % side) * PIECE) as i32, ((k / side) * PIECE) as i32))
    }

    /// What is wrong with fields read from a save, if anything.
    pub(crate) fn damage(&self) -> Option<&'static str> {
        if self.side == 0 {
            return (!self.pieces.is_empty()).then_some("pieces without a grid");
        }
        if self.side != pieces_per_side() || self.pieces.len() != (self.side * self.side) as usize {
            return Some("a grid of another size");
        }
        self.pieces
            .iter()
            .flatten()
            .any(|p| !p.sane())
            .then_some("a damaged piece")
    }

    /// The piece holding a position, made if need be (`None` off the grid).
    pub(crate) fn piece_at(&mut self, pos: [f32; 2]) -> Option<(&mut Piece, usize)> {
        self.ready();
        let (x, y) = self.cell_of(pos)?;
        let (p, i) = self.locate(x, y)?;
        Some((self.pieces[p].get_or_insert_with(Piece::new), i))
    }
}

fn unknown(l: Layer) -> f32 {
    match l {
        Layer::Value | Layer::ValueSlow => balance::VALUE_UNKNOWN,
        _ => 0.0,
    }
}

// ------------------------------------------------------------------ wind ----

/// The wind now: where it blows to, and how fast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wind {
    /// Heading it blows towards (radians, sim axes).
    pub toward_rad: f32,
    pub speed_mps: f32,
}

impl Wind {
    /// Unit vector it blows along.
    pub fn dir(&self) -> [f32; 2] {
        [libm::cosf(self.toward_rad), libm::sinf(self.toward_rad)]
    }

    /// Metres the air moves in a real second.
    pub fn velocity(&self) -> [f32; 2] {
        let d = self.dir();
        [d[0] * self.speed_mps, d[1] * self.speed_mps]
    }
}

/// The wind at `tick` of a world with `seed`: the prevailing direction
/// (`balance::WIND_FROM_RAD`, the way it blows) wandering slowly by up to
/// `WIND_SWING_RAD` over days, and its speed. A pure function of the clock
/// and the seed (nothing saved).
pub fn wind_at(seed: u64, tick: u64) -> Wind {
    use std::f64::consts::TAU;
    let days = tick as f64 / balance::TICKS_PER_DAY as f64;
    let ph = |k: u64| {
        ((seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(17 * k as u32) >> 11) % 10_000) as f64 / 10_000.0 * TAU
    };
    let [p0, p1] = balance::WIND_PERIODS_DAYS;
    let swing = 0.65 * libm::sin(TAU * days / p0 as f64 + ph(1)) + 0.35 * libm::sin(TAU * days / p1 as f64 + ph(2));
    let toward = balance::WIND_FROM_RAD + balance::WIND_SWING_RAD * swing as f32;
    let [mean, var] = balance::WIND_SPEED_MPS;
    let speed = mean + var * libm::sin(TAU * days / 1.9 + ph(3)) as f32;
    Wind {
        toward_rad: toward,
        speed_mps: speed.max(0.5),
    }
}

/// The wind now.
pub fn wind(world: &World) -> Wind {
    wind_at(world.seed, world.time.tick)
}

// ------------------------------------------------------------------ tick ----

/// One tick of the fields (see the module docs).
pub(crate) fn tick(world: &mut World) {
    let _p = crate::prof::span("step.fields");
    world.fields.ready();
    let cycle = balance::FIELD_CYCLE_TICKS;
    let t = world.time.tick % cycle;
    if t == 0 {
        start_cycle(world);
    }
    if world.time.tick.is_multiple_of(balance::FIELD_TRAFFIC_SAMPLE_TICKS) {
        sources::traffic(world);
    }
    sources::buildings(world, t, cycle);
    update_cells(world, t, cycle);
}

/// A new cycle: what was gathered becomes what feeds it, the air made in
/// the last one becomes the air, the neighbours of pieces with anything in
/// them are made, and the squares, greens and pedestrian streets are put
/// into the next cycle's sources.
fn start_cycle(world: &mut World) {
    let f = &mut world.fields;
    let side = f.side as i32;
    let mut wanted = Vec::new();
    for (k, p) in f.pieces.iter_mut().enumerate() {
        let Some(p) = p else { continue };
        std::mem::swap(&mut p.src, &mut p.src_next);
        p.src_next.clear();
        let a = Layer::Air.index() * PIECE_CELLS;
        p.layers[a..a + PIECE_CELLS].copy_from_slice(&p.air_next);
        if p.src.any() {
            let (px, py) = ((k as i32) % side, (k as i32) / side);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (x, y) = (px + dx, py + dy);
                    if (0..side).contains(&x) && (0..side).contains(&y) {
                        wanted.push((y * side + x) as usize);
                    }
                }
            }
        }
    }
    for k in wanted {
        f.pieces[k].get_or_insert_with(Piece::new);
    }
    sources::statics(world);
}

/// A cell's neighbours: offset and distance in cells.
const N8: [(i32, i32, f32); 8] = [
    (-1, 0, 1.0),
    (1, 0, 1.0),
    (0, -1, 1.0),
    (0, 1, 1.0),
    (-1, -1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (1, 1, std::f32::consts::SQRT_2),
];

/// What one cell's update writes.
struct CellOut {
    piece: usize,
    i: usize,
    air_next: u16,
    layers: [(usize, u16); 11],
}

/// The cells whose turn it is at tick `t` of the cycle.
fn update_cells(world: &mut World, t: u64, cycle: u64) {
    let f = &world.fields;
    let total = f.pieces.len() * PIECE_CELLS;
    let (lo, hi) = (
        (t as usize * total) / cycle as usize,
        ((t as usize + 1) * total) / cycle as usize,
    );
    if lo >= hi {
        return;
    }
    let ctx = Ctx::new(world);
    let mut out: Vec<CellOut> = Vec::new();
    let mut k = lo;
    while k < hi {
        let piece = k / PIECE_CELLS;
        let end = hi.min((piece + 1) * PIECE_CELLS);
        if f.pieces[piece].is_some() {
            for c in k..end {
                out.push(update_cell(f, &ctx, piece, c % PIECE_CELLS));
            }
        }
        k = end;
    }
    let f = &mut world.fields;
    for o in out {
        let Some(p) = f.pieces[o.piece].as_mut() else { continue };
        p.air_next[o.i] = o.air_next;
        for (l, v) in o.layers {
            p.layers[l * PIECE_CELLS + o.i] = v;
        }
    }
}

/// What every cell of a tick shares.
struct Ctx {
    /// Cells the air moves in a cycle.
    shift: [f32; 2],
}

impl Ctx {
    fn new(world: &World) -> Ctx {
        let v = wind(world).velocity();
        Ctx {
            shift: [v[0] * CYCLE_S / FIELD_M, v[1] * CYCLE_S / FIELD_M],
        }
    }
}

/// Air at a fractional cell position (bilinear between cell centres).
fn air_at(f: &Fields, x: f32, y: f32) -> f32 {
    let (fx, fy) = (libm::floorf(x), libm::floorf(y));
    let (ax, ay) = (x - fx, y - fy);
    let (x0, y0) = (fx as i32, fy as i32);
    let l = Layer::Air.index();
    let g = |dx: i32, dy: i32| f.raw(l, x0 + dx, y0 + dy) as f32;
    let top = g(0, 0) * (1.0 - ax) + g(1, 0) * ax;
    let bot = g(0, 1) * (1.0 - ax) + g(1, 1) * ax;
    (top * (1.0 - ay) + bot * ay) / Layer::Air.scale()
}

fn update_cell(f: &Fields, ctx: &Ctx, piece: usize, i: usize) -> CellOut {
    let p = f.pieces[piece].as_ref().expect("only pieces that exist are updated");
    let side = f.side as usize;
    let (x, y) = (
        ((piece % side) * PIECE + i % PIECE) as i32,
        ((piece / side) * PIECE + i / PIECE) as i32,
    );
    let src = &p.src;
    let marks = src.marks[i];
    let get = |l: Layer, dx: i32, dy: i32| -> f32 {
        let (lx, ly) = ((i % PIECE) as i32 + dx, (i / PIECE) as i32 + dy);
        let q = if (0..PIECE as i32).contains(&lx) && (0..PIECE as i32).contains(&ly) {
            p.raw(l.index(), ly as usize * PIECE + lx as usize)
        } else {
            f.raw(l.index(), x + dx, y + dy)
        };
        dequantise(l, q)
    };
    // Air: what the wind brings (from upwind one cycle ago), mixed with
    // the neighbours, settling, plus what is made here.
    let carried = air_at(f, x as f32 - ctx.shift[0], y as f32 - ctx.shift[1]);
    let around =
        (get(Layer::Air, -1, 0) + get(Layer::Air, 1, 0) + get(Layer::Air, 0, -1) + get(Layer::Air, 0, 1)) * 0.25;
    let air = (carried * (1.0 - balance::AIR_SPREAD) + around * balance::AIR_SPREAD)
        * (1.0 - balance::AIR_SETTLE_PER_CYCLE)
        + src.air[i] * CYCLE_S;
    let air = if air < 0.01 { 0.0 } else { air };
    // Noise: the loudest of what is made here and what comes from a
    // neighbour (less the distance), screened by the buildings here.
    let step = FIELD_M * balance::NOISE_DB_PER_M;
    let mut best = 0.0f32;
    for (dx, dy, d) in N8 {
        best = best.max(get(Layer::Noise, dx, dy) - step * d);
    }
    let built = marks[0] as f32 / 255.0;
    let arriving = best - balance::NOISE_SCREEN_DB * built;
    let made = if src.noise[i] > 1.0 {
        10.0 * libm::log10f(src.noise[i])
    } else {
        0.0
    };
    let noise = db_add(made, arriving).max(0.0);
    let noise = if noise < 1.0 { 0.0 } else { noise };
    // The day's levels.
    let k = balance::FIELD_DAY_SHARE;
    let ease = |l: Layer, to: f32| {
        let was = get(l, 0, 0);
        was + (to - was) * k
    };
    let air_day = ease(Layer::AirDay, air);
    let noise_day = ease(Layer::NoiseDay, noise);
    // Ground: builds up, goes slowly (at least a step at a time).
    let g0 = p.raw(Layer::Ground.index(), i);
    let gone = ((g0 as f32 * balance::GROUND_DECAY_PER_CYCLE) as u16).max(1).min(g0);
    let ground = dequantise(Layer::Ground, g0 - gone) + src.ground[i];
    // What is near: the best of here and a neighbour less the distance.
    let reach = [
        balance::REACH_GREEN_M,
        balance::REACH_SHOPS_M,
        balance::REACH_WORK_M,
        balance::REACH_CENTRE_M,
        balance::REACH_WORKS_M,
    ];
    let mut near = [0.0f32; AMENITIES];
    for (a, n) in near.iter_mut().enumerate() {
        let l = Layer::ALL[FIRST_AMENITY + a];
        let per = FIELD_M / reach[a];
        let mut v = marks[1 + a] as f32 / 255.0;
        for (dx, dy, d) in N8 {
            v = v.max(get(l, dx, dy) - per * d);
        }
        *n = v.max(0.0);
    }
    let pos = [(x as f32 + 0.5) * FIELD_M, (y as f32 + 0.5) * FIELD_M];
    let parts = crate::land::LandParts {
        noise_db: noise_day.max(balance::NOISE_FLOOR_DB),
        air: air_day,
        ground,
        green: near[0],
        shops: near[1],
        work: near[2],
        centre: near[3],
        works: near[4],
        water: crate::land::water_at(pos),
        hooks: crate::land::Hooks::at(pos),
    };
    let target = crate::land::value(&parts);
    let was = get(Layer::Value, 0, 0);
    let value = was + (target - was) * balance::VALUE_SHARE;
    let slow0 = get(Layer::ValueSlow, 0, 0);
    let slow = slow0 + (value - slow0) * balance::VALUE_SLOW_SHARE;
    let q = |l: Layer, v: f32| (l.index(), quantise(l, v));
    CellOut {
        piece,
        i,
        air_next: quantise(Layer::Air, air),
        layers: [
            q(Layer::Noise, noise),
            q(Layer::AirDay, air_day),
            q(Layer::NoiseDay, noise_day),
            q(Layer::Ground, ground),
            q(Layer::Value, value),
            q(Layer::ValueSlow, slow),
            q(Layer::Green, near[0]),
            q(Layer::Shops, near[1]),
            q(Layer::Work, near[2]),
            q(Layer::Centre, near[3]),
            q(Layer::Works, near[4]),
        ],
    }
}

/// Two sound levels together (dB; 0 is silence).
pub fn db_add(a: f32, b: f32) -> f32 {
    if a <= 0.0 {
        return b.max(0.0);
    }
    if b <= 0.0 {
        return a;
    }
    10.0 * libm::log10f(libm::powf(10.0, a / 10.0) + libm::powf(10.0, b / 10.0))
}

#[cfg(test)]
mod tests;

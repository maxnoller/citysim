//! Parking: kerb bays along streets, spaces on lots, and how far people
//! walk between a car and a door.

/// Kerb bays: parallel bays this wide beside a street's carriageway (the
/// pavement steps out round them: a build-out at each end), on streets only
/// (avenues and the highway keep their kerbs clear for traffic).
pub const KERB_BAY_W_M: f32 = 2.0;
/// Length of one parallel bay, metres (a car and room to get in and out).
pub const KERB_SPOT_M: f32 = 5.8;
/// No bay within this of a zebra or a junction's stop line, metres (the
/// five metres continental rules keep clear at a corner).
pub const KERB_CLEAR_M: f32 = 5.0;
/// The pavement's step out round a run of bays, metres along the road.
pub const KERB_RAMP_M: f32 = 1.2;
/// A run of bays needs room for at least this many cars.
pub const KERB_MIN_SPOTS: usize = 2;
/// Car parks on lots: bays this wide, rows this deep, an aisle between two
/// rows (shops and offices: up to `WORK_YARD_ROWS` rows of the yard; works:
/// the first row of their yard, the rest is storage).
pub const LOT_BAY_W_M: f32 = 2.6;
pub const LOT_ROW_M: f32 = 5.0;
pub const LOT_AISLE_M: f32 = 6.0;
pub const WORK_YARD_ROWS: f32 = 3.0;
/// The courtyard of a row or corner of a perimeter block (level 3) and of a
/// town-centre building from level 2: one row of bays in its yard.
pub const COURTYARD_ROWS: f32 = 1.0;
/// Spaces in the underground garage that comes with a building, per built
/// cell by level 1, 2, 3: rows and corners of a perimeter block, the town
/// centre, shops and offices, works (their staff car park, drawn only where
/// the yard has room: `WORKS_YARD_ROWS`), houses (the garage or carport
/// beside the house, besides any drive its model draws); terraces none (their
/// cars stand at the kerb, and people walk to them). A placed car park or
/// multi-storey garage adds its spaces through the same door
/// (`parking::garage_spaces`). Out of sight, but parked: a car there is
/// reached at the building's door.
pub const GARAGE_PER_CELL: [[f32; 3]; 5] = [
    [0.0, 0.0, 1.5],
    [0.5, 1.0, 1.5],
    [0.0, 1.0, 2.0],
    [0.5, 1.0, 1.0],
    [1.0, 1.0, 1.0],
];
/// Rows of a works' yard that are its staff car park (the rest is storage).
pub const WORKS_YARD_ROWS: f32 = 2.0;
/// A driver takes the nearest free space within this walk of the door
/// (straight line, metres) ...
pub const PARK_WALK_OK_M: f32 = 40.0;
/// ... further away when the street is full, up to this ... (Short: people
/// walk in real time on a compressed clock, so 80 m is an hour
/// of the day; see `docs/simulation.md`, "Map, coordinates and time".)
pub const PARK_WALK_MAX_M: f32 = 80.0;
/// How far people walk from a car park or garage the player placed (the
/// kerb's `PARK_WALK_MAX_M` is the limit for kerb spaces).
pub const PARK_PUBLIC_WALK_M: f32 = 120.0;
/// ... and beyond it gives up: the car is left out of sight (a garage or a
/// car park not on the map, not drawn) and the trip goes on. Nobody circles.
/// A free space across the street from the door counts as this much
/// further, metres (people park on their own side when they can).
pub const PARK_ACROSS_M: f32 = 30.0;
/// Drivers are looking for a space (the interface says so) once this far
/// (straight line) from where they are going, metres.
pub const PARK_SEARCH_M: f32 = 120.0;
/// Someone whose car stands within this much of as far away as where they
/// are going walks there instead (if it is a walk they would make), metres.
pub const CAR_AS_FAR_M: f32 = 40.0;
/// A car pulling into a kerb bay stands in its lane this long first
/// (parallel parking: the cars behind wait), seconds.
pub const KERB_PARK_DWELL_S: f32 = 3.0;
/// A car this close to the door (metres: a few doors along the street) is
/// reached without a walk drawn.
pub const CAR_AT_DOOR_M: f32 = 30.0;
/// The walks between door and car are drawn for everyone up to
/// `CAR_WALK_FULL_POP` residents, for a share falling linearly to
/// `CAR_WALK_SHARE_LARGE` at `CAR_WALK_LARGE_POP` (the same people every
/// time; the others reach the car at once): as with the car share, what is
/// drawn thins as the city grows so the step's cost does not run away.
pub const CAR_WALK_FULL_POP: u32 = 5_000;
pub const CAR_WALK_LARGE_POP: u32 = 20_000;
pub const CAR_WALK_SHARE_LARGE: f32 = 0.3;
/// Cars are looked after (new households' cars parked, cars of households
/// gone taken away, cars left out of sight brought back to a free space near
/// home) every this many ticks.
pub const CAR_SWEEP_TICKS: u64 = 1_600;
/// ... a part of the households at a time (by slot), so no one step looks
/// after all of them.
pub const CAR_SWEEP_PARTS: usize = 16;
/// At most this many cars left out of sight a part looks for a space near
/// home for (a city full of them does not stall the step).
pub const CAR_SWEEP_REPARK: usize = 64;

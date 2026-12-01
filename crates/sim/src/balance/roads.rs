//! Free-form road geometry: curves, bends, snapping, reserves.

/// Tightest centre-line radius a street / avenue may be built with, metres.
pub const STREET_MIN_RADIUS_M: f32 = 12.0;
pub const AVENUE_MIN_RADIUS_M: f32 = 24.0;
/// Shortest segment a command may leave behind, metres (between any two
/// nodes, including those made by splits and crossings).
pub const MIN_SEGMENT_M: f32 = 4.0;
/// Most arms a node may have.
pub const MAX_NODE_ARMS: usize = 6;
/// Smallest angle between two arms at a node, degrees.
pub const MIN_ARM_ANGLE_DEG: f32 = 25.0;
/// A road end this close to an existing node joins it; this close to an
/// existing road (and farther from its nodes) splits it into a T, metres.
pub const SNAP_NODE_M: f32 = 1.5;
pub const SNAP_ROAD_M: f32 = 0.75;
/// A road end put on an existing road this close (metres, along it) to that
/// road's end, the new road leaving along it towards that end, continues
/// from the end instead (a click a little short of a road's end).
pub const CONTINUE_SNAP_M: f32 = 2.0 * MIN_SEGMENT_M;
/// Two roads may not run closer side by side than this (centre lines,
/// metres) except where they meet at a node.
pub const MIN_ROAD_SPACING_M: f32 = 8.0;
/// Lateral acceleration drivers accept in curves, m/s² (speed limit on a
/// curve of radius `r` is `sqrt(CORNER_ACCEL * r)`).
pub const CORNER_ACCEL: f32 = 2.5;
/// Zone blocks: cells per block side, from the road (48 m: land between
/// streets up to about 100 m apart can be zoned all the way in; where the
/// rows of two roads meet, the cell nearer its own road keeps the land).
/// The data structures allow up to [`MAX_BLOCK_DEPTH`].
pub const BLOCK_DEPTH: u8 = 6;
pub const MAX_BLOCK_DEPTH: u8 = 6;
/// Rows of a lot that hold the building (its capacity); the rest of a
/// deeper lot is its yard.
pub const BUILT_DEPTH: u8 = 2;
/// Lattices of two blocks coincide (share cells) when their directions are
/// parallel or perpendicular within this many degrees and their offset is a
/// whole number of cells within this fraction of a cell, at both ends of
/// the newer block.
pub const LATTICE_ANGLE_TOL_DEG: f32 = 0.2;
pub const LATTICE_OFFSET_TOL: f32 = 0.02;
/// Body size of each vehicle class (`traffic::VehicleClass`, in its
/// order: compact, car, estate, van, lorry, long lorry, bus, articulated
/// bus, tram, fire engine, police car, ambulance, refuse lorry), length and
/// width in metres. Renderers draw each class at its size; queues keep
/// `BUMPER_GAP_M` between bumpers.
pub const VEHICLE_BODY_M: [[f32; 2]; 13] = [
    [4.05, 1.76],
    [4.6, 1.84],
    [4.8, 1.86],
    [5.5, 2.0],
    [6.6, 2.35],
    [7.6, 2.45],
    [12.0, 2.55],
    [18.0, 2.55],
    [30.0, 2.65],
    [7.4, 2.5],
    [4.9, 1.86],
    [6.0, 2.2],
    [7.5, 2.5],
];
/// The ordinary car's body (`VehicleClass::Car`): the queue spacing
/// (`MIN_GAP_M`, centre to centre) is its length plus `BUMPER_GAP_M`.
pub const CAR_BODY_M: [f32; 2] = VEHICLE_BODY_M[1];
/// The longest body a goods vehicle has (pedestrians judge the gap behind a
/// turning vehicle by it).
pub const LONGEST_BODY_M: [f32; 2] = VEHICLE_BODY_M[5];

/// The narrow residential street (`RoadKind::Narrow`): one narrow
/// carriageway shared by both directions, 30 km/h, wide pavements, cheap;
/// the default for housing. 2 x 2.25 m of carriageway and 1.75 m of
/// pavement each side, and a row of kerb bays on its right
/// (`RoadKind::reserve`).
pub const NARROW_SPEED_LIMIT: f32 = 8.33;
pub const NARROW_HALF_WIDTH_M: f32 = 2.25;
pub const NARROW_LANE_OFFSET_M: f32 = 1.1;
pub const NARROW_PAVEMENT_M: f32 = 1.75;
pub const NARROW_MIN_RADIUS_M: f32 = 10.0;
pub const NARROW_COST_PER_CELL: i64 = 32;
pub const NARROW_UPKEEP_PER_CELL_PER_DAY: i64 = 3;
/// The pedestrian street (`RoadKind::Pedestrian`): paved wall to wall, people
/// on foot everywhere; a car only to reach a building on it (deliveries,
/// residents), at walking pace; no through traffic: routes pay
/// `PEDESTRIAN_THROUGH_S` for every pedestrian street they pass along. The
/// vehicle way is the middle 4 m; 2 m each side are pavement.
pub const PEDESTRIAN_SPEED_LIMIT: f32 = 3.0;
pub const PEDESTRIAN_HALF_WIDTH_M: f32 = 2.0;
pub const PEDESTRIAN_LANE_OFFSET_M: f32 = 1.0;
pub const PEDESTRIAN_PAVEMENT_M: f32 = 2.0;
pub const PEDESTRIAN_MIN_RADIUS_M: f32 = 8.0;
pub const PEDESTRIAN_COST_PER_CELL: i64 = 55;
pub const PEDESTRIAN_UPKEEP_PER_CELL_PER_DAY: i64 = 4;
pub const PEDESTRIAN_THROUGH_S: f32 = 240.0;

/// The red cycle track beyond each of an avenue's pavements, metres (part of
/// its reserve; drawn by the game).
pub const AVENUE_CYCLE_M: f32 = 1.1;
/// The highway's shoulder beyond its carriageway, metres (part of its
/// reserve).
pub const HIGHWAY_SHOULDER_M: f32 = 0.5;

/// The ramp (`RoadKind::Ramp`, #115): a 3.5 m lane each way and a shoulder,
/// 60 km/h, costly like a short piece of motorway.
pub const RAMP_SPEED_LIMIT: f32 = 16.7;
pub const RAMP_HALF_WIDTH_M: f32 = 3.5;
pub const RAMP_LANE_OFFSET_M: f32 = 1.75;
pub const RAMP_COST_PER_CELL: i64 = 90;
/// A highway built on from its stub (`RoadKind::Highway`), per cell.
pub const HIGHWAY_COST_PER_CELL: i64 = 140;
/// Where a ramp meets the highway it may join at this shallow an angle
/// (other roads keep `MIN_ARM_ANGLE_DEG`), degrees.
pub const RAMP_MIN_ANGLE_DEG: f32 = 12.0;
/// Deliveries may drive along a pedestrian street from this hour to this
/// one (#114); its residents always, nobody else.
pub const DELIVERY_WINDOW_H: [f32; 2] = [6.0, 11.0];

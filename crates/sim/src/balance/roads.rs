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
/// Car and truck body sizes the traffic rules keep apart (length, width),
/// metres; renderers should draw vehicles within them. Queues keep
/// `MIN_GAP_M` between centres, so no body may be longer than that.
pub const CAR_BODY_M: [f32; 2] = [4.4, 1.9];
pub const TRUCK_BODY_M: [f32; 2] = [5.3, 2.2];

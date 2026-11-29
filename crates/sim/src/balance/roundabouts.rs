//! Roundabouts: ring sizes, speeds and rules.

/// Price to build a roundabout by size (mini, small, medium, large,
/// compact, grand: `RoundaboutSize` in its saved order), on top of taking
/// down what stands on its land. A signalled junction costs nothing to
/// build but `SIGNAL_UPKEEP_PER_DAY` a day.
pub const ROUNDABOUT_COST: [i64; 6] = [1_200, 3_000, 6_500, 11_000, 5_000, 24_000];
/// Upkeep of a roundabout per day by size (planting, kerbs, lamps), part
/// of road upkeep.
pub const ROUNDABOUT_UPKEEP_PER_DAY: [i64; 6] = [15, 25, 40, 60, 32, 110];
/// A grand ring's slip lanes: one lane this wide, beyond a splitter island
/// this wide outside the ring's outer kerb, metres.
pub const RING_SLIP_LANE_W_M: f32 = 4.5;
pub const RING_SLIP_SPLITTER_M: f32 = 2.0;
/// Pavement round a ring, metres.
pub const RING_PAVEMENT_M: f32 = 2.5;
/// Verge beyond the pavement that the ring's land includes, metres.
pub const RING_VERGE_M: f32 = 0.5;
/// Give-way line distance outside the ring's outer kerb along an arm.
pub const RING_GIVE_WAY_OUTSIDE_M: f32 = 1.0;
/// Road an arm keeps between the ring's give-way line and the next
/// junction's box, metres (a ring may not swallow its neighbour).
pub const RING_MIN_ARM_M: f32 = 10.0;
/// Roads a ring takes at most.
pub const RING_MAX_ARMS: usize = 6;
/// Least sweep round the ring between one arm's entry and the next arm's
/// exit, radians.
pub const RING_MIN_SWEEP: f32 = 0.12;
/// How far before an arm a ring lane turns off for it, relative to where
/// an entry joins (1 = alike).
pub const RING_EXIT_SPREAD: f32 = 1.0;
/// Sideways acceleration drivers accept on the ring: speed = sqrt(a r).
pub const RING_LATERAL_ACCEL: f32 = 2.4;
/// Slowest speed on a ring (the mini roundabout), m/s.
pub const RING_MIN_SPEED: f32 = 3.0;
/// Paths within this of a conflict point pass it, metres.
pub const RING_CONFLICT_M: f32 = 2.0;
/// Margin beyond a car's rear before a conflict point counts as cleared.
pub const RING_CLEAR_M: f32 = 1.0;
/// An entering car goes only when the next car on the ring reaches its
/// merge point at least this long after the entering car's rear cleared
/// it, seconds (with the time it takes to get there from where it stands,
/// a critical gap of about 3.5 s from a stand).
pub const RING_SAFETY_S: f32 = 0.8;
/// The same for a car leaving across the outer lane.
pub const RING_CROSS_SAFETY_S: f32 = 0.8;
/// Time headway on the ring, seconds.
pub const RING_HEADWAY_S: f32 = 1.0;
/// How far ahead along its path a car on the ring looks, metres.
pub const RING_LOOKAHEAD_M: f32 = 22.0;
/// Room a car on the ring keeps ahead of its body to another's (a
/// standing queue's bumper gap), metres.
pub const RING_FRONT_GAP_M: f32 = 1.0;
/// Room it keeps to its sides, metres.
pub const RING_SIDE_GAP_M: f32 = 0.3;
/// A roundabout's zebra across an arm: its middle this far out from the
/// give-way line (a car length: a car leaving stops between ring and zebra).
pub const RING_ZEBRA_M: f32 = 6.2;
/// Routing: expected wait at a roundabout's give-way line, seconds.
pub const ROUTE_RING_S: f32 = 2.5;

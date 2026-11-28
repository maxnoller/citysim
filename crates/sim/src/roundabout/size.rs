//! The four ring sizes, their dimensions and speeds, and why a ring is refused.

use super::*;

/// Size of a roundabout, from a mini roundabout that fits where two
/// streets cross to a large two-lane ring for avenues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RoundaboutSize {
    /// About the land of a street crossing; a low island trucks drive over.
    Mini,
    /// One lane round a planted island.
    Small,
    /// Two lanes; for an avenue meeting streets.
    Medium,
    /// Two wide lanes round a big island; avenues crossing.
    Large,
}

/// Dimensions of a ring, metres from its centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingDims {
    /// Outer kerb of the circulating carriageway.
    pub outer_r: f32,
    /// Inner edge of the circulating carriageway (where the apron or the
    /// island starts).
    pub inner_r: f32,
    /// Raised kerb of the central island (inside the apron trucks may use;
    /// equal to `inner_r` without an apron).
    pub island_r: f32,
    /// Circulating lanes (1 or 2).
    pub lanes: u8,
    /// Centre line of each ring lane, outer lane first.
    pub lane_r: [f32; 2],
    /// Width of one ring lane.
    pub lane_w: f32,
    /// The island is a low dome every vehicle may drive over (mini).
    pub mountable: bool,
    /// Pavement round the outside of the ring.
    pub pavement_m: f32,
}

impl RingDims {
    /// Radius of the land the ring takes: carriageway, pavement and a verge.
    pub fn reserve_r(&self) -> f32 {
        self.outer_r + self.pavement_m + balance::RING_VERGE_M
    }
}

impl RoundaboutSize {
    pub const ALL: [RoundaboutSize; 4] = [
        RoundaboutSize::Mini,
        RoundaboutSize::Small,
        RoundaboutSize::Medium,
        RoundaboutSize::Large,
    ];

    /// Lower-case name for the interface ("mini", "small", ...).
    pub fn name(self) -> &'static str {
        match self {
            RoundaboutSize::Mini => "mini",
            RoundaboutSize::Small => "small",
            RoundaboutSize::Medium => "medium",
            RoundaboutSize::Large => "large",
        }
    }

    pub fn dims(self) -> RingDims {
        let (outer_r, lanes, lane_w, apron, mountable) = match self {
            RoundaboutSize::Mini => (8.5, 1, 5.0, 0.0, true),
            RoundaboutSize::Small => (13.0, 1, 5.5, 1.5, false),
            RoundaboutSize::Medium => (19.0, 2, 4.5, 1.5, false),
            RoundaboutSize::Large => (27.0, 2, 4.75, 1.5, false),
        };
        let inner_r = outer_r - lane_w * lanes as f32;
        let lane_r = [outer_r - lane_w * 0.5, outer_r - lane_w * 1.5];
        RingDims {
            outer_r,
            inner_r,
            island_r: inner_r - apron,
            lanes,
            lane_r: if lanes == 1 { [lane_r[0], lane_r[0]] } else { lane_r },
            lane_w,
            mountable,
            pavement_m: balance::RING_PAVEMENT_M,
        }
    }

    /// Price to build (`balance::ROUNDABOUT_COST`).
    pub fn cost(self) -> i64 {
        balance::ROUNDABOUT_COST[self as usize]
    }

    /// Upkeep per day (`balance::ROUNDABOUT_UPKEEP_PER_DAY`), part of road
    /// upkeep.
    pub fn upkeep_per_day(self) -> i64 {
        balance::ROUNDABOUT_UPKEEP_PER_DAY[self as usize]
    }

    /// Speed on ring lane `lane` (0 outer), m/s: what its radius allows.
    pub fn lane_speed(self, lane: u8) -> f32 {
        ring_speed(self.dims().lane_r[(lane as usize).min(1)])
    }
}

/// Speed on a circle of radius `r`, m/s.
pub(super) fn ring_speed(r: f32) -> f32 {
    (balance::RING_LATERAL_ACCEL * r)
        .sqrt()
        .clamp(balance::RING_MIN_SPEED, balance::STREET_SPEED_LIMIT)
}

/// Why a junction cannot take a roundabout (of some size).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RingProblem {
    /// Fewer than three roads meet there (a bend or a road's end).
    TooFewArms,
    /// More roads meet than a ring takes (`balance::RING_MAX_ARMS`).
    TooManyArms,
    /// The highway ends or passes there.
    Highway,
    /// A mini roundabout is for streets only.
    AvenueOnMini,
    /// Two roads meet at too sharp an angle for this size (degrees between
    /// them, where).
    ArmsTooClose { degrees: f32, at: [f32; 2] },
    /// The ring would reach the next junction (or road end) on an arm.
    NeighbourTooClose { at: [f32; 2] },
    /// Another road passes through the ring's land.
    RoadInTheWay { at: [f32; 2] },
    /// The ring would reach off the map.
    OffMap,
    /// It is a roundabout of this size already.
    AlreadyThatSize,
    /// It is no roundabout (nothing to take away).
    NotARoundabout,
}

impl RingProblem {
    pub fn at(&self) -> Option<[f32; 2]> {
        match *self {
            RingProblem::ArmsTooClose { at, .. }
            | RingProblem::NeighbourTooClose { at }
            | RingProblem::RoadInTheWay { at } => Some(at),
            _ => None,
        }
    }
}

impl std::fmt::Display for RingProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RingProblem::TooFewArms => write!(f, "a roundabout needs three or more roads"),
            RingProblem::TooManyArms => write!(f, "too many roads meet here for a roundabout"),
            RingProblem::Highway => write!(f, "not where the highway meets"),
            RingProblem::AvenueOnMini => write!(f, "too small for an avenue"),
            RingProblem::ArmsTooClose { degrees, .. } => {
                write!(f, "roads meet at {degrees:.0}°: too sharp for this size")
            }
            RingProblem::NeighbourTooClose { .. } => write!(f, "too close to the next junction"),
            RingProblem::RoadInTheWay { .. } => write!(f, "another road is in the way"),
            RingProblem::OffMap => write!(f, "too close to the map's edge"),
            RingProblem::AlreadyThatSize => write!(f, "already this roundabout"),
            RingProblem::NotARoundabout => write!(f, "not a roundabout"),
        }
    }
}

//! The four ring sizes, their dimensions and speeds, and why a ring is refused.

use super::*;

/// Size of a roundabout, from a mini roundabout that fits where two
/// streets cross to a grand three-lane ring where the highway meets
/// avenues. Ordered by size (`rank`); saved by its place in this list, so
/// new sizes go at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoundaboutSize {
    /// About the land of a street crossing; a low island trucks drive over.
    Mini,
    /// One lane round a planted island.
    Small,
    /// Two lanes; for an avenue meeting streets.
    Medium,
    /// Two wide lanes round a big island; avenues crossing.
    Large,
    /// Two narrow lanes on the land of a small ring: a town's compact
    /// two-lane roundabout for a dense grid of avenues and streets.
    Compact,
    /// Three lanes, lane by exit (turbo style: each lane keeps to its exits,
    /// nobody changes lanes on the ring), and a slip lane for every right
    /// turn outside the ring; the one ring that takes the highway.
    Grand,
}

impl PartialOrd for RoundaboutSize {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RoundaboutSize {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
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
    /// Circulating lanes (1 to 3).
    pub lanes: u8,
    /// Centre line of each ring lane, outer lane first (beyond `lanes`: the
    /// innermost again).
    pub lane_r: [f32; 3],
    /// Width of one ring lane.
    pub lane_w: f32,
    /// The island is a low dome every vehicle may drive over (mini).
    pub mountable: bool,
    /// Pavement round the outside of the ring.
    pub pavement_m: f32,
    /// Centre line of the slip lanes outside the ring (right turns that
    /// bypass it), if it has them.
    pub slip_r: Option<f32>,
}

impl RingDims {
    /// Radius of the land the ring takes: carriageway, pavement and a verge.
    pub fn reserve_r(&self) -> f32 {
        let edge = self
            .slip_r
            .map_or(self.outer_r, |r| r + balance::RING_SLIP_LANE_W_M * 0.5);
        edge + self.pavement_m + balance::RING_VERGE_M
    }

    /// Radius of ring lane `lane` (0 outer); `lanes` is the slip lane.
    pub fn lane_radius(&self, lane: u8) -> f32 {
        match self.slip_r {
            Some(r) if lane >= self.lanes => r,
            _ => self.lane_r[(lane as usize).min(self.lanes.saturating_sub(1) as usize).min(2)],
        }
    }

    /// Radius of the arms' give-way lines: just outside the outer kerb, or
    /// outside the slip lanes (they leave the arm at its line).
    pub fn give_way_r(&self) -> f32 {
        let edge = self
            .slip_r
            .map_or(self.outer_r, |r| r + balance::RING_SLIP_LANE_W_M * 0.5);
        edge + balance::RING_GIVE_WAY_OUTSIDE_M
    }

    /// Radius of the middle of the pavement round the ring (outside the slip
    /// lanes where there are any).
    pub fn pavement_r(&self) -> f32 {
        let edge = self
            .slip_r
            .map_or(self.outer_r, |r| r + balance::RING_SLIP_LANE_W_M * 0.5);
        edge + self.pavement_m * 0.5
    }

    /// Is ring lane `lane` the slip lane?
    pub fn is_slip(&self, lane: u8) -> bool {
        self.slip_r.is_some() && lane >= self.lanes
    }
}

impl RoundaboutSize {
    /// Every size, smallest first.
    pub const ALL: [RoundaboutSize; 6] = [
        RoundaboutSize::Mini,
        RoundaboutSize::Small,
        RoundaboutSize::Compact,
        RoundaboutSize::Medium,
        RoundaboutSize::Large,
        RoundaboutSize::Grand,
    ];

    /// Place by size (the land it takes), smallest 0.
    pub fn rank(self) -> u8 {
        match self {
            RoundaboutSize::Mini => 0,
            RoundaboutSize::Small => 1,
            RoundaboutSize::Compact => 2,
            RoundaboutSize::Medium => 3,
            RoundaboutSize::Large => 4,
            RoundaboutSize::Grand => 5,
        }
    }

    /// Lower-case name for the interface ("mini", "small", ...).
    pub fn name(self) -> &'static str {
        match self {
            RoundaboutSize::Mini => "mini",
            RoundaboutSize::Small => "small",
            RoundaboutSize::Medium => "medium",
            RoundaboutSize::Large => "large",
            RoundaboutSize::Compact => "compact",
            RoundaboutSize::Grand => "grand",
        }
    }

    pub fn dims(self) -> RingDims {
        let (outer_r, lanes, lane_w, apron, mountable) = match self {
            RoundaboutSize::Mini => (8.5, 1, 5.0, 0.0, true),
            RoundaboutSize::Small => (13.0, 1, 5.5, 1.5, false),
            RoundaboutSize::Medium => (19.0, 2, 4.5, 1.5, false),
            RoundaboutSize::Large => (27.0, 2, 4.75, 1.5, false),
            RoundaboutSize::Compact => (15.0, 2, 4.0, 1.0, false),
            RoundaboutSize::Grand => (30.0, 3, 4.25, 2.0, false),
        };
        let inner_r = outer_r - lane_w * lanes as f32;
        let lane_r = [0.5f32, 1.5, 2.5].map(|k| outer_r - lane_w * k.min(lanes as f32 - 0.5));
        // Slip lanes: one lane outside the ring beyond a splitter island.
        let slip_r = (self == RoundaboutSize::Grand)
            .then_some(outer_r + balance::RING_SLIP_SPLITTER_M + balance::RING_SLIP_LANE_W_M * 0.5);
        RingDims {
            outer_r,
            inner_r,
            island_r: inner_r - apron,
            lanes,
            lane_r,
            lane_w,
            mountable,
            pavement_m: balance::RING_PAVEMENT_M,
            slip_r,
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

    /// Speed on ring lane `lane` (0 outer; `lanes`: the slip lanes), m/s:
    /// what its radius allows.
    pub fn lane_speed(self, lane: u8) -> f32 {
        ring_speed(self.dims().lane_radius(lane))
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
    /// The highway ends or passes there (only the grand ring takes it).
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
            RingProblem::TooFewArms => write!(f, "a roundabout needs two or more roads meeting: not at a dead end"),
            RingProblem::TooManyArms => write!(f, "too many roads meet here for a roundabout"),
            RingProblem::Highway => write!(f, "only a grand ring takes the highway"),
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

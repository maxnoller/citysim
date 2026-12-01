//! The road network: a general graph of nodes (metre positions) joined by
//! segments, each with a [`Curve`] centre line from its `a` node to its `b`
//! node (straight roads are straight curves).
//!
//! Pathfinding, vehicles and rendering rely only on this graph. Segments are
//! two-way; lengths are arc lengths.

use serde::{Deserialize, Serialize};
use slotmap::new_key_type;

use crate::IdMap;

use crate::balance;
use crate::curve::{ArcTable, Curve, Pose};
use crate::geom::{self, Cell};

new_key_type! {
    /// Stable id of a [`RoadNode`].
    pub struct NodeId;
    /// Stable id of a [`RoadSegment`].
    pub struct SegmentId;
}

/// Road class. Variants are only ever appended (saves store the index). The
/// save's body writes the kinds after `Avenue` as `Street` (an older build
/// reads them as streets); the extension block keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "RoadKindBody", into = "RoadKindBody")]
pub enum RoadKind {
    /// One lane each way, 40 km/h. About 8 m wide with sidewalks.
    Street,
    /// The pre-built stub connecting the map to the outside. Not bulldozable,
    /// two lanes each way.
    Highway,
    /// Two lanes each way, 60 km/h, much more capacity; costs more to build
    /// and keep. Drawn about 13 m wide but still occupies one line of cells.
    Avenue,
    /// A narrow residential street: one narrow carriageway, 30 km/h, wide
    /// pavements, cheap. Housing and the town centre grow beside it.
    Narrow,
    /// A pedestrian street: paved, people on foot; cars only to reach its
    /// buildings, at walking pace, never through. Shops, cafés and the town
    /// centre front it.
    Pedestrian,
    /// A ramp: one lane each way joining the highway along its length
    /// (#115). Where it meets the highway, traffic only leaves the highway
    /// onto it on the highway's right (diverge, from the kerb lane) and
    /// joins the highway from it in the direction that has it on the right
    /// (merge, into the kerb lane, giving way): no ramp traffic crosses the
    /// highway. Nothing grows beside it; no pavements.
    Ramp,
}

/// A road kind as the save's body stores it (the kinds of every format).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum RoadKindBody {
    Street,
    Highway,
    Avenue,
}

impl From<RoadKindBody> for RoadKind {
    fn from(k: RoadKindBody) -> RoadKind {
        match k {
            RoadKindBody::Street => RoadKind::Street,
            RoadKindBody::Highway => RoadKind::Highway,
            RoadKindBody::Avenue => RoadKind::Avenue,
        }
    }
}

impl From<RoadKind> for RoadKindBody {
    fn from(k: RoadKind) -> RoadKindBody {
        match k {
            RoadKind::Street | RoadKind::Narrow | RoadKind::Pedestrian | RoadKind::Ramp => RoadKindBody::Street,
            RoadKind::Highway => RoadKindBody::Highway,
            RoadKind::Avenue => RoadKindBody::Avenue,
        }
    }
}

impl RoadKind {
    /// Kinds a player can build with `Command::BuildRoad`: the highway too
    /// (on from its stub along the map, #115), and ramps to it.
    pub const BUILDABLE: [RoadKind; 6] = [
        RoadKind::Street,
        RoadKind::Avenue,
        RoadKind::Narrow,
        RoadKind::Pedestrian,
        RoadKind::Highway,
        RoadKind::Ramp,
    ];

    /// The ramp (`RoadKind::Ramp`).
    pub fn is_ramp(self) -> bool {
        self == RoadKind::Ramp
    }

    /// Does land of zone `z` grow buildings fronting a road of this kind?
    /// Narrow streets are for housing and the town centre (no lorries to
    /// workshops); pedestrian streets for shops, cafés and the town centre;
    /// the highway for nothing.
    pub fn grows(self, z: crate::Zone) -> bool {
        use crate::Zone;
        match self {
            RoadKind::Street | RoadKind::Avenue => true,
            RoadKind::Highway => true,
            RoadKind::Narrow => matches!(
                z,
                Zone::Residential | Zone::Houses | Zone::Mixed | Zone::Commercial | Zone::Square
            ),
            RoadKind::Pedestrian => matches!(z, Zone::Mixed | Zone::Commercial | Zone::Square),
            RoadKind::Ramp => false,
        }
    }

    /// Only people on foot pass along it (cars reach its buildings only).
    pub fn pedestrian(self) -> bool {
        self == RoadKind::Pedestrian
    }

    /// Metres per second.
    pub fn speed_limit(self) -> f32 {
        match self {
            RoadKind::Street => balance::STREET_SPEED_LIMIT,
            RoadKind::Highway => balance::HIGHWAY_SPEED_LIMIT,
            RoadKind::Avenue => balance::AVENUE_SPEED_LIMIT,
            RoadKind::Narrow => balance::NARROW_SPEED_LIMIT,
            RoadKind::Pedestrian => balance::PEDESTRIAN_SPEED_LIMIT,
            RoadKind::Ramp => balance::RAMP_SPEED_LIMIT,
        }
    }

    /// Lanes per direction (as a float, for capacity maths).
    pub fn lanes(self) -> f32 {
        self.lane_count() as f32
    }

    /// Lanes per direction. Lane 0 is the kerb-side (right-hand) lane,
    /// higher indices are further left (towards the centre line).
    pub fn lane_count(self) -> u8 {
        match self {
            RoadKind::Street | RoadKind::Narrow | RoadKind::Pedestrian | RoadKind::Ramp => balance::STREET_LANES,
            RoadKind::Highway => balance::HIGHWAY_LANES,
            RoadKind::Avenue => balance::AVENUE_LANES,
        }
    }

    /// Lateral offset of lane `lane`'s centre from the road's centre line,
    /// metres, to the right of travel (traffic drives on the right; in sim
    /// space "right" of a travel direction `d` is `(-d.y, d.x)`). Lanes
    /// beyond `lane_count` are clamped to the leftmost lane, except an
    /// avenue's turn pocket (lane [`RoadKind::lane_count`], see
    /// [`RoadKind::pocket_lane`]), which lies in the median.
    pub fn lane_offset_m(self, lane: u8) -> f32 {
        if self == RoadKind::Avenue && lane >= self.lane_count() {
            return balance::POCKET_OFFSET_M;
        }
        let l = lane.min(self.lane_count().saturating_sub(1));
        match self {
            RoadKind::Street => 1.4,
            RoadKind::Narrow => balance::NARROW_LANE_OFFSET_M,
            RoadKind::Pedestrian => balance::PEDESTRIAN_LANE_OFFSET_M,
            RoadKind::Ramp => balance::RAMP_LANE_OFFSET_M,
            // 13 m: a 2 m median (±1 m, cut into turn pockets before
            // junctions), 2.75 m lanes.
            RoadKind::Avenue => {
                if l == 0 {
                    5.125
                } else {
                    2.375
                }
            }
            // 12 m: two 2.8 m lanes each way (lorries pass side by side),
            // shoulders.
            RoadKind::Highway => {
                if l == 0 {
                    4.35
                } else {
                    1.55
                }
            }
        }
    }

    /// Index of the left-turn pocket lane on approaches that have one
    /// (avenues; `None` for roads that never get pockets). The pocket is the
    /// lane after the through lanes, in the median, only over the last
    /// metres before a junction (`junction::turn_pocket`).
    pub fn pocket_lane(self) -> Option<u8> {
        (self == RoadKind::Avenue).then(|| self.lane_count())
    }

    /// Half-width of the median between the two directions (0: a painted
    /// centre line), metres. Turn pockets are cut into it.
    pub fn median_half_width_m(self) -> f32 {
        match self {
            RoadKind::Avenue => balance::AVENUE_MEDIAN_HALF_M,
            _ => 0.0,
        }
    }

    /// Half the carriageway width (kerb to centre line), metres. Junction
    /// boxes and stop lines are laid out from these.
    pub fn half_width_m(self) -> f32 {
        match self {
            RoadKind::Street => 2.75,
            RoadKind::Avenue => 6.5,
            RoadKind::Highway => 6.0,
            RoadKind::Narrow => balance::NARROW_HALF_WIDTH_M,
            RoadKind::Pedestrian => balance::PEDESTRIAN_HALF_WIDTH_M,
            RoadKind::Ramp => balance::RAMP_HALF_WIDTH_M,
        }
    }

    /// Construction cost per cell (`Command::BuildRoad`).
    pub fn cost_per_cell(self) -> i64 {
        match self {
            RoadKind::Street => balance::ROAD_COST_PER_CELL,
            RoadKind::Avenue => balance::AVENUE_COST_PER_CELL,
            RoadKind::Highway => balance::HIGHWAY_COST_PER_CELL,
            RoadKind::Narrow => balance::NARROW_COST_PER_CELL,
            RoadKind::Pedestrian => balance::PEDESTRIAN_COST_PER_CELL,
            RoadKind::Ramp => balance::RAMP_COST_PER_CELL,
        }
    }

    /// Daily upkeep per cell.
    pub fn upkeep_per_cell(self) -> i64 {
        match self {
            RoadKind::Street => balance::ROAD_UPKEEP_PER_CELL_PER_DAY,
            RoadKind::Avenue => balance::AVENUE_UPKEEP_PER_CELL_PER_DAY,
            RoadKind::Highway => balance::ROAD_UPKEEP_PER_CELL_PER_DAY,
            RoadKind::Narrow => balance::NARROW_UPKEEP_PER_CELL_PER_DAY,
            RoadKind::Pedestrian => balance::PEDESTRIAN_UPKEEP_PER_CELL_PER_DAY,
            RoadKind::Ramp => balance::AVENUE_UPKEEP_PER_CELL_PER_DAY,
        }
    }

    /// Construction cost per metre (`cost_per_cell / CELL_SIZE`).
    pub fn cost_per_m(self) -> f64 {
        self.cost_per_cell() as f64 / crate::CELL_SIZE as f64
    }

    /// Daily upkeep per metre.
    pub fn upkeep_per_m(self) -> f64 {
        self.upkeep_per_cell() as f64 / crate::CELL_SIZE as f64
    }

    /// Tightest curve radius this kind may be built with, metres (centre
    /// line). `Command::BuildCurve` refuses tighter curves.
    pub fn min_radius_m(self) -> f32 {
        match self {
            RoadKind::Street => balance::STREET_MIN_RADIUS_M,
            RoadKind::Avenue => balance::AVENUE_MIN_RADIUS_M,
            RoadKind::Highway => balance::AVENUE_MIN_RADIUS_M,
            RoadKind::Narrow => balance::NARROW_MIN_RADIUS_M,
            RoadKind::Pedestrian => balance::PEDESTRIAN_MIN_RADIUS_M,
            RoadKind::Ramp => balance::AVENUE_MIN_RADIUS_M,
        }
    }

    /// The land a road of this kind keeps clear of buildings and zoning
    /// (its reserve): its real width, carriageway, kerb bays, pavements and
    /// cycle tracks, on each side of the centre line. A street with bays
    /// both sides 6 m each side (12 m), a narrow street 4 m on its left and
    /// 6 m on its right where its one row of bays is (10 m), a pedestrian
    /// street 4 m (8 m), an avenue 9.1 m (18.2 m), the highway 6.5 m.
    /// Roads of saves from before road widths keep [`Reserve::LEGACY`]
    /// (`RoadSegment::reserve`) until they are rebuilt or change kind.
    pub fn reserve(self) -> Reserve {
        let pave = crate::walk::pavement_m(self);
        let h = self.half_width_m();
        let bay = balance::KERB_BAY_W_M;
        match self {
            RoadKind::Street => Reserve::even(h + bay + pave),
            RoadKind::Narrow => Reserve {
                left: h + pave,
                right: h + bay + pave,
            },
            RoadKind::Pedestrian => Reserve::even(h + pave),
            RoadKind::Ramp => Reserve::even(h + balance::HIGHWAY_SHOULDER_M),
            RoadKind::Avenue => Reserve::even(h + pave + balance::AVENUE_CYCLE_M),
            RoadKind::Highway => Reserve::even(h + balance::HIGHWAY_SHOULDER_M),
        }
    }

    /// Road class for priority rules: higher wins (Street, Narrow and
    /// Pedestrian 0, Avenue 1, Highway 2).
    pub fn rank(self) -> u8 {
        match self {
            RoadKind::Street | RoadKind::Narrow | RoadKind::Pedestrian => 0,
            RoadKind::Ramp => 1,
            RoadKind::Avenue => 1,
            RoadKind::Highway => 2,
        }
    }
}

/// The land a road keeps clear: kerb line to centre line on each side of
/// travel `a -> b`, metres (`RoadKind::reserve`, `RoadSegment::reserve`).
/// Zoning's first row starts at the kerb line; a building closer than
/// that stands in the road's way.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Reserve {
    pub left: f32,
    pub right: f32,
}

impl Reserve {
    /// The reserve every road kept before roads took their real width
    /// (half a cell each side): roads of older saves keep it until they are
    /// rebuilt or change kind, so a loaded town keeps its lots.
    pub const LEGACY: Reserve = Reserve { left: 4.0, right: 4.0 };

    pub const fn even(half: f32) -> Reserve {
        Reserve {
            left: half,
            right: half,
        }
    }

    /// Kerb to centre line on the right of travel (`right`) or the left.
    pub fn side(self, right: bool) -> f32 {
        if right { self.right } else { self.left }
    }

    /// Half the reserve's width.
    pub fn half(self) -> f32 {
        (self.left + self.right) * 0.5
    }

    /// How far right of the centre line the middle of the reserve lies.
    pub fn offset(self) -> f32 {
        (self.right - self.left) * 0.5
    }

    /// The wider of the two sides.
    pub fn max(self) -> f32 {
        self.left.max(self.right)
    }

    /// Does this reserve reach beyond `o` on either side?
    pub fn wider_than(self, o: Reserve) -> bool {
        self.left > o.left + 0.01 || self.right > o.right + 0.01
    }

    /// The middle line of the reserve along a centre line `c` (`c` itself
    /// for an even reserve; else `c` moved `offset` to its right): a road's
    /// reserve is everything within `half` of it.
    pub fn band(self, c: &Curve) -> Curve {
        let o = self.offset();
        if o.abs() < 1e-4 {
            return *c;
        }
        let n0 = crate::curve::right_of(c.start_dir());
        let n1 = crate::curve::right_of(c.end_dir());
        let mv = |p: [f32; 2], n: [f32; 2]| [p[0] + n[0] * o, p[1] + n[1] * o];
        Curve {
            p: [mv(c.p[0], n0), mv(c.p[1], n0), mv(c.p[2], n1), mv(c.p[3], n1)],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadNode {
    /// Position in sim metres.
    pub pos: [f32; 2],
    /// Segments attached to this node (its degree is `segments.len()`).
    pub segments: Vec<SegmentId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoadSegment {
    pub a: NodeId,
    pub b: NodeId,
    pub kind: RoadKind,
    /// Centre line from `a`'s position to `b`'s.
    pub curve: Curve,
    /// Build order: lower is older. Split halves keep their segment's
    /// serial; zoning blocks of older roads win where blocks overlap.
    pub serial: u64,
    /// Metres along the centre line (`curve.length()`).
    pub length: f32,
    /// Metres per second.
    pub speed_limit: f32,
    /// Vehicles that fit per direction before it is jammed, indexed by
    /// [`RoadSegment::dir`]: `[a -> b, b -> a]`.
    pub capacity: [f32; 2],
    /// Vehicles currently on the segment per direction, `[a -> b, b -> a]`.
    pub load: [f32; 2],
    /// Arc-length table of `curve` (derived, rebuilt on load).
    #[serde(skip)]
    pub(crate) arc: ArcTable,
    /// Laid out under the reserve of saves from before road widths
    /// ([`Reserve::LEGACY`]): every road of such a save, and the pieces a
    /// split makes of it, until it is rebuilt or changes kind. Saved in
    /// extension block 19 (absent: every road).
    #[serde(skip)]
    pub legacy_reserve: bool,
}

impl PartialEq for RoadSegment {
    fn eq(&self, o: &Self) -> bool {
        self.a == o.a
            && self.b == o.b
            && self.kind == o.kind
            && self.curve == o.curve
            && self.serial == o.serial
            && self.length == o.length
            && self.speed_limit == o.speed_limit
            && self.capacity == o.capacity
            && self.load == o.load
            && self.legacy_reserve == o.legacy_reserve
    }
}

/// Speed limit of `kind` on `curve`: the kind's limit, lower on tight
/// curves (lateral acceleration `balance::CORNER_ACCEL`).
pub fn curve_speed_limit(kind: RoadKind, curve: &Curve) -> f32 {
    let (r, _) = curve.min_radius();
    let corner = (balance::CORNER_ACCEL * r).sqrt();
    kind.speed_limit().min(corner.max(balance::JUNCTION_SPEED))
}

impl RoadSegment {
    /// A straight segment of `kind` between two nodes `length` metres apart
    /// (positions unknown: the curve is a placeholder until the network
    /// sets it; prefer [`RoadNetwork::add_curve`]).
    pub fn new(a: NodeId, b: NodeId, kind: RoadKind, length: f32, load: [f32; 2]) -> RoadSegment {
        RoadSegment::with_curve(a, b, kind, Curve::straight([0.0, 0.0], [length, 0.0]), 0, load)
    }

    /// A segment of `kind` along `curve` (from `a` to `b`).
    pub fn with_curve(a: NodeId, b: NodeId, kind: RoadKind, curve: Curve, serial: u64, load: [f32; 2]) -> RoadSegment {
        let arc = curve.arc_table();
        let length = curve.length_with(&arc);
        RoadSegment {
            a,
            b,
            kind,
            curve,
            serial,
            length,
            speed_limit: curve_speed_limit(kind, &curve),
            capacity: capacity_for(kind, length),
            load,
            arc,
            legacy_reserve: false,
        }
    }

    /// The land this road keeps clear (see [`RoadKind::reserve`]).
    pub fn reserve(&self) -> Reserve {
        if self.legacy_reserve {
            Reserve::LEGACY
        } else {
            self.kind.reserve()
        }
    }

    /// Change the kind in place (upgrade / downgrade), keeping length and
    /// load. The road takes its new kind's reserve.
    pub fn set_kind(&mut self, kind: RoadKind) {
        self.kind = kind;
        self.legacy_reserve = false;
        self.speed_limit = curve_speed_limit(kind, &self.curve);
        self.capacity = capacity_for(kind, self.length);
    }

    /// [`Self::set_kind`] in a network laying roads out with the old reserve
    /// (`World::use_old_reserves`).
    pub(crate) fn set_kind_in(&mut self, kind: RoadKind, old_reserves: bool) {
        self.set_kind(kind);
        self.legacy_reserve = old_reserves;
    }

    /// Replace the centre line (length, speed limit and capacity follow).
    pub(crate) fn set_curve(&mut self, curve: Curve) {
        self.curve = curve;
        self.arc = curve.arc_table();
        self.length = curve.length_with(&self.arc);
        self.speed_limit = curve_speed_limit(self.kind, &curve);
        self.capacity = capacity_for(self.kind, self.length);
    }

    /// Rebuild the derived arc table (after loading).
    pub(crate) fn refresh_table(&mut self) {
        self.arc = self.curve.arc_table();
    }

    /// Pose `from_a` metres from `a` along the centre line, `offset` metres
    /// to the right of the `a -> b` direction.
    pub fn pose(&self, from_a: f32, offset: f32) -> Pose {
        self.curve.pose_at_with(&self.arc, from_a, offset)
    }

    /// Pose for travel in direction `forward` (`a -> b` when true):
    /// `progress` metres from the node it entered by, `offset` metres to the
    /// right of travel; `dir` points along travel.
    pub fn pose_dir(&self, forward: bool, progress: f32, offset: f32) -> Pose {
        if forward {
            self.pose(progress, offset)
        } else {
            let p = self.pose(self.length - progress, -offset);
            Pose {
                pos: p.pos,
                dir: [-p.dir[0], -p.dir[1]],
            }
        }
    }

    /// Nearest point of the centre line to `p`: `(metres from a, distance,
    /// point)`.
    pub fn nearest(&self, p: [f32; 2]) -> (f32, f32, [f32; 2]) {
        self.curve.nearest_with(&self.arc, p)
    }

    /// Unit direction away from node `n` (one of the ends) along the centre
    /// line.
    pub fn dir_from(&self, n: NodeId) -> [f32; 2] {
        if n == self.a {
            self.curve.start_dir()
        } else {
            let d = self.curve.end_dir();
            [-d[0], -d[1]]
        }
    }

    /// Lanes per direction.
    pub fn lane_count(&self) -> u8 {
        self.kind.lane_count()
    }

    pub fn other(&self, n: NodeId) -> NodeId {
        if self.a == n { self.b } else { self.a }
    }

    /// Index into `load` / `capacity`: 0 for travel `a -> b` (`forward`),
    /// 1 for `b -> a`.
    pub fn dir(forward: bool) -> usize {
        if forward { 0 } else { 1 }
    }

    /// `load / capacity` in one direction: 0 empty, 1 jammed.
    pub fn congestion_in(&self, forward: bool) -> f32 {
        let d = Self::dir(forward);
        if self.capacity[d] > 0.0 {
            (self.load[d] / self.capacity[d]).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The worse of the two directions.
    pub fn congestion(&self) -> f32 {
        self.congestion_in(true).max(self.congestion_in(false))
    }

    /// Both directions together.
    pub fn total_load(&self) -> f32 {
        self.load[0] + self.load[1]
    }
}

/// Per-direction capacity.
fn capacity_for(kind: RoadKind, length: f32) -> [f32; 2] {
    let c = (length * kind.lanes() / balance::VEHICLE_SPACING_M).max(1.0);
    [c, c]
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoadNetwork {
    pub nodes: IdMap<NodeId, RoadNode>,
    pub segments: IdMap<SegmentId, RoadSegment>,
    /// Where newcomers arrive: the outer end of the highway stub.
    pub entry: Option<NodeId>,
    /// Serial the next new segment gets.
    pub next_serial: u64,
    /// New roads keep the reserve of older saves (`World::use_old_reserves`;
    /// tests only, not saved, ignored by `==`).
    #[serde(skip)]
    pub(crate) old_reserves: bool,
    /// The map's size (`World::map`; not saved here, ignored by `==`).
    #[serde(skip)]
    pub(crate) map: crate::MapSize,
}

impl PartialEq for RoadNetwork {
    fn eq(&self, o: &Self) -> bool {
        self.nodes == o.nodes
            && self.segments == o.segments
            && self.entry == o.entry
            && self.next_serial == o.next_serial
    }
}

impl RoadNetwork {
    pub fn new() -> RoadNetwork {
        RoadNetwork::default()
    }

    /// The highway stub where newcomers arrive (the highway piece at the
    /// entry): it cannot be removed or changed. Highway the player builds on
    /// from it (#115) can.
    pub fn is_stub(&self, s: SegmentId) -> bool {
        // Its pieces lie within the stub's length of the entry (a road
        // joining the stub part-way splits it: both parts are the stub).
        let reach = (balance::HIGHWAY_STUB_CELLS - 1) as f32 * crate::CELL_SIZE + 0.5;
        let Some(entry) = self.entry.and_then(|e| self.nodes.get(e)) else {
            return false;
        };
        self.segments.get(s).is_some_and(|seg| {
            seg.kind == RoadKind::Highway
                && [seg.a, seg.b]
                    .iter()
                    .all(|&n| self.nodes.get(n).is_some_and(|n| geom::dist(n.pos, entry.pos) <= reach))
        })
    }

    /// The reserve a road of `kind` built now keeps (`RoadKind::reserve`;
    /// the old one in a world laid out as older saves were).
    pub fn new_reserve(&self, kind: RoadKind) -> Reserve {
        if self.old_reserves {
            Reserve::LEGACY
        } else {
            kind.reserve()
        }
    }

    pub fn node_pos(&self, n: NodeId) -> [f32; 2] {
        self.nodes[n].pos
    }

    /// Both end positions of a segment.
    pub fn segment_ends(&self, s: SegmentId) -> ([f32; 2], [f32; 2]) {
        let seg = &self.segments[s];
        (self.nodes[seg.a].pos, self.nodes[seg.b].pos)
    }

    /// Node exactly at `pos`, if any.
    pub fn node_at(&self, pos: [f32; 2]) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|(_, n)| geom::same_pos(n.pos, pos))
            .map(|(id, _)| id)
    }

    /// Segment whose interior (not its ends) passes through `pos`.
    pub fn segment_through(&self, pos: [f32; 2]) -> Option<SegmentId> {
        self.segments.keys().find(|&s| self.on_interior(s, pos))
    }

    /// Does the centre line of `s` pass through `pos` (within
    /// `geom::POS_EPS`), away from its ends?
    pub fn on_interior(&self, s: SegmentId, pos: [f32; 2]) -> bool {
        self.on_curve(s, pos) && {
            let (a, b) = self.segment_ends(s);
            !geom::same_pos(pos, a) && !geom::same_pos(pos, b)
        }
    }

    /// Does the centre line of `s` (ends included) pass through `pos`?
    pub fn on_curve(&self, s: SegmentId, pos: [f32; 2]) -> bool {
        let seg = &self.segments[s];
        if seg.curve.is_straight() {
            let (a, b) = self.segment_ends(s);
            return geom::on_segment(pos, a, b);
        }
        let (lo, hi) = seg.curve.bounds();
        if pos[0] < lo[0] - 0.01 || pos[0] > hi[0] + 0.01 || pos[1] < lo[1] - 0.01 || pos[1] > hi[1] + 0.01 {
            return false;
        }
        seg.nearest(pos).1 < 0.01
    }

    /// Does any node or segment lie at `pos`?
    pub fn covers(&self, pos: [f32; 2]) -> bool {
        self.node_at(pos).is_some() || self.segment_through(pos).is_some()
    }

    /// A segment containing both points (closed). With no overlapping
    /// segments this is the road piece from `p` to `q`, if built.
    pub fn segment_containing(&self, p: [f32; 2], q: [f32; 2]) -> Option<SegmentId> {
        self.segments
            .keys()
            .find(|&s| self.on_curve(s, p) && self.on_curve(s, q))
    }

    /// Segment directly joining two nodes.
    pub fn segment_between(&self, a: NodeId, b: NodeId) -> Option<SegmentId> {
        self.nodes[a]
            .segments
            .iter()
            .copied()
            .find(|&s| self.segments[s].other(a) == b)
    }

    /// The segment carrying the road piece between two cell centres.
    pub fn piece(&self, p: Cell, q: Cell) -> Option<SegmentId> {
        self.segment_containing(p.center(), q.center())
    }

    pub fn add_node(&mut self, pos: [f32; 2]) -> NodeId {
        self.nodes.insert(RoadNode {
            pos,
            segments: Vec::new(),
        })
    }

    /// Join two distinct nodes with a straight segment.
    pub fn add_segment(&mut self, a: NodeId, b: NodeId, kind: RoadKind) -> SegmentId {
        let curve = Curve::straight(self.nodes[a].pos, self.nodes[b].pos);
        self.add_curve(a, b, kind, curve)
    }

    /// Join two distinct nodes with a segment along `curve` (its ends are
    /// moved exactly onto the nodes). It gets the next serial.
    pub fn add_curve(&mut self, a: NodeId, b: NodeId, kind: RoadKind, curve: Curve) -> SegmentId {
        let serial = self.next_serial;
        self.next_serial += 1;
        self.add_curve_serial(a, b, kind, curve, serial)
    }

    fn add_curve_serial(&mut self, a: NodeId, b: NodeId, kind: RoadKind, curve: Curve, serial: u64) -> SegmentId {
        assert_ne!(a, b, "zero-length segment");
        let curve = curve.with_ends(self.nodes[a].pos, self.nodes[b].pos);
        let mut seg = RoadSegment::with_curve(a, b, kind, curve, serial, [0.0; 2]);
        seg.legacy_reserve = self.old_reserves;
        let s = self.segments.insert(seg);
        self.nodes[a].segments.push(s);
        self.nodes[b].segments.push(s);
        s
    }

    /// The centre line of `s`.
    pub fn curve(&self, s: SegmentId) -> &Curve {
        &self.segments[s].curve
    }

    /// The segment whose centre line passes nearest to `pos` within
    /// `max_dist` metres: `(segment, metres from a, distance)`; ties go to
    /// the lower slot.
    pub fn nearest_segment(&self, pos: [f32; 2], max_dist: f32) -> Option<(SegmentId, f32, f32)> {
        let mut best: Option<(SegmentId, f32, f32)> = None;
        for (s, seg) in self.segments.iter() {
            let (lo, hi) = seg.curve.bounds();
            if pos[0] < lo[0] - max_dist
                || pos[0] > hi[0] + max_dist
                || pos[1] < lo[1] - max_dist
                || pos[1] > hi[1] + max_dist
            {
                continue;
            }
            let (d, dist, _) = seg.nearest(pos);
            if dist <= max_dist && best.is_none_or(|b| dist < b.2) {
                best = Some((s, d, dist));
            }
        }
        best
    }

    /// Rebuild derived per-segment tables (after loading).
    pub(crate) fn refresh_tables(&mut self) {
        for seg in self.segments.values_mut() {
            seg.refresh_table();
        }
    }

    /// Remove a segment; its nodes stay (call [`Self::simplify_node`]).
    pub fn remove_segment(&mut self, s: SegmentId) {
        if let Some(seg) = self.segments.remove(s) {
            for n in [seg.a, seg.b] {
                if let Some(node) = self.nodes.get_mut(n) {
                    node.segments.retain(|&x| x != s);
                }
            }
        }
    }

    /// Split `s` at `from_a` metres from its `a` node (interior). The node
    /// goes exactly to `pos` when given (a point on the curve), else to the
    /// curve point. `s` keeps its id and becomes the `a`-side half.
    pub fn split_at(&mut self, s: SegmentId, from_a: f32, pos: Option<[f32; 2]>) -> NodeId {
        let seg = self.segments[s].clone();
        let (c1, c2) = seg.curve.split_at(from_a);
        let p = pos.unwrap_or(c1.end());
        let mid = self.add_node(p);
        let (c1, c2) = (c1.with_ends(seg.curve.start(), p), c2.with_ends(p, seg.curve.end()));
        let len_a = c1.length();
        let frac_a = (len_a / seg.length.max(1e-6)).clamp(0.0, 1.0);
        {
            let first = &mut self.segments[s];
            first.b = mid;
            first.set_curve(c1);
            first.load = seg.load.map(|l| l * frac_a);
        }
        self.nodes[seg.b].segments.retain(|&x| x != s);
        self.nodes[mid].segments.push(s);
        let second = self.add_curve_serial(mid, seg.b, seg.kind, c2, seg.serial);
        self.segments[second].load = seg.load.map(|l| l * (1.0 - frac_a));
        self.segments[second].legacy_reserve = seg.legacy_reserve;
        mid
    }

    /// Tidy a node after edits: delete it if it has no segments (unless it
    /// is the entry), or merge its two segments into one if they are
    /// collinear and of the same kind. Returns true if the node is gone.
    pub fn simplify_node(&mut self, n: NodeId) -> bool {
        let Some(node) = self.nodes.get(n) else {
            return true;
        };
        if Some(n) == self.entry {
            return false;
        }
        match node.segments.len() {
            0 => {
                self.nodes.remove(n);
                true
            }
            2 => {
                let (s1, s2) = (node.segments[0], node.segments[1]);
                let (seg1, seg2) = (&self.segments[s1], &self.segments[s2]);
                if seg1.kind != seg2.kind || seg1.legacy_reserve != seg2.legacy_reserve {
                    return false;
                }
                // The stub is not joined to the highway built on from it
                // (that can be taken away again).
                if self.is_stub(s1) != self.is_stub(s2) {
                    return false;
                }
                let (end1, end2) = (seg1.other(n), seg2.other(n));
                if end1 == end2 || self.segment_between(end1, end2).is_some() {
                    return false;
                }
                let p = node.pos;
                let d1 = geom::sub(self.nodes[end1].pos, p);
                let d2 = geom::sub(self.nodes[end2].pos, p);
                let l1 = geom::dot(d1, d1).sqrt();
                let l2 = geom::dot(d2, d2).sqrt();
                let collinear = (geom::cross(d1, d2) / (l1 * l2)).abs() < 1e-4 && geom::dot(d1, d2) < 0.0;
                if !collinear || !seg1.curve.is_straight() || !seg2.curve.is_straight() {
                    return false;
                }
                // Keep s1, extend it to end2 through n; drop s2.
                let seg2 = self.segments.remove(s2).expect("s2 exists");
                let s2_dir = geom::sub(self.nodes[seg2.b].pos, self.nodes[seg2.a].pos);
                self.nodes[end2].segments.retain(|&x| x != s2);
                self.nodes[end2].segments.push(s1);
                let first = &mut self.segments[s1];
                if first.a == n {
                    first.a = end2;
                } else {
                    first.b = end2;
                }
                first.serial = first.serial.min(seg2.serial);
                let (fa, fb) = (first.a, first.b);
                let curve = Curve::straight(self.nodes[fa].pos, self.nodes[fb].pos);
                let first = &mut self.segments[s1];
                first.set_curve(curve);
                // Add s2's load per direction, matching travel directions.
                let (fa, fb) = (first.a, first.b);
                let s1_dir = geom::sub(self.nodes[fb].pos, self.nodes[fa].pos);
                let first = &mut self.segments[s1];
                if geom::dot(s1_dir, s2_dir) > 0.0 {
                    first.load[0] += seg2.load[0];
                    first.load[1] += seg2.load[1];
                } else {
                    first.load[0] += seg2.load[1];
                    first.load[1] += seg2.load[0];
                }
                self.nodes.remove(n);
                true
            }
            _ => false,
        }
    }

    /// Check graph invariants. Used by tests; cheap enough for debug asserts
    /// on small maps (O(nodes * segments)).
    pub fn validate(&self) -> Result<(), String> {
        // Nodes by tile: only nodes in a segment's box can lie on it, only
        // nodes next to one can share its position (visited by slot, as a
        // scan of every node would find them).
        let ix = crate::spatial::TileIndex::new(
            self.nodes
                .iter()
                .map(|(n, node)| (crate::idmap::key_index(n) as u32, node.pos, node.pos)),
        );
        let mut near = Vec::new();
        let node_at_slot = |k: u32| self.nodes.key_at(k as usize).map(|n| (n, &self.nodes[n]));
        for (s, seg) in &self.segments {
            if seg.a == seg.b {
                return Err(format!("{s:?} is a loop"));
            }
            for n in [seg.a, seg.b] {
                let node = self.nodes.get(n).ok_or(format!("{s:?} references missing {n:?}"))?;
                if !node.segments.contains(&s) {
                    return Err(format!("{n:?} does not list {s:?}"));
                }
            }
            let (pa, pb) = self.segment_ends(s);
            if !geom::same_pos(seg.curve.start(), pa) || !geom::same_pos(seg.curve.end(), pb) {
                return Err(format!("{s:?} curve does not end at its nodes"));
            }
            let d = seg.curve.length();
            if d < geom::POS_EPS {
                return Err(format!("{s:?} has zero length"));
            }
            if (d - seg.length).abs() > 0.01 {
                return Err(format!("{s:?} length {} != {d}", seg.length));
            }
            let (lo, hi) = seg.curve.bounds();
            let (lo, hi) = (
                [lo[0].min(pa[0]).min(pb[0]) - 0.05, lo[1].min(pa[1]).min(pb[1]) - 0.05],
                [hi[0].max(pa[0]).max(pb[0]) + 0.05, hi[1].max(pa[1]).max(pb[1]) + 0.05],
            );
            ix.query(lo, hi, &mut near);
            for (n, node) in near.iter().filter_map(|&k| node_at_slot(k)) {
                if self.on_interior(s, node.pos) {
                    return Err(format!("{n:?} lies inside {s:?} (unsplit intersection/overlap)"));
                }
            }
        }
        for (n, node) in &self.nodes {
            for &s in &node.segments {
                let seg = self.segments.get(s).ok_or(format!("{n:?} lists missing {s:?}"))?;
                if seg.a != n && seg.b != n {
                    return Err(format!("{n:?} lists unrelated {s:?}"));
                }
            }
            let mut sorted = node.segments.clone();
            sorted.sort();
            sorted.dedup();
            if sorted.len() != node.segments.len() {
                return Err(format!("{n:?} lists a segment twice"));
            }
            if node.segments.is_empty() && Some(n) != self.entry {
                return Err(format!("{n:?} is dangling"));
            }
            let p = node.pos;
            ix.query([p[0] - 0.01, p[1] - 0.01], [p[0] + 0.01, p[1] + 0.01], &mut near);
            for (m, other) in near.iter().filter_map(|&k| node_at_slot(k)) {
                if m != n && geom::same_pos(node.pos, other.pos) {
                    return Err(format!("{n:?} and {m:?} are duplicates"));
                }
            }
            // Duplicate segments between the same pair of nodes.
            let mut ends: Vec<NodeId> = node.segments.iter().map(|&s| self.segments[s].other(n)).collect();
            ends.sort();
            let len = ends.len();
            ends.dedup();
            if ends.len() != len {
                return Err(format!("{n:?} has two segments to the same node"));
            }
        }
        if let Some(e) = self.entry
            && !self.nodes.contains_key(e)
        {
            return Err("entry node missing".into());
        }
        Ok(())
    }
}

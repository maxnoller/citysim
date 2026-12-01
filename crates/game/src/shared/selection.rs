//! Selection: what the interface points at or has picked (ui), the selected trip's route (ui), and where the
//! selected and followed things are drawn this frame (gfx), so ui's marks hang on what is on screen.

use super::*;

/// A stretch of road between two junctions (or dead ends).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoadStretch {
    /// The graph segments of the stretch, end to end.
    pub segments: Vec<SegmentId>,
    /// Its centre line as a polyline, sim metres (node positions).
    pub points: Vec<[f32; 2]>,
}

/// Something in the world the interface points at.
#[derive(Debug, Clone, PartialEq)]
pub enum WorldTarget {
    Building(BuildingId),
    Road(RoadStretch),
    /// A road node with three or more arms.
    Junction {
        node: NodeId,
        pos: [f32; 2],
    },
    /// A car or truck (follows it as it drives).
    Vehicle(VehicleId),
    /// A person walking on the map (any of a walking party; gfx draws the
    /// ring and marker on the drawn figure, `citysim_sim::walk::walker_of`).
    Walker(citysim_sim::CitizenId),
    /// A public transport stop (gfx rings it).
    Stop(citysim_sim::StopId),
    /// A public transport line (gfx draws its way over the map).
    Line(citysim_sim::LineId),
}

/// What gfx should highlight in the world: the hovered and the
/// inspected (clicked, pinned) thing, and what the bulldozer would remove.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct WorldHighlight {
    /// Under the cursor (inspect, junction tool, road-mode zoning/bulldozer).
    pub hovered: Option<WorldTarget>,
    /// Pinned by a click with Inspect (its card stays open).
    pub selected: Option<WorldTarget>,
    /// Buildings that would be removed: the bulldozer's, or those in the
    /// way of the road being drawn (tint red).
    pub doomed_buildings: Vec<BuildingId>,
    /// Bulldozer preview: the parts of roads that would be removed (centre
    /// lines and kinds; tint red over the road's width).
    pub doomed_roads: Vec<(Curve, RoadKind)>,
    /// Buildings that stay while the road being drawn takes the back of
    /// their lot, with the corners of the lot each keeps (gfx marks the
    /// part that goes in amber, the house is not tinted).
    pub shortened_lots: Vec<(BuildingId, [[f32; 2]; 4])>,
}

/// How a [`RouteView`] is under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RouteState {
    /// Nothing selected that travels (gfx draws nothing).
    #[default]
    None,
    /// A car on the road: `points` start at the car and follow the lanes it
    /// has planned (the part already driven is not in it).
    Driving,
    /// A trip that has not started yet (a person at home, at work...): the
    /// way they would drive now, from the building they are in.
    Planned,
    /// Under way where the map draws nothing (a lift, a car beyond the
    /// cars shown, a walk timed off the map): the way a car would take,
    /// start to end.
    Unseen,
    /// On foot on the map: `points` start at the person and follow the
    /// pavements and zebras they will take (gfx draws a narrower line).
    Walking,
}

/// One end of a [`RouteView`]: a ground point (sim metres) and the
/// building there, if any (the highway entry has none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RouteEnd {
    pub pos: [f32; 2],
    pub building: Option<BuildingId>,
}

/// The trip of the selected car or person, drawn on the map. Written by ui
/// (only when it changes meaningfully: a new route, the car a few metres on,
/// another selection), drawn by gfx. Empty (`state: None`) when nothing
/// travelling is selected.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct RouteView {
    pub state: RouteState,
    /// The way still ahead along the lanes, sim metres (lane offsets
    /// included), in driving order: from where they are now (`Driving`) or
    /// from the start (`Planned`, `Unseen`) to where the car will stop.
    pub points: Vec<[f32; 2]>,
    /// Where the trip started (quiet marker) and where it goes (strong
    /// marker; gfx also highlights that building).
    pub origin: Option<RouteEnd>,
    pub destination: Option<RouteEnd>,
    /// A person under way off the map (`Unseen`: on foot, a lift, a car
    /// beyond those drawn): where they should be by now, estimated from the
    /// share of the trip's time gone. `points` then start there and gfx
    /// draws the line as for a car, with a marker here (`gfx/route.rs`).
    pub traveller: Option<[f32; 2]>,
    /// The sim tick `traveller` was estimated at, and how far the traveller
    /// moves along `points` per sim tick (metres): gfx moves the marker on
    /// smoothly from there between updates (and trims the line behind it).
    pub traveller_tick: u64,
    pub traveller_pace: f32,
    /// `Driving`: the car (gfx starts the line at its drawn body).
    pub vehicle: Option<VehicleId>,
    /// `Walking`: the person on foot (gfx starts the line at their figure).
    pub walker: Option<CitizenId>,
}

/// A vehicle as gfx draws it this frame (sim metres): the centre of its
/// body (the sim's `vehicle_pose` is the front of the car, one sim tick
/// ahead of the drawn body at most), its heading (radians, as
/// `Vehicle::heading`) and half its length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnVehicle {
    pub pos: [f32; 2],
    pub heading: f32,
    pub half_length: f32,
}

/// Where gfx draws what the interface points at, this frame: the vehicles
/// and people on foot of `WorldHighlight::{selected, hovered}`,
/// `CameraFollow::on` and `RouteView::{vehicle, walker}`, and the off-map
/// traveller's marker. Written by gfx
/// in `GameSet::Render` (every frame, after it placed the cars); ui reads
/// it later in the frame (`PostUpdate`: the panel's leader line) so its
/// marks sit on the drawn body. Empty without gfx: use the sim's poses.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct DrawnPoses {
    pub vehicles: Vec<(VehicleId, DrawnVehicle)>,
    pub traveller: Option<[f32; 2]>,
    /// People walking on the map (`WorldTarget::Walker`, `FollowOn::Walker`,
    /// `RouteView::walker`): where their figure stands this frame.
    pub walkers: Vec<(CitizenId, [f32; 2])>,
}

impl DrawnPoses {
    pub fn vehicle(&self, id: VehicleId) -> Option<DrawnVehicle> {
        self.vehicles.iter().find(|(v, _)| *v == id).map(|(_, d)| *d)
    }

    pub fn walker(&self, id: CitizenId) -> Option<[f32; 2]> {
        self.walkers.iter().find(|(c, _)| *c == id).map(|(_, p)| *p)
    }
}

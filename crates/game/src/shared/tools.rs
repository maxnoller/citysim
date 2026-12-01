//! Tool feedback: the active tool and its modes, what it would do (preview, snapping, the free-form road being
//! drawn). ui writes all of it (with `set_if_neq`, only when it changes); gfx draws it. Positions in sim metres.

use super::*;

/// The tool the player has selected.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTool {
    /// Look at things; clicks do not change the world.
    #[default]
    Inspect,
    Road,
    /// `None` removes zoning.
    Zone(Option<Zone>),
    Bulldoze,
    /// Place a building of the catalogue (`citysim_sim::services`).
    Place(Facility),
    /// Draw or change a public transport line (`citysim_sim::transit`): click stops along the roads.
    Line,
    /// Lay or lift tram track along the roads (`citysim_sim::transit::track`): click points, the track follows the
    /// roads between them.
    Track,
}

/// What kind of change a [`ToolPreview`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewKind {
    /// Nothing to preview (no ghost).
    #[default]
    None,
    Road,
    /// Zoning (`None` = removing zoning).
    Zone(Option<Zone>),
    Bulldoze,
    Place(Facility),
}

/// The placing tool's ghost: the building it would place and where (`ok`:
/// it may stand there; otherwise `ToolPreview::error` says why, and what
/// stands in the way is `WorldHighlight::doomed_buildings`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceGhost {
    pub facility: Facility,
    pub footprint: citysim_sim::Footprint,
    pub ok: bool,
}

/// What the current tool would do right now (from `World::preview`).
/// Written by ui (only when it changes), drawn by gfx as the ghost. The
/// road tools' ghost is [`CurveToolView`]; zoning and the bulldozer fill
/// `area` (marquee modes) and `zone_cells`.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct ToolPreview {
    pub kind: PreviewKind,
    /// Marquee tools (zoning, bulldozer area): the dragged area, a
    /// rectangle along the lattice it started on, sim metres (corners in
    /// order). gfx draws its outline.
    pub area: Option<[[f32; 2]; 4]>,
    /// Zoning tools: the zoning cells that would change, on any lattice
    /// (`Preview::zone_cells`), drawn rotated along their roads.
    pub zone_cells: Vec<CellRef>,
    /// `None` when the command would succeed.
    pub error: Option<CommandError>,
    /// Money it would cost.
    pub cost: i64,
    /// Junction tool with a roundabout size picked, over a junction: the
    /// ring it would build there (gfx draws it from
    /// `roundabout::plan_ring`: outline and island, in the tool's colour,
    /// red with `error`; the buildings it takes are
    /// `WorldHighlight::doomed_buildings`).
    pub roundabout: Option<(citysim_sim::NodeId, citysim_sim::RoundaboutSize)>,
    /// The placing tool: the building under the cursor (gfx draws its model
    /// and lot, green or red).
    pub placing: Option<PlaceGhost>,
}

impl ToolPreview {
    pub fn is_valid(&self) -> bool {
        self.error.is_none()
    }
}

/// Road type the road tool builds (written by ui). Maps 1:1 onto the sim's
/// `RoadKind::{Street, Avenue}` (the highway is never player-built).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoadChoice {
    /// One lane each way, cheap; the default.
    #[default]
    Street,
    /// Two lanes each way, faster and with more capacity; drawn wider (about
    /// 13 m) but still one cell line in the grid.
    Avenue,
    /// A narrow residential street: one shared carriageway, 30 km/h.
    Narrow,
    /// A pedestrian street: people on foot, deliveries only.
    Pedestrian,
    /// The highway, built on from its stub (#115).
    Highway,
    /// A ramp joining the highway along its length (#115).
    Ramp,
}

/// What the road tool draws (sub-mode of `ActiveTool::Road`). Every
/// drawing mode shows its road in [`CurveToolView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoadMode {
    /// Straight pieces: click (or drag) from point to point.
    #[default]
    Straight,
    /// Three clicks per piece: start, the corner where the two directions
    /// meet, end.
    Curve,
    /// Each piece leaves the last one smoothly: click along the way.
    Continuous,
    /// Three clicks: a corner, the width, the length: a street grid at any
    /// angle.
    Grid,
    /// Draw along a road to change it to the chosen kind (upgrade or
    /// downgrade); click for the whole stretch between junctions.
    Upgrade,
    /// Hover a junction to see its control, click to switch it (no ghost;
    /// `WorldHighlight::hovered` is the junction).
    Junction,
}

impl RoadMode {
    /// Modes that draw new road.
    pub fn draws(self) -> bool {
        matches!(
            self,
            RoadMode::Straight | RoadMode::Curve | RoadMode::Continuous | RoadMode::Grid
        )
    }
}

/// What a zoning drag does (sub-mode of `ActiveTool::Zone(_)`). Every mode
/// previews exactly the cells it changes in `ToolPreview::zone_cells`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ZoneMode {
    /// Paint cells under the cursor while the button is held.
    #[default]
    Paint,
    /// Click a road side: that whole frontage between two junctions, to the
    /// chosen depth. Drag along the roads: the frontage passed over, through
    /// bends, pieces and junctions.
    Frontage,
    /// Click: the connected zoneable area under the cursor.
    Fill,
    /// Drag a rectangle turned to the cell it starts on; it takes the cells
    /// of every lattice inside (`ToolPreview::area`).
    Marquee,
}

/// What a bulldozer drag does (sub-mode of `ActiveTool::Bulldoze`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BulldozeMode {
    /// Click a road: the stretch between two junctions. Drag along a road:
    /// just the part passed over. Click a building: that building.
    #[default]
    Road,
    /// Drag a rectangle along the lattice it starts on: roads and buildings
    /// inside (`ToolPreview::area`).
    Area,
}

/// Sub-mode of every tool (written by ui; the active one is the field for
/// the current `ActiveTool`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToolModes {
    pub road: RoadMode,
    pub zone: ZoneMode,
    pub bulldoze: BulldozeMode,
}

/// What a snapped point attached to, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SnapTarget {
    /// Snapping is off (Alt held) or nothing applied: the plain cell.
    #[default]
    None,
    /// Plain grid cell (roads are built on cell centres).
    Grid,
    /// An existing road end or junction.
    Node,
    /// Onto the middle of an existing road (forms a T-junction).
    Road,
    /// The nearest 15-degree step of direction from the previous point.
    Angle,
    /// Perpendicular to a nearby road.
    Perpendicular,
    /// Parallel to (alongside) a nearby road.
    Parallel,
    /// On the extension of an existing road end.
    Extension,
    /// A length in whole cells (8 m) from the previous point.
    Length,
}

/// Why a guide line is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GuideKind {
    /// The straight / 45-degree ray from the previous corner.
    Angle,
    /// An existing road end continued straight on.
    Extension,
    /// Perpendicular through / to a nearby road.
    Perpendicular,
    /// Parallel to a nearby road at the snapped offset.
    Parallel,
    /// The road this spacing is measured from (to the snapped point).
    Spacing,
}

/// A dashed guide on the ground, in sim metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub kind: GuideKind,
}

/// Snapping feedback for the active tool (road tool; also zoning/bulldozer
/// road modes, which snap to road stretches). Empty (`point: None`) when the
/// tool does not snap.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct SnapFeedback {
    /// The snapped point (a cell centre), sim metres.
    pub point: Option<[f32; 2]>,
    /// The strongest rule that placed the point.
    pub target: SnapTarget,
    /// Every rule that agreed on it (includes `target`), e.g. Node + Angle.
    pub matched: Vec<SnapTarget>,
    /// Guide lines to draw.
    pub guides: Vec<Guide>,
    /// True while the player holds snapping off (Alt).
    pub suspended: bool,
}

/// What the free-form road tool shows right now (sim metres). Written by ui
/// while a road is being drawn (also the upgrade mode: pieces marked
/// `PieceChange::Upgrade` / `Downgrade`), drawn by gfx. The snap marker and
/// guide lines of the live point are in [`SnapFeedback`]; `snap` / `guides`
/// here are only filled by gfx's own sample states.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct CurveToolView {
    pub active: bool,
    pub kind: Option<RoadKind>,
    /// The road as it would be, split at its nodes, with the kind of change.
    pub pieces: Vec<(Curve, PieceChange)>,
    /// Curves the sim refuses (the whole piece in error).
    pub refused: Vec<Curve>,
    /// Where the sim says the problem is.
    pub error_at: Option<[f32; 2]>,
    /// Control points: start, corners, live end.
    pub points: Vec<[f32; 2]>,
    /// Tangent handles: (anchor, handle tip).
    pub handles: Vec<([f32; 2], [f32; 2])>,
    /// Tightest bend: (point, its centre of curvature, radius, too tight).
    pub tightest: Option<([f32; 2], [f32; 2], f32, bool)>,
    /// The snapped point and what it snapped to.
    pub snap: Option<([f32; 2], SnapTarget)>,
    pub guides: Vec<Guide>,
    /// Junctions it would make or use.
    pub nodes: Vec<([f32; 2], NodeChange)>,
    /// What is shown (`pieces`, `refused`, `error_at`, `nodes`) is the last
    /// plan checked; a newer one has been in the works for a moment (gfx
    /// draws it dimmed). The points, handles and snap are always current.
    pub stale: bool,
}

/// What the line tool shows (sim metres): the line as it would run (each leg along its roads, on the side it is
/// driven), its stops (`true`: new), the points clicked (stops and via points, in order) and the live point under
/// the pointer, where the sim says the problem is, and the line's colour (index into `LINE_COLOURS`). Written by
/// ui while the tool is on, drawn by gfx.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct LineToolView {
    pub active: bool,
    pub legs: Vec<Vec<[f32; 2]>>,
    pub stops: Vec<([f32; 2], bool)>,
    /// Points clicked, `true` for a via point.
    pub points: Vec<([f32; 2], bool)>,
    pub live: Option<[f32; 2]>,
    pub error_at: Option<[f32; 2]>,
    pub ok: bool,
    pub colour: u8,
    /// The track tool (the way drawn is track, not a line).
    pub track: bool,
}

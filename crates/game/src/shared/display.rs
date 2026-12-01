//! Display settings ui owns and gfx honours: the overlay, graphics quality, edge scrolling and lot markers, and the
//! performance panel's probe (ui asks, gfx measures).

use super::*;

/// Data overlay shown on the map (written by ui, drawn by gfx).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayMode {
    #[default]
    None,
    Zones,
    Traffic,
    /// How full the kerbs and car parks are.
    Parking,
    /// A networked city service: who is served and who goes without, and
    /// where its providers stand.
    Service(citysim_sim::Service),
    /// Air pollution (the day's), noise (the day's), land value: the
    /// simulation's fields (`citysim_sim::fields`), coloured by
    /// [`field_color`].
    Air,
    Noise,
    LandValue,
    /// Public transport: every line's way in its colour, the stops by how
    /// many board there.
    Transit,
}

/// The colours of the lines (`Line::colour` indexes them; sRGB): gfx paints the lines and the buses' lit numbers'
/// surrounds with them, ui the line chips. Twelve that tell apart on the map.
pub const LINE_COLOURS: [[f32; 3]; 12] = [
    [0.86, 0.20, 0.18],
    [0.10, 0.45, 0.80],
    [0.18, 0.62, 0.30],
    [0.95, 0.62, 0.10],
    [0.55, 0.30, 0.70],
    [0.05, 0.62, 0.66],
    [0.85, 0.36, 0.62],
    [0.50, 0.38, 0.22],
    [0.62, 0.70, 0.12],
    [0.20, 0.25, 0.55],
    [0.92, 0.45, 0.35],
    [0.40, 0.40, 0.42],
];

/// The colour of line colour index `c`.
pub fn line_colour(c: u8) -> Color {
    let [r, g, b] = LINE_COLOURS[c as usize % LINE_COLOURS.len()];
    Color::srgb(r, g, b)
}

impl OverlayMode {
    /// The field a map shows, if it shows one.
    pub fn field(self) -> Option<citysim_sim::fields::Layer> {
        use citysim_sim::fields::Layer;
        match self {
            OverlayMode::Air => Some(Layer::AirDay),
            OverlayMode::Noise => Some(Layer::NoiseDay),
            OverlayMode::LandValue => Some(Layer::Value),
            _ => None,
        }
    }
}

/// The colour scale of a field map: values at which the colours (sRGB) and
/// legend words stand, ascending. gfx paints the map with it, ui draws the
/// legend from it, so both say the same.
pub struct FieldScale {
    pub stops: &'static [(f32, [f32; 3], &'static str, &'static str)],
    /// Below the first stop the map is clear (nothing to show).
    pub clear_below: f32,
}

/// The scale of a field map (`None` for the other maps).
pub fn field_scale(mode: OverlayMode) -> Option<&'static FieldScale> {
    use citysim_sim::balance as b;
    static AIR: FieldScale = FieldScale {
        stops: &[
            (b::AIR_CLEAN, [0.80, 0.86, 0.62], "Clean", "fresh country air"),
            (15.0, [0.93, 0.80, 0.38], "Hazy", "exhaust and some smoke"),
            (28.0, [0.86, 0.52, 0.22], "Dirty", "homes are less wanted"),
            (b::AIR_BAD, [0.52, 0.26, 0.18], "Bad", "people fall ill"),
        ],
        clear_below: 2.0,
    };
    static NOISE: FieldScale = FieldScale {
        stops: &[
            (
                b::NOISE_QUIET_DB,
                [0.55, 0.72, 0.86],
                "Quiet",
                "a courtyard, a back street",
            ),
            (58.0, [0.62, 0.56, 0.84], "Lively", "a busy street"),
            (65.0, [0.84, 0.42, 0.70], "Loud", "an avenue, the works"),
            (
                b::NOISE_LOUD_DB,
                [0.70, 0.16, 0.36],
                "Very loud",
                "nobody wants to live here",
            ),
        ],
        clear_below: 47.0,
    };
    static VALUE: FieldScale = FieldScale {
        stops: &[
            (0.1, [0.66, 0.30, 0.26], "Poor", "beside the works, by the highway"),
            (0.3, [0.90, 0.72, 0.40], "Middling", "an ordinary street"),
            (0.45, [0.55, 0.78, 0.45], "Good", "shops near, quiet, clean"),
            (0.62, [0.16, 0.58, 0.48], "High", "a square, the centre, the river"),
        ],
        clear_below: -1.0,
    };
    match mode {
        OverlayMode::Air => Some(&AIR),
        OverlayMode::Noise => Some(&NOISE),
        OverlayMode::LandValue => Some(&VALUE),
        _ => None,
    }
}

/// The colour of value `v` on a field map's scale (sRGB, blended between
/// the stops).
pub fn field_color(scale: &FieldScale, v: f32) -> [f32; 3] {
    let s = scale.stops;
    if v <= s[0].0 {
        return s[0].1;
    }
    for w in s.windows(2) {
        if v <= w[1].0 {
            let k = (v - w[0].0) / (w[1].0 - w[0].0);
            return [0, 1, 2].map(|i| w[0].1[i] + (w[1].1[i] - w[0].1[i]) * k);
        }
    }
    s[s.len() - 1].1
}

/// How far beyond its cover a response still reads "near the limit" on the
/// fire, police and health maps (a factor of `services::cover_s`).
pub const COVER_NEAR: f32 = 1.5;

/// A road's band on the fire, police and health maps by the estimated
/// response of the service's best station (`services::segment_response`):
/// gfx paints the roads with it, ui's maps legend names it, so both agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverBand {
    /// Reached within the service's cover (`services::cover_s`).
    Covered,
    /// Reached, but late: up to `COVER_NEAR` times the cover.
    Near,
    /// Reached only well after the cover.
    Beyond,
    /// No station reaches it.
    Unreached,
}

impl CoverBand {
    pub const ALL: [CoverBand; 4] = [
        CoverBand::Covered,
        CoverBand::Near,
        CoverBand::Beyond,
        CoverBand::Unreached,
    ];

    /// Its colour on the map and in the legend (sRGB).
    pub fn srgb(self) -> [f32; 3] {
        match self {
            CoverBand::Covered => [0.36, 0.83, 0.55],
            CoverBand::Near => [0.89, 0.65, 0.24],
            CoverBand::Beyond => [0.91, 0.41, 0.35],
            CoverBand::Unreached => [0.45, 0.48, 0.53],
        }
    }
}

/// The band of an estimated response of service `s` (seconds; `None`: no
/// station reaches).
pub fn cover_band(s: citysim_sim::Service, secs: Option<f32>) -> CoverBand {
    let cover = citysim_sim::services::cover_s(s);
    match secs {
        None => CoverBand::Unreached,
        Some(t) if t <= cover => CoverBand::Covered,
        Some(t) if t <= cover * COVER_NEAR => CoverBand::Near,
        Some(_) => CoverBand::Beyond,
    }
}

/// How long a building's refuse has waited on the waste map (`services::waste::days_waiting`): gfx paints the
/// map with it, ui's legend and panels name it, so both agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasteBand {
    /// Collected within the last day.
    Fresh,
    /// Waiting up to `balance::WASTE_OVERDUE_DAYS`.
    Waiting,
    /// Overdue: waiting longer (it lowers the land value, makes people ill and unhappy).
    Overdue,
}

impl WasteBand {
    pub const ALL: [WasteBand; 3] = [WasteBand::Fresh, WasteBand::Waiting, WasteBand::Overdue];

    /// Its colour on the map and in the legend (sRGB): the cover bands' green, amber and red.
    pub fn srgb(self) -> [f32; 3] {
        match self {
            WasteBand::Fresh => CoverBand::Covered.srgb(),
            WasteBand::Waiting => CoverBand::Near.srgb(),
            WasteBand::Overdue => CoverBand::Beyond.srgb(),
        }
    }
}

/// The band of refuse that has waited `days`.
pub fn waste_band(days: f32) -> WasteBand {
    if days < 1.0 {
        WasteBand::Fresh
    } else if days <= citysim_sim::balance::WASTE_OVERDUE_DAYS {
        WasteBand::Waiting
    } else {
        WasteBand::Overdue
    }
}

/// What a home has of schools on the education map (`services::education::reach`, worst of primary and
/// secondary): gfx paints homes with it, ui's legend and panels name it, so both agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchoolBand {
    /// A free place within reach at both levels.
    Place,
    /// Within a catchment, but the schools there are full.
    Full,
    /// Outside every catchment of a level the town has schools of.
    Beyond,
    /// No school of the level in town.
    NoSchool,
}

impl SchoolBand {
    pub const ALL: [SchoolBand; 4] = [
        SchoolBand::Place,
        SchoolBand::Full,
        SchoolBand::Beyond,
        SchoolBand::NoSchool,
    ];

    /// Its colour on the map and in the legend (sRGB): the cover bands' green, amber, red and grey.
    pub fn srgb(self) -> [f32; 3] {
        match self {
            SchoolBand::Place => CoverBand::Covered.srgb(),
            SchoolBand::Full => CoverBand::Near.srgb(),
            SchoolBand::Beyond => CoverBand::Beyond.srgb(),
            SchoolBand::NoSchool => CoverBand::Unreached.srgb(),
        }
    }
}

/// The band of `home` on the education map: the worse of its primary and secondary reach.
pub fn school_band(world: &citysim_sim::World, home: citysim_sim::BuildingId) -> SchoolBand {
    use citysim_sim::services::education::{SchoolReach, reach};
    let one = |l| match reach(world, l, home) {
        SchoolReach::Free(_) => SchoolBand::Place,
        SchoolReach::Full => SchoolBand::Full,
        SchoolReach::Beyond => SchoolBand::Beyond,
        SchoolReach::NoSchool => SchoolBand::NoSchool,
    };
    let rank = |b: SchoolBand| SchoolBand::ALL.iter().position(|&x| x == b).unwrap_or(3);
    let (a, b) = (
        one(citysim_sim::Education::Primary),
        one(citysim_sim::Education::Secondary),
    );
    if rank(a) >= rank(b) { a } else { b }
}

/// The police map's crime patches (`services::crime_at`) and the health
/// map's care areas (`services::care_at`), sRGB.
pub const CRIME_SRGB: [f32; 3] = [0.91, 0.41, 0.35];
pub const CARE_SRGB: [f32; 3] = [0.36, 0.83, 0.55];

/// Traffic overlay bands for a segment direction's `congestion_in` (load /
/// capacity). The sim counts a direction as congested above 0.8 (cars crawl
/// below ~12 km/h, `stats.congestion_share`); 0.5 is where cars start to
/// slow noticeably. Below `CONGESTION_BUSY` = free flow (green), up to
/// `CONGESTION_JAM` = busy (amber), from it on = jammed (red).
pub const CONGESTION_BUSY: f32 = 0.5;

pub const CONGESTION_JAM: f32 = citysim_sim::balance::JAMMED_CONGESTION;

/// Rendering quality preset (written by ui, applied by gfx).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicsQuality {
    Low,
    Medium,
    #[default]
    High,
}

/// Player display settings that gfx honours (written by ui from the
/// settings panel). Both off by default: in a window the cursor crosses
/// the border whenever it leaves the game.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct DisplaySettings {
    /// Move the camera when the cursor touches a window edge.
    pub edge_scroll: bool,
    /// Mark zoned-but-empty lots always; when false (the default) gfx draws
    /// no lot markers, and zoned land shows only in the zone overlay (the
    /// Zones map or a zoning tool).
    pub lot_markers: bool,
}

/// Where the player's settings (`settings.cfg`) are read and written (written by dev at start-up, read by ui).
/// `None`: a windowless or scripted development run, which starts from the defaults and never touches the file.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct SettingsFile {
    pub dir: Option<std::path::PathBuf>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        SettingsFile {
            dir: Some(player_config_dir()),
        }
    }
}

/// The settings folder: `CITYSIM_CONFIG_DIR`, else the platform config directory (`$XDG_CONFIG_HOME/citysim`,
/// default `~/.config/citysim` on Linux, `~/Library/Application Support/CitySim` on macOS, `%APPDATA%\CitySim` on
/// Windows).
pub fn player_config_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    if let Some(dir) = explicit_config_dir() {
        return dir;
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "windows") {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("CitySim");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = home() {
            return h.join("Library/Application Support/CitySim");
        }
    } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(xdg).join("citysim");
    } else if let Some(h) = home() {
        return h.join(".config/citysim");
    }
    PathBuf::from(".")
}

/// `CITYSIM_CONFIG_DIR`, when set and not empty.
pub fn explicit_config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("CITYSIM_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map(Into::into)
}

/// How much the performance panel shows (written by ui). gfx measures its
/// figures only while it is `Full`; `Off` and `Small` cost it nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PerfDetail {
    #[default]
    Off,
    /// Frames per second and frame time.
    Small,
    /// Everything, including what only the renderer knows.
    Full,
}

/// The performance panel's link to the renderer: ui sets `detail`, gfx
/// fills `render` a few times a second while `detail` is `Full` (and
/// leaves it as it was otherwise).
#[derive(Resource, Debug, Clone, Default)]
pub struct PerfProbe {
    pub detail: PerfDetail,
    pub render: Option<RenderStats>,
}

/// What only the renderer knows, averaged over the frames since the last
/// refresh. `None` / empty where this backend or build cannot tell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderStats {
    /// Real time (s since start) of this refresh.
    pub at: f32,
    /// GPU time per frame (ms): the sum of the top-level render passes
    /// (timestamp queries; Vulkan and DX12 only).
    pub gpu_ms: Option<f32>,
    /// GPU ms per frame of each top-level pass, slowest first.
    pub passes: Vec<(String, f32)>,
    /// CPU time of the render thread per frame (ms): from the start of its
    /// frame to the GPU submit, not counting the wait for a swapchain image.
    pub render_cpu_ms: Option<f32>,
    /// Draw calls per frame: the main camera's passes, all shadow views.
    pub draw_calls: (u32, u32),
    /// Triangles per frame in the main passes (pipeline statistics).
    pub triangles: Option<u64>,
    /// Mesh entities, and how many of them are on screen.
    pub meshes: (u32, u32),
    /// Cars and trucks drawn, and how many of them are on screen.
    pub vehicles: (u32, u32),
    /// GPU memory the game has allocated and reserved (bytes; Vulkan and
    /// DX12 only).
    pub gpu_memory: Option<(u64, u64)>,
    /// Graphics card, graphics API in use, driver.
    pub adapter: String,
    pub backend: String,
    pub driver: String,
}

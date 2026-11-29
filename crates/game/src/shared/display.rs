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
}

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

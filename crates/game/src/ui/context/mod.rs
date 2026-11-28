//! The cursor readout: a small tag beside the cursor with what the next
//! click does, what it costs and the snap that applied (red with the sim's
//! reason when it is refused); with Inspect, the hovered building, road or
//! car with live numbers. Also the card builders the side panel and the
//! junction tray use (`inspect_card`, `junction_card`).

use bevy::prelude::*;
use bevy::ui::ComputedNode;
use bevy::window::PrimaryWindow;
use citysim_sim::junction;
use citysim_sim::{
    Aspect, Building, BuildingId, CommandError, JunctionControl, JunctionSetting, RoadKind, RoadSegment, SignalStage,
    World, Zone, balance,
};

use super::UiState;
use super::format;
use super::fsnap;
use super::plate::{PlateAnim, PlateStyle};
use super::readout::{self, Readout, Symbol};
use super::theme::{self as t, UiFonts, icon};
use super::tools::{ToolOptions, ToolState};
use super::widgets::{approach, figure, label, layout, plate_node, zone_icon};
use crate::shared::{
    ActiveTool, CONGESTION_BUSY, CONGESTION_JAM, GameSet, PointerOverUi, RoadChoice, RoadMode, SimWorld, ToolModes,
    ToolPreview, WorldHighlight, WorldTarget,
};

mod cards;
mod tag;
mod words;
pub use cards::*;
use tag::*;
pub use words::*;

pub struct ContextPlugin;

impl Plugin for ContextPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_tag)
            .add_systems(Update, update_tag.in_set(GameSet::Render));
    }
}

#[derive(Component)]
struct TagRoot;

#[derive(Component)]
struct TagPlate;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum TagPart {
    Title,
    Price,
    /// One small line under the title.
    Line(usize),
    Hint,
}

/// Lines the tag shows under its title.
const TAG_LINES: usize = 4;

/// Rows a card can show.
pub const MAX_ROWS: usize = 8;

/// One line of a card: a muted label on the left and a value on the right
/// (an empty label lets the value read as a plain line).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub color: Color,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>, color: Color) -> Row {
        Row {
            label: label.into(),
            value: value.into(),
            color,
        }
    }

    pub fn line(value: impl Into<String>, color: Color) -> Row {
        Row::new("", value, color)
    }
}

/// What the card shows this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub glyph: char,
    pub color: Color,
    pub title: String,
    pub title_color: Color,
    /// Up to [`MAX_ROWS`]; the meter (if any) sits below the first row.
    pub rows: Vec<Row>,
    pub hint: String,
    /// Fill fraction and colour of a small meter (occupancy, congestion).
    pub bar: Option<(f32, Color)>,
}

impl Card {
    fn new(glyph: char, color: Color) -> Card {
        Card {
            glyph,
            color,
            title: String::new(),
            title_color: t::TEXT,
            rows: Vec::new(),
            hint: String::new(),
            bar: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::{Cell, Command};

    #[test]
    fn bands_follow_the_shared_thresholds() {
        assert_eq!(Band::of(0.0), Band::Free);
        assert_eq!(Band::of(CONGESTION_BUSY - 0.01), Band::Free);
        assert_eq!(Band::of(CONGESTION_BUSY), Band::Busy);
        assert_eq!(Band::of(CONGESTION_JAM), Band::Jammed);
        assert_eq!(Band::of(1.0), Band::Jammed);
    }

    #[test]
    fn headings() {
        assert_eq!(heading_name([0.0, 0.0], [8.0, 0.0]), "Eastbound");
        assert_eq!(heading_name([0.0, 0.0], [0.0, -8.0]), "Northbound");
        assert_eq!(heading_name([0.0, 0.0], [-8.0, 8.0]), "Southwest");
    }

    #[test]
    fn insufficient_funds_names_both_amounts() {
        let e = CommandError::InsufficientFunds {
            cost: 1_250,
            money: -40,
        };
        assert_eq!(error_text(&e), "Not enough money: costs $1,250, you have \u{2212}$40");
    }

    #[test]
    fn road_card_reads_the_sim() {
        let mut w = World::new(1);
        w.apply(Command::BuildRoad {
            from: Cell::new(11, 128),
            to: Cell::new(30, 128),
            kind: citysim_sim::RoadKind::Street,
        })
        .unwrap();
        let t = super::super::tools::target_at(&w, Cell::new(20, 128).center(), 4.0).expect("road");
        let card = inspect_card(&w, &t).expect("road card");
        assert_eq!(card.title, "Street · 1 lane each way · 152 m");
        assert_eq!(card.rows[0].value, "Free flow");
        assert!(card.rows.iter().any(|r| r.label.starts_with("Eastbound")));
        assert!(card.rows.iter().any(|r| r.label == "Westbound"));
    }

    #[test]
    fn cut_off_countdown_follows_the_hourly_check() {
        let grace = balance::ABANDON_UNREACHABLE_GRACE_TICKS;
        let hour = balance::REACHABILITY_CHECK_INTERVAL_TICKS;
        // Found cut off at an hourly check: exactly one day to go.
        assert_eq!(abandon_in_ticks(10 * hour, 10 * hour), grace);
        assert_eq!(hours_text(abandon_in_ticks(10 * hour, 10 * hour)), "24 h");
        assert_eq!(hours_text(abandon_in_ticks(10 * hour, 10 * hour + grace - 5)), "1 h");
    }
}

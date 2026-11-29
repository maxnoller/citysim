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
use super::readout::{self, Readout, Role, Symbol, Tone};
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
/// (an empty label lets the value read as a plain line). The tone gives its
/// colour (`theme::tone_color`); the role and the detail let a layout place
/// parts of it apart (`readout::Role`).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub detail: Option<String>,
    pub tone: Tone,
    pub role: Role,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            label: label.into(),
            value: value.into(),
            detail: None,
            tone,
            role: Role::Plain,
        }
    }

    pub fn line(value: impl Into<String>, tone: Tone) -> Row {
        Row::new("", value, tone)
    }

    /// A readout line as a row.
    pub fn of(l: &readout::Line) -> Row {
        Row {
            label: l.label.clone(),
            value: l.value.clone(),
            detail: l.detail.clone(),
            tone: l.tone,
            role: l.role,
        }
    }

    /// Value and detail as one text.
    pub fn text(&self) -> String {
        match &self.detail {
            Some(d) => format!("{} · {d}", self.value),
            None => self.value.clone(),
        }
    }

    pub fn color(&self) -> Color {
        t::tone_color(self.tone)
    }
}

/// What the card shows this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub glyph: char,
    pub color: Color,
    /// What it is ("Avenue", "Traffic lights"); `headline` says more on the same line ("2 lanes each way · 152 m").
    pub title: String,
    pub headline: String,
    /// The action would be refused (the tag turns red).
    pub refused: bool,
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
            headline: String::new(),
            refused: false,
            rows: Vec::new(),
            hint: String::new(),
            bar: None,
        }
    }

    /// Title and headline as one line.
    pub fn full_title(&self) -> String {
        if self.headline.is_empty() {
            self.title.clone()
        } else {
            format!("{} · {}", self.title, self.headline)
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
        assert_eq!(card.full_title(), "Street · 1 lane each way · 152 m");
        assert_eq!(card.title, "Street");
        assert_eq!(card.rows[0].value, "Free flow");
        assert!(card.rows.iter().any(|r| r.label.starts_with("Eastbound")));
        assert!(card.rows.iter().any(|r| r.label == "Westbound"));
    }

    #[test]
    fn the_tag_places_rows_by_their_role_not_their_label() {
        let mut card = Card::new(icon::ROAD, t::ACCENT);
        card.title = "Street · straight".into();
        card.hint = "Click to add points".into();
        card.rows = vec![
            Row {
                role: Role::Length,
                ..Row::new("Length", "72 m", Tone::Normal)
            },
            Row {
                role: Role::Price,
                detail: Some("upkeep $20/day".into()),
                ..Row::new("Price", "$329", Tone::Normal)
            },
            // A row that only happens to be called "Length" or "Price" stays a line.
            Row::new("Length", "of the queue", Tone::Muted),
            Row::new("Price", "about $90 if it could be built", Tone::Muted),
            Row::line("Bend too tight", Tone::Bad),
        ];
        let tag = tag_of(&card);
        assert_eq!(tag.title, "Street · straight · 72 m");
        assert_eq!(tag.price, "$329");
        assert_eq!(tag.hint, "", "measured: the hint gives way");
        let texts: Vec<&str> = tag.lines.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Bend too tight",
                "upkeep $20/day",
                "Length · of the queue",
                "Price · about $90 if it could be built"
            ]
        );
        assert_eq!(tag.lines[0].1, Tone::Bad);
        assert!(!tag.refused);
        card.refused = true;
        assert!(tag_of(&card).refused);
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

//! The shape of a sheet on the panel (its sections, rows and bars) as built from `people::Sheet`, and the texts and
//! bars it shows.

use super::*;

/// The kind of an item, for deciding whether to rebuild.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ItemShape {
    Line(bool),
    Link(Target),
    Bar,
    Jump,
}

/// What a sheet's widgets look like, without the texts.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SheetShape {
    pub(super) kind: SheetKind,
    pub(super) portrait: Option<Portrait>,
    pub(super) trip: bool,
    pub(super) mood: bool,
    /// Per section: titled, folded, items (none while folded).
    pub(super) sections: Vec<(bool, bool, Vec<ItemShape>)>,
    pub(super) actions: Vec<Target>,
    /// Back, following, can follow, junction setting.
    pub(super) controls: (bool, bool, bool, Option<JunctionSetting>),
    /// Laid out for a small window (the city drawer).
    pub(super) compact: bool,
}

pub(super) fn shape_of(s: &Sheet, controls: (bool, bool, bool, Option<JunctionSetting>), folds: &Folds) -> SheetShape {
    SheetShape {
        kind: s.kind,
        portrait: s.portrait,
        trip: s.trip.is_some(),
        mood: s.mood.is_some(),
        sections: s
            .sections
            .iter()
            .map(|sec| {
                let folded = sec.fold.is_some_and(|k| !folds.open(k));
                (
                    !sec.title.is_empty(),
                    folded,
                    if folded {
                        Vec::new()
                    } else {
                        sec.items
                            .iter()
                            .map(|it| match it {
                                Item::Line(l) => ItemShape::Line(l.label.is_empty()),
                                Item::Link(l) => ItemShape::Link(l.target),
                                Item::Bar { .. } => ItemShape::Bar,
                                Item::Jump { .. } => ItemShape::Jump,
                            })
                            .collect()
                    },
                )
            })
            .collect(),
        actions: s.actions.iter().map(|l| l.target).collect(),
        controls,
        compact: false,
    }
}

pub(super) fn tone_of(c: Color) -> Tone {
    if c == t::NEGATIVE {
        Tone::Bad
    } else if c == t::WARNING {
        Tone::Warn
    } else if c == t::POSITIVE {
        Tone::Good
    } else if c == t::TEXT_MUTED || c == t::TEXT_FAINT {
        Tone::Muted
    } else if c == t::ACCENT || c == t::ACCENT_TEXT {
        Tone::Accent
    } else {
        Tone::Normal
    }
}

/// The text and colour a tagged entity shows in a sheet.
pub(super) fn text_of(s: &Sheet, tag: SheetText) -> Option<(String, Option<Color>)> {
    Some(match tag {
        SheetText::Title => (s.title.to_uppercase(), None),
        SheetText::Headline => (s.headline.clone(), None),
        SheetText::Subtitle => (s.subtitle.clone(), None),
        SheetText::TripTitle => (s.trip.as_ref()?.title.to_uppercase(), None),
        SheetText::TripIcon => {
            let on_foot = s.trip.as_ref()?.title.starts_with("Walking");
            ((if on_foot { icon::WALK } else { icon::CAR }).to_string(), None)
        }
        SheetText::TripLeft => {
            let trip = s.trip.as_ref()?;
            (
                trip.left.clone(),
                Some(if trip.late { t::WARNING } else { t::ACCENT_TEXT }),
            )
        }
        SheetText::TripFrom => (s.trip.as_ref()?.from.clone(), None),
        SheetText::TripTo => (s.trip.as_ref()?.to.clone(), None),
        SheetText::MoodValue => (format!("{}", (s.mood? * 100.0).round() as i64), None),
        SheetText::MoodReason => (s.mood_reason.clone().unwrap_or_default(), None),
        SheetText::Section(i) => (s.sections.get(i)?.title.to_uppercase(), None),
        SheetText::Label(i, j) => match s.sections.get(i)?.items.get(j)? {
            Item::Line(l) => (l.label.to_uppercase(), None),
            Item::Link(l) => (l.label.to_uppercase(), None),
            Item::Bar { label, .. } => (label.to_uppercase(), None),
            Item::Jump { label, .. } => (label.to_uppercase(), None),
        },
        SheetText::Value(i, j) => match s.sections.get(i)?.items.get(j)? {
            Item::Line(l) if l.label.is_empty() => (l.value.clone(), Some(t::tone_color(l.tone))),
            Item::Line(l) => (l.value.clone(), Some(t::tone_color(l.tone))),
            Item::Link(l) => (l.value.clone(), None),
            Item::Bar { value, .. } => (value.clone(), None),
            Item::Jump { value, .. } => (value.clone(), None),
        },
    })
}

pub(super) fn bar_of(s: &Sheet, b: SheetBar) -> Option<f32> {
    match b {
        SheetBar::Trip => s.trip.as_ref().map(|t| t.progress),
        SheetBar::Item(i, j) => match s.sections.get(i)?.items.get(j)? {
            Item::Bar { share, .. } => Some(*share),
            _ => None,
        },
    }
}

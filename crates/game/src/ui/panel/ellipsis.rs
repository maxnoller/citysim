//! Which of the side panel's texts are cut with "…" by their measured width (`widgets::Ellipsis`).

use super::*;

/// Give one-line sheet texts an [`Ellipsis`].
pub(super) fn add_ellipsis(mut commands: Commands, added: Query<(Entity, &SheetText, &TextLayout), Added<SheetText>>) {
    for (e, tag, layout) in &added {
        let measured = matches!(
            tag,
            SheetText::Title | SheetText::Headline | SheetText::Section(_) | SheetText::Value(..)
        );
        if measured && layout.linebreak == bevy::text::LineBreak::NoWrap {
            commands.entity(e).insert(Ellipsis::default());
        }
    }
}

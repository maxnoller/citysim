//! One-line texts cut with "…" by their measured width.

use super::*;

/// A one-line text cut with "…" to the width its node gets (measured from
/// the laid-out text, so it does not depend on the font or the letters).
/// `full` is the whole text; the shown `Text` may be shorter.
#[derive(Component, Debug, Default)]
pub struct Ellipsis {
    pub full: String,
}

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

/// Cut texts wider than their node: estimate from the measured widths,
/// then a letter at a time until it fits (each step is measured on the
/// next layout).
pub fn fit_ellipsis(mut texts: Query<(&mut Text, &Ellipsis, &ComputedNode, &bevy::text::TextLayoutInfo)>) {
    for (mut text, e, node, info) in &mut texts {
        let avail = node.size.x - node.padding.min_inset.x - node.padding.max_inset.x;
        if avail <= 1.0 || info.size.x <= avail + 0.5 || e.full.is_empty() {
            continue;
        }
        let shown: Vec<char> = text.0.trim_end_matches('\u{2026}').chars().collect();
        if shown.len() <= 1 {
            continue;
        }
        let guess = (shown.len() as f32 * avail / info.size.x).floor() as usize;
        let keep = guess.min(shown.len() - 1).max(1);
        let cut: String = shown[..keep].iter().collect();
        text.0 = format!("{}\u{2026}", cut.trim_end());
    }
}

//! Where the window sits: beside the performance panel when there is room, its keys, the area it covers.

use super::*;

/// Tab / Shift+Tab: the next / previous page.
pub(super) fn window_keys(keys: Res<ButtonInput<KeyCode>>, mut ui: ResMut<UiState>) {
    if ui.menu_open {
        return;
    }
    if let Some(p) = ui.window
        && keys.just_pressed(KeyCode::Tab)
    {
        let back = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        ui.window = Some(p.next(if back { -1 } else { 1 }));
    }
}

/// Room the window needs beside the full performance panel (logical px).
pub(super) const BESIDE_PERF_W: f32 = 880.0;

/// The window's right edge (logical px): left of the side panel while it
/// is open, else the screen's.
pub(super) fn right_edge(panel: &crate::ui::panel::PanelArea, screen: Vec2) -> f32 {
    match panel.0 {
        Some(r) => r.min.x - 14.0,
        None => screen.x - SIDE,
    }
}

/// The performance panel's form on screen: the player's choice, except the
/// full panel steps down to its small strip while the city window is open
/// and there is no room for both side by side (the window then sits below
/// the strip); it comes back full when the window closes. Whatever else
/// sets `UiState::perf` (F3, the panel's buttons, the settings, the
/// environment) sets the choice.
pub(super) fn perf_room(
    mut ui: ResMut<UiState>,
    ui_scale: Res<UiScale>,
    panel: Res<crate::ui::panel::PanelArea>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut written: Local<Option<crate::shared::PerfDetail>>,
) {
    use crate::shared::PerfDetail;
    if *written != Some(ui.perf) && ui.perf_choice != ui.perf {
        ui.perf_choice = ui.perf;
    }
    let Ok(win) = window.single() else { return };
    let screen = Vec2::new(win.width(), win.height()) / ui_scale.0.max(0.01);
    let room = right_edge(&panel, screen) - (crate::ui::perf::FULL_W + 14.0) >= BESIDE_PERF_W;
    let crowded = ui.window.is_some() && !ui.menu_open && !room;
    let shown = if ui.perf_choice == PerfDetail::Full && crowded {
        PerfDetail::Small
    } else {
        ui.perf_choice
    };
    if ui.perf != shown {
        ui.perf = shown;
    }
    *written = Some(shown);
}

/// Size and place the window, slide it in and out, show its page.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn place_window(
    time: Res<Time<Real>>,
    ui: Res<UiState>,
    ui_scale: Res<UiScale>,
    panel: Res<crate::ui::panel::PanelArea>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut root: Query<(&mut CityWindow, &mut Node, &mut UiTransform, &mut Visibility)>,
    mut pages: Query<(&PageBody, &mut Node), Without<CityWindow>>,
    mut scroll: Query<&mut ScrollPosition, With<PageScroll>>,
    perf_full: Query<(&crate::ui::perf::FullRoot, &ComputedNode)>,
) {
    let Ok((mut w, mut node, mut tf, mut vis)) = root.single_mut() else {
        return;
    };
    let want = ui.window.filter(|_| !ui.menu_open);
    if want.is_some() && want != w.shown && (w.t <= 0.001 || w.shown.is_some()) {
        w.shown = want;
        for (p, mut n) in &mut pages {
            let d = if Some(p.0) == want {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != d {
                n.display = d;
            }
        }
        if let Ok(mut s) = scroll.single_mut() {
            s.0 = Vec2::ZERO;
        }
    }
    let target = if want.is_some() { 1.0 } else { 0.0 };
    let tau = if target > w.t { 0.06 } else { 0.035 };
    w.t += (target - w.t) * approach(time.delta_secs(), tau);
    if (target - w.t).abs() < 0.003 {
        w.t = target;
    }
    if w.t == 0.0 {
        w.shown = None;
    }
    vis.set_if_neq(if w.t > 0.0 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    let e = 1.0 - (1.0 - w.t).powi(2);
    let y = Val2::px(0.0, (1.0 - e) * 18.0);
    if tf.translation != y {
        tf.translation = y;
    }
    // Size: as large as the room between the top edge and the bar, left of
    // the side panel while it is open, centred when there is room.
    let Ok(win) = window.single() else { return };
    let screen = Vec2::new(win.width(), win.height()) / ui_scale.0.max(0.01);
    let right_edge = right_edge(&panel, screen);
    // Beside the full performance panel (docked left) when there is room
    // for a useful window, else over it; below the small one.
    let mut left_edge = SIDE;
    let mut top_edge = TOP;
    match ui.perf {
        crate::shared::PerfDetail::Full => {
            let w = perf_full
                .single()
                .map(|(r, c)| c.size.x * c.inverse_scale_factor * r.fit)
                .unwrap_or(crate::ui::perf::FULL_W);
            if right_edge - (w + 14.0) >= BESIDE_PERF_W {
                left_edge = w + 14.0;
            }
        }
        crate::shared::PerfDetail::Small => {
            top_edge = top_edge.max(crate::ui::perf::TOP + crate::ui::perf::SMALL_H + 8.0);
        }
        crate::shared::PerfDetail::Off => {}
    }
    let avail_w = (right_edge - left_edge).max(400.0);
    let width = avail_w.min(MAX_W);
    let left = (screen.x * 0.5 - width * 0.5).clamp(left_edge, (right_edge - width).max(left_edge));
    let avail_h = (screen.y - top_edge - BOTTOM).max(300.0);
    let height = avail_h.min(MAX_H);
    let top = top_edge + (avail_h - height) * 0.5;
    let (l, tp, wd, ht) = (px(left.round()), px(top.round()), px(width.round()), px(height.round()));
    if node.left != l || node.top != tp || node.width != wd || node.height != ht {
        node.left = l;
        node.top = tp;
        node.width = wd;
        node.height = ht;
    }
}

/// Record where the window's plate is (logical px), while it is up.
pub(super) fn window_area(
    roots: Query<(&CityWindow, &InheritedVisibility)>,
    plate: Query<(&ComputedNode, &UiGlobalTransform), With<WindowPlate>>,
    mut area: ResMut<WindowArea>,
) {
    let open = roots.iter().any(|(r, v)| v.get() && r.t > 0.05);
    let got = plate.single().ok().filter(|_| open);
    let new = WindowArea {
        logical: got.map(|(n, tf)| {
            let inv = n.inverse_scale_factor;
            Rect::from_center_size(tf.translation * inv, n.size * inv)
        }),
        physical: got.map(|(n, tf)| Rect::from_center_size(tf.translation, n.size)),
    };
    area.set_if_neq(new);
}

/// Pages laid out once while hidden, a page two frames (`warm_pages`).
#[derive(Default)]
pub(super) struct Warm {
    frame: usize,
    done: bool,
    /// Texts given the sample this frame, with what they said.
    sampled: Vec<(Entity, String)>,
}

/// Every character the window's figures and live words use: drawn once into the glyph atlas at each text's size.
const GLYPH_SAMPLE: &str = "0123456789 $,.:%+-\u{2212}\u{2013}\u{2014}\u{00b7}\u{2026}/()x&' \
    ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz";

/// A page's first layout took a 10-20 ms frame the first time it opened (#33), almost all of it its figures' glyphs
/// drawn into the atlas at sizes nothing else uses; opening it again costs nothing. So each page is laid out once
/// at start-up, behind the loading card, in the hidden window: for one frame its empty figures carry a sample of
/// every character, for the next they are empty again, then the next page.
#[allow(clippy::type_complexity)]
pub(super) fn warm_pages(
    ui: Res<UiState>,
    fonts: Res<UiFonts>,
    assets: Res<AssetServer>,
    mut warm: Local<Warm>,
    mut pages: Query<(Entity, &PageBody, &mut Node)>,
    children: Query<&Children>,
    mut texts: Query<&mut Text>,
) {
    if warm.done {
        return;
    }
    // Put back what the sample replaced.
    for (e, was) in std::mem::take(&mut warm.sampled) {
        if let Ok(mut t) = texts.get_mut(e) {
            t.0 = was;
        }
    }
    // Once the window is asked for, `place_window` owns the pages.
    if ui.window.is_some() {
        warm.done = true;
        return;
    }
    if !fonts.loaded(&assets) {
        return;
    }
    let showing = CityPage::ALL.get(warm.frame / 2).copied();
    for (page, p, mut n) in &mut pages {
        let d = if Some(p.0) == showing {
            Display::Flex
        } else {
            Display::None
        };
        if n.display != d {
            n.display = d;
        }
        if Some(p.0) == showing && warm.frame.is_multiple_of(2) {
            for e in children.iter_descendants(page) {
                if let Ok(mut t) = texts.get_mut(e)
                    && (t.0.is_empty() || t.0 == "\u{2014}")
                {
                    let was = std::mem::replace(&mut t.0, GLYPH_SAMPLE.to_string());
                    warm.sampled.push((e, was));
                }
            }
        }
    }
    warm.frame += 1;
    warm.done = showing.is_none();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glyph_sample_holds_every_character_of_the_figures() {
        let mut figures = vec![
            format::group(1_234_567),
            format::money(-98_765),
            format::money(1_234),
            format::signed_money(-4_321),
            format::signed_money(56),
            format::percent(0.125),
            crate::ui::readout::metres(1_234.0),
            crate::ui::readout::metres(56.0),
            "08:30 · Thu · day 4 · 3 h · 12 min (2/3) x".to_string(),
        ];
        figures.extend(CityPage::ALL.iter().map(|p| p.title().to_string()));
        for f in figures {
            for c in f.chars() {
                assert!(GLYPH_SAMPLE.contains(c), "{c:?} of {f:?} is not in the warm-up sample");
            }
        }
    }
}

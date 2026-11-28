//! Keyboard focus (F6) through the city window, the open drawer and the side panel: which plate holds it, moving it
//! with the arrows, Enter and Esc.

use super::*;

/// The control that has the keyboard focus.
#[derive(Default)]
pub(super) struct TrayFocus(Option<Entity>);

/// The plates the keyboard can work in, in F6 order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusArea {
    Window,
    Drawer,
    Panel,
}

impl FocusArea {
    pub(super) const ALL: [FocusArea; 3] = [FocusArea::Window, FocusArea::Drawer, FocusArea::Panel];
}

pub(super) type FocusButtons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static UiButton,
        &'static ComputedNode,
        &'static bevy::ui::UiGlobalTransform,
        &'static InheritedVisibility,
        Has<Disabled>,
        Has<Focused>,
    ),
>;

/// The plate entities of the three areas.
pub(super) type FocusPlates<'w, 's> = (
    Query<'w, 's, Entity, With<crate::ui::city::WindowPlate>>,
    Query<'w, 's, Entity, With<TrayPlate>>,
    Query<'w, 's, Entity, With<crate::ui::panel::PanelPlate>>,
);

/// Is `e` inside `root` (or `root` itself)? Also returns the nearest
/// scrolling node on the way up, if any (every node has a
/// `ScrollPosition`; the ones that scroll have `Overflow` scroll).
pub(super) fn inside(
    e: Entity,
    root: Entity,
    parents: &Query<&ChildOf>,
    nodes: &Query<&Node>,
) -> (bool, Option<Entity>) {
    let mut cur = e;
    let mut scroll = None;
    for _ in 0..64 {
        if cur == root {
            return (true, scroll);
        }
        if scroll.is_none() && cur != e && nodes.get(cur).is_ok_and(|n| n.overflow.y == OverflowAxis::Scroll) {
            scroll = Some(cur);
        }
        match parents.get(cur) {
            Ok(p) => cur = p.parent(),
            Err(_) => return (false, None),
        }
    }
    (false, None)
}

/// Keyboard focus in the city window, the open drawer or the side panel
/// (see the module notes).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn tray_keys(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut ui: ResMut<UiState>,
    root: Query<&TrayRoot>,
    plates: FocusPlates,
    buttons: FocusButtons,
    (parents, scrollers): (Query<&ChildOf>, Query<&Node>),
    mut scroll: Query<(&mut ScrollPosition, &ComputedNode, &bevy::ui::UiGlobalTransform)>,
    mut focus: Local<TrayFocus>,
    (time, mut waited): (Res<Time<Real>>, Local<(Option<FocusArea>, f32)>),
    mut out: MessageWriter<UiAction>,
    (window_area, panel_area): (Res<crate::ui::city::WindowArea>, Res<crate::ui::panel::PanelArea>),
) {
    let open = |a: FocusArea| match a {
        FocusArea::Window => ui.window.is_some() && window_area.physical.is_some(),
        FocusArea::Drawer => root.single().is_ok_and(|r| r.t > 0.9 && r.shown.is_some()),
        FocusArea::Panel => panel_area.0.is_some(),
    };
    let areas: Vec<FocusArea> = FocusArea::ALL.into_iter().filter(|a| open(*a)).collect();
    // Focus asked for a plate still sliding in (a capture sets it with the
    // selection) is kept for a moment.
    let opening = ui.focus.filter(|a| !areas.contains(a));
    match (opening, &mut *waited) {
        (Some(a), w) if w.0 == Some(a) => w.1 += time.delta_secs(),
        (Some(a), w) => *w = (Some(a), 0.0),
        (None, w) => *w = (None, 0.0),
    }
    let mut area = ui
        .focus
        .filter(|a| areas.contains(a) || waited.0 == Some(*a) && waited.1 < 1.0);
    if keys.just_pressed(KeyCode::F6) && !ui.menu_open {
        // Through what is open, then out (Shift: the other way).
        let back = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let mut order: Vec<Option<FocusArea>> = areas.iter().copied().map(Some).collect();
        order.insert(0, None);
        let i = order.iter().position(|a| *a == area).unwrap_or(0) as i32;
        let n = order.len() as i32;
        area = order[(i + if back { -1 } else { 1 }).rem_euclid(n) as usize];
        if area != ui.focus {
            focus.0 = None;
        }
    }
    if ui.menu_open || keys.just_pressed(KeyCode::Escape) {
        area = None;
    }
    if ui.focus != area {
        ui.focus = area;
    }
    if ui.tray_focus != area.is_some() {
        ui.tray_focus = area.is_some();
    }
    let plate = match area {
        Some(FocusArea::Window) => plates.0.single().ok(),
        Some(FocusArea::Drawer) => plates.1.single().ok(),
        Some(FocusArea::Panel) => plates.2.single().ok(),
        None => None,
    };
    // Its controls: visible buttons inside the plate (physical px), with
    // the scrolling node each sits in.
    let controls: Vec<(Entity, Vec2, UiAction, Option<Entity>, Vec2)> = match plate {
        Some(plate) => buttons
            .iter()
            .filter(|b| b.4.get() && !b.5 && b.1.kind != ButtonKind::Slot && b.2.size.x > 1.0)
            .filter_map(|b| {
                let (yes, sc) = inside(b.0, plate, &parents, &scrollers);
                yes.then_some((b.0, b.3.translation, b.1.action, sc, b.2.size))
            })
            .collect(),
        None => Vec::new(),
    };
    if controls.is_empty() {
        focus.0 = None;
    } else {
        let cur = focus.0.and_then(|e| controls.iter().find(|c| c.0 == e));
        let dir = [
            (KeyCode::ArrowRight, Vec2::X),
            (KeyCode::ArrowLeft, -Vec2::X),
            (KeyCode::ArrowDown, Vec2::Y),
            (KeyCode::ArrowUp, -Vec2::Y),
        ]
        .into_iter()
        .find(|(k, _)| keys.just_pressed(*k))
        .map(|(_, d)| d);
        let mut moved = false;
        match (cur, dir) {
            // First focus: the top-left control in view.
            (None, _) => {
                let in_view = |c: &&(Entity, Vec2, UiAction, Option<Entity>, Vec2)| {
                    c.3.and_then(|s| scroll.get(s).ok())
                        .is_none_or(|(_, n, tf)| Rect::from_center_size(tf.translation, n.size).contains(c.1))
                };
                focus.0 = controls
                    .iter()
                    .filter(in_view)
                    .min_by(|a, b| (a.1.x + a.1.y * 4.0).total_cmp(&(b.1.x + b.1.y * 4.0)))
                    .or_else(|| controls.first())
                    .map(|c| c.0);
            }
            (Some(&(_, at, ..)), Some(d)) => {
                // Nearest control ahead, preferring ones straight ahead.
                let next = controls
                    .iter()
                    .filter_map(|c| {
                        let off = c.1 - at;
                        let along = off.dot(d);
                        (along > 2.0).then(|| (along + (off - d * along).length() * 3.0, c.0))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, e)) = next {
                    focus.0 = Some(e);
                    moved = true;
                }
            }
            (Some(&(_, _, action, ..)), None) => {
                if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
                    out.write(action);
                }
            }
        }
        // Keep the focused control in view of its scrolling page.
        if moved
            && let Some(&(_, at, _, Some(sc), size)) = focus.0.and_then(|e| controls.iter().find(|c| c.0 == e))
            && let Ok((mut pos, n, tf)) = scroll.get_mut(sc)
        {
            let view = Rect::from_center_size(tf.translation, n.size);
            let margin = 24.0 / n.inverse_scale_factor.max(1e-3);
            let (top, bottom) = (at.y - size.y * 0.5 - margin, at.y + size.y * 0.5 + margin);
            let shift = if top < view.min.y {
                top - view.min.y
            } else if bottom > view.max.y {
                bottom - view.max.y
            } else {
                0.0
            };
            if shift != 0.0 {
                // ScrollPosition is in logical px.
                pos.0.y = (pos.0.y + shift * n.inverse_scale_factor).max(0.0);
            }
        }
    }
    for (e, .., focused) in &buttons {
        let want = area.is_some() && focus.0 == Some(e);
        if want && !focused {
            commands.entity(e).insert(Focused);
        } else if !want && focused && !ui.menu_open {
            commands.entity(e).remove::<Focused>();
        }
    }
}

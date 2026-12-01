//! Drawing a sheet into the panel's nodes when it changes.

use super::*;

#[derive(Default)]
pub(super) struct Shown {
    pub(super) panel: Option<SheetShape>,
    pub(super) city: Option<SheetShape>,
    /// The page the city sheet was drawn for (another page's sheet goes into its own body).
    pub(super) city_page: Option<CityPage>,
    pub(super) age: f32,
}

pub(super) type TextQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static SheetText,
        &'static Of,
        &'static mut Text,
        &'static mut TextColor,
        Option<&'static mut Ellipsis>,
    ),
>;

pub(super) type BarQuery<'w, 's> =
    Query<'w, 's, (&'static SheetBar, &'static Of, &'static mut Node), Without<TripMark>>;

/// Rebuild a sheet's widgets when its shape changed; otherwise update its
/// texts and bars in place (a few times a second).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn draw_sheets(
    mut commands: Commands,
    time: Res<Time<Real>>,
    fonts: Res<UiFonts>,
    sim: Res<SimWorld>,
    ui: Res<UiState>,
    (view, folds): (Res<PeopleView>, Res<Folds>),
    hl: Res<WorldHighlight>,
    mut routes: ResMut<crate::ui::route::TripCache>,
    mut roots: Query<&mut PanelRoot>,
    bodies: Query<(Entity, &Body)>,
    (city_body, civic, refuse, schools): (
        Query<(Entity, &crate::ui::city::CitySheetBody)>,
        Res<crate::ui::civic::CivicFigures>,
        Res<crate::ui::waste::WasteFigures>,
        Res<crate::ui::education::EducationFigures>,
    ),
    mut texts: TextQuery,
    mut bars: BarQuery,
    mut marks: Query<(&Of, &mut Node), With<TripMark>>,
    mut pips: Query<(&Pip, &Of, &mut BackgroundColor)>,
    mut shown: Local<Shown>,
) {
    routes.on_world(sim.generation);
    shown.age += time.delta_secs();
    if shown.age < 0.25 && !view.is_changed() && !ui.is_changed() && !hl.is_changed() && !folds.is_changed() {
        return;
    }
    shown.age = 0.0;
    let w = &sim.world;
    let panel = panel_sheet(w, &view, &hl, &mut routes).filter(|_| !ui.menu_open);
    let city = match ui.window.filter(|_| !ui.menu_open) {
        Some(CityPage::People) => Some(people::city_sheet(w)),
        Some(CityPage::Safety) => civic.view.as_ref().map(people::safety_sheet),
        Some(CityPage::Waste) => refuse.view.as_ref().map(|v| people::waste_sheet(w, v)),
        Some(CityPage::Education) => schools
            .view
            .as_ref()
            .map(|v| people::education_sheet(w, v, schools.lack.as_ref())),
        _ => None,
    };
    let city_page = ui.window.filter(|p| {
        matches!(
            p,
            CityPage::People | CityPage::Safety | CityPage::Waste | CityPage::Education
        )
    });
    if city_page != shown.city_page {
        // Another page: its body is drawn afresh.
        shown.city = None;
        shown.city_page = city_page;
    }
    if let Ok(mut r) = roots.single_mut() {
        r.open = panel.is_some();
    }
    let fonts = fonts.into_inner();
    let setting = match (&panel, &hl.selected) {
        (Some(s), Some(WorldTarget::Junction { node, .. })) if s.kind == SheetKind::Junction => {
            junction::junction(w, *node).map(|j| j.setting)
        }
        _ => None,
    };
    let can_follow = matches!(view.current(), Some(Target::Person(_) | Target::Vehicle(_)));
    let controls = (view.stack.len() > 1, ui.following, can_follow, setting);
    for (root, sheet) in [(Root::Panel, &panel), (Root::City, &city)] {
        let shape = sheet.as_ref().map(|s| SheetShape {
            compact: root == Root::City && ui.compact,
            ..shape_of(s, controls, &folds)
        });
        let old = match root {
            Root::Panel => &mut shown.panel,
            Root::City => &mut shown.city,
        };
        // A closing panel keeps its content while it slides out.
        if shape.is_none() && root == Root::Panel {
            continue;
        }
        if shape != *old {
            let target = match root {
                Root::Panel => bodies.iter().find(|b| b.1.0 == Root::Panel).map(|b| b.0),
                Root::City => city_body.iter().find(|b| Some(b.1.0) == city_page).map(|b| b.0),
            };
            if let Some(body) = target {
                commands.entity(body).despawn_children();
                if let Some(s) = sheet {
                    commands.entity(body).with_children(|p| match root {
                        Root::Panel => spawn_panel_sheet(p, fonts, s, controls, &folds),
                        Root::City => spawn_city_sheet(p, fonts, s, ui.compact, city_page),
                    });
                }
            }
            *old = shape;
            // Fill the new widgets' texts on the next frame (they exist then).
            shown.age = f32::INFINITY;
            continue;
        }
        let Some(s) = sheet else { continue };
        for (tag, of, mut text, mut color, ellipsis) in &mut texts {
            if of.0 != root {
                continue;
            }
            if let Some((v, c)) = text_of(s, *tag) {
                match ellipsis {
                    // Measured texts: start again from the whole text when
                    // it changes (`fit_ellipsis` cuts it to fit).
                    Some(mut e) => e.set(&mut text, &v),
                    None => {
                        if text.0 != v {
                            text.0 = v;
                        }
                    }
                }
                if let Some(c) = c {
                    color.set_if_neq(TextColor(c));
                }
            }
        }
        for (tag, of, mut node) in &mut bars {
            if of.0 != root {
                continue;
            }
            if let Some(share) = bar_of(s, *tag) {
                let wv = percent((share.clamp(0.0, 1.0) * 100.0).max(1.5));
                if node.width != wv {
                    node.width = wv;
                }
            }
        }
        if let Some(trip) = &s.trip {
            for (of, mut n) in &mut marks {
                if of.0 == root {
                    let l = percent(trip.progress.clamp(0.0, 1.0) * 100.0);
                    if n.left != l {
                        n.left = l;
                    }
                }
            }
        }
        if let Some(m) = s.mood {
            for (p, of, mut bg) in &mut pips {
                if of.0 == root {
                    bg.set_if_neq(BackgroundColor(pip_color(m, p.0)));
                }
            }
        }
    }
}

pub(super) fn pip_color(mood: f32, i: usize) -> Color {
    if (i as f32) < (mood * 10.0).round() {
        t::mood_color(mood)
    } else {
        t::LINE
    }
}

pub(super) fn action_of(t: Target) -> UiAction {
    match t {
        Target::Person(c) => UiAction::Person(c),
        Target::Place(b) => UiAction::Place(b),
        Target::Vehicle(v) => UiAction::Vehicle(v),
        Target::Funding(b, step) => UiAction::Funding(b, step),
        Target::Line(l) => UiAction::Line(l),
        Target::Stop(s) => UiAction::Stop(s),
        Target::LineSet(l, k, d) => UiAction::LineSet(l, k, d),
        Target::LineEdit(l) => UiAction::LineEdit(l),
        Target::LineRemove(l) => UiAction::LineRemove(l),
        Target::StopBay(s) => UiAction::StopBay(s),
    }
}

pub(super) fn kind_icon(k: SheetKind) -> char {
    match k {
        SheetKind::Person | SheetKind::City => icon::USER,
        SheetKind::Home => icon::HOUSE,
        SheetKind::Workplace => icon::BRIEFCASE,
        SheetKind::Vehicle => icon::CAR,
        SheetKind::Road => icon::ROAD,
        SheetKind::Junction => icon::WAYPOINTS,
        SheetKind::Line | SheetKind::Bus => icon::BUS,
        SheetKind::Stop => icon::SIGNPOST,
        SheetKind::Facility(f) => icon::facility(f),
        SheetKind::ServiceVehicle(s) => icon::service_vehicle(s),
    }
}

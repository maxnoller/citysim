//! The panel's input: what is selected, links and actions, following, and the sheet for the selection.

use super::*;

pub(super) fn target_of(t: &WorldTarget) -> Option<Target> {
    match t {
        WorldTarget::Building(b) => Some(Target::Place(*b)),
        WorldTarget::Vehicle(v) => Some(Target::Vehicle(*v)),
        WorldTarget::Walker(c) => Some(Target::Person(*c)),
        WorldTarget::Stop(s) => Some(Target::Stop(*s)),
        WorldTarget::Line(l) => Some(Target::Line(*l)),
        _ => None,
    }
}

/// Clicks on links, panel buttons and the map.
#[allow(clippy::too_many_arguments)]
pub(super) fn people_input(
    keys: Res<ButtonInput<KeyCode>>,
    tool: Res<ActiveTool>,
    mut actions: MessageReader<UiAction>,
    mut view: ResMut<PeopleView>,
    mut ui: ResMut<UiState>,
    mut highlight: ResMut<WorldHighlight>,
    mouse: Res<ButtonInput<MouseButton>>,
    over_ui: Res<crate::shared::PointerOverUi>,
    sim: Res<SimWorld>,
    mut cmds: MessageWriter<SimCommand>,
    mut toasts: MessageWriter<Toast>,
    mut folds: ResMut<Folds>,
) {
    for a in actions.read() {
        match *a {
            UiAction::Person(c) => view.open(Target::Person(c)),
            UiAction::Place(b) => view.open(Target::Place(b)),
            UiAction::ShowPlace(b) => {
                ui.following = false;
                view.open(Target::Place(b));
            }
            UiAction::Vehicle(v) => view.open(Target::Vehicle(v)),
            UiAction::Line(l) => view.open(Target::Line(l)),
            UiAction::Stop(s) => view.open(Target::Stop(s)),
            UiAction::Follow => ui.following = !ui.following && view.current().is_some(),
            UiAction::StopFollow => ui.following = false,
            UiAction::PeopleBack => {
                view.stack.pop();
                if view.stack.is_empty() {
                    ui.following = false;
                }
            }
            UiAction::ClosePeople => {
                view.stack.clear();
                ui.following = false;
                highlight.selected = None;
            }
            UiAction::Fold(k) => {
                let open = folds.open(k);
                folds.0.insert(k, !open);
            }
            UiAction::SetJunction(s) => {
                if let Some(WorldTarget::Junction { node, .. }) = highlight.selected {
                    let cmd = Command::SetNodeControl { node, control: s };
                    if sim.world.preview(&cmd).is_ok() {
                        // A roundabout becomes an ordinary junction again.
                        if citysim_sim::roundabout::roundabout(&sim.world, node).is_some() {
                            cmds.write(SimCommand(Command::SetRoundabout { node, size: None }));
                        }
                        cmds.write(SimCommand(cmd));
                    } else {
                        toasts.write(Toast::new(ToastKind::Error, "This junction can't be changed"));
                    }
                }
            }
            _ => {}
        }
    }
    // F follows whoever the panel shows.
    if keys.just_pressed(KeyCode::KeyF) && !ui.menu_open && view.current().is_some() {
        ui.following = !ui.following;
    }
    // A camera pan key stops following.
    if ui.following
        && keys.any_just_pressed([
            KeyCode::KeyW,
            KeyCode::KeyA,
            KeyCode::KeyS,
            KeyCode::KeyD,
            KeyCode::ArrowUp,
            KeyCode::ArrowDown,
            KeyCode::ArrowLeft,
            KeyCode::ArrowRight,
        ])
    {
        ui.following = false;
    }
    // A click with Inspect (the tools pinned what it hit this frame): a
    // building or car opens its people; a road or junction shows itself;
    // empty ground closes the panel (unless following).
    if mouse.just_pressed(MouseButton::Left) && !over_ui.0 && *tool == ActiveTool::Inspect {
        match highlight.selected.as_ref() {
            Some(sel) => match target_of(sel) {
                Some(t) => view.open(t),
                None => {
                    view.stack.clear();
                    ui.following = false;
                }
            },
            None if !ui.following => view.stack.clear(),
            None => {}
        }
    }
    if view.stack.is_empty() {
        ui.following = false;
    }
}

/// The car on the map a person is in, if any.
pub(super) fn person_car(w: &citysim_sim::World, c: citysim_sim::CitizenId) -> Option<citysim_sim::VehicleId> {
    citysim_sim::inspect::citizen(w, c)?
        .trip?
        .vehicle
        .filter(|car| w.vehicles.contains_key(*car))
}

/// Keep the camera on whoever is followed, and highlight where they are.
pub(super) fn follow(
    sim: Res<SimWorld>,
    mut ui: ResMut<UiState>,
    mut view: ResMut<PeopleView>,
    mut cam: ResMut<CameraFollow>,
    mut highlight: ResMut<WorldHighlight>,
    mut routes: ResMut<crate::ui::route::TripCache>,
    mut owner_of: Local<Option<(citysim_sim::VehicleId, citysim_sim::CitizenId)>>,
) {
    routes.on_world(sim.generation);
    // A new world (a load, a new game): what was shown belonged to the one before, whose ids mean other things here.
    if view.generation != sim.generation {
        view.generation = sim.generation;
        view.stack.clear();
        *owner_of = None;
        highlight.selected = None;
        if ui.following {
            ui.following = false;
        }
    }
    let w = &sim.world;
    // Who the car shown belongs to (its trip goes when it arrives).
    if let Some(Target::Vehicle(v)) = view.current()
        && let Some(o) = w.traffic.trips.get(v).and_then(|t| t.owner)
    {
        *owner_of = Some((v, o));
    }
    // A car that arrived: carry on with its owner.
    if let Some(Target::Vehicle(v)) = view.current()
        && !w.vehicles.contains_key(v)
    {
        let owner = w
            .traffic
            .trips
            .get(v)
            .and_then(|t| t.owner)
            .or(owner_of.filter(|(car, _)| *car == v).map(|(_, o)| o))
            .filter(|o| w.citizens.contains_key(*o));
        view.stack.pop();
        if let Some(o) = owner {
            view.open(Target::Person(o));
        }
    }
    let (at, on) = match view.current() {
        Some(Target::Person(c)) => match person_car(w, c) {
            // In a car on the map: the car.
            Some(car) => (
                w.vehicles.get(car).map(|v| citysim_sim::drive::vehicle_pose(w, v).0),
                FollowOn::Vehicle(car),
            ),
            // On foot on the map: gfx follows the drawn figure.
            None if citysim_sim::walk::walker_of(w, c).is_some() => {
                (people::person_position(w, c), FollowOn::Walker(c))
            }
            // Under way off the map: where they should be by now (gfx
            // follows the marker), else where they are.
            None => match routes.person(w, c).and_then(|t| t.at) {
                Some(at) => (Some(at), FollowOn::Traveller),
                None => (people::person_position(w, c), FollowOn::Point),
            },
        },
        Some(Target::Place(b) | Target::Funding(b, _)) => (w.buildings.get(b).map(|b| b.center()), FollowOn::Point),
        Some(Target::Vehicle(v)) => (
            w.vehicles.get(v).map(|veh| citysim_sim::drive::vehicle_pose(w, veh).0),
            FollowOn::Vehicle(v),
        ),
        Some(t) => (super::leader::transit_point(w, t), FollowOn::Point),
        None => (None, FollowOn::Point),
    };
    let focus = at.filter(|_| ui.following);
    cam.set_if_neq(CameraFollow {
        focus,
        on: if focus.is_some() { on } else { FollowOn::Point },
    });
    // Where a person is shows in the world (their car or building).
    if let Some(Target::Person(c)) = view.current()
        && let Some(v) = citysim_sim::inspect::citizen(w, c)
    {
        let car = v.trip.and_then(|t| t.vehicle).filter(|c| w.vehicles.contains_key(*c));
        let walking = citysim_sim::walk::walker_of(w, c).is_some();
        let sel = match (car, v.trip, v.inside) {
            (Some(car), _, _) => Some(WorldTarget::Vehicle(car)),
            // On foot on the map: the figure.
            (None, Some(_), _) if walking => Some(WorldTarget::Walker(c)),
            // On the way where the map draws nothing: the route's marker
            // shows where they should be (and the destination glows).
            (None, Some(_), _) => None,
            (None, None, Some(b)) => Some(WorldTarget::Building(b)),
            _ => None,
        };
        if highlight.selected != sel {
            highlight.selected = sel;
        }
    }
    // A car shown in the panel stays marked; a line's way and a stop show on the map.
    let sel = match view.current().map(Target::view) {
        Some(Target::Vehicle(v)) => Some(WorldTarget::Vehicle(v)),
        Some(Target::Line(l)) => Some(WorldTarget::Line(l)),
        Some(Target::Stop(s)) => Some(WorldTarget::Stop(s)),
        _ => None,
    };
    if sel.is_some() && highlight.selected != sel {
        highlight.selected = sel;
    }
}

/// The sheet the panel shows now: a person / place / car, else the
/// selected road or junction.
pub(super) fn panel_sheet(
    world: &citysim_sim::World,
    view: &PeopleView,
    hl: &WorldHighlight,
    routes: &mut crate::ui::route::TripCache,
) -> Option<Sheet> {
    if let Some(t) = view.current() {
        return match t {
            Target::Person(c) => people::person_sheet(world, c, routes),
            Target::Place(b) | Target::Funding(b, _) => people::place_sheet(world, b),
            Target::Vehicle(v) => people::bus_sheet(world, v).or_else(|| people::vehicle_sheet(world, v)),
            t => match t.view() {
                Target::Line(l) => people::line_sheet(world, l),
                Target::Stop(s) => people::stop_sheet(world, s),
                _ => None,
            },
        };
    }
    let target = hl.selected.as_ref()?;
    if !matches!(target, WorldTarget::Road(_) | WorldTarget::Junction { .. }) {
        return None;
    }
    let card = crate::ui::context::inspect_card(world, target)?;
    let mut s = Sheet {
        kind: if matches!(target, WorldTarget::Junction { .. }) {
            SheetKind::Junction
        } else {
            SheetKind::Road
        },
        ..Default::default()
    };
    s.title = card.title.clone();
    s.headline = card.headline.clone();
    s.subtitle = card.hint.clone();
    let mut sec = people::Section::new("");
    for r in &card.rows {
        sec.line(r.label.clone(), r.text(), r.tone);
    }
    if let Some((f, _)) = card.bar {
        sec.bar("Load", format!("{}%", (f * 100.0).round() as i64), f);
    }
    s.sections.push(sec);
    Some(s)
}

//! The leader line from the panel to the selected car or person as drawn this frame.

use super::*;

pub(super) fn spawn_leader(mut commands: Commands) {
    commands.spawn((
        Name::new("Leader line"),
        layout(Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: px(0),
            height: px(2),
            ..default()
        }),
        BackgroundColor(t::TEXT),
        Outline {
            width: px(1),
            offset: px(0),
            color: t::alpha(Color::BLACK, 0.35),
        },
        UiTransform::default(),
        Leader::Line,
        GlobalZIndex(21),
        Visibility::Hidden,
    ));
    for (which, size) in [(Leader::Dot, 7.0), (Leader::Tip, 10.0)] {
        commands.spawn((
            Name::new(if which == Leader::Dot {
                "Leader dot"
            } else {
                "Leader tip"
            }),
            layout(Node {
                position_type: PositionType::Absolute,
                width: px(size),
                height: px(size),
                ..default()
            }),
            BackgroundColor(if which == Leader::Tip { t::ACCENT } else { t::TEXT }),
            UiTransform {
                rotation: Rot2::degrees(45.0),
                ..default()
            },
            which,
            GlobalZIndex(23),
            Visibility::Hidden,
        ));
    }
}

/// Record where the panel's plate is (the cursor readout keeps clear).
pub(super) fn panel_area(
    roots: Query<(&PanelRoot, &InheritedVisibility)>,
    plate: Query<(&ComputedNode, &bevy::ui::UiGlobalTransform), With<PanelPlate>>,
    mut area: ResMut<PanelArea>,
) {
    let open = roots.iter().any(|(r, v)| v.get() && r.t > 0.5);
    let rect = plate.single().ok().filter(|_| open).map(|(n, tf)| {
        let inv = n.inverse_scale_factor;
        Rect::from_center_size(tf.translation * inv, n.size * inv)
    });
    if area.0 != rect {
        area.0 = rect;
    }
}

/// A line from the selected car, person, building or road to the panel,
/// with a dot at the thing and an accent diamond at the panel.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn leader(
    area: Res<PanelArea>,
    view: Res<PeopleView>,
    hl: Res<WorldHighlight>,
    sim: Res<SimWorld>,
    route: Res<crate::shared::RouteView>,
    drawn: Res<DrawnPoses>,
    ui_scale: Res<UiScale>,
    cameras: Query<(&Camera, &Transform), With<WorldCamera>>,
    mut parts: Query<(&Leader, &mut Node, &mut UiTransform, &mut Visibility)>,
    mut held: Local<Option<Vec2>>,
) {
    let w = &sim.world;
    // A car where it is drawn this frame (the sim's point is its front, up
    // to a tick ahead), else where the sim has it.
    let car = |v: citysim_sim::VehicleId| {
        drawn
            .vehicle(v)
            .map(|d| d.pos)
            .or_else(|| w.vehicles.get(v).map(|veh| citysim_sim::drive::vehicle_pose(w, veh).0))
    };
    let at = match view.current() {
        Some(Target::Person(c)) => match person_car(w, c) {
            Some(v) => car(v),
            // On foot: their figure as drawn; under way off the map: to the
            // marker of where they should be.
            None => drawn
                .walker(c)
                .or(drawn.traveller)
                .or(route.traveller)
                .or_else(|| people::person_position(w, c)),
        },
        Some(Target::Place(b) | Target::Funding(b, _)) => w.buildings.get(b).map(|b| b.center()),
        Some(Target::Vehicle(v)) => car(v),
        Some(
            t @ (Target::Line(_)
            | Target::Stop(_)
            | Target::LineSet(..)
            | Target::LineEdit(_)
            | Target::LineRemove(_)
            | Target::StopBay(_)),
        ) => transit_point(w, t),
        None => match &hl.selected {
            Some(WorldTarget::Junction { pos, .. }) => Some(*pos),
            Some(WorldTarget::Road(s)) => s.points.get(s.points.len() / 2).copied(),
            _ => None,
        },
    };
    let scale = ui_scale.0.max(0.01);
    let ends = (|| {
        let rect = area.0?;
        let (cam, tf) = cameras.single().ok()?;
        // The camera has no parent: its transform of this frame (its global
        // transform is propagated later in the frame).
        let tf = GlobalTransform::from(*tf);
        let p = cam.world_to_viewport(&tf, crate::shared::sim_to_world(at?, 1.5)).ok()?;
        // On whole pixels, held while it moves less than 0.75 px (a followed car
        // stands still on screen give or take rounding noise: the dot must
        // not flicker between two pixels).
        let p = match *held {
            Some(h) if (p - h).abs().max_element() < 0.75 => h,
            _ => p.round(),
        };
        *held = Some(p);
        let p = p / scale;
        if p.x > rect.min.x - 30.0 || p.x < 0.0 || p.y < 0.0 {
            return None;
        }
        let q = Vec2::new(rect.min.x - 2.0, p.y.clamp(rect.min.y + 40.0, rect.max.y - 40.0));
        Some((p, q))
    })();
    for (which, mut node, mut tf, mut vis) in &mut parts {
        let Some((p, q)) = ends else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        vis.set_if_neq(Visibility::Inherited);
        match which {
            Leader::Line => {
                let d = q - p;
                let len = d.length();
                let mid = (p + q) * 0.5;
                node.left = px(mid.x - len * 0.5);
                node.top = px(mid.y - 1.0);
                node.width = px(len);
                tf.rotation = Rot2::radians(d.y.atan2(d.x));
            }
            Leader::Dot => {
                node.left = px(p.x - 3.5);
                node.top = px(p.y - 3.5);
            }
            Leader::Tip => {
                node.left = px(q.x - 5.0);
                node.top = px(q.y - 5.0);
            }
        }
    }
}

/// Where a line (its first stop) or a stop is.
pub(super) fn transit_point(w: &citysim_sim::World, t: Target) -> Option<[f32; 2]> {
    match t.view() {
        Target::Stop(s) => w.transit.stops.get(s).map(|x| x.pos),
        Target::Line(l) => w
            .transit
            .lines
            .get(l)
            .and_then(|x| x.stops().next())
            .and_then(|s| w.transit.stops.get(s))
            .map(|x| x.pos),
        _ => None,
    }
}

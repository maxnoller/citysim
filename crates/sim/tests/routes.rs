//! The route shown for a planned trip is the route its car then takes.

mod common;

use citysim_sim::*;

/// The car of the trip from `from` to `to` once it is on the road: (its
/// segment, direction, route).
fn depart(w: &mut World, from: Place, to: Place) -> (SegmentId, bool, Vec<SegmentId>) {
    traffic::debug_request_places(w, from, to);
    for _ in 0..1200 {
        w.step();
        if let Some((_, v)) = w
            .vehicles
            .iter()
            .find(|(id, _)| w.traffic.trips.get(*id).is_some_and(|t| t.from == from && t.to == to))
        {
            return (v.segment.unwrap(), v.forward, v.route.clone());
        }
    }
    panic!(
        "the car never set off ({} waiting, {} cars)",
        w.traffic.pending.len(),
        w.vehicles.len()
    );
}

#[test]
fn the_planned_route_is_the_route_the_car_takes_even_from_the_highway() {
    // A small grid of streets and avenues off the highway, empty of traffic.
    let mut w = common::world();
    for y in [110, 128, 146] {
        common::build(
            &mut w,
            (11, y),
            (70, y),
            if y == 128 { RoadKind::Avenue } else { RoadKind::Street },
        )
        .unwrap();
    }
    for x in [11, 30, 50, 70] {
        common::build(&mut w, (x, 110), (x, 146), RoadKind::Street).unwrap();
    }
    let at = |x: i32, y: i32| Place::At([(x as f32 + 0.5) * 8.0, (y as f32 + 0.5) * 8.0 + 3.0]);
    let (a, b) = (at(20, 110), at(60, 146));
    let (Place::At(a), Place::At(b)) = (a, b) else {
        unreachable!()
    };
    let mut checked = 0;
    for (from, to) in [
        (Place::At(a), Place::At(b)),
        (Place::Entry, Place::At(b)),
        (Place::At(b), Place::Entry),
    ] {
        let planned = inspect::planned_route_between(&w, from, to).expect("a route is shown");
        let (seg, forward, route) = depart(&mut w, from, to);
        assert_eq!(seg, planned.start.segment, "{from:?} -> {to:?}: starts where shown");
        assert_eq!(forward, planned.forward, "{from:?} -> {to:?}: the direction shown");
        assert_eq!(route, planned.segments, "{from:?} -> {to:?}: the route shown");
        checked += 1;
    }
    assert_eq!(checked, 3);
}

//! Routes: path requests from a place to a place, re-planning cars whose route a road edit broke (a budget of
//! search steps per tick), moving and redirecting trips.

use super::*;

/// Shortest route (by current travel time) from `from` to `to` as a list of
/// segments.
pub fn shortest_path(roads: &RoadNetwork, from: NodeId, to: NodeId) -> Option<Vec<SegmentId>> {
    let mut scratch = path::PathScratch::default();
    let mut budget = i64::MAX;
    scratch
        .search(
            roads,
            &[],
            &[],
            &[(from, 0.0)],
            Target::Node(to),
            crate::path::Bound::SAFE,
            &mut budget,
        )
        .map(|f| f.segments)
}

/// Queue a trip. The car appears once a route is found and the driveway is
/// clear.
pub(crate) fn request(world: &mut World, household: Option<HouseholdId>, purpose: TripPurpose, from: Place, to: Place) {
    let mut d = Departure::new(world, purpose, from, to);
    d.household = household;
    request_trip(world, d);
}

/// Queue a trip (see [`Departure`]).
pub(crate) fn request_trip(world: &mut World, dep: Departure) {
    world.traffic.pending.push_back(dep);
}

/// A household left the city while `party` of its members were in car
/// `id`: the car takes them out to the highway instead.
pub(crate) fn move_out(world: &mut World, id: VehicleId, party: u8) {
    let Some(t) = world.traffic.trips.get_mut(id) else {
        return;
    };
    t.purpose = TripPurpose::MoveOut;
    t.to = Place::Entry;
    t.to_building = None;
    t.citizen = None;
    t.party = party;
    t.needs_route = true;
    queue_replan(&mut world.traffic, id, true);
    if let Some(v) = world.vehicles.get_mut(id) {
        v.household = None;
    }
}

/// The people in car `id` change their mind: it heads for `to` instead
/// (they turn back home when the shop or venue they were driving to has
/// closed).
pub(crate) fn redirect(world: &mut World, id: VehicleId, to: Place, to_building: Option<BuildingId>) {
    let Some(t) = world.traffic.trips.get_mut(id) else {
        return;
    };
    t.to = to;
    t.to_building = to_building;
    t.needs_route = true;
    queue_replan(&mut world.traffic, id, true);
}

pub(super) fn place_pos(world: &World, p: Place) -> Option<[f32; 2]> {
    match p {
        Place::At(p) => Some(p),
        Place::Entry => world.roads.entry.and_then(|e| world.roads.nodes.get(e)).map(|n| n.pos),
    }
}

pub(super) fn resolve(world: &World, place: Place) -> Option<Access> {
    match place {
        Place::Entry => {
            let e = world.roads.entry?;
            let s = *world.roads.nodes.get(e)?.segments.first()?;
            let seg = &world.roads.segments[s];
            Some(Access {
                segment: s,
                from_a: if seg.a == e { 0.0 } else { seg.length },
            })
        }
        Place::At(p) => world.cache.access_near(&world.roads, p),
    }
}

pub(super) fn replan_some(world: &mut World, budget: &mut i64, ended: &mut Vec<Ended>) {
    let mut tries = world.traffic.replan.len();
    while tries > 0 && *budget > 0 {
        tries -= 1;
        let Some(id) = world.traffic.replan.pop_front() else {
            break;
        };
        let Some(trip) = world.traffic.trips.get_mut(id) else {
            continue;
        };
        trip.queued = false;
        let to = trip.to;
        let Some(v) = world.vehicles.get(id) else { continue };
        if v.junction.is_some() {
            // Crossing a junction: its next segment is committed. Try
            // again once it is out of the box.
            if let Some(t) = world.traffic.trips.get_mut(id) {
                t.queued = true;
            }
            world.traffic.replan.push_back(id);
            continue;
        }
        let Some(s) = v.segment.filter(|&s| world.roads.segments.contains_key(s)) else {
            continue;
        };
        let dest = resolve(world, to);
        let Some(dest) = dest else {
            remove_vehicle(world, id, TripEnd::Vanished, ended);
            continue;
        };
        let seg = &world.roads.segments[s];
        let here_from_a = if v.forward { v.progress } else { seg.length - v.progress };
        let (route, last) =
            if dest.segment == s && (dest.from_a - here_from_a) * if v.forward { 1.0 } else { -1.0 } >= 0.0 {
                (Vec::new(), None)
            } else {
                let end = if v.forward { seg.b } else { seg.a };
                let remaining = path::drive_time(seg, v.forward, seg.length - v.progress);
                let cache = &mut world.cache;
                match cache.path.search(
                    &world.roads,
                    &cache.route_delay,
                    &cache.route_turns,
                    &[(end, remaining)],
                    Target::Access(dest),
                    cache.route_bound,
                    budget,
                ) {
                    Some(found) => (found.segments, Some(found.last_node)),
                    None => {
                        remove_vehicle(world, id, TripEnd::Vanished, ended);
                        continue;
                    }
                }
            };
        let v = &mut world.vehicles[id];
        v.route = route;
        v.destination = last;
        let t = world.traffic.trips.get_mut(id).expect("checked");
        t.dest = Some(dest);
        t.needs_route = false;
    }
}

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

/// Where a car setting off from `from` (on the road nearest the trip's
/// start `place`) can first get to, and the time to each: both ends of its
/// segment, or only the far end when it comes in from the highway.
pub(crate) fn route_sources(roads: &RoadNetwork, from: Access, place: Place) -> Vec<(NodeId, f32)> {
    let Some(seg) = roads.segments.get(from.segment) else {
        return Vec::new();
    };
    match place {
        Place::Entry => {
            let fwd = from.from_a == 0.0;
            let end = if fwd { seg.b } else { seg.a };
            vec![(end, path::drive_time(seg, fwd, seg.length))]
        }
        Place::At(_) => vec![
            (seg.a, path::drive_time(seg, false, from.from_a)),
            (seg.b, path::drive_time(seg, true, seg.length - from.from_a)),
        ],
    }
}

/// The route a departing car searches from `from` (trip start `place`) to
/// `to`: expected travel time at today's loads, the cached junction delays,
/// turn costs and heuristic bound (`drive::ensure_tables`). The departure
/// and the route shown for a planned trip both use it, so the preview is the
/// route.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search_route(
    roads: &RoadNetwork,
    cache: &crate::derived::Derived,
    scratch: &mut path::PathScratch,
    from: Access,
    place: Place,
    to: Access,
    budget: &mut i64,
) -> Option<path::Found> {
    let sources = route_sources(roads, from, place);
    scratch.search(
        roads,
        &cache.route_delay,
        &cache.route_turns,
        &sources,
        Target::Access(to),
        cache.route_bound,
        budget,
    )
}

/// The tables `search_route` reads, as `drive::ensure_tables` would make
/// them now: the world's own when they are up to date, else fresh ones (a
/// view between a road edit and the next step).
pub(crate) fn route_tables(world: &World) -> std::borrow::Cow<'_, crate::derived::Derived> {
    let key = (world.traffic.junctions_version, world.traffic.control_version);
    if world.cache.route_delay_key == Some(key) {
        return std::borrow::Cow::Borrowed(&world.cache);
    }
    let states = &world.traffic.junction_states;
    let mut fresh = crate::derived::Derived::default();
    fresh.route_delay = crate::drive::build_route_delays(&world.roads, states);
    fresh.route_turns = crate::drive::build_route_turns(&world.roads, states);
    fresh.route_bound = crate::path::Bound::of(&world.roads);
    std::borrow::Cow::Owned(fresh)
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

/// [`resolve`], remembered for each place while the roads stay as they are
/// (departures look up the same doors tick after tick).
pub(crate) fn resolve_cached(world: &mut World, place: Place) -> Option<Access> {
    let Place::At(p) = place else {
        return resolve(world, place);
    };
    let v = world.versions.roads;
    let memo = &mut world.cache.access_memo;
    if memo.0 != v || memo.1.len() > balance::ACCESS_MEMO_MAX {
        memo.0 = v;
        memo.1.clear();
    }
    let key = (p[0].to_bits(), p[1].to_bits());
    if let Some(&a) = memo.1.get(&key) {
        return a;
    }
    let a = resolve(world, place);
    world.cache.access_memo.1.insert(key, a);
    a
}

pub(crate) fn resolve(world: &World, place: Place) -> Option<Access> {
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

/// May a car of this trip drive along a pedestrian street to reach its
/// end there (#114)? Its residents always (a household's car to or from
/// its home there) and people moving in or out; deliveries in the morning
/// window (`balance::DELIVERY_WINDOW_H`); nobody else: at midday a
/// pedestrian street is people.
pub(crate) fn may_use_way(
    world: &World,
    purpose: TripPurpose,
    household: Option<crate::HouseholdId>,
    building: Option<crate::BuildingId>,
) -> bool {
    match purpose {
        // (Fire engines, police cars, ambulances and refuse lorries: any
        // time.)
        TripPurpose::MoveIn | TripPurpose::MoveOut | TripPurpose::Service => true,
        TripPurpose::Goods => {
            let h = world.time.hour();
            (balance::DELIVERY_WINDOW_H[0]..balance::DELIVERY_WINDOW_H[1]).contains(&h)
        }
        _ => household
            .and_then(|h| world.households.get(h))
            .is_some_and(|h| Some(h.home) == building),
    }
}

/// [`resolve`] for one end of a car trip: a pedestrian street's end a car
/// may not drive to (see [`may_use_way`]) moves to the nearest road at that
/// street's end the car may use; the people walk the rest.
pub(crate) fn resolve_end(
    world: &World,
    place: Place,
    purpose: TripPurpose,
    household: Option<crate::HouseholdId>,
    building: Option<crate::BuildingId>,
) -> Option<Access> {
    let a = resolve(world, place)?;
    end_for(world, a, purpose, household, building)
}

/// [`resolve_end`], the place's road access remembered ([`resolve_cached`]).
pub(crate) fn resolve_end_cached(
    world: &mut World,
    place: Place,
    purpose: TripPurpose,
    household: Option<crate::HouseholdId>,
    building: Option<crate::BuildingId>,
) -> Option<Access> {
    let a = resolve_cached(world, place)?;
    end_for(world, a, purpose, household, building)
}

/// The end of a car trip at road access `a` (see [`resolve_end`]).
fn end_for(
    world: &World,
    a: Access,
    purpose: TripPurpose,
    household: Option<crate::HouseholdId>,
    building: Option<crate::BuildingId>,
) -> Option<Access> {
    let seg = world.roads.segments.get(a.segment)?;
    if !seg.kind.pedestrian() || may_use_way(world, purpose, household, building) {
        return Some(a);
    }
    // The ends of the pedestrian street, nearer first.
    let ends = if a.from_a <= seg.length * 0.5 {
        [seg.a, seg.b]
    } else {
        [seg.b, seg.a]
    };
    for n in ends {
        let Some(node) = world.roads.nodes.get(n) else { continue };
        let other = node
            .segments
            .iter()
            .filter_map(|&t| Some((t, world.roads.segments.get(t)?)))
            .find(|(_, t)| !t.kind.pedestrian() && t.kind != crate::RoadKind::Highway);
        if let Some((t, ts)) = other {
            let d = 12.0f32;
            let from_a = if ts.a == n {
                d.min(ts.length)
            } else {
                (ts.length - d).max(0.0)
            };
            return Some(Access { segment: t, from_a });
        }
    }
    Some(a)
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
        let (purpose, to_building) = world
            .traffic
            .trips
            .get(id)
            .map_or((TripPurpose::ToWork, None), |t| (t.purpose, t.to_building));
        let household = v.household;
        let dest = resolve_end_cached(world, to, purpose, household, to_building);
        let Some(dest) = dest else {
            remove_vehicle(world, id, TripEnd::Vanished, ended);
            continue;
        };
        let Some(v) = world.vehicles.get(id) else { continue };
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

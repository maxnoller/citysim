//! A car trip drawn on the map, door to door: walk to the car, drive, look for a space near where they are going,
//! park, walk to the door (`crate::parking` holds the cars and spaces). Trips made off the map take the car along:
//! it leaves its space when they set off and stands near where they went when they arrive.

use super::*;
use crate::parking::{self, CarAt, CarTrip, Leg, SpotKey};

/// Whose door a citizen uses (their household's: `walk::door_for`).
fn who(world: &World, id: CitizenId) -> u64 {
    world
        .citizens
        .get(id)
        .map_or(0, |c| crate::idmap::key_index(c.household) as u64)
}

/// Are this driver's walks to and from the car drawn (`CAR_WALK_*`)?
pub(crate) fn walks_drawn(world: &World, id: CitizenId) -> bool {
    let pop = world.stats.population;
    let share = if pop <= balance::CAR_WALK_FULL_POP {
        1.0
    } else {
        let t = (pop - balance::CAR_WALK_FULL_POP) as f32
            / (balance::CAR_WALK_LARGE_POP - balance::CAR_WALK_FULL_POP) as f32;
        1.0 - (1.0 - balance::CAR_WALK_SHARE_LARGE) * t.min(1.0)
    };
    world.citizens.get(id).is_some_and(|c| habit(c.seed, 0xACCE) < share)
}

/// The point a car on space `s` is reached from on foot (kerb: the pavement beside it; a lot: none, the car is at
/// the door), and where the car joins the road.
fn reach(world: &World, s: SpotKey) -> Option<([f32; 2], Option<[f32; 2]>)> {
    // (A public car park's spaces are reached from its door, as kerb spaces from the pavement.)
    if let Some(k) = parking::kerb_spot(world, s) {
        return Some((k.pos, Some(k.walk)));
    }
    match s {
        SpotKey::Kerb { .. } => parking::kerb_spot(world, s).map(|k| (k.pos, Some(k.walk))),
        SpotKey::Lot { building, .. } => Some((pos_of(world, Some(building)), None)),
    }
}

/// Set off by car on the map (`d`: the drive from the door). The driver (and `party`, who come along on foot) walk
/// to the car first when it stands away from the door.
pub(super) fn start_drawn(
    world: &mut World,
    id: CitizenId,
    from: Option<BuildingId>,
    to: BuildingId,
    party: &[CitizenId],
    mut d: Departure,
) {
    parking::ensure(world);
    abandon(world, id);
    let Some(car) = parking::take_car(world, id, from) else {
        traffic::request_trip(world, d);
        return;
    };
    let spot = match world.parking.cars[&car].at {
        CarAt::Spot(s) => Some(s),
        _ => None,
    };
    let mut trip = CarTrip {
        car,
        leg: Leg::Driving,
        to,
        depart: None,
        then: Leg::Driving,
        walk_s: 0.0,
    };
    // The space they will look for near where they are going: chosen (and
    // held) now, so the car is routed there once.
    if let Some(b) = world.buildings.get(to) {
        let door = crate::walk::door_for(b, who(world, id));
        match parking::choose(world, to, door) {
            Some((s, far)) => {
                parking::hold(world, s, car);
                if far {
                    world.parking.stats.far += 1;
                }
                trip.leg = Leg::Searching(s);
                if let Some((road, _)) = reach(world, s) {
                    d.to = Place::At(road);
                }
            }
            None => {
                world.parking.stats.gave_up += 1;
                trip.leg = Leg::GaveUp;
            }
        }
    }
    let leg = trip.leg;
    let Some((road, walk)) = spot.and_then(|s| reach(world, s)) else {
        world.parking.trips.insert(id, trip);
        traffic::request_trip(world, d);
        return;
    };
    d.from = Place::At(road);
    // A car at the door (on the lot, or a few steps away) is reached at once.
    let door_path = from
        .and_then(|b| world.buildings.get(b))
        .map(|b| crate::walk::door_path(b, who(world, id)));
    let route = match (walk, door_path) {
        (Some(w), Some(dp))
            if geom::dist(dp[0], w) > balance::CAR_AT_DOOR_M
                && walks_drawn(world, id)
                && world.walking.walkers.len() < crate::walk::walker_budget(world)
                && !world.walking.walkers.contains_key(&id) =>
        {
            crate::walk::ensure_net(world);
            world
                .walking
                .net
                .route(dp[1], w, 2.0 * balance::PARK_WALK_MAX_M)
                .map(|r| r.between_doors(Some(dp[0]), None))
        }
        _ => None,
    };
    match route {
        Some(r) => {
            world.parking.stats.walked_m += r.len;
            trip.walk_s = r.len / crate::walk::pace(world, id);
            trip.leg = Leg::ToCar;
            trip.depart = Some(d);
            trip.then = leg;
            world.parking.trips.insert(id, trip);
            crate::walk::start(world, id, party, from, to, r);
        }
        None => {
            world.parking.trips.insert(id, trip);
            traffic::request_trip(world, d);
        }
    }
}

/// Set off by car off the map: the car leaves its space now (it is wherever they are going when they arrive).
pub(super) fn leave_offmap(world: &mut World, id: CitizenId, from: Option<BuildingId>) {
    parking::ensure(world);
    if let Some(k) = parking::take_car(world, id, from) {
        parking::put(world, k, CarAt::Away);
    }
}

/// The car of driver `id` pulled out as vehicle `v` (traffic callback).
pub(crate) fn boarded(world: &mut World, id: CitizenId, v: crate::VehicleId) {
    if let Some(k) = parking::car_of(world, id) {
        parking::put(world, k, CarAt::Road(v));
    }
}

/// A walker of a car trip reached the end of the way: the car (it sets off), or the door (they arrive). False when
/// this walk is not part of a car trip.
pub(crate) fn walk_done(world: &mut World, id: CitizenId, party: &[CitizenId]) -> bool {
    let Some(t) = world.parking.trips.get_mut(&id) else {
        return false;
    };
    match t.leg {
        Leg::ToCar => {
            t.leg = t.then;
            if let Some(mut d) = t.depart.take() {
                d.requested_tick = world.time.tick;
                traffic::request_trip(world, d);
            }
            true
        }
        Leg::FromCar => {
            // (`arrive` ends the trip, counting its walks.)
            arrive(world, id);
            for &p in party {
                if world.citizens.get(p).is_some_and(|c| {
                    matches!(c.location, Location::Travelling(j) if j.driver == Some(id) && j.arrive_tick.is_none())
                }) {
                    arrive(world, p);
                }
            }
            true
        }
        _ => false,
    }
}

/// The car of driver `id` reached the end of its drive: it stands on the space it was heading for (or the best one
/// free now, or out of sight). True when they walk on from it (their arrival comes with the walk).
pub(crate) fn arrived(world: &mut World, id: CitizenId, riders: &[CitizenId]) -> bool {
    let Some(t) = world.parking.trips.get(&id).cloned() else {
        return false;
    };
    // A space held for it that it does not take is let go.
    let held = t.held();
    let Some(b) = world.buildings.get(t.to) else {
        world.parking.trips.remove(&id);
        parking::put(world, t.car, CarAt::Away);
        if let Some(h) = held {
            parking::release_hold(world, h, t.car);
        }
        return false;
    };
    let door_path = crate::walk::door_path(b, who(world, id));
    let spot = match t.leg {
        Leg::Searching(s) => Some(s),
        Leg::GaveUp => None,
        _ => parking::choose(world, t.to, door_path[0]).map(|x| x.0),
    };
    // (The space must still be there and theirs.)
    let spot = spot
        .filter(|&s| parking::spot_pose(world, s).is_some() && world.parking.occ.get(&s).is_none_or(|&o| o == t.car))
        .or_else(|| match t.leg {
            Leg::GaveUp => None,
            _ => parking::choose(world, t.to, door_path[0]).map(|x| x.0),
        });
    match spot {
        Some(s) => {
            parking::put(world, t.car, CarAt::Spot(s));
            match s {
                SpotKey::Lot { .. } => world.parking.stats.lot += 1,
                SpotKey::Kerb { .. } => world.parking.stats.kerb += 1,
            }
        }
        None => parking::put(world, t.car, CarAt::Away),
    }
    if let Some(h) = held
        && spot != Some(h)
    {
        parking::release_hold(world, h, t.car);
    }
    // From a kerb space away from the door: on foot.
    let walk = spot.and_then(|s| reach(world, s)).and_then(|x| x.1);
    let route = match walk {
        Some(w)
            if geom::dist(w, door_path[0]) > balance::CAR_AT_DOOR_M
                && walks_drawn(world, id)
                && world.walking.walkers.len() < crate::walk::walker_budget(world)
                && !world.walking.walkers.contains_key(&id) =>
        {
            crate::walk::ensure_net(world);
            world
                .walking
                .net
                .route(w, door_path[1], 2.0 * balance::PARK_WALK_MAX_M)
                .map(|r| r.between_doors(None, Some(door_path[0])))
        }
        _ => None,
    };
    let Some(r) = route else {
        world.parking.trips.remove(&id);
        return false;
    };
    world.parking.stats.walked_m += r.len;
    let pace = crate::walk::pace(world, id);
    if let Some(t) = world.parking.trips.get_mut(&id) {
        t.leg = Leg::FromCar;
        t.walk_s += r.len / pace;
    }
    // Out of the car (it is gone from the road).
    for m in std::iter::once(id).chain(riders.iter().copied()) {
        if let Some(c) = world.citizens.get_mut(m)
            && let Location::Travelling(j) = &mut c.location
        {
            j.vehicle = None;
        }
    }
    let hid = world.citizens[id].household;
    people::refresh_household(world, hid);
    let from = world.citizens[id].location.building();
    crate::walk::start(world, id, riders, from, t.to, r);
    true
}

/// The driver of car trip `id` turned back for `home`: any space held near where they were going is let go, and
/// they look for one near home.
pub(super) fn heading_home(world: &mut World, id: CitizenId, home: BuildingId) {
    let Some(t) = world.parking.trips.get_mut(&id) else {
        return;
    };
    let held = t.held().map(|s| (s, t.car));
    t.to = home;
    if matches!(t.leg, Leg::Searching(_) | Leg::GaveUp) {
        t.leg = Leg::Driving;
    }
    if t.leg == Leg::ToCar {
        t.then = Leg::Driving;
    }
    if let Some((s, car)) = held {
        parking::release_hold(world, s, car);
    }
}

/// A car trip that could not go on (the car never started, or was taken off the road): the trip is forgotten; a car
/// taken off the road is out of sight until they arrive.
pub(crate) fn abandon(world: &mut World, id: CitizenId) {
    let Some(t) = world.parking.trips.remove(&id) else {
        return;
    };
    if let Some(s) = t.held() {
        parking::release_hold(world, s, t.car);
    }
    if world
        .parking
        .cars
        .get(&t.car)
        .is_some_and(|c| matches!(c.at, CarAt::Road(_)))
    {
        parking::put(world, t.car, CarAt::Away);
    }
}

/// A car trip that goes on off the map (its departure cancelled while the car still stood on its space, the road
/// taken away under it, or the walk to the car finished off screen): the trip is forgotten and the car leaves with
/// them, out of sight until they arrive, as a trip off the map from the start takes it (#119). A car the driver has
/// already parked at the end of the drive (walking from it to the door) stays where it stands.
pub(crate) fn abandon_off_map(world: &mut World, id: CitizenId) {
    let parked = world
        .parking
        .trips
        .get(&id)
        .filter(|t| t.leg != Leg::FromCar)
        .map(|t| t.car)
        .filter(|k| {
            world
                .parking
                .cars
                .get(k)
                .is_some_and(|c| matches!(c.at, CarAt::Spot(_)))
        });
    abandon(world, id);
    if let Some(k) = parked {
        parking::put(world, k, CarAt::Away);
    }
}

/// A driver arrived without a car trip drawn on the map (off the map, or after the car was taken off the road):
/// their car is where they went.
pub(super) fn arrived_offmap(world: &mut World, id: CitizenId, to: BuildingId) {
    if world.parking.trips.contains_key(&id) {
        return;
    }
    let Some(k) = parking::car_of(world, id) else { return };
    let near = match world.parking.cars[&k].at {
        CarAt::Spot(s) => parking::spot_pose(world, s).is_some_and(|(p, _)| {
            world
                .buildings
                .get(to)
                .is_some_and(|b| geom::dist(p, crate::walk::door(b)) <= balance::PARK_WALK_MAX_M)
        }),
        CarAt::Road(v) => world.vehicles.contains_key(v),
        CarAt::Away => false,
    };
    if !near {
        parking::ensure(world);
        parking::park_near(world, k, to);
    }
}

/// Per tick (after the walkers): spaces and cars kept up, and drivers near where they are going look for a space.
pub(crate) fn parking_tick(world: &mut World) {
    parking::tick(world);
    if !world.time.tick.is_multiple_of(4) {
        return;
    }
    let driving: Vec<(CitizenId, BuildingId)> = world
        .parking
        .trips
        .iter()
        .filter(|(_, t)| t.leg == Leg::Driving)
        .map(|(&c, t)| (c, t.to))
        .collect();
    for (id, to) in driving {
        let Some(c) = world.citizens.get(id) else { continue };
        let Location::Travelling(j) = c.location else { continue };
        let Some(v) = j
            .vehicle
            .and_then(|v| world.vehicles.get(v).map(|x| (v, x.pos, x.route.len())))
        else {
            continue;
        };
        let Some(b) = world.buildings.get(to) else { continue };
        let door = crate::walk::door_for(b, who(world, id));
        if geom::dist(v.1, door) > balance::PARK_SEARCH_M && v.2 > 1 {
            continue;
        }
        let car = world.parking.trips[&id].car;
        match parking::choose(world, to, door) {
            Some((s, far)) => {
                parking::hold(world, s, car);
                if far {
                    world.parking.stats.far += 1;
                }
                if let Some(t) = world.parking.trips.get_mut(&id) {
                    t.leg = Leg::Searching(s);
                }
                if let Some((road, _)) = reach(world, s) {
                    traffic::redirect(world, v.0, Place::At(road), Some(to));
                }
            }
            None => {
                // Nothing free within a walk they accept: the car goes out
                // of sight on arrival (a garage or car park not on the map),
                // no circling the block.
                world.parking.stats.gave_up += 1;
                if let Some(t) = world.parking.trips.get_mut(&id) {
                    t.leg = Leg::GaveUp;
                }
            }
        }
    }
}

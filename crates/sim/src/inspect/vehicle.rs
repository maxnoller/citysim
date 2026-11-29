//! A vehicle and a planned trip as the interface shows them: driver, riders, purpose, the route a departing car
//! would take.

use super::*;

/// Who is in a car and where it goes.
#[derive(Debug, Clone, Copy)]
pub struct VehicleView {
    pub purpose: TripPurpose,
    /// Why the trip is made (`TripReason::text()`), judged from the
    /// owner's home and workplace and the time the trip was asked for.
    pub reason: TripReason,
    /// The household it belongs to (none for trucks and cars of households
    /// that have left).
    pub household: Option<HouseholdId>,
    /// The citizen driving (none for trucks, and once its people have
    /// arrived on the calendar: see `Journey::due_tick`).
    pub driver: Option<CitizenId>,
    /// The citizen whose trip this car draws, also after they got out (the
    /// car is finishing the drive to where they now are).
    pub owner: Option<CitizenId>,
    /// People in the car, driver included (citizens, plus `party`).
    pub occupants: u8,
    pub origin: Place,
    pub destination: Place,
    /// Buildings at the two ends (none for the highway; a building that
    /// has been removed since the car set off is still named).
    pub origin_building: Option<BuildingId>,
    pub destination_building: Option<BuildingId>,
    /// People aboard a car of a household that is leaving the city (they
    /// are no longer citizens); 0 otherwise.
    pub party: u8,
    /// Goods aboard a truck, units.
    pub cargo: f32,
    /// Tick the trip was asked for (the people left the building) and the
    /// tick the car pulled out onto the road.
    pub requested_tick: u64,
    pub started_tick: u64,
    /// Seconds of vehicle time since the car pulled out.
    pub on_road_s: f32,
}

/// Look up a vehicle's trip and occupants.
pub fn vehicle(world: &World, id: VehicleId) -> Option<VehicleView> {
    let v = world.vehicles.get(id)?;
    let t = world.traffic.trips.get(id)?;
    let at = |p: Place| match p {
        Place::At(pos) => building_at(world, pos),
        Place::Entry => None,
    };
    let driver = t.citizen.filter(|&c| world.citizens.contains_key(c));
    let now = world.time.tick;
    let owner = t.owner.filter(|&c| world.citizens.contains_key(c));
    let origin_building = t.from_building.or_else(|| at(t.from));
    let destination_building = t.to_building.or_else(|| at(t.to));
    let (home, workplace) = owner
        .or(driver)
        .and_then(|c| citizen(world, c))
        .map_or((None, None), |c| (Some(c.home), c.workplace));
    let home = home.or_else(|| v.household.and_then(|h| world.households.get(h)).map(|h| h.home));
    Some(VehicleView {
        purpose: t.purpose,
        reason: reason_of(
            world,
            t.purpose,
            (origin_building, destination_building),
            t.requested_tick,
            (home, workplace),
        ),
        household: v.household,
        driver,
        owner,
        occupants: (occupants(world, id).count() + t.party as usize).min(u8::MAX as usize) as u8,
        origin: t.from,
        destination: t.to,
        origin_building,
        destination_building,
        party: t.party,
        cargo: t.cargo,
        requested_tick: t.requested_tick,
        started_tick: t.started_tick,
        on_road_s: now.saturating_sub(t.started_tick) as f32 / crate::TICKS_PER_SECOND as f32,
    })
}

/// A car route the traffic would plan right now between two buildings:
/// the segment the car would pull out on and in which direction, the
/// segments after it (the last one is the segment the destination lies
/// on), and where it would stop. Read only: for showing a trip that has
/// not started yet (or happens off the map). The live route of a car on
/// the road is `Vehicle::route`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedRoute {
    pub start: crate::Access,
    /// Driving `start.segment` from `a` towards `b`.
    pub forward: bool,
    pub segments: Vec<crate::SegmentId>,
    pub end: crate::Access,
}

/// [`PlannedRoute`] from one building to another (from their middles, as
/// trips set off): see [`planned_route_between`].
pub fn planned_route(world: &World, from: BuildingId, to: BuildingId) -> Option<PlannedRoute> {
    let at = |b: BuildingId| {
        Some(crate::Place::At(crate::derived::rect_center(
            world.buildings.get(b)?.footprint,
        )))
    };
    planned_route_between(world, at(from)?, at(to)?)
}

/// [`PlannedRoute`] between two places (`Place::Entry`: the highway), by the
/// very search a departing car makes now (`traffic::search_route`: the same
/// sources, junction delays, turn costs and heuristic bound), so the route
/// shown is the route the car takes if nothing changes before it sets off.
/// `None` when either has no road nearby or no route joins them. Allocates
/// its own search buffers: call it when the plan changes, not every frame.
pub fn planned_route_between(world: &World, from: crate::Place, to: crate::Place) -> Option<PlannedRoute> {
    let start = crate::traffic::resolve(world, from)?;
    let end = crate::traffic::resolve(world, to)?;
    let seg = world.roads.segments.get(start.segment)?;
    if start.segment == end.segment {
        return Some(PlannedRoute {
            start,
            forward: end.from_a >= start.from_a,
            segments: Vec::new(),
            end,
        });
    }
    let mut scratch = crate::path::PathScratch::default();
    let mut budget = i64::MAX;
    let tables = crate::traffic::route_tables(world);
    let found = crate::traffic::search_route(&world.roads, &tables, &mut scratch, start, from, end, &mut budget)?;
    Some(PlannedRoute {
        start,
        forward: found.first == seg.b,
        segments: found.segments,
        end,
    })
}

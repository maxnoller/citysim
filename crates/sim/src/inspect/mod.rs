//! Read API for the interface: one citizen, one building, one vehicle, and
//! city-wide population statistics.
//!
//! Everything here is cheap enough to call every frame for one target:
//! lookups and small fixed-size loops over one household or one building's
//! lists; nothing allocates. City statistics are kept in
//! [`crate::World::people`]`.stats` ([`CityPeople`]), refreshed every
//! `balance::PEOPLE_STATS_INTERVAL_TICKS` ticks and at midnight, so reading
//! them is free; [`activity_shares`] is live.
//!
//! Names and looks: derive them from `Citizen::seed` (stable for the
//! citizen's life, different for every citizen).

use serde::{Deserialize, Serialize};

use crate::citizens::{Activity, Citizen, CitizenId, HappinessPart, JobTier, LifeStage, Location, TravelMode};
use crate::households::{Household, HouseholdKind};
use crate::traffic::{Place, TripPurpose};
use crate::{BuildingId, HouseholdId, VehicleId, World, Zone, balance};

mod citizen;
mod city;
mod place;
mod vehicle;
pub use citizen::*;
pub use city::*;
pub use place::*;
pub use vehicle::*;

// ---------------------------------------------------------- citizens ----

// ------------------------------------------------------------- plans ----

// --------------------------------------------------------- buildings ----

// ---------------------------------------------------------- vehicles ----

#[cfg(test)]
mod route_tests {
    use super::*;
    use crate::{Cell, Command, RoadKind, scenarios};

    #[test]
    fn a_planned_route_joins_the_two_buildings_segment_by_segment() {
        let mut w = World::new(5);
        w.apply(Command::BuildRoad {
            from: Cell::new(11, 128),
            to: Cell::new(60, 128),
            kind: RoadKind::Street,
        })
        .unwrap();
        // A side street, so the route has to turn at a junction.
        w.apply(Command::BuildRoad {
            from: Cell::new(35, 128),
            to: Cell::new(35, 150),
            kind: RoadKind::Street,
        })
        .unwrap();
        scenarios::zone(&mut w, (12, 126), (60, 127), Zone::Residential);
        scenarios::zone(&mut w, (36, 135), (37, 150), Zone::Commercial);
        for _ in 0..balance::TICKS_PER_DAY / 3 {
            w.step();
        }
        let pick = |z: Zone, far: bool| {
            let mut v: Vec<(BuildingId, f32)> = w
                .buildings
                .iter()
                .filter(|(_, b)| b.kind == z)
                .map(|(id, b)| (id, b.center()[0] + b.center()[1]))
                .collect();
            v.sort_by(|a, b| a.1.total_cmp(&b.1));
            if far {
                v.last().map(|x| x.0)
            } else {
                v.first().map(|x| x.0)
            }
        };
        let (home, shop) = (
            pick(Zone::Residential, false).unwrap(),
            pick(Zone::Commercial, true).unwrap(),
        );
        let r = planned_route(&w, home, shop).expect("a route");
        assert!(!r.segments.is_empty());
        assert_eq!(*r.segments.last().unwrap(), r.end.segment);
        // Each segment starts where the one before ends.
        let seg = &w.roads.segments[r.start.segment];
        let mut at = if r.forward { seg.b } else { seg.a };
        for &s in &r.segments {
            let seg = &w.roads.segments[s];
            assert!(seg.a == at || seg.b == at, "segments joined end to end");
            at = seg.other(at);
        }
        // Same building: no segments, still a route.
        let same = planned_route(&w, home, home).unwrap();
        assert!(same.segments.is_empty());
    }
}

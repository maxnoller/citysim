//! The catalogue of buildings the player places by hand, as data: what each
//! is called, its lot, where its door and its drive are, what it costs to
//! build and to run, what it provides and how much, what it needs, where it
//! may stand and which milestone unlocks it.
//!
//! Variants of [`Facility`] are only ever appended (saves store the index).
//! Every number is a `balance`-like tunable kept here with its entry, so one
//! table says what a building is.

use serde::{Deserialize, Serialize};

/// What a placed building provides, or what a building needs. Variants are
/// only ever appended (saves store the index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Service {
    /// Electricity, megawatts. Carried along the roads (every road holds a
    /// line), so a plant serves the buildings on roads connected to it.
    Power,
    /// Drinking water, cubic metres an hour, in pipes along the roads.
    Water,
    /// Sewage taken away, cubic metres an hour, in sewers along the roads.
    Sewage,
    /// Parking spaces offered to everyone (car parks and garages), through
    /// `crate::parking`.
    Parking,
}

impl Service {
    /// The services with a network along the roads, in the order they are
    /// worked out (water pumps need power, sewage follows the water used).
    pub const NETWORKED: [Service; 3] = [Service::Power, Service::Water, Service::Sewage];
    pub const ALL: [Service; 4] = [Service::Power, Service::Water, Service::Sewage, Service::Parking];

    /// Stable index (`ALL` order); also the bit of [`crate::services::Lack`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The unit its amounts are in.
    pub fn unit(self) -> &'static str {
        match self {
            Service::Power => "MW",
            Service::Water | Service::Sewage => "m³/h",
            Service::Parking => "spaces",
        }
    }

    /// Its name in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Service::Power => "Power",
            Service::Water => "Water",
            Service::Sewage => "Sewage",
            Service::Parking => "Parking",
        }
    }

    /// How it reaches the buildings it serves.
    pub fn reach(self) -> Reach {
        match self {
            Service::Power | Service::Water | Service::Sewage => Reach::Network,
            Service::Parking => Reach::Spaces,
        }
    }
}

/// How a service reaches its consumers: the one model every service uses
/// (`crate::services::coverage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Reach {
    /// Along the roads: every building on a road connected to the provider
    /// is in reach; the provider's capacity is shared among them, nearest
    /// first (power, water, sewage).
    Network,
    /// Within this many metres along the roads from the provider's drive
    /// (fire, police, health, schools: not built yet).
    Road(f32),
    /// Within this many metres as the crow flies (parks: not built yet).
    Area(f32),
    /// Spaces the parking module hands out (car parks).
    Spaces,
}

/// Where a facility may stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Site {
    /// On zone land fronting a road.
    Road,
    /// On zone land fronting a road, with its lot within
    /// [`RIVER_SITE_M`] of the river beyond the west edge of the map.
    River,
}

/// How far from the map's west edge (the river) a river site may be: the
/// lot's centre, metres.
pub const RIVER_SITE_M: f32 = 120.0;

/// The groups of the catalogue (pages of the tool's drawer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Group {
    Power,
    Water,
    Parking,
    Transit,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Power, Group::Water, Group::Parking, Group::Transit];

    pub fn name(self) -> &'static str {
        match self {
            Group::Power => "Power",
            Group::Water => "Water & sewage",
            Group::Parking => "Parking",
            Group::Transit => "Public transport",
        }
    }
}

/// A placeable building. Variants are only ever appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Facility {
    GasPlant,
    WindTurbine,
    SolarField,
    CoalPlant,
    WaterPump,
    Well,
    WaterTower,
    TreatmentWorks,
    Outfall,
    CarPark,
    Garage,
    /// Where a town's buses start and end their day (`transit`): a city needs one before its first line runs.
    BusDepot,
    /// Where the trams start and end their day: a shed over tracks, reached by track (`transit::track`).
    TramDepot,
}

/// One entry of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub facility: Facility,
    pub name: &'static str,
    /// One line for the drawer and the tooltip.
    pub blurb: &'static str,
    pub group: Group,
    /// The lot in cells: `[width along the front, depth]`.
    pub size: [u8; 2],
    /// Where the door is along the front, 0 (left, seen from the road) to 1.
    pub door: f32,
    /// Where its drive meets the road along the front, 0 to 1 (the road
    /// connection: networks join there, cars turn in there).
    pub access: f32,
    /// Price to build, dollars.
    pub price: i64,
    /// Running cost per day at full funding, dollars (fuel comes on top:
    /// `fuel_per_unit`).
    pub upkeep: i64,
    /// What it provides, and how much at full funding (`Service::unit`; for
    /// wind and sun the most it makes).
    pub provides: Option<(Service, f32)>,
    /// What it needs to run, per service (`Service::unit`).
    pub needs: &'static [(Service, f32)],
    /// Water held for the peaks (towers), cubic metres.
    pub store: f32,
    /// Fuel per unit made per hour, dollars (gas, coal): a plant that makes
    /// little costs little.
    pub fuel_per_unit: f32,
    /// Smoke it gives off at full output (a field the land-value work
    /// reads; 0 for clean ones).
    pub pollution: f32,
    pub site: Site,
    /// Residents the city needs before it can be built (the milestone).
    pub unlock: u32,
    /// Storeys or decks (the model and, for garages, the spaces).
    pub storeys: u8,
}

const POWER_SMALL: &[(Service, f32)] = &[(Service::Power, 0.05)];
const POWER_PUMP: &[(Service, f32)] = &[(Service::Power, 0.4)];
const POWER_WORKS: &[(Service, f32)] = &[(Service::Power, 0.6)];
const POWER_DEPOT: &[(Service, f32)] = &[(Service::Power, 0.15)];
const NOTHING: &[(Service, f32)] = &[];

/// The catalogue, in drawer order.
pub const CATALOGUE: [Spec; 13] = [
    Spec {
        facility: Facility::GasPlant,
        name: "Gas power station",
        blurb: "Steady power day and night; burns gas for what it makes",
        group: Group::Power,
        size: [3, 3],
        door: 0.25,
        access: 0.7,
        price: 6_000,
        upkeep: 150,
        provides: Some((Service::Power, 6.0)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 42.0,
        pollution: 0.3,
        site: Site::Road,
        unlock: 0,
        storeys: 2,
    },
    Spec {
        facility: Facility::WindTurbine,
        name: "Wind turbine",
        blurb: "Free power when the wind blows; little in a calm",
        group: Group::Power,
        size: [2, 2],
        door: 0.5,
        access: 0.5,
        price: 5_500,
        upkeep: 110,
        provides: Some((Service::Power, 2.5)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 1,
    },
    Spec {
        facility: Facility::SolarField,
        name: "Solar field",
        blurb: "Free power by day, none at night",
        group: Group::Power,
        size: [4, 3],
        door: 0.15,
        access: 0.15,
        price: 8_000,
        upkeep: 140,
        provides: Some((Service::Power, 4.0)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 600,
        storeys: 1,
    },
    Spec {
        facility: Facility::CoalPlant,
        name: "Coal power station",
        blurb: "Cheap power in bulk; smoke spoils the land around it",
        group: Group::Power,
        size: [5, 5],
        door: 0.2,
        access: 0.8,
        price: 42_000,
        upkeep: 2_000,
        provides: Some((Service::Power, 45.0)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 30.0,
        pollution: 1.0,
        site: Site::Road,
        unlock: 4_000,
        storeys: 3,
    },
    Spec {
        facility: Facility::WaterPump,
        name: "River pumping station",
        blurb: "Draws river water: build it upstream of any sewage",
        group: Group::Water,
        size: [2, 2],
        door: 0.3,
        access: 0.5,
        price: 5_000,
        upkeep: 260,
        provides: Some((Service::Water, 180.0)),
        needs: POWER_PUMP,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::River,
        unlock: 0,
        storeys: 1,
    },
    Spec {
        facility: Facility::Well,
        name: "Well",
        blurb: "A little groundwater anywhere in town",
        group: Group::Water,
        size: [1, 1],
        door: 0.5,
        access: 0.5,
        price: 2_400,
        upkeep: 70,
        provides: Some((Service::Water, 24.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 1,
    },
    Spec {
        facility: Facility::WaterTower,
        name: "Water tower",
        blurb: "Stores water at night for the morning and evening peaks",
        group: Group::Water,
        size: [1, 1],
        door: 0.5,
        access: 0.5,
        price: 4_500,
        upkeep: 60,
        provides: Some((Service::Water, 0.0)),
        needs: NOTHING,
        store: 400.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 800,
        storeys: 4,
    },
    Spec {
        facility: Facility::TreatmentWorks,
        name: "Sewage works",
        blurb: "Cleans the town's sewage before it goes back to the river",
        group: Group::Water,
        size: [4, 3],
        door: 0.2,
        access: 0.2,
        price: 12_000,
        upkeep: 380,
        provides: Some((Service::Sewage, 200.0)),
        needs: POWER_WORKS,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::River,
        unlock: 1_000,
        storeys: 1,
    },
    Spec {
        facility: Facility::Outfall,
        name: "Sewage outfall",
        blurb: "Lets sewage into the river untreated: cheap, and it fouls the water downstream",
        group: Group::Water,
        size: [1, 1],
        door: 0.5,
        access: 0.5,
        price: 1_500,
        upkeep: 30,
        provides: Some((Service::Sewage, 10_000.0)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::River,
        unlock: 0,
        storeys: 1,
    },
    Spec {
        facility: Facility::CarPark,
        name: "Car park",
        blurb: "Open parking for the streets around it",
        group: Group::Parking,
        size: [3, 3],
        door: 0.85,
        access: 0.3,
        price: 3_200,
        upkeep: 40,
        provides: Some((Service::Parking, 0.0)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 1,
    },
    Spec {
        facility: Facility::Garage,
        name: "Parking garage",
        blurb: "Four decks of spaces on the lot of a car park",
        group: Group::Parking,
        size: [3, 3],
        door: 0.85,
        access: 0.3,
        price: 12_000,
        upkeep: 160,
        provides: Some((Service::Parking, 0.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 3_000,
        storeys: 4,
    },
    Spec {
        facility: Facility::BusDepot,
        name: "Bus depot",
        blurb: "Garages and a yard for the buses: lines send their vehicles out from here",
        group: Group::Transit,
        size: [4, 4],
        door: 0.15,
        access: 0.6,
        price: 9_000,
        upkeep: 220,
        provides: None,
        needs: POWER_DEPOT,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 1,
    },
    Spec {
        facility: Facility::TramDepot,
        name: "Tram depot",
        blurb: "A shed over tracks for the trams: tram lines send their trams out from here, by track",
        group: Group::Transit,
        size: [5, 4],
        door: 0.15,
        access: 0.5,
        price: 14_000,
        upkeep: 300,
        provides: None,
        needs: POWER_DEPOT,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 1,
    },
];

impl Facility {
    pub const ALL: [Facility; 13] = [
        Facility::GasPlant,
        Facility::WindTurbine,
        Facility::SolarField,
        Facility::CoalPlant,
        Facility::WaterPump,
        Facility::Well,
        Facility::WaterTower,
        Facility::TreatmentWorks,
        Facility::Outfall,
        Facility::CarPark,
        Facility::Garage,
        Facility::BusDepot,
        Facility::TramDepot,
    ];

    /// Its catalogue entry.
    pub fn spec(self) -> &'static Spec {
        &CATALOGUE[self as usize]
    }

    /// Stable index (declaration order).
    pub fn index(self) -> usize {
        self as usize
    }

    /// The facility at `index` (`None` beyond the catalogue: a newer save).
    pub fn from_index(index: usize) -> Option<Facility> {
        Facility::ALL.get(index).copied()
    }

    /// Does it offer parking to everyone?
    pub fn is_parking(self) -> bool {
        matches!(self, Facility::CarPark | Facility::Garage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_is_in_facility_order_and_fits_a_block() {
        for (k, s) in CATALOGUE.iter().enumerate() {
            assert_eq!(s.facility.index(), k, "{}", s.name);
            assert_eq!(Facility::from_index(k), Some(s.facility));
            assert!(s.size[0] >= 1 && s.size[1] >= 1);
            assert!(s.size[1] as usize <= crate::balance::BLOCK_DEPTH as usize, "{}", s.name);
            assert!((0.0..=1.0).contains(&s.door) && (0.0..=1.0).contains(&s.access));
            assert!(s.price > 0 && s.upkeep > 0);
        }
    }
}

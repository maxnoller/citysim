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
    /// Fire engines that reach a fire in time (`services::cover`, by road
    /// travel time from the station).
    Fire,
    /// Police cars answering crime.
    Police,
    /// Ambulances and beds; clinics and hospitals also care for the people
    /// living within their area.
    Health,
    /// Refuse collected on rounds from a depot, tonnes a day
    /// (`services::waste`).
    Waste,
    /// School places for the children and young people within a school's
    /// catchment (`services::education`).
    Education,
}

impl Service {
    /// The services with a network along the roads, in the order they are
    /// worked out (water pumps need power, sewage follows the water used).
    pub const NETWORKED: [Service; 3] = [Service::Power, Service::Water, Service::Sewage];
    pub const ALL: [Service; 9] = [
        Service::Power,
        Service::Water,
        Service::Sewage,
        Service::Parking,
        Service::Fire,
        Service::Police,
        Service::Health,
        Service::Waste,
        Service::Education,
    ];
    /// The services that answer calls with vehicles from their stations
    /// (`services::cover`, `services::fleet`).
    pub const EMERGENCY: [Service; 3] = [Service::Fire, Service::Police, Service::Health];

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
            Service::Fire | Service::Police | Service::Health => "vehicles",
            Service::Waste => "t/day",
            Service::Education => "places",
        }
    }

    /// Its name in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Service::Power => "Power",
            Service::Water => "Water",
            Service::Sewage => "Sewage",
            Service::Parking => "Parking",
            Service::Fire => "Fire",
            Service::Police => "Police",
            Service::Health => "Health",
            Service::Waste => "Waste",
            Service::Education => "Education",
        }
    }

    /// Does it answer calls with vehicles (fire, police, ambulances)?
    pub fn is_emergency(self) -> bool {
        matches!(self, Service::Fire | Service::Police | Service::Health)
    }

    /// Its place in [`Service::EMERGENCY`] (per-service arrays of the
    /// emergency services).
    pub fn emergency_index(self) -> Option<usize> {
        Service::EMERGENCY.iter().position(|&s| s == self)
    }

    /// How it reaches the buildings it serves.
    pub fn reach(self) -> Reach {
        match self {
            Service::Power | Service::Water | Service::Sewage => Reach::Network,
            Service::Parking => Reach::Spaces,
            Service::Fire => Reach::Response(crate::balance::FIRE_COVER_S),
            Service::Police => Reach::Response(crate::balance::POLICE_COVER_S),
            Service::Health => Reach::Response(crate::balance::HEALTH_COVER_S),
            Service::Waste => Reach::Response(crate::balance::WASTE_ROUND_S),
            Service::Education => Reach::Response(crate::balance::SCHOOL_CATCHMENT_S[0]),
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
    /// (schools: not built yet).
    Road(f32),
    /// Within this many seconds of a station's vehicles (fire, police,
    /// ambulances): road travel time at their speed, times what their runs
    /// through traffic measured (`services::cover`).
    Response(f32),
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
    Safety,
    Health,
    Waste,
    Education,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Power,
        Group::Water,
        Group::Parking,
        Group::Transit,
        Group::Safety,
        Group::Health,
        Group::Waste,
        Group::Education,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Power => "Power",
            Group::Water => "Water & sewage",
            Group::Parking => "Parking",
            Group::Transit => "Public transport",
            Group::Safety => "Fire & police",
            Group::Health => "Health",
            Group::Waste => "Waste",
            Group::Education => "Education",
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
    FireStation,
    FireHq,
    PoliceStation,
    Clinic,
    Hospital,
    WasteDepot,
    Landfill,
    RecyclingYard,
    Incinerator,
    PrimarySchool,
    SecondarySchool,
    College,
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
    /// Vehicles it sends out at full funding (fire engines, police cars,
    /// ambulances: `services::fleet`).
    pub vehicles: u8,
    /// Beds for patients (clinics, hospitals).
    pub beds: u16,
    /// Everyday care for the people living within this many metres
    /// (clinics, hospitals: `land::health_care`), 0 for none.
    pub care_m: f32,
    /// Jobs it gives at full funding (staff: `Use::Public` places that pay
    /// no business tax).
    pub staff: u16,
    /// Refuse it takes in a day, tonnes (a tip: landfill, incinerator,
    /// recycling yard; `services::waste`), 0 for none.
    pub tip: f32,
    /// Refuse it holds before it is full, tonnes (landfills).
    pub holds: f32,
    /// School places at full funding (`services::education`).
    pub places: u16,
}

const POWER_SMALL: &[(Service, f32)] = &[(Service::Power, 0.05)];
const POWER_PUMP: &[(Service, f32)] = &[(Service::Power, 0.4)];
const POWER_WORKS: &[(Service, f32)] = &[(Service::Power, 0.6)];
const POWER_DEPOT: &[(Service, f32)] = &[(Service::Power, 0.15)];
const POWER_HOSPITAL: &[(Service, f32)] = &[(Service::Power, 0.3)];
const NOTHING: &[(Service, f32)] = &[];

/// The catalogue, in drawer order.
pub const CATALOGUE: [Spec; 25] = [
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 12,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 1,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 2,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 60,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 6,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 1,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 1,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 14,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 1,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 1,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 4,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        // (Drivers and fitters.)
        staff: 30,
        tip: 0.0,
        holds: 0.0,
        places: 0,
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
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        // (Drivers and fitters.)
        staff: 40,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::FireStation,
        name: "Fire station",
        blurb: "Two fire engines for the streets they reach in time",
        group: Group::Safety,
        size: [3, 3],
        door: 0.3,
        access: 0.3,
        price: 9_000,
        upkeep: 1_400,
        provides: Some((Service::Fire, 2.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 2,
        vehicles: 2,
        beds: 0,
        care_m: 0.0,
        staff: 14,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::FireHq,
        name: "Main fire station",
        blurb: "Five engines and a training yard: the brigade of a large town",
        group: Group::Safety,
        size: [4, 4],
        door: 0.25,
        access: 0.25,
        price: 26_000,
        upkeep: 3_600,
        provides: Some((Service::Fire, 5.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 4_000,
        storeys: 3,
        vehicles: 5,
        beds: 0,
        care_m: 0.0,
        staff: 36,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::PoliceStation,
        name: "Police station",
        blurb: "Three patrol cars that answer crime in the streets they reach",
        group: Group::Safety,
        size: [3, 2],
        door: 0.5,
        access: 0.85,
        price: 8_000,
        upkeep: 1_300,
        provides: Some((Service::Police, 3.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 400,
        storeys: 3,
        vehicles: 3,
        beds: 0,
        care_m: 0.0,
        staff: 18,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::Clinic,
        name: "Clinic",
        blurb: "Doctors for the neighbourhood, an ambulance and a few beds",
        group: Group::Health,
        size: [2, 2],
        door: 0.5,
        access: 0.8,
        price: 6_000,
        upkeep: 900,
        provides: Some((Service::Health, 1.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 300,
        storeys: 2,
        vehicles: 1,
        beds: 8,
        care_m: 450.0,
        staff: 12,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::Hospital,
        name: "Hospital",
        blurb: "Four ambulances, sixty beds and care for a whole district",
        group: Group::Health,
        size: [5, 4],
        door: 0.5,
        access: 0.15,
        price: 30_000,
        upkeep: 4_200,
        provides: Some((Service::Health, 4.0)),
        needs: POWER_HOSPITAL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 3_000,
        storeys: 5,
        vehicles: 4,
        beds: 60,
        care_m: 1_000.0,
        staff: 80,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::WasteDepot,
        name: "Refuse depot",
        blurb: "Four refuse lorries that empty the bins on their rounds",
        group: Group::Waste,
        size: [3, 3],
        door: 0.2,
        access: 0.6,
        price: 7_000,
        upkeep: 900,
        provides: Some((Service::Waste, 4.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 600,
        storeys: 1,
        vehicles: 4,
        beds: 0,
        care_m: 0.0,
        staff: 16,
        tip: 0.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::Landfill,
        name: "Landfill",
        blurb: "Buries the town's refuse until it is full: a poor neighbour",
        group: Group::Waste,
        size: [5, 5],
        door: 0.1,
        access: 0.1,
        price: 9_000,
        upkeep: 500,
        provides: None,
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 1,
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 6,
        tip: 400.0,
        holds: 2_500.0,
        places: 0,
    },
    Spec {
        facility: Facility::RecyclingYard,
        name: "Recycling yard",
        blurb: "Sorts what can be used again: less to bury",
        group: Group::Waste,
        size: [3, 3],
        door: 0.3,
        access: 0.7,
        price: 10_000,
        upkeep: 700,
        provides: None,
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 3_000,
        storeys: 1,
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 14,
        tip: 25.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::Incinerator,
        name: "Waste incinerator",
        blurb: "Burns refuse and makes a little power; smoke over the land around",
        group: Group::Waste,
        size: [4, 4],
        door: 0.2,
        access: 0.75,
        price: 28_000,
        upkeep: 1_600,
        provides: Some((Service::Power, 4.0)),
        needs: NOTHING,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.5,
        site: Site::Road,
        unlock: 6_000,
        storeys: 3,
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 24,
        tip: 60.0,
        holds: 0.0,
        places: 0,
    },
    Spec {
        facility: Facility::PrimarySchool,
        name: "Primary school",
        blurb: "Places for the children of the streets around it, six to ten",
        group: Group::Education,
        size: [3, 3],
        door: 0.5,
        access: 0.2,
        price: 12_000,
        upkeep: 1_100,
        provides: Some((Service::Education, 360.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 0,
        storeys: 2,
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 22,
        tip: 0.0,
        holds: 0.0,
        places: 360,
    },
    Spec {
        facility: Facility::SecondarySchool,
        name: "Secondary school",
        blurb: "Places for eleven to seventeen: the skills offices and good shops want",
        group: Group::Education,
        size: [4, 4],
        door: 0.5,
        access: 0.15,
        price: 26_000,
        upkeep: 2_300,
        provides: Some((Service::Education, 700.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 1_500,
        storeys: 3,
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 45,
        tip: 0.0,
        holds: 0.0,
        places: 700,
    },
    Spec {
        facility: Facility::College,
        name: "College",
        blurb: "Places for young adults from the whole town: the professions",
        group: Group::Education,
        size: [5, 4],
        door: 0.5,
        access: 0.2,
        price: 48_000,
        upkeep: 3_800,
        provides: Some((Service::Education, 900.0)),
        needs: POWER_SMALL,
        store: 0.0,
        fuel_per_unit: 0.0,
        pollution: 0.0,
        site: Site::Road,
        unlock: 6_000,
        storeys: 4,
        vehicles: 0,
        beds: 0,
        care_m: 0.0,
        staff: 70,
        tip: 0.0,
        holds: 0.0,
        places: 900,
    },
];

impl Facility {
    pub const ALL: [Facility; 25] = [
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
        Facility::FireStation,
        Facility::FireHq,
        Facility::PoliceStation,
        Facility::Clinic,
        Facility::Hospital,
        Facility::WasteDepot,
        Facility::Landfill,
        Facility::RecyclingYard,
        Facility::Incinerator,
        Facility::PrimarySchool,
        Facility::SecondarySchool,
        Facility::College,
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

    /// Does it send refuse lorries on rounds?
    pub fn is_depot(self) -> bool {
        self == Facility::WasteDepot
    }

    /// The level of school it is, if it is one.
    pub fn school_level(self) -> Option<crate::Education> {
        match self {
            Facility::PrimarySchool => Some(crate::Education::Primary),
            Facility::SecondarySchool => Some(crate::Education::Secondary),
            Facility::College => Some(crate::Education::Higher),
            _ => None,
        }
    }

    /// Does it take refuse in (landfill, incinerator, recycling yard)?
    pub fn is_tip(self) -> bool {
        self.spec().tip > 0.0
    }

    /// The emergency service it sends vehicles for, if any.
    pub fn emergency(self) -> Option<Service> {
        self.spec().provides.map(|p| p.0).filter(|s| s.is_emergency())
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

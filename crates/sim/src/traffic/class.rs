//! Vehicle classes: what kind of vehicle makes a trip, chosen when it sets off, and what that means on the road
//! (body size, acceleration, speed through turns).

use serde::{Deserialize, Serialize};

use super::{Place, TripPurpose};
use crate::{World, balance};

/// What a vehicle is. Renderers draw each class at its body size
/// (`dims`); the rules space, accelerate and turn it by its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum VehicleClass {
    /// A small hatchback.
    Compact,
    /// A saloon or SUV.
    #[default]
    Car,
    /// An estate, people carrier or pickup.
    Estate,
    /// A box van: households moving, small deliveries.
    Van,
    /// A rigid delivery lorry (industry to shops).
    Lorry,
    /// A long rigid lorry (imports and exports by the highway).
    LongLorry,
    /// A 12 m bus (a line's vehicle, `transit`).
    Bus,
    /// An 18 m articulated bus.
    ArticBus,
    /// A 30 m tram (on track only, `transit::track`).
    Tram,
    /// A fire engine (`services::fleet`).
    FireEngine,
    /// A police patrol car.
    PoliceCar,
    /// An ambulance.
    Ambulance,
    /// A refuse collection lorry.
    RefuseLorry,
}

impl VehicleClass {
    pub const ALL: [VehicleClass; 13] = [
        VehicleClass::Compact,
        VehicleClass::Car,
        VehicleClass::Estate,
        VehicleClass::Van,
        VehicleClass::Lorry,
        VehicleClass::LongLorry,
        VehicleClass::Bus,
        VehicleClass::ArticBus,
        VehicleClass::Tram,
        VehicleClass::FireEngine,
        VehicleClass::PoliceCar,
        VehicleClass::Ambulance,
        VehicleClass::RefuseLorry,
    ];
    /// The classes older saves know (block 14 writes the others as one of
    /// these: [`VehicleClass::in_old_saves`]).
    pub const OLD: usize = 7;

    fn index(self) -> usize {
        self as usize
    }

    /// Body length and width, metres (`balance::VEHICLE_BODY_M`).
    pub fn dims(self) -> [f32; 2] {
        balance::VEHICLE_BODY_M[self.index()]
    }

    /// Acceleration, m/s².
    pub fn acceleration(self) -> f32 {
        balance::VEHICLE_ACCELERATION[self.index()]
    }

    /// Speed through turns and round rings, as a share of a car's.
    pub fn turn_factor(self) -> f32 {
        balance::VEHICLE_TURN_SPEED[self.index()]
    }

    /// A city service's vehicle (`services::fleet`).
    pub fn is_service(self) -> bool {
        matches!(
            self,
            VehicleClass::FireEngine | VehicleClass::PoliceCar | VehicleClass::Ambulance | VehicleClass::RefuseLorry
        )
    }

    /// The class an older build reads in its place (a save's block 14).
    pub fn in_old_saves(self) -> VehicleClass {
        match self {
            VehicleClass::FireEngine | VehicleClass::RefuseLorry => VehicleClass::Lorry,
            VehicleClass::PoliceCar => VehicleClass::Estate,
            VehicleClass::Ambulance => VehicleClass::Van,
            c => c,
        }
    }

    /// A lorry-sized body: lorries, and the fire engine and refuse lorry
    /// built on their chassis (no turn pockets: too wide beside the inner
    /// lane; slow away from the line). Vans on deliveries are told by the
    /// trip.
    pub fn is_lorry(self) -> bool {
        matches!(
            self,
            VehicleClass::Lorry | VehicleClass::LongLorry | VehicleClass::FireEngine | VehicleClass::RefuseLorry
        )
    }

    /// A line's vehicle (`transit`).
    pub fn is_transit(self) -> bool {
        matches!(self, VehicleClass::Bus | VehicleClass::ArticBus | VehicleClass::Tram)
    }

    /// A tram: it keeps to its track's lane (`drive::tram_lane`) and is given priority at signals.
    pub fn is_tram(self) -> bool {
        self == VehicleClass::Tram
    }

    /// Lower-case name for the interface.
    pub fn name(self) -> &'static str {
        match self {
            VehicleClass::Compact => "compact car",
            VehicleClass::Car => "car",
            VehicleClass::Estate => "estate car",
            VehicleClass::Van => "van",
            VehicleClass::Lorry => "lorry",
            VehicleClass::LongLorry => "long lorry",
            VehicleClass::Bus => "bus",
            VehicleClass::ArticBus => "articulated bus",
            VehicleClass::Tram => "tram",
            VehicleClass::FireEngine => "fire engine",
            VehicleClass::PoliceCar => "police car",
            VehicleClass::Ambulance => "ambulance",
            VehicleClass::RefuseLorry => "refuse lorry",
        }
    }
}

/// A stable number in `0..1` from a seed (the same household always gets
/// the same answer).
fn unit(seed: u32, salt: u32) -> f32 {
    let mut x = seed ^ salt;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// The class of the vehicle a trip goes in: goods to or from the highway
/// in a long lorry, a lorry or a van (`IMPORT_VAN_LORRY_SHARES`), other
/// goods in a lorry or a van (`DELIVERY_VAN_SHARE`), a household moving in
/// a van, everyone else in their household's own car: the one the driver
/// has (`parking::car_of`, by its looks seed, so a car is the same parked
/// and driving), else by the household's seed (`seed` when there is none).
pub fn class_for(
    world: &World,
    purpose: TripPurpose,
    from: Place,
    to: Place,
    citizen: Option<crate::CitizenId>,
    seed: u32,
) -> VehicleClass {
    match purpose {
        TripPurpose::Goods if from == Place::Entry || to == Place::Entry => {
            // From and to the highway: long lorries, and as many parcels
            // and part loads in vans and rigid lorries.
            let [van, lorry] = balance::IMPORT_VAN_LORRY_SHARES;
            let x = unit(seed, 0x2f6a_91c3);
            if x < van {
                VehicleClass::Van
            } else if x < van + lorry {
                VehicleClass::Lorry
            } else {
                VehicleClass::LongLorry
            }
        }
        TripPurpose::Goods => {
            // A pedestrian street lets in delivery vans only (a lorry could
            // not pass the cars on its one way).
            let on_foot_street = [from, to].into_iter().any(|p| {
                super::resolve(world, p)
                    .and_then(|a| world.roads.segments.get(a.segment))
                    .is_some_and(|s| s.kind.pedestrian())
            });
            if on_foot_street || unit(seed, 0x6b1d_5a3f) < balance::DELIVERY_VAN_SHARE {
                VehicleClass::Van
            } else {
                VehicleClass::Lorry
            }
        }
        TripPurpose::MoveIn | TripPurpose::MoveOut => VehicleClass::Van,
        _ => {
            if let Some(car) = citizen
                .and_then(|c| crate::parking::car_of(world, c))
                .and_then(|k| world.parking.cars.get(&k))
            {
                return private_car(car.seed);
            }
            let hh = citizen
                .and_then(|c| world.citizens.get(c))
                .and_then(|c| world.households.get(c.household))
                .map_or(seed, |h| h.seed);
            private_car(hh)
        }
    }
}

/// The class of a household's own car, by its seed (a parked car's
/// `parking::Car::seed`: drawn at this class's size, it fits a kerb bay and
/// a lot's row, `balance::KERB_SPOT_M`, `LOT_ROW_M`).
pub fn private_car(household_seed: u32) -> VehicleClass {
    let [compact, car, _] = balance::PRIVATE_CAR_SHARES;
    let x = unit(household_seed, 0x51ed_270b);
    if x < compact {
        VehicleClass::Compact
    } else if x < compact + car {
        VehicleClass::Car
    } else {
        VehicleClass::Estate
    }
}

/// The class of vehicle `id` (a car when there is none).
pub fn vehicle_class(world: &World, id: super::VehicleId) -> VehicleClass {
    world.vehicles.get(id).map_or(VehicleClass::Car, |v| v.class)
}

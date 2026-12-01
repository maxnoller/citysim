//! Land value and what the fields do to the city.
//!
//! The fields (`fields`) say, per 16 m of land, how loud and how dirty it is
//! and what is near. This module turns that into:
//! * the **land value** of a spot ([`value`], kept per cell by the fields);
//! * the **desirability** of a spot for what would grow there
//!   ([`desirability`]: the one place growth asks): homes mind the air and
//!   the noise fully, shops and offices less, industry not at all;
//! * what rent a home costs and what tax a business pays there
//!   ([`rent_factor`], [`tax_factor`]);
//! * how its residents feel about it and how healthy they are
//!   ([`surroundings`], [`health`]);
//! * the words for it ([`reasons`], read by `inspect::land`).
//!
//! The hooks for city services, schools and what is not built yet ([`Hooks`]:
//! public transport) are read here and nowhere else.

use crate::fields::Layer;
use crate::{BuildingId, World, Zone, balance};

/// What raises and lowers the value of a spot, as the fields hold it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LandParts {
    /// The day's noise (dB(A), at least the town's hum) and air (points).
    pub noise_db: f32,
    pub air: f32,
    pub ground: f32,
    /// 1 on the spot .. 0 out of reach: parks and squares; shops,
    /// cafés and bars; workplaces; the town centre and pedestrian streets;
    /// a works; the river.
    pub green: f32,
    pub shops: f32,
    pub work: f32,
    pub centre: f32,
    pub works: f32,
    pub water: f32,
    /// How fouled the river is here (0 clean .. 1: untreated sewage let
    /// in upstream, [`foul_at`]): its bank smells instead of pleasing.
    pub foul: f32,
    pub hooks: Hooks,
}

/// What raises land value from services within reach (0..1 each). `services`
/// is the power and water coverage (buildings near served with both, the
/// fields' `Served` layer); `schools` the catchments of primary and
/// secondary schools (`services::cover::schools_at`); public transport will
/// fill its own in [`Hooks::at`]. The value formula weighs them
/// (`balance::VALUE_SERVICES`, `VALUE_SCHOOLS`, `VALUE_TRANSIT`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hooks {
    pub services: f32,
    pub schools: f32,
    pub transit: f32,
    /// Crime nearby (0..1: `services::crime_at`), taken off.
    pub crime: f32,
    /// Refuse piling up nearby (0..1: `services::waste::waste_at`), taken
    /// off.
    pub waste: f32,
}

impl Hooks {
    /// Coverage at a position by what the fields do not hold: public
    /// transport (`transit::coverage`, from the stops and how often a vehicle
    /// calls). (The utilities' coverage is the fields' `Served` layer, the
    /// schools' `services::cover::schools_at`.)
    pub fn at(cover: &crate::transit::Cover, pos: [f32; 2]) -> Hooks {
        Hooks {
            transit: cover.at(pos),
            ..Hooks::default()
        }
    }
}

/// How bad `x` is between `ok` (0) and `bad` (1).
pub fn pen(x: f32, ok: f32, bad: f32) -> f32 {
    ((x - ok) / (bad - ok)).clamp(0.0, 1.0)
}

impl LandParts {
    pub fn noise_pen(&self) -> f32 {
        pen(self.noise_db, balance::NOISE_QUIET_DB, balance::NOISE_LOUD_DB)
    }
    pub fn air_pen(&self) -> f32 {
        pen(self.air, balance::AIR_CLEAN, balance::AIR_BAD)
    }
    pub fn ground_pen(&self) -> f32 {
        pen(self.ground, balance::GROUND_OK, balance::GROUND_BAD)
    }

    /// What is near, as value (before pollution).
    fn amenity(&self) -> f32 {
        let h = &self.hooks;
        balance::VALUE_BASE + balance::VALUE_GREEN * self.green + balance::VALUE_WATER * self.water * (1.0 - self.foul)
            - balance::VALUE_FOUL * self.water * self.foul
            + balance::VALUE_SHOPS * self.shops
            + balance::VALUE_WORK * self.work
            + balance::VALUE_CENTRE * self.centre
            + balance::VALUE_SERVICES * h.services
            + balance::VALUE_SCHOOLS * h.schools
            + balance::VALUE_TRANSIT * h.transit
            - balance::VALUE_CRIME * h.crime
            - balance::VALUE_WASTE * h.waste
            - balance::VALUE_WORKS * self.works
    }

    /// What pollution takes off.
    fn pollution(&self) -> f32 {
        balance::VALUE_NOISE * self.noise_pen()
            + balance::VALUE_AIR * self.air_pen()
            + balance::VALUE_GROUND * self.ground_pen()
    }
}

/// Land value (0..1) of a spot with these parts.
pub fn value(p: &LandParts) -> f32 {
    (p.amenity() - p.pollution()).clamp(0.0, 1.0)
}

/// The river beyond the west edge of the map, 0..1 (1 on the bank).
pub fn water_at(pos: [f32; 2]) -> f32 {
    const RIVER_X_M: f32 = -45.0;
    (1.0 - (pos[0] - RIVER_X_M) / balance::REACH_WATER_M).clamp(0.0, 1.0)
}

/// How fouled the river is at the latitude of `pos` (0..1): the untreated
/// sewage let in upstream (`services::Services::river`, outfalls with what
/// they let out; the river flows towards +y), against what fouls it fully.
pub fn foul_at(river: &[([f32; 2], f32)], pos: [f32; 2]) -> f32 {
    let m: f32 = river.iter().filter(|&&(p, _)| p[1] < pos[1]).map(|&(_, m)| m).sum();
    (m / balance::RIVER_FOUL_M3H).clamp(0.0, 1.0)
}

/// The parts at a position, as the fields hold them now.
pub fn parts_at(world: &World, pos: [f32; 2]) -> LandParts {
    let f = &world.fields;
    LandParts {
        noise_db: f.at(Layer::NoiseDay, pos).max(balance::NOISE_FLOOR_DB),
        air: f.at(Layer::AirDay, pos),
        ground: f.at(Layer::Ground, pos),
        green: f.at(Layer::Green, pos),
        shops: f.at(Layer::Shops, pos),
        work: f.at(Layer::Work, pos),
        centre: f.at(Layer::Centre, pos),
        works: f.at(Layer::Works, pos),
        water: water_at(pos),
        foul: foul_at(&world.services.river, pos),
        hooks: Hooks {
            services: f.at(Layer::Served, pos),
            crime: crate::services::crime_at(world, pos),
            waste: crate::services::waste::waste_at(world, pos),
            schools: crate::services::cover::schools_at(world, pos),
            ..Hooks::at(&crate::transit::cover(world), pos)
        },
    }
}

/// Land value at a position (the fields' slowly followed value).
pub fn value_at(world: &World, pos: [f32; 2]) -> f32 {
    world.fields.at(Layer::Value, pos)
}

/// Where a building's land is read: the middle of what is built (its front
/// rows).
pub fn spot_of(b: &crate::Building) -> [f32; 2] {
    let fp = b.footprint;
    let f = [libm::cosf(fp.rotation), libm::sinf(fp.rotation)];
    let lot = fp.size[1] as f32 * crate::CELL_SIZE;
    let built = fp.size[1].min(balance::BUILT_DEPTH) as f32 * crate::CELL_SIZE;
    let a = lot * 0.5 - built * 0.5;
    [fp.center[0] + f[0] * a, fp.center[1] + f[1] * a]
}

/// How much what grows on zone `z` wants to stand at a spot (0..1): **the
/// one place** where the fields become a preference. Homes: the land value
/// itself (they mind noise and dirt fully). Shops and offices: the town
/// centre, other shops and work near count most, pollution a third as much.
/// The town centre: both. Industry: cheap land away from the centre, and
/// pollution not at all.
pub fn desirability(z: Zone, p: &LandParts, value: f32) -> f32 {
    let business = || {
        (balance::VALUE_BASE + 0.22 * p.centre + 0.16 * p.shops + 0.10 * p.work + 0.05 * p.green
            - balance::ENV_WEIGHT_BUSINESS * p.pollution())
        .clamp(0.0, 1.0)
    };
    match z {
        Zone::Residential | Zone::Houses => value,
        Zone::Commercial => business(),
        Zone::Mixed => 0.5 * (value + business()),
        Zone::Industrial => (0.75 - 0.35 * p.amenity().clamp(0.0, 1.0)).clamp(0.0, 1.0),
        Zone::Square => 0.0,
    }
}

/// Desirability of a spot for zone `z` now.
pub fn desirability_at(world: &World, z: Zone, pos: [f32; 2]) -> f32 {
    desirability(z, &parts_at(world, pos), value_at(world, pos))
}

/// Desirability of a building where it stands, for what it is.
pub fn building_desirability(world: &World, id: BuildingId) -> f32 {
    world
        .buildings
        .get(id)
        .map_or(0.0, |b| desirability_at(world, b.zone, spot_of(b)))
}

/// May a building whose land has desirability `d` grow to `level`?
pub fn level_allowed(z: Zone, level: u8, d: f32) -> bool {
    if z == Zone::Industrial || level <= 1 {
        return true;
    }
    d >= balance::LEVEL_NEEDS[(level.min(3) - 2) as usize]
}

/// Rent follows land value (times this).
pub fn rent_factor(world: &World, home: BuildingId) -> f32 {
    let v = world
        .buildings
        .get(home)
        .map_or(balance::VALUE_UNKNOWN, |b| value_at(world, spot_of(b)));
    balance::RENT_LAND[0] + balance::RENT_LAND[1] * v
}

/// A business pays tax on the value of where it stands (times this).
pub fn tax_factor(world: &World, b: &crate::Building) -> f32 {
    balance::TAX_LAND[0] + balance::TAX_LAND[1] * value_at(world, spot_of(b))
}

/// How the residents of a home feel about its air and noise (0..1).
pub fn surroundings(p: &LandParts) -> f32 {
    (1.0 - balance::SURROUNDINGS_NOISE * p.noise_pen() - balance::SURROUNDINGS_AIR * p.air_pen()).clamp(0.0, 1.0)
}

/// Health care within reach of a home (0..1). **The hook** for health
/// services: a clinic's or hospital's area raises its residents' health
/// towards full (`services::care_at`).
pub fn health_care(world: &World, pos: [f32; 2]) -> f32 {
    crate::services::care_at(world, pos)
}

/// How healthy the residents of a home are (0..1): mostly the air, the
/// ground and the noise at night; care within reach makes up for part of it.
pub fn health(world: &World, pos: [f32; 2], p: &LandParts) -> f32 {
    let h = (1.0
        - balance::HEALTH_AIR * p.air_pen()
        - balance::HEALTH_GROUND * p.ground_pen()
        - balance::HEALTH_NOISE * p.noise_pen())
    .clamp(0.0, 1.0);
    h + (1.0 - h) * health_care(world, pos)
}

/// Quantised as the save keeps it (happiness parts travel as bytes).
pub(crate) fn q8(v: f32) -> f32 {
    libm::roundf(v.clamp(0.0, 1.0) * 250.0) / 250.0
}

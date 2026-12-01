//! Buildings appearing, densifying and being abandoned on zoned land.
//!
//! # Lots
//!
//! A building stands on cells of one zoning lattice and always fronts a
//! road: the cells along its front side (`facing`, in lattice axes) are in
//! the front row of a block of that road. Blocks are `BLOCK_DEPTH` (6) cells
//! deep: a front row and the rows behind it. Growth only starts buildings on
//! front-row cells whose road is connected to the highway; the lot takes the
//! front cell and the whole rows of free zoned cells of the same zone behind
//! it, up to the block depth (land nearer another road is left to that
//! road's lots). The front `BUILT_DEPTH` (2) rows hold the building, the
//! rest is its yard. At level 2+ a one-wide lot may widen to two into free
//! cells beside it (commercial and industrial lots may start two wide).
//! Back-row cells that no front lot can absorb stay empty. Corner cells of
//! a shared lattice front two roads; the lot picks one (preferring a deep
//! lot, then a random rotation).
//!
//! Every `GROWTH_INTERVAL_TICKS` each zone accumulates `demand *
//! GROWTH_PER_HOUR` growth events; each event builds one building on a
//! random zoned, empty cell with road access to the highway, or (sometimes,
//! or when no land is left) upgrades a full building one level. Buildings
//! that stayed empty for several midnights, or that have been cut off from
//! the highway for longer than `ABANDON_UNREACHABLE_GRACE_TICKS` (checked
//! every in-game hour), are abandoned and removed (the zoning stays).

use serde::{Deserialize, Serialize};

use crate::derived::zone_index;
use crate::lots;
pub use crate::lots::{front_cells, has_frontage, place_cells};
use crate::side::SideTable;
use crate::{Building, BuildingId, Form, Use, UseSlot, Uses, World, Zone, balance, households};

/// Per-building bookkeeping not needed by renderers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BuildingMeta {
    /// Consecutive midnights with nobody in it.
    pub empty_days: u8,
    /// Consecutive midnights without a road connection to the highway.
    /// Informational; abandonment uses `unreachable_since`.
    pub unreachable_days: u8,
    /// Tick at which the building was first found without a road
    /// connection to the highway (checked every
    /// `balance::REACHABILITY_CHECK_INTERVAL_TICKS`); `None` while
    /// connected. The building is abandoned once
    /// `balance::ABANDON_UNREACHABLE_GRACE_TICKS` have passed since.
    /// (Saved in the save file's extension block.)
    #[serde(skip)]
    pub unreachable_since: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GrowthState {
    /// Pending growth events per zone `[R, C, I]`.
    pub acc: [f32; 3],
    /// Pending growth events of the town centre (`Zone::Mixed`; saved in
    /// the extension block).
    #[serde(skip)]
    pub acc_mixed: f32,
    /// Pending growth events of houses (`Zone::Houses`; saved in the
    /// extension block).
    #[serde(skip)]
    pub acc_houses: f32,
    /// Pending move-ins (used by `households`).
    pub move_in_acc: f32,
    pub meta: SideTable<BuildingId, BuildingMeta>,
    /// Buildings abandoned so far.
    pub abandoned_total: u32,
    /// Smoothed residential demand ignoring empty housing: how much
    /// newcomers want to move in (`demand` module).
    pub attractiveness: f32,
    /// Second-row buildings of format-3 saves merged into the lot in front on
    /// load.
    pub legacy_lots_merged: u32,
}

fn demand_of(world: &World, z: Zone) -> f32 {
    world.demand.of(z)
}

/// Pending growth events of zone `z` (the town centre's travels in the
/// save's extension block).
fn acc_mut(g: &mut GrowthState, z: Zone) -> &mut f32 {
    match z {
        Zone::Mixed | Zone::Square => &mut g.acc_mixed,
        Zone::Houses => &mut g.acc_houses,
        _ => &mut g.acc[zone_index(z)],
    }
}

pub(crate) fn tick(world: &mut World) {
    // Every hour at half past (the day's count at 00:30: the step at
    // midnight only books the day, #29).
    let every = balance::REACHABILITY_CHECK_INTERVAL_TICKS;
    if world.time.tick % every == every / 2 {
        abandon(world);
    }
    // (Half an interval off the hour: the step at midnight only books the
    // day.)
    if world.time.tick % balance::GROWTH_INTERVAL_TICKS != balance::GROWTH_INTERVAL_TICKS / 2 {
        return;
    }
    round(world);
}

/// One round of growth events: each growing zone's demand added to its
/// accumulator, and a building spawned or levelled up for each whole one
/// (every `GROWTH_INTERVAL_TICKS`; benchmarks may run more,
/// `scenarios::grow_more`).
pub(crate) fn round(world: &mut World) {
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    world.cache.ensure_zoning(&world.zoning);
    let per_tick = balance::GROWTH_INTERVAL_TICKS as f32 / balance::TICKS_PER_HOUR as f32;
    // Houses grow from the housing stream (one housing demand for both
    // densities): see `housing_pick`.
    world.growth.acc_houses = 0.0;
    for z in Zone::GROWING.into_iter().filter(|&z| z != Zone::Houses) {
        let zi = zone_index(z);
        // A town without land of a newer zone zoned or built does not draw
        // for it.
        let built = match z {
            Zone::Mixed => world.stats.buildings_mixed,
            Zone::Houses => world.stats.buildings_houses,
            _ => 1,
        };
        if built == 0 && world.cache.candidates(&world.zoning, z).is_empty() {
            *acc_mut(&mut world.growth, z) = 0.0;
            continue;
        }
        let d = demand_of(world, z).max(0.0);
        let acc = acc_mut(&mut world.growth, z);
        *acc = if d > 0.0 {
            (*acc + d * balance::GROWTH_PER_HOUR[zi] * per_tick).min(3.0)
        } else {
            0.0
        };
        while *acc_mut(&mut world.growth, z) >= 1.0 {
            *acc_mut(&mut world.growth, z) -= 1.0;
            let upgrade_first = world.rng.next_f32() < balance::UPGRADE_SHARE;
            // Housing: town housing or houses, by the land each has.
            let (z, other) = if z == Zone::Residential {
                housing_pick(world)
            } else {
                (z, None)
            };
            let ok = if upgrade_first {
                upgrade(world, z) || spawn(world, z)
            } else {
                let built = spawn(world, z);
                built || upgrade(world, z)
            } || other.is_some_and(|o| spawn(world, o) || upgrade(world, o));
            let z = if z == Zone::Houses { Zone::Residential } else { z };
            if !ok {
                let a = acc_mut(&mut world.growth, z);
                *a = a.min(0.0);
                break;
            }
        }
    }
}

/// What grows on land of zone `z`, from the street up: the uses of a
/// building of `level` with `area` built cells, each with its capacity
/// (`balance::CAPACITY_PER_CELL`; the town centre's
/// `MIXED_*_PER_CELL`: a shop floor, or offices for
/// `MIXED_OFFICE_GROUND_PERCENT` of buildings by `seed`, offices above it
/// at level 3, flats above).
pub fn uses_for(z: Zone, level: u8, area: u32, seed: u32) -> Uses {
    let l = (level.clamp(1, 3) - 1) as usize;
    let per_cell = |z: Zone| balance::CAPACITY_PER_CELL[zone_index(z)][l];
    let one = |u: Use, z: Zone| UseSlot::new(u, per_cell(z) * area);
    match z {
        Zone::Residential => Uses::of(&[one(Use::Homes, z)]),
        Zone::Houses => Uses::of(&[UseSlot::new(
            Use::Homes,
            homes_on(balance::HOMES_PER_CELL[Form::Detached.index()][l], area),
        )]),
        Zone::Commercial => Uses::of(&[one(Use::Shops, z)]),
        Zone::Industrial => Uses::of(&[one(Use::Industry, z)]),
        Zone::Square => Uses::default(),
        Zone::Mixed => {
            let offices_below = seed % 100 < balance::MIXED_OFFICE_GROUND_PERCENT;
            let shops = UseSlot::new(Use::Shops, balance::MIXED_SHOPS_PER_CELL[l] * area);
            let offices = UseSlot::new(Use::Offices, balance::MIXED_OFFICES_PER_CELL[l] * area);
            let homes = UseSlot::new(Use::Homes, homes_on(balance::MIXED_HOMES_PER_CELL[l], area));
            let mut v = Vec::with_capacity(3);
            if offices_below {
                v.push(UseSlot::new(Use::Offices, (shops.capacity + offices.capacity).max(1)));
            } else {
                v.push(shops);
                if offices.capacity > 0 {
                    v.push(offices);
                }
            }
            v.push(homes);
            Uses::of(&v)
        }
    }
}

/// Which housing zone a housing growth event goes to: town housing or
/// houses in proportion to their growth candidates (a draw only when both
/// have land), and the other one to try if it cannot grow.
fn housing_pick(world: &mut World) -> (Zone, Option<Zone>) {
    let h = world.cache.candidates(&world.zoning, Zone::Houses).len();
    if h == 0 && world.stats.buildings_houses == 0 {
        return (Zone::Residential, None);
    }
    let r = world.cache.candidates(&world.zoning, Zone::Residential).len();
    if r == 0 {
        return (Zone::Houses, Some(Zone::Residential));
    }
    if world.rng.below((r + h) as u32) < h as u32 {
        (Zone::Houses, Some(Zone::Residential))
    } else {
        (Zone::Residential, Some(Zone::Houses))
    }
}

/// The form of a building of zone `z` at `level` on `fp` (fronting
/// `facing`), `was` its form before an upgrade. The zone decides the
/// density; within it the form follows the lot and the neighbours:
/// * houses: detached, or semi-detached beside a detached or semi-detached
///   house; they stay so at every level (better houses, not taller ones);
/// * town housing: terraces at levels 1 and 2, a row of flats at level 3
///   (a corner block on a corner lot);
/// * town centre and shops: a row of the perimeter block, a corner
///   building on a corner lot;
/// * industry: free-standing works.
pub fn form_for(
    world: &World,
    z: Zone,
    level: u8,
    fp: &crate::Footprint,
    facing: crate::Facing,
    was: Option<Form>,
) -> Form {
    let corner = lots::front_cells(fp, facing)
        .first()
        .and_then(|&c| world.zoning.cell(c))
        .is_some_and(|x| x.fronts.count_ones() >= 2);
    let row = if corner { Form::Corner } else { Form::Row };
    match z {
        Zone::Industrial | Zone::Square => Form::Detached,
        Zone::Commercial | Zone::Mixed => row,
        Zone::Residential if level >= 3 => row,
        Zone::Residential => Form::Terrace,
        Zone::Houses => match was {
            Some(f @ (Form::Detached | Form::Semi)) => f,
            _ if beside_detached(world, fp, facing) => Form::Semi,
            _ => Form::Detached,
        },
    }
}

/// Is a detached house the next lot along the front of `fp`?
fn beside_detached(world: &World, fp: &crate::Footprint, facing: crate::Facing) -> bool {
    let front = lots::front_cells(fp, facing);
    front.iter().any(|&c| {
        crate::Facing::ALL
            .into_iter()
            .filter(|&f| f != facing && f != crate::blocks::opposite(facing))
            .filter_map(|f| world.zoning.cell(c.step(f))?.building)
            .any(|id| {
                let b = &world.buildings[id];
                b.zone == Zone::Houses && matches!(b.form, Form::Detached | Form::Semi)
            })
    })
}

/// What grows on land of zone `z` in `form` at `level` on `area` built
/// cells: housing by form (`balance::HOMES_PER_CELL`), everything else as
/// [`uses_for`].
pub fn uses_for_form(z: Zone, form: Form, level: u8, area: u32, seed: u32) -> Uses {
    if !z.housing() {
        return uses_for(z, level, area, seed);
    }
    let l = (level.clamp(1, 3) - 1) as usize;
    let n = homes_on(balance::HOMES_PER_CELL[form.index()][l], area);
    // A house on land zoned for houses has room for two, however small
    // its footprint.
    let n = if z == Zone::Houses {
        n.max(balance::HOUSE_MIN_RESIDENTS)
    } else {
        n
    };
    Uses::one(Use::Homes, n)
}

/// Residents of homes at `per_cell` on `area` built cells: rounded to whole
/// residents, at least one.
pub fn homes_on(per_cell: f32, area: u32) -> u32 {
    (libm::roundf(per_cell * area as f32) as u32).max(1)
}

/// A free cell of zone `z`.
fn free_for(world: &World, c: crate::zoning::CellRef, z: Zone) -> bool {
    world.zoning.cell(c).is_some_and(|x| x.free() && x.zone == Some(z))
}

fn spawn(world: &mut World, z: Zone) -> bool {
    let n = world.cache.candidates(&world.zoning, z).len();
    if n == 0 {
        return false;
    }
    // A few random free candidates (the list also holds built-up cells),
    // or the next free one after the last try; of those found, the most
    // desirable land (`land::desirability`).
    let mut found: Vec<crate::zoning::CellRef> = Vec::new();
    let mut at = 0;
    for _ in 0..24 {
        at = world.rng.below(n as u32) as usize;
        let c = world.cache.candidates_built(z)[at];
        if free_for(world, c, z) && !found.contains(&c) {
            found.push(c);
            if found.len() >= balance::GROWTH_CHOICES {
                break;
            }
        }
    }
    // (Not again while no cell was let go since a look found none.)
    let zi = zone_index(z);
    let now = world.cache.cells_freed;
    if found.is_empty() && world.cache.none_free[zi] != Some(now) {
        let list = world.cache.candidates_built(z);
        match (0..n).map(|k| list[(at + k) % n]).find(|&c| free_for(world, c, z)) {
            Some(c) => found.push(c),
            None => world.cache.none_free[zi] = Some(now),
        }
    }
    // The clearly more desirable first (`balance::GROWTH_CLEARLY_BETTER`;
    // else in the order drawn); the next if no lot fits there.
    let mut ranked: Vec<(f32, crate::zoning::CellRef)> = found
        .iter()
        .filter_map(|&c| Some((crate::land::desirability_at(world, z, world.zoning.cell_center(c)?), c)))
        .collect();
    if ranked.len() > 1 && ranked[1].0 > ranked[0].0 + balance::GROWTH_CLEARLY_BETTER {
        ranked.swap(0, 1);
    }
    let wide = world.rng.below(100) < balance::BIG_FOOTPRINT_PERCENT[zi];
    let Some((_, lot)) = ranked
        .iter()
        .find_map(|&(_, c)| Some((c, lots::plan(world, c, z, wide)?)))
    else {
        return false;
    };
    let (footprint, facing) = (lot.footprint, lot.facing);
    let form = form_for(world, z, 1, &footprint, facing, None);
    let b = Building {
        zone: z,
        footprint,
        level: 1,
        uses: Uses::default(),
        facing,
        seed: world.rng.next_u64() as u32,
        created_tick: world.time.tick,
        form,
        placed: None,
    };
    debug_assert!(
        has_frontage(world, &footprint, facing),
        "{footprint:?} {facing:?} has no frontage"
    );
    let mut b = b;
    b.uses = uses_for_form(z, form, 1, footprint.built_area(), b.seed);
    let id = world.buildings.insert(b);
    world.cache.buildings_ix.touch(crate::idmap::key_index(id));
    world.growth.meta.insert(id, BuildingMeta::default());
    world.versions.buildings += 1;
    crate::changes::note(
        world,
        crate::changes::Kind::Buildings,
        crate::changes::footprint_area(&footprint),
    );
    lots::take(world, id, lot);
    crate::errands::stock_up(world, id);
    true
}

fn upgrade(world: &mut World, z: Zone) -> bool {
    let zi = zone_index(z);
    let now = world.time.tick;
    let full: Vec<BuildingId> = world
        .buildings
        .iter()
        .filter(|(_, b)| {
            // (A house is full with its household in it.)
            b.zone == z
                && b.level < balance::MAX_LEVEL[zi]
                && (b.uses.occupants() as f32
                    >= b.uses.iter().map(|u| u.capacity).sum::<u32>() as f32 * balance::UPGRADE_MIN_FULL
                    || (b.one_household() && b.residents() > 0))
                && now.saturating_sub(b.created_tick) >= balance::UPGRADE_MIN_AGE_TICKS
        })
        .map(|(id, _)| id)
        .collect();
    if full.is_empty() {
        return false;
    }
    // From one of them at random, the first (in order, round) that its
    // services and land let grow (`services::can_upgrade`,
    // `land::level_allowed`): the land is weighed only for the ones looked at.
    let start = world.rng.below(full.len() as u32) as usize;
    let Some(id) = (0..full.len()).map(|k| full[(start + k) % full.len()]).find(|&id| {
        // (Services last: it reads the stations' reach.)
        crate::land::level_allowed(
            z,
            world.buildings[id].level + 1,
            crate::land::building_desirability(world, id),
        ) && crate::services::can_upgrade(world, id)
    }) else {
        return false;
    };
    world.buildings[id].level += 1;
    let (level, fp, facing, old) = {
        let b = &world.buildings[id];
        (b.level, b.footprint, b.facing, b.form)
    };
    let form = form_for(world, z, level, &fp, facing, Some(old));
    world.buildings[id].form = form;
    // Joined buildings keep their narrow frontage.
    if !form.joined() {
        lots::widen(world, id);
    }
    let b = &mut world.buildings[id];
    // Each use grows (never shrinks); a use the new level adds starts empty.
    let grown = uses_for_form(z, form, b.level, b.footprint.built_area(), b.seed);
    let mut slots: Vec<UseSlot> = Vec::new();
    for g in grown.iter() {
        let old = b.uses.get(g.kind).copied().unwrap_or(UseSlot::new(g.kind, 0));
        slots.push(UseSlot {
            capacity: g.capacity.max(old.capacity),
            ..old
        });
    }
    for o in b.uses.iter() {
        if !grown.has(o.kind) {
            slots.push(*o);
        }
    }
    b.uses = Uses::of(&slots);
    let area = crate::changes::footprint_area(&b.footprint);
    world.versions.buildings += 1;
    crate::changes::note(world, crate::changes::Kind::Buildings, area);
    // Better jobs pay better.
    crate::people::retier(world, id);
    true
}

/// Every hour: track road access and abandon buildings cut off for longer
/// than the grace period. At half past midnight also count empty /
/// unreachable days and abandon buildings that stayed empty too long.
fn abandon(world: &mut World) {
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    world.cache.ensure_zoning(&world.zoning);
    let now = world.time.tick;
    let midnight = world.time.tick_of_day as u64 == balance::REACHABILITY_CHECK_INTERVAL_TICKS / 2;
    let mut doomed = Vec::new();
    let ids: Vec<BuildingId> = world.buildings.keys().collect();
    for id in ids {
        let b = &world.buildings[id];
        // The player's own buildings stand until the player takes them down.
        if b.is_placed() {
            continue;
        }
        let old_enough = now.saturating_sub(b.created_tick) >= balance::TICKS_PER_DAY as u64;
        let empty = b.uses.empty() && old_enough;
        let reachable = households::connected(world, b.footprint);
        let m = world.growth.meta.entry(id);
        if reachable {
            m.unreachable_since = None;
        } else if m.unreachable_since.is_none() {
            m.unreachable_since = Some(now);
        }
        if midnight {
            m.empty_days = if empty { m.empty_days.saturating_add(1) } else { 0 };
            m.unreachable_days = if reachable {
                0
            } else {
                m.unreachable_days.saturating_add(1)
            };
        }
        let cut_off_too_long = m
            .unreachable_since
            .is_some_and(|t| now.saturating_sub(t) >= balance::ABANDON_UNREACHABLE_GRACE_TICKS);
        if m.empty_days >= balance::ABANDON_EMPTY_DAYS || cut_off_too_long {
            doomed.push(id);
        }
    }
    remove_buildings(world, &doomed);
    world.growth.abandoned_total += doomed.len() as u32;
}

/// Remove buildings (keeping zoning) and let their households react.
pub(crate) fn remove_buildings(world: &mut World, ids: &[BuildingId]) {
    if ids.is_empty() {
        return;
    }
    let mut held = Vec::new();
    for &id in ids {
        world.cache.buildings_ix.touch(crate::idmap::key_index(id));
        if let Some(b) = world.buildings.remove(id) {
            held.push((id, b.footprint));
        }
        world.growth.meta.remove(id);
        world.services.forget(id);
    }
    world.versions.buildings += 1;
    let areas: Vec<crate::changes::Area> = held.iter().map(|(_, fp)| crate::changes::footprint_area(fp)).collect();
    crate::changes::note_all(world, crate::changes::Kind::Buildings, &areas);
    lots::release(world, &held);
    world.versions.grid += 1;
    crate::changes::note_all(world, crate::changes::Kind::Grid, &areas);
    households::buildings_removed(world, ids);
}

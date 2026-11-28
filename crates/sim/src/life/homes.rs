//! Finding a home: cheaper, roomier, free, nearer work.

use super::*;

/// A home with room for `n` whose rent would be clearly lower.
pub(super) fn cheaper_home(world: &mut World, hid: HouseholdId, n: u32, rent: i64) -> Option<BuildingId> {
    world.cache.ensure_places(&world.buildings, world.versions.buildings);
    let homes = world.cache.homes.len();
    if homes == 0 {
        return None;
    }
    let cur = world.households[hid].home;
    let mut best: Option<(i64, BuildingId)> = None;
    for _ in 0..balance::HOME_SEARCH_SAMPLES {
        let b = world.cache.homes[world.rng.below(homes as u32) as usize];
        let Some(bb) = world.buildings.get(b) else { continue };
        if b == cur || bb.capacity < bb.occupied + n || !households::connected(world, bb.footprint) {
            continue;
        }
        let r = rent_for(world, b, n);
        if (r as f32) < rent as f32 * balance::CHEAPER_HOME_FACTOR && best.is_none_or(|x| r < x.0) {
            best = Some((r, b));
        }
    }
    best.map(|b| b.1)
}

/// A home with room for `n` whose rent stays within
/// `balance::ROOMIER_HOME_RENT_FACTOR` of `rent`.
pub(super) fn roomier_home(world: &mut World, hid: HouseholdId, n: u32, rent: i64) -> Option<BuildingId> {
    world.cache.ensure_places(&world.buildings, world.versions.buildings);
    let homes = world.cache.homes.len();
    if homes == 0 {
        return None;
    }
    let cur = world.households[hid].home;
    let near = home_pos(world, cur);
    let mut best: Option<(f32, BuildingId)> = None;
    for _ in 0..balance::HOME_SEARCH_SAMPLES {
        let b = world.cache.homes[world.rng.below(homes as u32) as usize];
        let Some(bb) = world.buildings.get(b) else { continue };
        if b == cur || bb.capacity < bb.occupied + n || !households::connected(world, bb.footprint) {
            continue;
        }
        let r = rent_for(world, b, n - 1);
        if r as f32 > (rent as f32 * balance::ROOMIER_HOME_RENT_FACTOR).max(rent as f32 + 1.0) {
            continue;
        }
        let d = geom::dist(near, rect_center(bb.footprint));
        if best.is_none_or(|x| d < x.0) {
            best = Some((d, b));
        }
    }
    best.map(|b| b.1)
}

/// A free home with room for one more, near `near`.
pub(super) fn free_home(world: &mut World, near: [f32; 2], exclude: BuildingId) -> Option<BuildingId> {
    world.cache.ensure_places(&world.buildings, world.versions.buildings);
    let homes = world.cache.homes.len();
    if homes == 0 {
        return None;
    }
    let mut best: Option<(f32, BuildingId)> = None;
    for _ in 0..balance::HOME_SEARCH_SAMPLES {
        let b = world.cache.homes[world.rng.below(homes as u32) as usize];
        let Some(bb) = world.buildings.get(b) else { continue };
        if b == exclude || bb.occupied >= bb.capacity || !households::connected(world, bb.footprint) {
            continue;
        }
        let d = geom::dist(near, rect_center(bb.footprint));
        if best.is_none_or(|x| d < x.0) {
            best = Some((d, b));
        }
    }
    best.map(|b| b.1)
}

pub(super) fn home_pos(world: &World, home: BuildingId) -> [f32; 2] {
    world
        .buildings
        .get(home)
        .map_or([0.0, 0.0], |b| rect_center(b.footprint))
}

/// A free home with room for `n` at most `COMMUTE_MOVE_NEARER` times as far
/// from `work` as the current one.
pub(super) fn nearer_home(world: &mut World, hid: HouseholdId, n: u32, work: BuildingId) -> Option<BuildingId> {
    world.cache.ensure_places(&world.buildings, world.versions.buildings);
    let homes = world.cache.homes.len();
    if homes == 0 {
        return None;
    }
    let cur = world.households[hid].home;
    let wp = home_pos(world, work);
    let now_d = geom::dist(wp, home_pos(world, cur));
    let mut best: Option<(f32, BuildingId)> = None;
    for _ in 0..balance::HOME_SEARCH_SAMPLES {
        let b = world.cache.homes[world.rng.below(homes as u32) as usize];
        let Some(bb) = world.buildings.get(b) else { continue };
        if b == cur || bb.capacity < bb.occupied + n || !households::connected(world, bb.footprint) {
            continue;
        }
        let d = geom::dist(wp, rect_center(bb.footprint));
        if d <= now_d * balance::COMMUTE_MOVE_NEARER && best.is_none_or(|x| d < x.0) {
            best = Some((d, b));
        }
    }
    best.map(|b| b.1)
}

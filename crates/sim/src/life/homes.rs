//! Finding a home: cheaper, roomier, free, nearer work. Every search is the
//! one destination sampler (`day::pick_home`) with its own cost.

use super::*;

/// A home with room for `n` whose rent would be clearly lower.
pub(super) fn cheaper_home(world: &mut World, hid: HouseholdId, n: u32, rent: i64) -> Option<BuildingId> {
    let cur = world.households[hid].home;
    crate::day::pick_home(world, n, Some(cur), f32::MIN, |w, b, _| {
        let r = rent_for(w, b, n);
        ((r as f32) < rent as f32 * balance::CHEAPER_HOME_FACTOR).then_some(r as f32)
    })
}

/// A home with room for `n` whose rent stays within
/// `balance::ROOMIER_HOME_RENT_FACTOR` of `rent`, the nearest.
pub(super) fn roomier_home(world: &mut World, hid: HouseholdId, n: u32, rent: i64) -> Option<BuildingId> {
    let cur = world.households[hid].home;
    let near = home_pos(world, cur);
    crate::day::pick_home(world, n, Some(cur), f32::MIN, |w, b, bb| {
        let r = rent_for(w, b, n - 1);
        (r as f32 <= (rent as f32 * balance::ROOMIER_HOME_RENT_FACTOR).max(rent as f32 + 1.0))
            .then(|| geom::dist(near, rect_center(bb.footprint)))
    })
}

/// A free home with room for one more, near `near`.
pub(super) fn free_home(world: &mut World, near: [f32; 2], exclude: BuildingId) -> Option<BuildingId> {
    crate::day::pick_home(world, 1, Some(exclude), f32::MIN, |_, _, bb| {
        Some(geom::dist(near, rect_center(bb.footprint)))
    })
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
    let cur = world.households[hid].home;
    let wp = home_pos(world, work);
    let now_d = geom::dist(wp, home_pos(world, cur));
    crate::day::pick_home(world, n, Some(cur), f32::MIN, |_, _, bb| {
        let d = geom::dist(wp, rect_center(bb.footprint));
        (d <= now_d * balance::COMMUTE_MOVE_NEARER).then_some(d)
    })
}

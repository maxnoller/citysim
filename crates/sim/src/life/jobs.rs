//! Jobs: the shift a job has and the job search that matches people and vacancies.

use super::*;

/// A shift for a new worker of use `work` of building `b`: a start time
/// per workplace (industry early, offices later, shops in an early and a
/// late shift, some night shifts in industry), a personal offset, two days
/// off a week.
pub(crate) fn shift_for(world: &mut World, b: BuildingId, work: Use, part_time: bool) -> Shift {
    let bld = &world.buildings[b];
    let bs = bld.seed;
    let base = |lo: f32, hi: f32| lo + habit(bs, 0x5A1F7) * (hi - lo);
    let r = world.rng.next_f32();
    let mut spread = balance::SHIFT_PERSONAL_SPREAD_H;
    let (start_h, len_h) = if part_time {
        (base(15.0, 17.0), balance::PART_TIME_SHIFT_H)
    } else {
        match (work, bld.level) {
            (Use::Industry, _) if r < balance::NIGHT_SHIFT_SHARE => (base(21.0, 22.5), balance::SHIFT_H),
            (Use::Industry, _) => (
                base(balance::INDUSTRY_START_H[0], balance::INDUSTRY_START_H[1]),
                balance::SHIFT_H,
            ),
            (Use::Offices | Use::Public, _) | (Use::Shops, 3..) => (
                base(balance::OFFICE_START_H[0], balance::OFFICE_START_H[1]),
                balance::SHIFT_H,
            ),
            _ if r < balance::LATE_SHIFT_SHARE => {
                spread = balance::LATE_SHIFT_SPREAD_H;
                (
                    base(balance::SHOP_START_H[0], balance::SHOP_START_H[1]) + balance::LATE_SHIFT_OFFSET_H,
                    balance::SHIFT_H,
                )
            }
            _ => (
                base(balance::SHOP_START_H[0], balance::SHOP_START_H[1]),
                balance::SHIFT_H,
            ),
        }
    };
    // Triangular personal offset.
    let o = (world.rng.next_f32() + world.rng.next_f32() - 1.0) * spread;
    let start = (start_h + o).rem_euclid(24.0);
    let first_off = world.rng.below(balance::DAYS_PER_WEEK);
    let days_off = if part_time {
        // Part-time: three days a week.
        let mut m = 0u8;
        for k in 0..4 {
            m |= 1 << ((first_off + k * 2) % balance::DAYS_PER_WEEK);
        }
        m
    } else {
        (1 << first_off) | (1 << ((first_off + 1) % balance::DAYS_PER_WEEK))
    };
    Shift {
        start: hours(start).min(balance::TICKS_PER_DAY - 1),
        length: hours(len_h),
        days_off,
    }
}

/// Match job seekers to vacancies.
pub(crate) fn match_jobs(world: &mut World) {
    if world.people.seekers.is_empty() {
        return;
    }
    world.cache.ensure_roads(&world.roads, world.versions.roads);
    // Vacancies: (building, use, centre, free places, wage, open to teens,
    // the education it asks for, basic work), one entry per workplace use
    // with room.
    type Vacancy = (BuildingId, Use, [f32; 2], u32, f32, bool, crate::Education, bool);
    let mut vac: Vec<Vacancy> = world
        .buildings
        .iter()
        .filter(|(_, b)| b.uses.vacancy().is_some())
        .filter(|(_, b)| households::connected(world, b.footprint))
        .flat_map(|(id, b)| {
            b.uses.work().filter(|s| s.free() > 0).map(move |s| {
                let tier = people::job_tier(b, s.kind);
                let w = people::wage_of(tier, false) as f32;
                let need = crate::Education::for_tier(tier);
                let basic = tier == crate::JobTier::Basic;
                (
                    id,
                    s.kind,
                    rect_center(b.footprint),
                    s.free(),
                    w,
                    teen_work(s.kind),
                    need,
                    basic,
                )
            })
        })
        .collect();
    if vac.is_empty() {
        return;
    }
    let mut tries = world.people.seekers.len().min(balance::JOB_MATCH_PER_ROUND);
    let mut retry = Vec::new();
    while tries > 0 && !vac.is_empty() {
        tries -= 1;
        let Some(id) = world.people.seekers.pop_front() else {
            break;
        };
        let Some(c) = world.citizens.get(id) else { continue };
        if !c.job_seeker() {
            continue;
        }
        let teen = c.stage == LifeStage::Teen;
        // Jobs ask for education; the college-educated leave basic work to
        // commuters from outside until they have been out of work a while.
        let edu = c.education;
        let picky = edu == crate::Education::Higher
            && c.unemployed_days < balance::PICKY_DAYS
            && world.stats.unemployment < balance::PICKY_UNEMPLOYMENT;
        let Some(h) = world.households.get(c.household) else {
            continue;
        };
        let Some(hb) = world.buildings.get(h.home) else {
            continue;
        };
        if !households::connected(world, hb.footprint) {
            // Not reachable yet: try again later.
            retry.push(id);
            continue;
        }
        let home = rect_center(hb.footprint);
        let mut best: Option<(f32, usize)> = None;
        for _ in 0..balance::JOB_MATCH_SAMPLES.min(vac.len() * 2) {
            let i = world.rng.below(vac.len() as u32) as usize;
            if teen && !vac[i].5 {
                continue;
            }
            if edu < vac[i].6 || (picky && vac[i].7) {
                continue;
            }
            let d = geom::dist(home, vac[i].2);
            let score = vac[i].4 * (1.0 - (d / balance::JOB_DIST_SCALE_M).min(0.9));
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, i));
            }
        }
        let Some((_, i)) = best else {
            retry.push(id);
            continue;
        };
        let (bid, work) = (vac[i].0, vac[i].1);
        vac[i].3 -= 1;
        if vac[i].3 == 0 {
            vac.swap_remove(i);
        }
        let shift = shift_for(world, bid, work, teen);
        people::hire(world, id, bid, work, shift);
    }
    world.people.seekers.extend(retry);
}

/// Teens take part-time jobs in shops only.
fn teen_work(u: Use) -> bool {
    u == Use::Shops
}

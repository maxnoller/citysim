//! The town centre (`Zone::Mixed`): shops, cafés and offices on the ground
//! floor, flats above, each use with its own people, jobs, goods and taxes;
//! people living above the shop walk to it.

mod common;

use citysim_sim::*;
use common::*;

/// The compact grid town, zoned as a town centre or apart, grown `days`.
fn grown(mixed: bool, seed: u64, days: u64) -> World {
    let mut w = World::new(seed);
    scenarios::prebuilt(&mut w, |w| scenarios::town_centre(w, mixed));
    for _ in 0..days * DAY {
        w.step();
    }
    w
}

#[test]
fn a_town_centre_grows_shops_below_and_flats_above_and_counts_both() {
    let mut w = grown(true, 3, 2);
    w.check_invariants().unwrap();
    w.check_sim_invariants().unwrap();
    let centre: Vec<&Building> = w.buildings.values().filter(|b| b.zone == Zone::Mixed).collect();
    assert!(centre.len() > 20, "{} town-centre buildings", centre.len());
    for b in &centre {
        // The ground floor is a workplace, the top is flats.
        let first = b.uses.first().unwrap().kind;
        assert!(matches!(first, Use::Shops | Use::Offices), "{:?}", b.uses);
        assert_eq!(b.uses.iter().last().unwrap().kind, Use::Homes);
        assert!(b.uses.iter().all(|u| u.capacity > 0));
    }
    assert!(centre.iter().any(|b| b.uses.has(Use::Shops)) && centre.iter().any(|b| !b.uses.has(Use::Shops)));
    // People live there and work downstairs.
    let residents: u32 = centre.iter().map(|b| b.residents()).sum();
    let staff: u32 = centre.iter().map(|b| b.uses.workers()).sum();
    assert!(residents > 500 && staff > 100, "{residents} residents, {staff} staff");
    // The statistics and the demand count both uses: the shop floors are
    // commercial jobs, the flats housing.
    let shops: u32 = w.buildings.values().map(|b| b.uses.jobs_in(Business::Commercial)).sum();
    let homes: u32 = w.buildings.values().map(|b| b.home_capacity()).sum();
    assert_eq!(w.stats.commercial_jobs, shops);
    assert_eq!(w.stats.residential_capacity, homes);
    assert_eq!(w.stats.buildings_mixed as usize, centre.len());
    // The shop floors sell and pay commercial tax.
    assert!(economy::budget_now(&w).commercial_tax > 0);
    let selling = centre.iter().filter(|b| b.uses.has(Use::Shops)).count();
    assert!(selling > 0);
    // Saved and loaded: the same town centre; an older build reads housing.
    let loaded = World::load(&w.save()).unwrap();
    assert!(loaded == w);
    // Levelling keeps every use and grows it.
    let mut w2 = w.clone();
    for _ in 0..2 * DAY {
        w2.step();
    }
    assert!(w2.buildings.values().any(|b| b.zone == Zone::Mixed && b.level >= 2));
    for b in w2.buildings.values().filter(|b| b.zone == Zone::Mixed) {
        assert_eq!(b.uses.iter().last().unwrap().kind, Use::Homes);
    }
}

#[test]
fn living_above_the_shop_means_more_walking_and_fewer_car_trips() {
    let towns = par_map([true, false], |mixed| grown(mixed, 7, 6));
    let measure = |w: &World| {
        let m = w.people.modes_yesterday;
        let all: u32 = m.iter().sum();
        let walked = m[3] as f32 / all.max(1) as f32;
        let car_per_resident = m[0] as f32 / w.stats.population.max(1) as f32;
        (walked, car_per_resident)
    };
    let (mixed, apart) = (measure(&towns[0]), measure(&towns[1]));
    eprintln!("on foot / car trips per resident: town centre {mixed:?}, zoned apart {apart:?}");
    assert!(mixed.0 > apart.0 + 0.1, "more of the trips walked: {mixed:?} {apart:?}");
    assert!(
        mixed.1 < apart.1 * 0.85,
        "fewer car trips per resident: {mixed:?} {apart:?}"
    );
    for w in &towns {
        w.check_sim_invariants().unwrap();
    }
}

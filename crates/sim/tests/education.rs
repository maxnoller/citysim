//! Schools: places within a catchment, pupils who go there on school days,
//! the education they finish with, jobs that ask for it, newcomers who bring
//! it, saves.

mod common;

use citysim_sim::services::education::{self, Pupil};
use citysim_sim::services::{self, Facility};
use citysim_sim::*;
use common::*;

/// Place `f` on the free road land nearest the town's homes.
fn place_mid(w: &mut World, f: Facility) -> BuildingId {
    w.economy.money += 1_000_000;
    w.stats.population = w.stats.population.max(10_000);
    let homes: Vec<[f32; 2]> = w
        .buildings
        .values()
        .filter(|b| b.has_homes())
        .map(|b| b.center())
        .collect();
    let s = homes.iter().fold([0.0f32; 2], |a, p| [a[0] + p[0], a[1] + p[1]]);
    let mid = [s[0] / homes.len() as f32, s[1] / homes.len() as f32];
    let before: Vec<BuildingId> = w.buildings.keys().collect();
    assert!(scenarios::place_near(w, f, mid, 900.0).unwrap(), "{f:?} placed");
    w.buildings
        .keys()
        .find(|k| !before.contains(k))
        .expect("the new building")
}

/// Step until every household has had its night (and a little more).
fn nights(w: &mut World, n: u64) {
    for _ in 0..(n * DAY) {
        w.step();
    }
}

#[test]
fn children_get_a_place_in_the_catchment_and_go_to_school() {
    let mut w = town();
    let school = place_mid(&mut w, Facility::PrimarySchool);
    nights(&mut w, 1);
    let pupils: Vec<(CitizenId, Pupil)> = w
        .services
        .schools
        .pupils
        .iter()
        .map(|(&c, &p)| (c, p))
        .filter(|(_, p)| p.school == school)
        .collect();
    assert!(!pupils.is_empty(), "pupils enrolled");
    for (c, p) in &pupils {
        let years = w.citizens[*c].age_days / balance::DAYS_PER_YEAR;
        assert_eq!(education::level_for_age(years), Some(p.level));
        let home = w.households[w.citizens[*c].household].home;
        assert!(education::in_catchment(&w, Education::Primary, home));
    }
    assert_eq!(education::taken(&w, school), pupils.len() as u32);
    // A school day: at school in the morning.
    while !education::school_day(w.time.day) || (w.time.tick_of_day as u64) != 3 * balance::TICKS_PER_HOUR as u64 {
        w.step();
    }
    let mut at_school = 0;
    let mut walked = false;
    for _ in 0..(12 * balance::TICKS_PER_HOUR) {
        w.step();
        for (c, _) in &pupils {
            if let Some(cz) = w.citizens.get(*c) {
                if cz.location == citizens::Location::In(school) {
                    at_school += 1;
                }
                if let citizens::Location::Travelling(j) = cz.location
                    && j.to == school
                    && j.mode == citizens::TravelMode::Walking
                {
                    walked = true;
                }
            }
        }
        if at_school > 0 && walked {
            break;
        }
    }
    assert!(at_school > 0, "pupils at school");
    assert!(walked, "some walked there");
    assert!(w.services.schools.today.attended > 0);
    w.check_sim_invariants().unwrap();
}

#[test]
fn a_pupil_who_attended_long_enough_finishes_with_the_level() {
    let mut w = town();
    let school = place_mid(&mut w, Facility::PrimarySchool);
    nights(&mut w, 1);
    let (&c, _) = w
        .services
        .schools
        .pupils
        .iter()
        .find(|(_, p)| p.school == school)
        .expect("a pupil");
    // (As after years of school days: attended enough, and now too old.)
    let p = w.services.schools.pupils.get_mut(&c).unwrap();
    p.attended = balance::SCHOOL_DAYS[0];
    w.citizens[c].age_days = (balance::SCHOOL_AGES[0][1] + 1) * balance::DAYS_PER_YEAR;
    nights(&mut w, 1);
    assert!(
        w.citizens[c].education >= Education::Primary,
        "{:?}",
        w.citizens[c].education
    );
    assert!(
        w.services
            .schools
            .pupils
            .get(&c)
            .is_none_or(|p| p.level == Education::Secondary)
    );
}

#[test]
fn newcomers_bring_an_education_and_children_born_here_have_none_yet() {
    let w = town();
    let mut adults = [0u32; 4];
    for c in w.citizens.values() {
        if c.stage == LifeStage::Adult {
            adults[c.education.index()] += 1;
        }
        if c.age_days < balance::DAYS_PER_YEAR * 6 {
            assert_eq!(c.education, Education::None);
        }
    }
    let n: u32 = adults.iter().sum();
    assert!(n > 100);
    // Most adults have finished secondary school.
    assert!(adults[2] + adults[3] > n / 2, "{adults:?}");
    assert!(adults[3] > 0 && adults[0] > 0, "{adults:?}");
}

#[test]
fn jobs_ask_for_education() {
    let w = {
        let mut w = town();
        nights(&mut w, 1);
        w
    };
    // (A worker whose building levelled up keeps the job, promoted: most of
    // the skilled and professional work is still done by those it asks for.)
    let (mut asked, mut ok) = (0u32, 0u32);
    for c in w.citizens.values() {
        let Some(j) = c.job else { continue };
        let need = Education::for_tier(j.tier);
        if need > Education::None {
            asked += 1;
            ok += u32::from(c.education >= need);
        }
    }
    assert!(asked > 20, "{asked}");
    assert!(ok * 10 >= asked * 7, "{ok} of {asked}");
}

#[test]
fn pupils_survive_a_save_in_lockstep() {
    let mut w = town();
    place_mid(&mut w, Facility::PrimarySchool);
    nights(&mut w, 1);
    assert!(!w.services.schools.pupils.is_empty());
    let mut l = World::load(&w.save()).unwrap();
    assert!(l == w, "loads as saved");
    for _ in 0..(DAY / 2) {
        w.step();
        l.step();
    }
    assert!(l == w, "and steps alike");
}

#[test]
fn a_save_from_before_schools_loads_with_an_educated_town_and_no_pupils() {
    let mut w = town();
    place_mid(&mut w, Facility::PrimarySchool);
    nights(&mut w, 1);
    // (As an older build's town: nobody had an education.)
    for c in w.citizens.values_mut() {
        c.education = Education::None;
    }
    let old = save::save_with_extension(&w, 7, 23);
    let l = World::load(&old).unwrap();
    assert!(l.services.schools.pupils.is_empty());
    let educated = l
        .citizens
        .values()
        .filter(|c| c.stage == LifeStage::Adult && c.education >= Education::Secondary)
        .count();
    assert!(educated > 0);
}

#[test]
fn a_damaged_schools_block_is_refused() {
    let mut w = town();
    place_mid(&mut w, Facility::PrimarySchool);
    nights(&mut w, 1);
    let c = *w.services.schools.pupils.keys().next().unwrap();
    w.services.schools.pupils.get_mut(&c).unwrap().level = Education::None;
    match World::load(&w.save()) {
        Err(save::LoadError::Corrupt(e)) => assert_eq!(e.kind, save::Damage::Services, "{e}"),
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn schools_raise_the_land_in_their_catchment() {
    let mut w = town();
    let school = place_mid(&mut w, Facility::PrimarySchool);
    w.step();
    let p = w.buildings[school].center();
    assert!(services::cover::schools_at(&w, p) > 0.0);
    assert!(land::parts_at(&w, p).hooks.schools > 0.0);
}

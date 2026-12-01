//! Land value and pollution in grown towns: the works upwind of the homes
//! make a poorer district than the same works downwind, and a world saved
//! while the fields are spreading continues exactly.

mod common;

use citysim_sim::fields::Layer;
use citysim_sim::*;
use common::{DAY, HOUR, par_map};

/// The town of `scenarios::works_and_homes` grown for `days`.
fn town(works_upwind: bool, days: u64) -> World {
    let mut w = World::new(11);
    scenarios::prebuilt(&mut w, |w| scenarios::works_and_homes(w, works_upwind));
    while w.time.tick < days * DAY {
        w.step();
    }
    w
}

/// Over the homes of the four middle columns (the same land in both
/// towns): mean air, land value, residents' health, and the share of
/// homes past level 1.
fn homes(w: &World) -> (f32, f32, f32, f32) {
    let (mut air, mut value, mut n, mut up) = (0.0, 0.0, 0.0, 0.0);
    for b in w.buildings.values().filter(|b| b.zone == Zone::Residential) {
        let p = land::spot_of(b);
        air += w.fields.at(Layer::AirDay, p);
        value += land::value_at(w, p);
        n += 1.0;
        if b.level > 1 {
            up += 1.0;
        }
    }
    let (mut health, mut people) = (0.0, 0.0);
    for c in w.citizens.values() {
        health += c.happiness.health;
        people += 1.0;
    }
    (air / n, value / n, health / people, up / n)
}

#[test]
fn works_upwind_of_the_homes_make_a_poorer_district_than_works_downwind() {
    let towns = par_map([true, false], |upwind| town(upwind, 4));
    let (bad, good) = (homes(&towns[0]), homes(&towns[1]));
    eprintln!("works upwind (air, value, health, levelled): {bad:?}");
    eprintln!("works downwind: {good:?}");
    assert!(
        bad.0 > 2.0 * good.0 + 2.0,
        "dirtier air at home: {bad:?} against {good:?}"
    );
    // (0.02: towns with no stations carry crime and uncollected refuse
    // on both sides since fire, police, health and waste.)
    assert!(
        bad.1 < good.1 - 0.02,
        "the land is worth less: {bad:?} against {good:?}"
    );
    assert!(bad.2 < good.2, "and people are less healthy: {bad:?} against {good:?}");
    // What the building panel says about a home on the works' side.
    let w = &towns[0];
    // (The home with the worst air on the works' side.)
    let home = w
        .buildings
        .iter()
        .filter(|(_, b)| b.zone == Zone::Residential)
        .max_by(|a, b| {
            let air = |b: &Building| w.fields.at(Layer::AirDay, land::spot_of(b));
            air(a.1).total_cmp(&air(b.1))
        })
        .map(|(id, _)| id)
        .unwrap();
    let view = inspect::land(w, home).unwrap();
    assert!(
        view.reasons.iter().any(|r| !r.good && r.text.starts_with("Bad air")),
        "{view:?}"
    );
}

#[test]
fn a_world_saved_while_the_fields_spread_continues_exactly() {
    let mut w = town(true, 1);
    // Mid-cycle, cars on the road, works on shift.
    while w.time.tick % balance::FIELD_CYCLE_TICKS != 77 || w.time.hour() < 9.0 {
        w.step();
    }
    assert!(w.fields.pieces().count() > 0);
    let mut loaded = World::load(&w.save()).unwrap();
    assert_eq!(loaded, w);
    for _ in 0..3 * balance::FIELD_CYCLE_TICKS + HOUR {
        w.step();
        loaded.step();
    }
    assert!(loaded.fields == w.fields, "the fields went their own way");
    assert_eq!(loaded.save(), w.save());
    // An older save (no block 15): the fields start again and run.
    let mut old = World::load(&save::save_with_extension(&w, 7, 14)).unwrap();
    assert_eq!(old.fields.pieces().count(), 0);
    for _ in 0..2 * balance::FIELD_CYCLE_TICKS {
        old.step();
    }
    assert!(old.fields.pieces().count() > 0);
}

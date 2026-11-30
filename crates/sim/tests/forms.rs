//! Building forms within the density the player chose: houses stay
//! detached or semi-detached however full their district gets; town
//! housing is terraces, then rows of flats and corner buildings, joined at
//! the front of narrow lots; the town centre and shops stand in rows.

mod common;

use citysim_sim::*;
use common::*;

#[test]
fn each_housing_zone_keeps_its_density_and_the_forms_follow_the_lot() {
    let mut w = World::new(11);
    scenarios::prebuilt(&mut w, |w| {
        let refused = scenarios::european(w);
        assert!(refused.is_empty(), "european layout refused: {refused:?}");
    });
    for _ in 0..5 * DAY {
        w.step();
    }
    w.check_invariants().unwrap();
    let of = |z: Zone| w.buildings.values().filter(move |b| b.zone == z);
    let houses: Vec<&Building> = of(Zone::Houses).collect();
    let town: Vec<&Building> = of(Zone::Residential).collect();
    let count = |v: &[&Building], f: Form| v.iter().filter(|b| b.form == f).count();
    eprintln!(
        "houses: detached {}, semi {}; town housing: terrace {}, row {}, corner {}",
        count(&houses, Form::Detached),
        count(&houses, Form::Semi),
        count(&town, Form::Terrace),
        count(&town, Form::Row),
        count(&town, Form::Corner)
    );
    assert!(houses.len() > 20 && town.len() > 20);
    // Houses: never joined, never flats, at any level, however full.
    for b in &houses {
        assert!(matches!(b.form, Form::Detached | Form::Semi), "{b:?}");
    }
    assert!(count(&houses, Form::Semi) > 0, "pairs beside each other");
    assert!(houses.iter().any(|b| b.level >= 2), "houses level up too");
    // Town housing: terraces, rows of flats at the top level, corners on
    // corner lots; narrow frontages.
    for b in &town {
        assert!(b.form.joined(), "{b:?}");
        assert_eq!(b.size().0, 1, "{b:?}");
        if b.level >= 3 {
            assert!(matches!(b.form, Form::Row | Form::Corner), "{b:?}");
        }
    }
    // More homes on a metre of street in town than in houses, at each level.
    for l in 0..3 {
        let [d, s, t, r, _] = balance::HOMES_PER_CELL;
        assert!(t[l].max(r[l]) > d[l].max(s[l]));
    }
    // Shops and the town centre stand in rows, corner lots turning the
    // corner.
    for b in w
        .buildings
        .values()
        .filter(|b| matches!(b.zone, Zone::Commercial | Zone::Mixed))
    {
        assert!(matches!(b.form, Form::Row | Form::Corner), "{b:?}");
    }
    // (Corner buildings on corner lots: the European town's curved streets
    // meet at angles where no lot fronts two of them; `tests/europe.rs`
    // finds them in the avenue city's grid.)
    // Zones and forms are saved; an older build reads houses as housing.
    let loaded = World::load(&w.save()).unwrap();
    assert!(loaded == w);
}

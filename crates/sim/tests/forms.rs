//! Building forms: terraces and rows in town, joined and at the front of
//! narrow lots; detached and semi-detached houses at the edge of town.

mod common;

use citysim_sim::scenarios::GridPlayer;
use citysim_sim::*;
use common::*;

#[test]
fn town_houses_are_terraces_and_the_edge_of_town_is_detached() {
    let mut w = World::new(11);
    let mut p = GridPlayer::new(&Zone::APART);
    for _ in 0..2 * DAY {
        p.act(&mut w);
        w.step();
    }
    w.check_invariants().unwrap();
    let houses: Vec<&Building> = w.buildings.values().filter(|b| b.zone == Zone::Residential).collect();
    let count = |f: Form| houses.iter().filter(|b| b.form == f).count();
    let (det, semi, ter, row) = (
        count(Form::Detached),
        count(Form::Semi),
        count(Form::Terrace),
        count(Form::Row),
    );
    eprintln!("detached {det}, semi {semi}, terrace {ter}, row {row}");
    assert!(ter + row > det + semi, "town houses are mostly joined");
    assert!(det + semi > 0, "the edge of town has free-standing houses");
    // Joined houses keep their narrow frontage (one cell, 8 m).
    for b in houses.iter().filter(|b| b.form.joined()) {
        assert_eq!(b.size().0, 1, "{b:?}");
    }
    // More homes on a metre of street in a terrace than in a detached house
    // of the same level.
    for l in 0..3 {
        let [d, _, t, ..] = balance::HOMES_PER_CELL;
        assert!(t[l] > d[l]);
    }
    // Shops and the town centre stand in rows, corner lots turning the
    // corner.
    for b in w.buildings.values().filter(|b| b.zone == Zone::Commercial) {
        assert!(matches!(b.form, Form::Row | Form::Corner), "{b:?}");
    }
    assert!(w.buildings.values().any(|b| b.form == Form::Corner));
    // Forms are saved.
    let loaded = World::load(&w.save()).unwrap();
    assert!(loaded == w);
}

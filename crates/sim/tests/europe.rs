//! The European balance: housing as dense as the forms it shows (#101), and a
//! town of streets only overloaded where the same blocks with avenues are not
//! (#19).

mod common;

use citysim_sim::scenarios::GridPlayer;
use citysim_sim::*;
use common::*;

/// Grow a scripted city to `pop` residents (or `days`), its player acting.
fn grow(mut p: GridPlayer, seed: u64, pop: u32, days: u64) -> World {
    let mut w = World::new(seed);
    while w.stats.population < pop && w.time.tick < days * DAY {
        p.act(&mut w);
        w.step();
    }
    w
}

/// Residents' places per hectare of lot, by (zone, form, level 3?).
fn per_ha(w: &World, f: impl Fn(&Building) -> bool) -> f32 {
    let (mut places, mut cells) = (0u32, 0u32);
    for b in w.buildings.values().filter(|b| f(b)) {
        places += b.home_capacity();
        cells += b.footprint.area();
    }
    places as f32 / (cells as f32 * CELL_SIZE * CELL_SIZE / 10_000.0).max(1e-6)
}

#[test]
fn housing_is_as_dense_as_the_european_forms_it_shows() {
    let w = grow(GridPlayer::hierarchy(), 3, u32::MAX, 6);
    let rows = per_ha(&w, |b| {
        b.zone == Zone::Residential && matches!(b.form, Form::Row | Form::Corner) && b.level == 3
    });
    // Corner buildings turn the corners of the grid's blocks.
    assert!(w.buildings.values().any(|b| b.form == Form::Corner));
    let terraces = per_ha(&w, |b| b.form == Form::Terrace);
    let houses = per_ha(&w, |b| b.zone == Zone::Houses);
    eprintln!("per hectare of lot: perimeter rows {rows:.0}, terraces {terraces:.0}, houses {houses:.0}");
    // Perimeter blocks 300-600 a hectare net (corner lots are a little
    // denser); terraces 80-150 (the scripted grid's lots are shallow, so a
    // little more); houses well below terraces.
    assert!((300.0..650.0).contains(&rows), "{rows}");
    assert!((80.0..220.0).contains(&terraces), "{terraces}");
    assert!(houses < terraces, "{houses} {terraces}");
    // About 300 residents a hectare of zoned housing land in all (1,088
    // before the European densities).
    let (mut places, mut cells) = (0u32, 0u32);
    for (_, c) in w.zoning.cells() {
        if c.zone.is_some_and(|z| z.housing() || z == Zone::Mixed) {
            cells += 1;
        }
    }
    for b in w.buildings.values() {
        places += b.home_capacity();
    }
    let zoned = places as f32 / (cells as f32 * CELL_SIZE * CELL_SIZE / 10_000.0);
    eprintln!("per hectare of zoned housing: {zoned:.0}");
    assert!((150.0..450.0).contains(&zoned), "{zoned}");
}

#[test]
fn a_town_of_streets_only_is_overloaded_where_the_avenue_city_is_not() {
    let towns = par_map([true, false], |avenues| {
        let p = if avenues {
            GridPlayer::hierarchy()
        } else {
            GridPlayer::new(&Zone::APART)
        };
        let mut w = grow(p, 5, 9_000, 16);
        // The delay over the next day, hour by hour (a moment's figure
        // swings with the hour the town reached its size).
        let mut sum = 0.0;
        for _ in 0..24 {
            for _ in 0..HOUR {
                w.step();
            }
            sum += traffic::delay_factor(&w);
        }
        (w, sum / 24.0)
    });
    let ((ave, a), (st, s)) = (&towns[0], &towns[1]);
    let (a, s) = (*a, *s);
    eprintln!(
        "at {} and {} residents: trip time over free flow {a:.2} with avenues, {s:.2} on streets only",
        ave.stats.population, st.stats.population
    );
    // (At 9,000: with a household to each house fewer residents work and
    // drive, and at 6,000 the streets-only town is slower, about 1.8, but
    // not yet overloaded.)
    assert!(ave.stats.population >= 9_000 && st.stats.population >= 9_000);
    // What the player sees: the trip delay of the streets-only town well over
    // the 2.5 where newcomers start to stay away, the avenue city's well
    // under 2.
    assert!(a < 1.9, "{a}");
    assert!(s > 2.2 && s > a * 1.5, "{s} against {a}");
}

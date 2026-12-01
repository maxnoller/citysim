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
    // The trip delay on the hour as each town grows from 5,000 to 7,000
    // residents, averaged (one moment's figure swings by a third either way
    // from one seed or rule to the next).
    let towns = par_map([true, false], |avenues| {
        let mut p = if avenues {
            GridPlayer::hierarchy()
        } else {
            GridPlayer::new(&Zone::APART)
        };
        let mut w = World::new(5);
        let mut delays = Vec::new();
        while w.stats.population < 7_000 && w.time.tick < 14 * DAY {
            p.act(&mut w);
            w.step();
            if w.stats.population >= 5_000 && w.time.tick.is_multiple_of(HOUR) {
                delays.push(traffic::delay_factor(&w));
            }
        }
        let mean = delays.iter().sum::<f32>() / delays.len().max(1) as f32;
        (w.stats.population, delays.len(), mean)
    });
    let ((pa, na, a), (ps, ns, s)) = (towns[0], towns[1]);
    eprintln!("from 5,000 residents: trip time over free flow {a:.2} with avenues, {s:.2} on streets only");
    assert!(pa >= 7_000 && ps >= 7_000 && na > 10 && ns > 10, "{towns:?}");
    // What the player sees: the trip delay of the streets-only town over 2
    // on average (its rush hours past the 2.5 where newcomers start to stay
    // away), the avenue city's well under 2.
    assert!(a < 1.9, "{a}");
    // (Fire, police and health: some of the ill stay home, the town's own
    // staff work near: a little less than 2.2. With buses and trams and
    // pupils walking to school, both towns' roads carry fewer cars: about 1.7
    // against 1.2.)
    assert!(s > 1.6 && s > a * 1.35, "{s} against {a}");
}

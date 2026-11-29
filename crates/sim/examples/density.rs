//! Density by building form: lots, homes and jobs per hectare, frontage per
//! home and homes per 100 m of street, in grown towns.
//!
//! cargo run -p citysim_sim --release --example density [days]
use citysim_sim::scenarios::{self, GridPlayer};
use citysim_sim::*;

fn report(name: &str, w: &World) {
    // (buildings, lot m², built m², residents' places, jobs, frontage m)
    let mut rows: std::collections::BTreeMap<String, [f64; 6]> = Default::default();
    for b in w.buildings.values() {
        let key = format!("{:<13} {}", format!("{:?}", b.zone), form_of(b));
        let cell = CELL_SIZE as f64 * CELL_SIZE as f64;
        let r = rows.entry(key).or_default();
        r[0] += 1.0;
        r[1] += b.footprint.area() as f64 * cell;
        r[2] += b.footprint.built_area() as f64 * cell;
        r[3] += b.home_capacity() as f64;
        r[4] += b.uses.jobs() as f64;
        r[5] += b.size().0 as f64 * CELL_SIZE as f64;
    }
    let size = balance::ARRIVAL_AVG_SIZE as f64;
    println!(
        "== {name}: {} residents, {} buildings",
        w.stats.population,
        w.buildings.len()
    );
    println!(
        "{:<34} {:>5} {:>8} {:>10} {:>9} {:>9} {:>11} {:>11}",
        "zone / form", "n", "lots ha", "places/ha", "homes/ha", "jobs/ha", "m per home", "homes/100m"
    );
    for (k, r) in rows {
        let ha = r[1] / 10_000.0;
        let homes = r[3] / size;
        println!(
            "{k:<34} {:>5} {:>8.2} {:>10.0} {:>9.0} {:>9.0} {:>11.1} {:>11.1}",
            r[0],
            ha,
            r[3] / ha,
            homes / ha,
            r[4] / ha,
            if homes > 0.0 { r[5] / homes } else { f64::NAN },
            if r[5] > 0.0 { homes / r[5] * 100.0 } else { f64::NAN }
        );
    }
}

fn form_of(b: &Building) -> String {
    format!("{:?} l{}", b.form, b.level)
}

fn main() {
    let days: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(6);
    let day = balance::TICKS_PER_DAY as u64;
    let mut w = World::new(1);
    let mut p = GridPlayer::hierarchy();
    while w.time.tick < days * day {
        p.act(&mut w);
        w.step();
    }
    report("avenue city", &w);
    let mut e = World::new(1);
    scenarios::prebuilt(&mut e, |w| {
        scenarios::european(w);
    });
    while e.time.tick < days * day {
        e.step();
    }
    report("european town", &e);
}

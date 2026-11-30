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

/// Residents (places) per hectare of zoned land by zone (lots, empty cells
/// and the cells no lot reached).
fn zoned(w: &World) {
    let mut cells: std::collections::BTreeMap<String, (f64, f64)> = Default::default();
    let cell_ha = (CELL_SIZE * CELL_SIZE) as f64 / 10_000.0;
    for (_, c) in w.zoning.cells() {
        if let Some(z) = c.zone {
            cells.entry(format!("{z:?}")).or_default().0 += cell_ha;
        }
    }
    for b in w.buildings.values() {
        cells.entry(format!("{:?}", b.zone)).or_default().1 += b.home_capacity() as f64;
    }
    let (mut ha, mut res) = (0.0, 0.0);
    for (z, (a, r)) in &cells {
        println!(
            "  zoned {z:<12} {a:>7.2} ha, {r:>6.0} places, {:>5.0} per ha",
            r / a.max(1e-9)
        );
        if z == "Residential" || z == "Houses" || z == "Mixed" {
            ha += a;
            res += r;
        }
    }
    println!(
        "  zoned housing (town housing, houses, town centre): {ha:.2} ha, {:.0} places per ha",
        res / ha.max(1e-9)
    );
}

/// Lots by size (width x depth, cells) per zone.
fn lot_sizes(w: &World) {
    let mut m: std::collections::BTreeMap<(String, u32, u32), u32> = Default::default();
    for b in w.buildings.values() {
        *m.entry((
            format!("{:?}", b.zone),
            b.footprint.size[0] as u32,
            b.footprint.size[1] as u32,
        ))
        .or_default() += 1;
    }
    for ((z, wd, d), n) in m {
        println!("  lots {z:<12} {wd} x {d}: {n}");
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
    zoned(&w);
    lot_sizes(&w);
    let mut e = World::new(1);
    scenarios::prebuilt(&mut e, |w| {
        scenarios::european(w);
    });
    while e.time.tick < days * day {
        e.step();
    }
    report("european town", &e);
    zoned(&e);
}

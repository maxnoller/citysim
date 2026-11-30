//! Air, noise, ground and land value of a grown town, for calibration and
//! pictures.
//!
//! ```text
//! cargo run -p citysim_sim --release --example land -- dump SCENARIO DAYS OUT_DIR [SEED]
//! uv run --with matplotlib --with numpy python crates/sim/examples/plot_land.py OUT_DIR/SCENARIO out.png
//! ```
//!
//! `SCENARIO` is `hierarchy`, `streets`, `european` or `organic` (as in
//! `headless`). Writes `SCENARIO_cells.csv` (every field cell: `x,y` and
//! each layer), `SCENARIO_buildings.csv` (every building: position, zone,
//! level, residents, land value, desirability) and prints a summary of the
//! layers over homes, shops and works.
use citysim_sim::fields::{FIELD_M, Layer, PIECE};
use citysim_sim::scenarios::{self, GridPlayer};
use citysim_sim::{Use, World, Zone, balance, land};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("dump") => {
            let name = args.get(1).map_or("hierarchy", String::as_str);
            let days: u32 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(8);
            let out = args.get(3).map_or("target/land", String::as_str);
            let seed: u64 = args.get(4).and_then(|a| a.parse().ok()).unwrap_or(1);
            let w = grow(name, days, seed);
            std::fs::create_dir_all(out).expect("out dir");
            dump(&w, &format!("{out}/{name}"));
            summary(&w);
        }
        // The district-up-front player of `tests/balance.rs`, hour by hour
        // while it waits for money.
        Some("district") => {
            let mut w = World::new(7);
            let mut p = GridPlayer::new(&Zone::APART);
            p.build_ahead(&mut w, [8, 3, 3]);
            while w.stats.population < 5000 && w.time.day < 20 {
                p.act(&mut w);
                w.step();
                if w.time.tick.is_multiple_of(balance::TICKS_PER_HOUR as u64) {
                    let t = citysim_sim::services::totals(&w, citysim_sim::Service::Power);
                    println!(
                        "day {} h {:4.1} pop {:5} money {:7} net/day {:6} power demand {:6.1} supply {:6.1} wanted {} stations {} waiting {:?}",
                        w.time.day,
                        w.time.hour(),
                        w.stats.population,
                        w.economy.money,
                        w.economy.last_day.net(),
                        t.demand,
                        t.supply,
                        citysim_sim::scenarios::power_wanted(&w),
                        w.buildings.values().filter(|b| b.placed.is_some()).count(),
                        p.money_wait_ticks / 50
                    );
                }
            }
        }
        // The summary of a saved city.
        Some("stats") => {
            let w = World::load(&std::fs::read(&args[1]).expect("read save")).expect("save loads");
            summary(&w);
        }
        // The step's phases over `TICKS` steps of a saved city (where the
        // time goes).
        Some("prof") => {
            let mut w = World::load(&std::fs::read(&args[1]).expect("read save")).expect("save loads");
            let ticks: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(2000);
            citysim_sim::prof::enable(true);
            for _ in 0..ticks {
                w.step();
            }
            let mut v = citysim_sim::prof::take();
            v.sort_by_key(|x| std::cmp::Reverse(x.2));
            for (name, calls, ns) in v.iter().take(30) {
                println!(
                    "{name:28} {calls:8} calls {:9.1} us/step",
                    *ns as f64 / 1e3 / ticks as f64
                );
            }
        }
        _ => eprintln!("usage: land dump SCENARIO DAYS OUT_DIR [SEED] | prof SAVE [TICKS]"),
    }
}

/// A scenario grown for `days`.
pub fn grow(name: &str, days: u32, seed: u64) -> World {
    let mut w = World::new(seed);
    let mut player = match name {
        "hierarchy" => Some(GridPlayer::hierarchy()),
        "streets" => Some(GridPlayer::new(&Zone::APART)),
        "european" => {
            scenarios::prebuilt(&mut w, |w| {
                scenarios::european(w);
            });
            None
        }
        "short" => {
            scenarios::prebuilt(&mut w, scenarios::short_of_industry);
            None
        }
        "upwind" | "downwind" => {
            scenarios::prebuilt(&mut w, |w| scenarios::works_and_homes(w, name == "upwind"));
            None
        }
        "organic" => {
            scenarios::prebuilt(&mut w, |w| {
                scenarios::organic(w);
            });
            None
        }
        _ => panic!("unknown scenario {name}"),
    };
    let total = days as u64 * balance::TICKS_PER_DAY as u64;
    while w.time.tick < total {
        if let Some(p) = player.as_mut() {
            p.act(&mut w);
        }
        w.step();
    }
    w
}

fn dump(w: &World, stem: &str) {
    let f = &w.fields;
    let mut s = String::from("x,y");
    for l in Layer::ALL {
        s.push_str(&format!(",{l:?}"));
    }
    s.push('\n');
    for (x0, y0) in f.pieces() {
        for dy in 0..PIECE as i32 {
            for dx in 0..PIECE as i32 {
                let (x, y) = (x0 + dx, y0 + dy);
                s.push_str(&format!("{x},{y}"));
                for l in Layer::ALL {
                    s.push_str(&format!(",{:.3}", f.get(l, x, y)));
                }
                s.push('\n');
            }
        }
    }
    std::fs::write(format!("{stem}_cells.csv"), s).expect("write cells");
    let mut b = String::from("x,y,zone,level,residents,jobs,value,desirability,noise,air,ground\n");
    for (id, bb) in w.buildings.iter() {
        let p = land::spot_of(bb);
        let parts = land::parts_at(w, p);
        b.push_str(&format!(
            "{:.1},{:.1},{:?},{},{},{},{:.3},{:.3},{:.1},{:.2},{:.2}\n",
            p[0],
            p[1],
            bb.zone,
            bb.level,
            bb.residents(),
            bb.uses.jobs(),
            land::value_at(w, p),
            land::building_desirability(w, id),
            parts.noise_db,
            parts.air,
            parts.ground
        ));
    }
    std::fs::write(format!("{stem}_buildings.csv"), b).expect("write buildings");
    let wind = citysim_sim::fields::wind(w);
    std::fs::write(
        format!("{stem}_meta.csv"),
        format!(
            "field_m,wind_toward_rad,wind_speed,population\n{FIELD_M},{},{},{}\n",
            wind.toward_rad, wind.speed_mps, w.stats.population
        ),
    )
    .expect("write meta");
}

fn summary(w: &World) {
    type Group = (&'static str, fn(&citysim_sim::Building) -> bool);
    let groups: [Group; 3] = [
        ("homes", |b| b.has_homes()),
        ("shops", |b| b.has_customers()),
        ("works", |b| b.uses.has(Use::Industry)),
    ];
    println!(
        "pop {} buildings {} day {} pieces {}",
        w.stats.population,
        w.buildings.len(),
        w.time.day,
        w.fields.pieces().count()
    );
    for (name, f) in groups {
        let mut v: Vec<(f32, f32, f32, f32)> = w
            .buildings
            .values()
            .filter(|b| f(b))
            .map(|b| {
                let p = land::spot_of(b);
                let parts = land::parts_at(w, p);
                (parts.noise_db, parts.air, parts.ground, land::value_at(w, p))
            })
            .collect();
        if v.is_empty() {
            continue;
        }
        let q = |v: &mut Vec<(f32, f32, f32, f32)>, k: usize| -> [f32; 5] {
            let mut x: Vec<f32> = v
                .iter()
                .map(|t| match k {
                    0 => t.0,
                    1 => t.1,
                    2 => t.2,
                    _ => t.3,
                })
                .collect();
            x.sort_by(f32::total_cmp);
            let at = |p: f32| x[((x.len() - 1) as f32 * p) as usize];
            [at(0.0), at(0.1), at(0.5), at(0.9), at(1.0)]
        };
        println!(
            "{name:6} n={:5} noise {:?} air {:?} ground {:?} value {:?}",
            v.len(),
            q(&mut v, 0),
            q(&mut v, 1),
            q(&mut v, 2),
            q(&mut v, 3)
        );
    }
    let mut levels = [[0u32; 3]; 6];
    for b in w.buildings.values() {
        let z = Zone::GROWING.iter().position(|&z| z == b.zone).unwrap_or(5).min(5);
        levels[z][(b.level.clamp(1, 3) - 1) as usize] += 1;
    }
    println!("levels by zone {:?}: {levels:?}", Zone::GROWING);
    let cap: u32 = w.buildings.values().map(|b| b.home_capacity()).sum();
    println!(
        "commute {:.0} s, delay {:.2}, happiness {:.3}, homes {} of {} taken, demand {:?}",
        w.traffic.avg_commute_s,
        citysim_sim::traffic::delay_factor(w),
        w.people.stats.avg_happiness,
        w.stats.population,
        cap,
        w.demand
    );
}

//! Car bodies never overlap: measure it. Every tick, every vehicle is an
//! oriented rectangle at its body pose (`drive::body_pose`) and
//! of its own body size (`traffic::car_bodies`); overlapping pairs are
//! counted, by where they happen.
//!
//! ```text
//! cargo run -p citysim_sim --release --example overlap               # every scenario
//! cargo run -p citysim_sim --release --example overlap -- hierarchy  # one
//! ```
//! Scenarios (all grown side by side, one thread each): `organic`,
//! `hierarchy` (the avenue city), `streets` (the streets-only city), `rings`
//! (the avenue city with large and medium rings where avenues meet),
//! `minis` (the avenue city with mini rings where streets meet),
//! `street_rings` (the streets city with small rings, mini where small
//! does not fit), `street_minis` (the streets city with mini rings), `demo`
//! (the rings demo town: every size), `european` (narrow and pedestrian
//! streets, `scenarios::european`), `grand` (the avenue city with grand
//! rings where avenues cross, compact ones where that does not fit),
//! `compacts` (the streets city with compact two-lane rings). Each is grown to its day (`--days N`
//! overrides), then two in-game hours from `--hour H` (default 7) are
//! measured, with seed 11 (`--seeds N`: seeds 1..=N, one run per core at a
//! time). `OVERLAP_DETAIL=1` prints every pair.

use std::collections::BTreeMap;

use citysim_sim::scenarios::{self, GridPlayer};
use citysim_sim::*;

const ALL: &[&str] = &[
    "organic",
    "hierarchy",
    "streets",
    "rings",
    "minis",
    "street_rings",
    "street_minis",
    "demo",
    "european",
    "grand",
    "compacts",
];

struct Report {
    name: String,
    population: u32,
    ticks: u64,
    cars: u64,
    pairs: u64,
    worst: usize,
    deepest: f32,
    kinds: BTreeMap<String, u64>,
    detail: Vec<String>,
}

fn describe(w: &World, id: VehicleId) -> String {
    let v = &w.vehicles[id];
    let class = w.traffic.trips.get(id).map(|t| t.purpose);
    match v.junction {
        Some(jm) => {
            let ring = roundabout::roundabout(w, jm.node);
            let arms = w.traffic.junction_states.get(jm.node).map_or(String::new(), |j| {
                let m = &j.movements[jm.movement as usize];
                let kind = |a: u8| {
                    j.arms
                        .get(a as usize)
                        .map(|x| format!("{:?}", x.kind))
                        .unwrap_or_default()
                };
                format!(
                    " mv {} arm {} {}->{} {}",
                    jm.movement,
                    m.from_arm,
                    kind(m.from_arm),
                    m.to_arm,
                    kind(m.to_arm)
                )
            });
            format!(
                "{class:?} box {:?} ({} arms{}){arms} {:?} lane {}->{} at {:.1}/{:.1} m, {:.1} m/s",
                jm.node,
                w.roads.nodes[jm.node].segments.len(),
                ring.map_or(String::new(), |r| format!(", {r:?} ring")),
                jm.turn,
                jm.from_lane,
                jm.to_lane,
                jm.distance,
                jm.length,
                v.speed
            )
        }
        None => {
            let Some(s) = v.segment else {
                return "off the road".into();
            };
            let seg = &w.roads.segments[s];
            let (lo, hi) = drive::drivable_range(w, s, v.forward).unwrap_or((0.0, 0.0));
            format!(
                "{class:?} lane {s:?} {:?} fwd {} lane {} shift {:.2} at {:.1} (range {lo:.1}..{hi:.1} of {:.1}) {:.1} m/s",
                seg.kind, v.forward, v.lane, v.lane_shift, v.progress, seg.length, v.speed
            )
        }
    }
}

fn kind_of(w: &World, a: VehicleId, b: VehicleId) -> String {
    let (va, vb) = (&w.vehicles[a], &w.vehicles[b]);
    let ring = |v: &Vehicle| v.junction.and_then(|j| roundabout::roundabout(w, j.node));
    if let Some(r) = ring(va).or(ring(vb)) {
        return format!("{r:?} ring");
    }
    match (va.junction.is_some(), vb.junction.is_some()) {
        (true, true) => "both in a junction box".into(),
        (true, false) | (false, true) => "box and lane".into(),
        _ if va.segment == vb.segment && va.forward == vb.forward && va.lane == vb.lane => "same lane".into(),
        _ if va.segment == vb.segment && va.forward == vb.forward => "neighbouring lanes".into(),
        _ => "different roads".into(),
    }
}

fn run(name: &str, seed: u64, days: Option<u32>, hour: u64) -> Report {
    use citysim_sim::RoundaboutSize as R;
    let mut w = World::new(seed);
    let mut p = None;
    let default_days = match name {
        "organic" | "demo" | "european" => 6,
        "streets" | "street_rings" | "street_minis" | "compacts" => 10,
        _ => 9,
    };
    match name {
        "hierarchy" | "rings" | "minis" | "grand" => p = Some(GridPlayer::hierarchy()),
        "streets" | "street_rings" | "street_minis" | "compacts" => p = Some(GridPlayer::new(&Zone::ALL)),
        "demo" => scenarios::prebuilt(&mut w, |w| {
            scenarios::rings(w);
        }),
        "european" => scenarios::prebuilt(&mut w, |w| {
            scenarios::european(w);
        }),
        _ => scenarios::prebuilt(&mut w, |w| {
            scenarios::organic(w);
        }),
    }
    let days = days.unwrap_or(default_days) as u64;
    let start = days * balance::TICKS_PER_DAY as u64 + hour * balance::TICKS_PER_HOUR as u64
        - balance::START_TICK_OF_DAY as u64;
    let rings = |w: &mut World| {
        if w.time.tick % balance::TICKS_PER_HOUR as u64 == 1 {
            let (avenue, street): (&[R], &[R]) = match name {
                "rings" => (&[R::Large, R::Medium], &[]),
                "minis" | "street_minis" => (&[], &[R::Mini]),
                "street_rings" => (&[], &[R::Small, R::Mini]),
                "grand" => (&[R::Grand, R::Compact], &[]),
                "compacts" => (&[], &[R::Compact, R::Small]),
                _ => return,
            };
            // (The new forms are what is measured: their price is no object.)
            if matches!(name, "grand" | "compacts") {
                w.economy.money = w.economy.money.max(200_000);
            }
            scenarios::add_roundabouts_of(w, avenue, street, 20_000);
        }
    };
    let mut step = |w: &mut World| {
        if let Some(p) = p.as_mut() {
            p.act(w);
        }
        rings(w);
        w.step();
    };
    while w.time.tick < start {
        step(&mut w);
    }
    let mut r = Report {
        name: if seed == 11 {
            name.into()
        } else {
            format!("{name} seed {seed}")
        },
        population: w.stats.population,
        ticks: 0,
        cars: 0,
        pairs: 0,
        worst: 0,
        deepest: 0.0,
        kinds: BTreeMap::new(),
        detail: Vec::new(),
    };
    let detail = std::env::var("OVERLAP_DETAIL").is_ok();
    for _ in 0..2 * balance::TICKS_PER_HOUR {
        step(&mut w);
        r.ticks += 1;
        let bodies = traffic::car_bodies(&w);
        r.cars += bodies.len() as u64;
        let hits = traffic::overlapping_bodies(&bodies, 0.05);
        r.worst = r.worst.max(hits.len());
        r.pairs += hits.len() as u64;
        for &(a, b, depth) in &hits {
            r.deepest = r.deepest.max(depth);
            let (ia, ib) = (bodies[a].0, bodies[b].0);
            *r.kinds.entry(kind_of(&w, ia, ib)).or_default() += 1;
            if detail {
                r.detail.push(format!(
                    "  t {} depth {depth:.2}: {} | {}",
                    w.time.tick,
                    describe(&w, ia),
                    describe(&w, ib)
                ));
            }
        }
    }
    r
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<u64> {
        let i = args.iter().position(|a| a == flag)?;
        let v = args.get(i + 1).and_then(|v| v.parse().ok());
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let days = take("--days").map(|d| d as u32);
    let hour = take("--hour").unwrap_or(7);
    let seeds: Vec<u64> = match take("--seeds") {
        Some(n) => (1..=n).collect(),
        None => vec![11],
    };
    let names: Vec<&str> = if args.is_empty() {
        ALL.to_vec()
    } else {
        ALL.iter().copied().filter(|n| args.iter().any(|a| a == n)).collect()
    };
    let jobs: Vec<(&str, u64)> = names.iter().flat_map(|&n| seeds.iter().map(move |&s| (n, s))).collect();
    // One run per core at a time.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut reports: Vec<(usize, Report)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads.min(jobs.len()))
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&(n, seed)) = jobs.get(k) else { break };
                        out.push((k, run(n, seed, days, hour)));
                    }
                    out
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("scenario thread"))
            .collect()
    });
    reports.sort_by_key(|r| r.0);
    let reports: Vec<Report> = reports.into_iter().map(|r| r.1).collect();
    println!("scenario,population,cars_mean,pair_ticks,worst_at_once,deepest_m,where");
    for r in &reports {
        let kinds: Vec<String> = r.kinds.iter().map(|(k, n)| format!("{k}: {n}")).collect();
        println!(
            "{},{},{:.0},{},{},{:.2},{}",
            r.name,
            r.population,
            r.cars as f64 / r.ticks.max(1) as f64,
            r.pairs,
            r.worst,
            r.deepest,
            kinds.join("; ")
        );
        for d in &r.detail {
            println!("{d}");
        }
    }
}

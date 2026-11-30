//! What caps public transport's share: every worker's commute (home to work) in a saved city with lines, weighed
//! as the travel choice weighs it (`transit::offer`, `transit::ride_choice`), and the share that would ride with the
//! door-to-door cap (`RIDE_MAX_S`) at other values.
//!
//! ```text
//! cargo run -p citysim_sim --release --example transit_share -- SAVE
//! ```
use citysim_sim::{TripPurpose, World, balance, transit};

fn main() {
    let path = std::env::args().nth(1).expect("usage: transit_share SAVE");
    let w = World::load(&std::fs::read(&path).expect("read save")).expect("save loads");
    let caps = [420.0f32, 600.0, 900.0, 1200.0, 1800.0, f32::INFINITY];
    let (mut workers, mut no_offer) = (0u32, 0u32);
    let (mut over, mut carless, mut carless_ok) = (0u32, 0u32, 0u32);
    let mut expect = [0.0f64; 6];
    let mut times: Vec<f32> = Vec::new();
    let mut drives: Vec<f32> = Vec::new();
    let (mut cl_ride, mut cl_other): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    let mut car_ride: Vec<f32> = Vec::new();
    for (id, c) in w.citizens.iter() {
        let Some(job) = c.job else { continue };
        let Some(h) = w.households.get(c.household) else {
            continue;
        };
        let (Some(home), Some(work)) = (w.buildings.get(h.home), w.buildings.get(job.workplace)) else {
            continue;
        };
        workers += 1;
        let (from, to) = (home.center(), work.center());
        let pace = citysim_sim::walk::pace(&w, id);
        let Some(o) = transit::offer(&w, from, to, pace) else {
            no_offer += 1;
            continue;
        };
        let may_drive = c.drives() && h.cars > 0;
        let r = transit::ride_choice(&w, TripPurpose::ToWork, may_drive, &o, from, to, job.workplace);
        times.push(o.time_s);
        if may_drive {
            drives.push(r.other_s);
            car_ride.push(r.ride_s);
        } else {
            cl_ride.push(r.ride_s);
            cl_other.push(r.other_s);
            carless += 1;
            carless_ok += u32::from(r.share >= 1.0);
        }
        over += u32::from(r.over_cap);
        for (k, &cap) in caps.iter().enumerate() {
            if o.time_s <= cap {
                expect[k] += r.share as f64;
            }
        }
    }
    let pct = |v: &mut Vec<f32>, p: f32| {
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(((v.len() as f32 - 1.0) * p) as usize)
            .copied()
            .unwrap_or(f32::NAN)
    };
    let offered = workers - no_offer;
    println!(
        "{workers} workers; {no_offer} without a ride on offer (no stop within {} m of both doors); {offered} offered",
        balance::STOP_WALK_MAX_M
    );
    println!(
        "offered rides door to door: p25 {:.0} s, median {:.0} s, p75 {:.0} s; over the cap of {:.0} s: {over}",
        pct(&mut times, 0.25),
        pct(&mut times, 0.5),
        pct(&mut times, 0.75),
        balance::RIDE_MAX_S
    );
    println!(
        "the car as it feels for those with one: median {:.0} s; without a car: {carless}, of whom {carless_ok} would \
         ride (before the cap)",
        pct(&mut drives, 0.5)
    );
    println!(
        "as it feels, medians: car owners' ride {:.0} s against the car {:.0} s; without a car, the ride {:.0} s \
         against {:.0} s (their way without a car, times CARLESS_RIDE_FACTOR {})",
        pct(&mut car_ride, 0.5),
        pct(&mut drives, 0.5),
        pct(&mut cl_ride, 0.5),
        pct(&mut cl_other, 0.5),
        balance::CARLESS_RIDE_FACTOR
    );
    for (k, &cap) in caps.iter().enumerate() {
        println!(
            "cap {:>6} s: {:.0} expected riders, {:.1} % of workers",
            if cap.is_finite() {
                format!("{cap:.0}")
            } else {
                "none".into()
            },
            expect[k],
            100.0 * expect[k] / workers.max(1) as f64
        );
    }
}

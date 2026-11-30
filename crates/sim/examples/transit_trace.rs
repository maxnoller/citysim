//! Trace a town's buses: where each line's vehicles are, how fast, what they are doing (a debugging aid).
//! `cargo run -p citysim_sim --release --example transit_trace -- [seed] [pop] [hours]`

use citysim_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let pop: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(5000);
    let hours: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(6);
    let mut w = World::new(seed);
    let mut p = scenarios::GridPlayer::hierarchy();
    while w.stats.population < pop && w.time.day < 20 {
        p.act(&mut w);
        w.step();
    }
    w.economy.money += 200_000;
    let mut tp = scenarios::transit::TransitPlayer::default();
    tp.act(&mut w, 0, 0);
    let quiet = std::env::var("QUIET").is_ok();
    let h = balance::TICKS_PER_HOUR as u64;
    for t in 0..hours * h {
        w.step();
        if t % (balance::TICKS_PER_HOUR as u64 / 4) == 0 {
            tp.act(&mut w, 0, 0);
        }
        if t % 100 == 0 && !quiet {
            for (v, b) in w.transit.buses.iter() {
                let Some(veh) = w.vehicles.get(v) else { continue };
                let line = w.transit.lines.get(b.line).map_or(0, |l| l.number);
                let trip = w.traffic.trips.get(v);
                println!(
                    "t {t:6} line {line} {v:?} {:?} call {} spd {:4.1} seg {:?} prog {:5.1} lane {} route {} wait {} box {}",
                    b.state,
                    b.call,
                    veh.speed,
                    veh.segment,
                    veh.progress,
                    veh.lane,
                    veh.route.len(),
                    trip.map_or(0, |t| t.wait_ticks),
                    veh.junction.is_some()
                );
            }
        }
    }
    for l in w.transit.lines.values() {
        println!(
            "line {}: {} calls, cycle {:.0} s, {} vehicles, headway {:?}, today {:?}",
            l.number,
            l.plan.calls.len(),
            l.plan.cycle_s,
            l.vehicles,
            l.headway_s(),
            l.today
        );
    }
    let waits: Vec<u64> = w
        .transit
        .stops
        .values()
        .flat_map(|s| s.queue.iter().map(|q| (w.time.tick - q.since) / 20))
        .collect();
    println!("waiting now {} (longest {:?} s)", waits.len(), waits.iter().max());
    println!("{:?}", w.transit.today);
}

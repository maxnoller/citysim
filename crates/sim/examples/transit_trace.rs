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
    scenarios::transit::ensure_depot(&mut w);
    w.cache_roads();
    let stops = scenarios::transit::stop_places(&w, 160.0);
    for l in scenarios::transit::line_layouts(&stops, 250.0) {
        scenarios::transit::draw_line(&mut w, &l);
    }
    let h = balance::TICKS_PER_HOUR as u64;
    for t in 0..hours * h {
        w.step();
        if t % 100 == 0 {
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
    println!("{:?}", w.transit.today);
}

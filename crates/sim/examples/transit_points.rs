//! Points for scripted play on a saved town: each line's stops, and road midpoints (streets and avenues) near a
//! point. `cargo run -p citysim_sim --example transit_points -- SAVE [X Y R]`
use citysim_sim::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w = World::load(&std::fs::read(&a[1]).expect("a save")).expect("loads");
    for (id, l) in w.transit.lines.iter() {
        let pts: Vec<String> = l
            .stops()
            .filter_map(|s| w.transit.stops.get(s))
            .map(|s| format!("{:.0},{:.0}", s.pos[0], s.pos[1]))
            .collect();
        println!("line {} {:?}: {}", l.number, id, pts.join(" "));
    }
    if let Ok(out) = std::env::var("AS_BLOCK18") {
        // The same world as a build before public transport writes it (for comparing builds).
        std::fs::write(out, save::save_with_extension(&w, 7, 18)).expect("write");
        return;
    }
    if std::env::var("OFFERS").is_ok() {
        let mut w = w.clone();
        w.economy.money = 1_000_000;
        let n = scenarios::transit::TransitPlayer::default().act(&mut w, 0, 0);
        println!("{n} lines laid out, {} stops", w.transit.stops.len());
        let homes: Vec<_> = w
            .buildings
            .iter()
            .filter(|(_, b)| b.has_homes())
            .map(|(_, b)| b.center())
            .collect();
        let works: Vec<_> = w
            .buildings
            .iter()
            .filter(|(_, b)| !b.has_homes())
            .map(|(_, b)| b.center())
            .collect();
        let delay = traffic::delay_factor(&w);
        let mut rows = Vec::new();
        for k in 0..600usize {
            let a = homes[(k * 7919) % homes.len()];
            let b = works[(k * 104729) % works.len()];
            let Some(o) = transit::offer(&w, a, b, 1.75) else {
                continue;
            };
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
            let est = d * 1.3 / 10.0 + 6.0;
            rows.push((
                d,
                o.time_s,
                o.felt_s,
                o.walk_in + o.walk_out,
                est * delay,
                est * 1.8 * delay * 2.0,
                o.legs.len(),
            ));
        }
        rows.sort_by(|x, y| x.0.total_cmp(&y.0));
        let take = rows.iter().filter(|r| r.2 <= r.5).count();
        println!("carless would take {take} of {}", rows.len());
        for r in rows.iter().step_by(rows.len().max(20) / 20) {
            println!(
                "dist {:5.0} ride {:5.0} felt {:5.0} walks {:4.0} | car {:4.0} carless*2 {:5.0} legs {}",
                r.0, r.1, r.2, r.3, r.4, r.5, r.6
            );
        }
        println!("{} offers, delay {delay:.2}", rows.len());
        return;
    }
    if std::env::var("LAYOUT").is_ok() {
        let mut w = w.clone();
        let old: Vec<LineId> = w.transit.lines.keys().collect();
        for l in old {
            w.apply(Command::Transit(TransitCommand::RemoveLine { line: l }))
                .unwrap();
        }
        w.economy.money = 1_000_000;
        w.cache_roads();
        let stops = scenarios::transit::stop_places(&w, scenarios::transit::STOP_SPACING_M);
        let centre = scenarios::transit::town_centre(&w);
        println!("{} stop places, centre {centre:?}", stops.len());
        for l in scenarios::transit::radial_layouts(&stops, centre) {
            let points: Vec<transit::PointRef> = l
                .iter()
                .map(|&pos| transit::PointRef::Stop(transit::StopRef::New { pos, bay: true }))
                .collect();
            let r = w.preview(&Command::Transit(TransitCommand::SetLine {
                line: None,
                points,
                looped: false,
                fleet: transit::Fleet::Bus,
            }));
            println!("layout of {}: {:?}", l.len(), r.map(|p| p.cost));
            println!("  drawn: {:?}", scenarios::transit::draw_line(&mut w, &l));
        }
        return;
    }
    let (x, y, r) = if a.len() >= 5 {
        (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap())
    } else {
        (1000.0f32, 1000.0f32, 300.0f32)
    };
    for (_, s) in w.roads.segments.iter() {
        let p = s.pose(s.length * 0.5, 0.0).pos;
        if ((p[0] - x).powi(2) + (p[1] - y).powi(2)).sqrt() < r && s.length > 50.0 {
            println!("road {:?} len {:.0} mid {:.0},{:.0}", s.kind, s.length, p[0], p[1]);
        }
    }
}

#[allow(dead_code)]
fn unused() {}

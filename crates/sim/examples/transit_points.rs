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

//! Car trips given up, by the kind of road they stood on and by junction:
//! `cargo run -p citysim_sim --release --example giveups -- SCENARIO SEED DAYS` (european, 1, 10). Grows the
//! scripted town (`organic`, `european`, or a `GridPlayer` layout: `hierarchy`, `streets`) and prints, per road kind,
//! how many cars gave up standing on it, then the ten nodes the most of them were waiting for.

use std::collections::BTreeMap;

use citysim_sim::scenarios::{self, GridPlayer};
use citysim_sim::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = args.first().map_or("european", String::as_str);
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let days: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let mut w = World::new(seed);
    let mut player = match name {
        "hierarchy" => Some(GridPlayer::hierarchy()),
        "streets" => Some(GridPlayer::new(&Zone::APART)),
        "organic" => {
            scenarios::prebuilt(&mut w, |w| {
                scenarios::organic(w);
            });
            None
        }
        _ => {
            scenarios::prebuilt(&mut w, |w| {
                let _ = scenarios::european(w);
            });
            None
        }
    };
    // On the last day from 12:00 to 17:00, once a minute: cars on a
    // pedestrian street, by why they are there.
    let mut midday: BTreeMap<&str, u32> = BTreeMap::new();
    while w.time.tick < days * balance::TICKS_PER_DAY as u64 {
        if let Some(p) = &mut player {
            p.act(&mut w);
        }
        w.step();
        let h = w.time.hour();
        if w.time.tick + (balance::TICKS_PER_DAY as u64) >= days * balance::TICKS_PER_DAY as u64
            && (12.0..17.0).contains(&h)
            && w.time.tick.is_multiple_of(balance::TICKS_PER_HOUR as u64 / 60)
        {
            for (id, v) in w.vehicles.iter() {
                let Some(s) = v
                    .segment
                    .filter(|&s| w.roads.segments.get(s).is_some_and(|x| x.kind.pedestrian()))
                else {
                    continue;
                };
                let Some(t) = w.traffic.trips.get(id) else { continue };
                let home = v.household.and_then(|h| w.households.get(h)).map(|h| h.home);
                let why = if matches!(t.purpose, TripPurpose::MoveIn | TripPurpose::MoveOut) {
                    "moving"
                } else if home.is_some() && (home == t.from_building || home == t.to_building) {
                    "resident"
                } else if t.purpose == TripPurpose::Goods {
                    "delivery"
                } else if t.dest.is_some_and(|d| d.segment == s) {
                    "other, ending there"
                } else {
                    "other, passing or leaving"
                };
                *midday.entry(why).or_default() += 1;
            }
        }
    }
    let mut by_kind: BTreeMap<String, u32> = BTreeMap::new();
    let mut by_node: BTreeMap<NodeId, u32> = BTreeMap::new();
    for &(_, s, fwd, _, _) in traffic::debug_gave_up(&w) {
        let Some(seg) = w.roads.segments.get(s) else {
            *by_kind.entry("(road gone)".into()).or_default() += 1;
            continue;
        };
        *by_kind.entry(format!("{:?}", seg.kind)).or_default() += 1;
        *by_node.entry(if fwd { seg.b } else { seg.a }).or_default() += 1;
    }
    println!(
        "{name} seed {seed}, {days} days: {} residents, {} given up",
        w.stats.population, w.traffic.stuck_removed
    );
    println!("  cars on pedestrian streets, 12:00-17:00 of the last day, sampled each minute: {midday:?}");
    for (k, n) in &by_kind {
        println!("  on {k}: {n}");
    }
    let mut nodes: Vec<(u32, NodeId)> = by_node.into_iter().map(|(n, c)| (c, n)).collect();
    nodes.sort_by_key(|n| std::cmp::Reverse(n.0));
    for (c, n) in nodes.into_iter().take(10) {
        let node = &w.roads.nodes[n];
        let kinds: Vec<String> = node
            .segments
            .iter()
            .map(|&s| format!("{:?}", w.roads.segments[s].kind))
            .collect();
        let control = junction::junction(&w, n).map(|j| format!("{:?}", j.control));
        println!("  node {n:?} at {:?}: {c} ({kinds:?}, {control:?})", node.pos);
    }
}

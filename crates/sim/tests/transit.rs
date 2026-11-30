//! Public transport: lines drawn over a grown town, buses as vehicles, people riding them.

mod common;

use citysim_sim::transit::{BusState, RideStage};
use citysim_sim::*;
use common::*;

/// The avenue city grown to a few thousand residents by its scripted player.
fn grown(seed: u64, pop: u32) -> World {
    let mut w = World::new(seed);
    let mut p = scenarios::GridPlayer::hierarchy();
    while w.stats.population < pop && w.time.day < 20 {
        p.act(&mut w);
        w.step();
    }
    w
}

/// A depot and the scripted player's lines.
fn with_lines(w: &mut World) -> usize {
    w.economy.money += 200_000;
    assert!(scenarios::transit::ensure_depot(w), "a depot");
    w.cache_roads();
    let stops = scenarios::transit::stop_places(w, 160.0);
    let layouts = scenarios::transit::line_layouts(&stops, 250.0);
    eprintln!(
        "pop {} day {}: {} stop places, {} layouts {:?}",
        w.stats.population,
        w.time.day,
        stops.len(),
        layouts.len(),
        layouts.iter().map(|l| l.len()).collect::<Vec<_>>()
    );
    let mut n = 0;
    for l in layouts {
        let r = scenarios::transit::draw_line(w, &l);
        eprintln!("line of {} stops: {r:?}", l.len());
        if r.is_some() {
            n += 1;
        }
    }
    n
}

#[test]
fn buses_run_and_people_ride() {
    let mut w = grown(3, 5_000);
    let lines = with_lines(&mut w);
    assert!(lines >= 2, "{lines} lines");
    let mut most_buses = 0;
    let mut riding = 0;
    for t in 0..(30 * HOUR) {
        w.step();
        if t % 200 == 0 {
            w.check_sim_invariants().unwrap();
            most_buses = most_buses.max(w.transit.buses.values().count());
            riding = riding.max(
                w.transit
                    .riders
                    .values()
                    .filter(|r| matches!(r.stage, RideStage::Riding(_)))
                    .count(),
            );
        }
    }
    for (id, l) in w.transit.lines.iter() {
        let buses: Vec<_> = w
            .transit
            .buses
            .values()
            .filter(|b| b.line == id)
            .map(|b| (b.state, b.call, b.aboard.len()))
            .collect();
        eprintln!(
            "line {}: {} calls, cycle {:.0} s, {} vehicles, headway {:?}, cut {:?}; y {:?} t {:?}; buses {:?}",
            l.number,
            l.plan.calls.len(),
            l.plan.cycle_s,
            l.vehicles,
            l.headway_s(),
            l.plan.cut,
            l.yesterday,
            l.today,
            buses
        );
    }
    eprintln!("yesterday {:?}", w.transit.yesterday);
    let today = w.transit.yesterday;
    eprintln!(
        "{lines} lines, {most_buses} buses at most, {} offered, {} trips, {} boardings, ${:.0} fares, ${:.0} running, {} gave up, {riding} riding at most",
        today.offered, today.trips, today.boardings, today.fares, today.running, today.gave_up
    );
    assert!(most_buses >= lines, "buses out: {most_buses}");
    assert!(today.trips > 50, "trips by public transport: {}", today.trips);
    assert!(today.boardings > 20, "boardings: {}", today.boardings);
    assert!(today.rides > 20, "rides to the door: {}", today.rides);
    assert!(
        w.transit
            .buses
            .values()
            .any(|b| b.state == BusState::AtStop || b.state == BusState::Running),
        "buses on their lines"
    );
    // The save keeps it all, and a reload is the same world.
    let bytes = w.save();
    let back = World::load(&bytes).unwrap();
    back.check_sim_invariants().unwrap();
    assert!(back.transit == w.transit, "transit after a reload");
    assert!(back == w, "the world after a reload");
}

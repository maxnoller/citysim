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
    let mut in_bay = false;
    for t in 0..(30 * HOUR) {
        w.step();
        if t % 200 == 0 {
            w.check_sim_invariants().unwrap();
            most_buses = most_buses.max(w.transit.buses.values().count());
            in_bay |= w.transit.buses.values().any(|b| b.in_bay);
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
    assert!(in_bay, "a bus pulled into a bay");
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

/// An older build's save (block 19) of a city with lines loads as a city without them: riders on their way arrive
/// off the map, the buses are vans finishing their trip, nothing is broken.
#[test]
fn a_save_without_the_transit_block_is_a_city_without_lines() {
    let mut w = grown(3, 3_000);
    with_lines(&mut w);
    for _ in 0..(6 * HOUR) {
        w.step();
    }
    assert!(w.transit.riders.values().next().is_some(), "people riding");
    let old = World::load(&save::save_with_extension(&w, 7, 19)).unwrap();
    assert!(old.transit.lines.is_empty() && old.transit.stops.is_empty());
    old.check_sim_invariants().unwrap();
    let mut old = old;
    for _ in 0..HOUR {
        old.step();
    }
    old.check_sim_invariants().unwrap();
}

/// A road under a line taken away: the line takes another way or is cut (and says so); undo gives it back exactly.
#[test]
fn a_road_edit_reroutes_or_cuts_a_line_and_undo_gives_it_back() {
    let mut w = grown(3, 3_000);
    with_lines(&mut w);
    let (l, line) = w.transit.lines.iter().next().unwrap();
    let stop_roads: Vec<SegmentId> = line.stops().map(|s| w.transit.stops[s].segment).collect();
    let s = line
        .plan
        .legs
        .iter()
        .flat_map(|g| g.route.iter().copied())
        .find(|s| !stop_roads.contains(s) && w.roads.segments[*s].kind != RoadKind::Highway)
        .expect("a road a leg runs on");
    let before = w.clone();
    let plan = w.transit.lines[l].plan.clone();
    let len = w.roads.segments[s].length;
    let cmd = Command::RemoveRoad {
        segment: s,
        from_m: 0.0,
        to_m: len,
    };
    w.apply(cmd).unwrap();
    let after = w.clone();
    let line = &w.transit.lines[l];
    assert!(line.plan != plan, "planned again");
    assert!(
        line.plan.legs.iter().all(|g| !g.route.contains(&s)) || !line.plan.cut.is_empty(),
        "off the road that went, or cut"
    );
    use citysim_sim::transit::NoticeKind;
    assert!(
        w.transit
            .notices
            .iter()
            .any(|n| n.line == l && matches!(n.what, NoticeKind::Rerouted | NoticeKind::Cut)),
        "the player is told: {:?}",
        w.transit.notices
    );
    w.apply(Command::Undo(Box::new(EditRecord::new(&before, &after, &before))))
        .unwrap();
    assert_eq!(w.transit.lines[l].plan, plan, "the plan back");
    assert!(w.transit.stops == before.transit.stops || w.transit.stops.len() == before.transit.stops.len());
    w.check_sim_invariants().unwrap();
}

/// A tram line on track through the avenue city: track laid (a reserved strip on the avenue), a tram depot, trams
/// out on the line and people riding them; cars keep out of the strip's lane; the save keeps it all; a road split
/// under the track keeps it on both halves; lifting track under the line cuts it, and undo puts it back.
#[test]
fn trams_run_on_track_and_cars_keep_off_the_strip() {
    let mut w = grown(3, 5_000);
    w.economy.money += 600_000;
    assert!(scenarios::transit::ensure_depot(&mut w), "a depot");
    w.cache_roads();
    let stops = scenarios::transit::stop_places(&w, 160.0);
    let pool = scenarios::transit::stop_places(&w, 60.0);
    let centre = scenarios::transit::town_centre(&w);
    let _ = stops;
    let _ = pool;
    let way = scenarios::transit::tram_corridor(&w, centre, 150.0);
    eprintln!("tram way: {} stops", way.len());
    let line = scenarios::transit::make_tram_line(&mut w, &way).expect("a tram line");
    let strip = w
        .transit
        .tracks
        .values()
        .filter(|t| t.kind == transit::TrackKind::Reserved)
        .count();
    eprintln!("{} pieces of track, {strip} reserved", w.transit.tracks.len());
    assert!(strip > 0, "a reserved strip on the avenue");
    w.check_sim_invariants().unwrap();
    let (mut trams, mut at_stop, mut in_strip_lane, mut on_strip) = (0, false, 0usize, 0usize);
    for t in 0..(12 * HOUR) {
        w.step();
        if t % 100 == 0 {
            w.check_sim_invariants().unwrap();
            trams = trams.max(w.vehicles.values().filter(|v| v.class == VehicleClass::Tram).count());
            at_stop |= w
                .transit
                .buses
                .iter()
                .any(|(v, b)| b.state == BusState::AtStop && w.vehicles[v].class == VehicleClass::Tram);
            for v in w.vehicles.values() {
                if let Some(s) = v.segment
                    && w.transit
                        .tracks
                        .get(&s)
                        .is_some_and(|t| t.kind == transit::TrackKind::Reserved)
                    && !v.class.is_tram()
                    && v.lane_shift == 0.0
                {
                    on_strip += 1;
                    in_strip_lane += usize::from(v.lane == 1);
                }
            }
        }
    }
    let l = &w.transit.lines[line];
    eprintln!(
        "line fleet {:?}; vehicles out: {:?}",
        l.fleet,
        w.transit
            .buses
            .iter()
            .map(|(v, b)| (b.line == line, w.vehicles.get(v).map(|x| x.class)))
            .collect::<Vec<_>>()
    );
    eprintln!(
        "trams {trams}, line yesterday {:?} today {:?}; cars on strip roads {on_strip}, in its lane {in_strip_lane}",
        l.yesterday, l.today
    );
    assert!(trams >= 1, "trams out");
    assert!(at_stop, "a tram at a stop");
    assert!(l.yesterday.riders + l.today.riders > 10, "people ride the tram");
    // (Those in it are turning left across it at the next junction: on this avenue's short pieces, a car
    // turning left is always within its preparing distance.)
    assert!(
        (in_strip_lane as f32) < 0.12 * on_strip.max(1) as f32,
        "cars keep out of the strip's lane: {in_strip_lane} of {on_strip}"
    );
    let bytes = w.save();
    let back = World::load(&bytes).unwrap();
    assert!(back.transit == w.transit, "transit after a reload");
    assert!(back == w, "the world after a reload");

    // A road split under the track (the middle of a tracked avenue piece made a street) keeps the track on all
    // three parts, the strip in the street on the street's.
    let (&s, _) = w
        .transit
        .tracks
        .iter()
        .find(|(s, _)| w.roads.segments[**s].length > 50.0 && w.roads.segments[**s].kind == RoadKind::Avenue)
        .expect("a long tracked avenue piece");
    let tracked_len: f32 = w.transit.tracks.keys().map(|s| w.roads.segments[*s].length).sum();
    let len = w.roads.segments[s].length;
    let before = w.clone();
    let r = w.apply(Command::SetRoadKind {
        segment: s,
        from_m: len * 0.4,
        to_m: len * 0.6,
        kind: RoadKind::Street,
    });
    if r.is_ok() {
        let after_len: f32 = w.transit.tracks.keys().map(|s| w.roads.segments[*s].length).sum();
        eprintln!("track {tracked_len:.0} m before the split, {after_len:.0} m after");
        assert!((after_len - tracked_len).abs() < 2.0, "the track on both halves");
        w.check_sim_invariants().unwrap();
        let after = w.clone();
        w.apply(Command::Undo(Box::new(EditRecord::new(&before, &after, &before))))
            .unwrap();
        assert!(w.transit.tracks == before.transit.tracks, "undo gives the track back");
    } else {
        eprintln!("the avenue could not be made a street there: {r:?}");
    }

    // Lifting the track under the line cuts it; undo gives it back.
    let plan = w.transit.lines[line].plan.clone();
    let stop = w.transit.stops[plan.calls[1].stop].pos;
    let next = w.transit.stops[plan.calls[2].stop].pos;
    let before = w.clone();
    w.apply(Command::Transit(transit::TransitCommand::LayTrack {
        points: vec![stop, next],
        kind: None,
    }))
    .unwrap();
    assert!(!w.transit.lines[line].plan.cut.is_empty(), "the line is cut");
    let after = w.clone();
    w.apply(Command::Undo(Box::new(EditRecord::new(&before, &after, &before))))
        .unwrap();
    assert!(w.transit.tracks == before.transit.tracks, "the track back");
    assert_eq!(w.transit.lines[line].plan, plan, "the plan back");
    w.check_sim_invariants().unwrap();
}

/// A line drawn anew without the stop a rider got on at (they are aboard): the rider's leg goes on from where they
/// get off, and the city saves and loads (the leg kept the old call's index, past the shorter plan's end: the save
/// check refused the town's own save).
#[test]
fn a_rider_aboard_keeps_a_valid_leg_when_their_stop_leaves_the_line() {
    let mut w = grown(3, 3_000);
    with_lines(&mut w);
    let mut found = None;
    // (Got on at one of the round's last calls: its index is past the end of a plan two calls shorter.)
    for _ in 0..(30 * HOUR) {
        w.step();
        found =
            w.transit.riders.iter().find_map(|(c, r)| {
                let leg = r.legs.get(r.leg as usize)?;
                let line = w.transit.lines.get(leg.line)?;
                (matches!(r.stage, RideStage::Riding(_)) && leg.board as usize + 2 >= line.plan.calls.len())
                    .then_some((c, leg.line, line.plan.calls[leg.board as usize].stop))
            });
        if found.is_some() {
            break;
        }
    }
    let (c, line, stop) = found.expect("someone riding");
    let points: Vec<transit::PointRef> = w.transit.lines[line]
        .points
        .iter()
        .filter(|p| **p != transit::LinePoint::Stop(stop))
        .map(|p| match *p {
            transit::LinePoint::Stop(s) => transit::PointRef::Stop(transit::StopRef::At(s)),
            transit::LinePoint::Via(v) => transit::PointRef::Via(v),
        })
        .collect();
    let r = w.apply(Command::Transit(transit::TransitCommand::SetLine {
        line: Some(line),
        points,
        looped: w.transit.lines[line].looped,
        fleet: w.transit.lines[line].fleet,
    }));
    eprintln!(
        "rider {c:?} on line {line:?}, the stop it got on at taken out: {:?}",
        r.map(|p| p.cost)
    );
    w.check_sim_invariants().unwrap();
    for _ in 0..HOUR {
        w.step();
    }
    w.check_sim_invariants().unwrap();
    let back = World::load(&w.save()).expect("its own save loads");
    assert!(back.transit == w.transit);
}

/// On a map larger than the standard one the town lies beyond the standard
/// map's edge (the highway enters at the middle of the west edge): its
/// lines' stops still give cover and find riders, and a save of it loads as
/// it was (the stops, the cover and the save's checks reach as far as the
/// map does).
#[test]
fn lines_run_beyond_the_standard_map_on_a_larger_one() {
    let map = MapSize::new(768).unwrap();
    let mut w = World::new_on(5, map);
    let mut p = scenarios::GridPlayer::hierarchy();
    while w.stats.population < 1500 && w.time.day < 20 {
        p.act(&mut w);
        w.step();
    }
    assert!(with_lines(&mut w) > 0, "lines drawn");
    let beyond = |q: [f32; 2]| q[0].max(q[1]) > MAP_SIZE_M + 1000.0;
    assert!(
        w.transit.stops.values().any(|s| beyond(s.pos)),
        "stops beyond the standard map"
    );
    let start = w.time.tick;
    while w.time.tick < start + balance::TICKS_PER_DAY as u64 {
        w.step();
    }
    assert!(
        w.transit
            .stops
            .values()
            .any(|s| beyond(s.pos) && transit::coverage(&w, s.pos) > 0.0),
        "cover beyond the standard map"
    );
    assert!(w.transit.yesterday.boardings + w.transit.today.boardings > 0, "riders");
    let bytes = w.save();
    let back = World::load(&bytes).expect("the larger town with lines loads");
    assert_eq!(back.map, map);
    assert!(back == w);
}

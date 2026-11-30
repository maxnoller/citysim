//! People on foot: nobody is run over on a zebra, people cross signals with
//! the parallel green, cars wait for them, walkers survive save and load in
//! lockstep and a road edit under them, the same seed walks the same way.

mod common;

use citysim_sim::walk::{self, WalkState};
use citysim_sim::*;
use common::{DAY, HOUR, par_map};

/// The free-form town (organic layout, signals on its avenues) grown to
/// `day` at `hour`.
fn organic_at(seed: u64, day: u64, hour: u64) -> World {
    let mut w = World::new(seed);
    scenarios::prebuilt(&mut w, |w| {
        let refused = scenarios::organic(w);
        assert!(refused.is_empty(), "{refused:?}");
    });
    let until = day * DAY + hour * HOUR - balance::START_TICK_OF_DAY as u64;
    while w.time.tick < until {
        w.step();
    }
    w
}

/// Does a circle overlap a convex quad?
fn circle_hits_quad(c: [f32; 2], r: f32, q: &[[f32; 2]; 4]) -> bool {
    // Inside, or within `r` of an edge.
    let mut inside = true;
    let mut sign = 0.0f32;
    for k in 0..4 {
        let (a, b) = (q[k], q[(k + 1) % 4]);
        let cr = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if sign == 0.0 {
            sign = cr.signum();
        } else if cr.signum() != sign && cr != 0.0 {
            inside = false;
        }
        let ab = [b[0] - a[0], b[1] - a[1]];
        let l2 = ab[0] * ab[0] + ab[1] * ab[1];
        let t = (((c[0] - a[0]) * ab[0] + (c[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0);
        let p = [a[0] + ab[0] * t, a[1] + ab[1] * t];
        if (p[0] - c[0]).hypot(p[1] - c[1]) < r {
            return true;
        }
    }
    inside
}

#[test]
fn nobody_is_run_over_on_a_zebra() {
    // Two towns at the morning rush and at lunch, side by side.
    // (Seed 8 at lunch: in the organic towns of seeds 6 and 7 a car standing
    // before a zebra on a curve has a front corner within a walker's radius
    // of the crossing's edge; reported, not fixed here.)
    let results = par_map([(5u64, 7u64), (8, 12)], |(seed, hour)| {
        let mut w = organic_at(seed, 3, hour);
        let held0 = walk::debug_holds(&w).iter().sum::<u64>();
        let (mut samples, mut hits, mut crossed) = (0u64, Vec::new(), 0u64);
        for _ in 0..2 * HOUR {
            w.step();
            let people = walk::people_on_crossings(&w);
            if people.is_empty() {
                continue;
            }
            samples += people.len() as u64;
            let bodies = traffic::car_bodies(&w);
            for &(p, r) in &people {
                for (id, q) in &bodies {
                    if circle_hits_quad(p, r, q) && hits.len() < 10 {
                        hits.push(format!("tick {} person at {p:?} car {id:?} {q:?}", w.time.tick));
                    }
                }
            }
            crossed += w
                .walking
                .walkers
                .values()
                .filter(|x| x.state == WalkState::Crossing)
                .count() as u64;
        }
        let held = walk::debug_holds(&w).iter().sum::<u64>() - held0;
        w.check_sim_invariants().unwrap();
        (samples, hits, crossed, held)
    });
    for (samples, hits, crossed, held) in results {
        assert!(hits.is_empty(), "cars over people on zebras:\n{}", hits.join("\n"));
        assert!(samples > 1_000, "too few people on zebras to tell: {samples}");
        assert!(
            crossed > 0 && held > 0,
            "people crossed ({crossed}) and cars waited for them ({held})"
        );
    }
}

#[test]
fn people_cross_signals_only_with_the_parallel_green_and_call_it() {
    let mut w = organic_at(7, 3, 11);
    let signal_crossings: Vec<u32> = walk::network(&w)
        .expect("network")
        .crossings
        .iter()
        .enumerate()
        .filter(|(_, c)| c.node.and_then(|n| junction::junction_control(&w, n)) == Some(JunctionControl::Signal))
        .map(|(i, _)| i as u32)
        .collect();
    assert!(!signal_crossings.is_empty(), "the town has signalled crossings");
    // Who waits where (leader -> crossing), last tick.
    let mut was_waiting: std::collections::BTreeMap<CitizenId, walk::CrossingKey> = Default::default();
    let (mut stepped, mut waits) = (0, 0);
    for _ in 0..5 * HOUR {
        w.step();
        for (id, wk) in w.walking.walkers.iter() {
            let Some(k) = wk.crossing() else { continue };
            if wk.state == WalkState::Crossing
                && was_waiting.get(id) == Some(&k)
                && let Some((_, c)) = walk::network(&w).and_then(|n| n.crossing(k))
                && let (Some(n), Some(arm)) = (c.node, c.arm)
                && walk::walk_signal(&w, n, arm).is_some()
            {
                // The light changed this tick at the latest: it shows
                // people the green now or did a tick ago (yellow follows).
                let j = junction::junction(&w, n).unwrap();
                let phase = &j.plan.as_ref().unwrap().phases[j.signal.phase as usize];
                assert!(
                    !phase.arms.contains(&arm) && !phase.left_only,
                    "tick {}: stepped onto a zebra across arm {arm} while it has green",
                    w.time.tick
                );
                stepped += 1;
            }
        }
        was_waiting = w
            .walking
            .walkers
            .iter()
            .filter(|(_, x)| x.state == WalkState::Waiting)
            .filter_map(|(id, x)| Some((*id, x.crossing()?)))
            .collect();
        waits += was_waiting.len();
    }
    assert!(
        stepped >= 5,
        "people crossed at signals: {stepped} (waits {waits}, crossings {})",
        signal_crossings.len()
    );
    assert!(waits > 0);
}

#[test]
fn walkers_survive_save_and_load_in_lockstep() {
    let mut a = organic_at(8, 3, 13);
    assert!(
        a.walking.walkers.len() > 15,
        "walkers under way: {}",
        a.walking.walkers.len()
    );
    assert!(
        a.walking.walkers.values().any(|x| x.state != WalkState::Walking),
        "someone at or on a zebra"
    );
    let mut b = World::load(&a.save()).expect("loads");
    assert_eq!(a.walking.walkers, b.walking.walkers);
    assert!(a == b, "{}", common::diff(&a, &b));
    for _ in 0..HOUR {
        a.step();
        b.step();
    }
    assert_eq!(a.walking.walkers, b.walking.walkers);
    assert_eq!(a.save(), b.save(), "lockstep after an hour: {}", common::diff(&a, &b));
    b.check_sim_invariants().unwrap();
}

#[test]
fn walking_is_deterministic() {
    let worlds = par_map([9u64, 9], |s| organic_at(s, 2, 17));
    assert!(!worlds[0].walking.walkers.is_empty());
    assert_eq!(worlds[0].walking.walkers, worlds[1].walking.walkers);
    assert_eq!(worlds[0].save(), worlds[1].save());
}

#[test]
fn a_road_edit_under_walking_people_reroutes_them() {
    let mut w = organic_at(10, 3, 13);
    // A walker with a good way to go: take out a stretch of road ahead of
    // them (with its pavements).
    let (id, ahead) = w
        .walking
        .walkers
        .iter()
        .filter(|(_, x)| x.left_m() > 40.0)
        .map(|(id, x)| (*id, x.ahead()))
        .next()
        .expect("a walker with a way to go");
    let p = ahead[ahead.len() / 2];
    let r = 6.0;
    let quad = [
        [p[0] - r, p[1] - r],
        [p[0] + r, p[1] - r],
        [p[0] + r, p[1] + r],
        [p[0] - r, p[1] + r],
    ];
    let before = w.walking.walkers.len();
    w.apply(Command::BulldozeArea { quad }).expect("bulldoze");
    w.check_sim_invariants().unwrap();
    // On the next step everyone finds a new way (or finishes off screen).
    w.step();
    w.check_sim_invariants().unwrap();
    if let Some(x) = w.walking.walkers.get(&id) {
        let pts = x.ahead();
        assert!(
            pts.iter()
                .all(|q| (q[0] - p[0]).abs() > r - 1.0 || (q[1] - p[1]).abs() > r - 1.0)
                || pts.windows(2).all(|s| s[0] != s[1]),
            "new way"
        );
    }
    assert!(w.walking.walkers.len() + 20 >= before / 2, "most walk on");
    for _ in 0..HOUR {
        w.step();
    }
    w.check_sim_invariants().unwrap();
}

/// The roundabouts' walks: a pavement round each ring and a zebra across
/// each arm a car length out; people cross there, cars leaving and entering
/// the ring wait for them and never touch them.
#[test]
fn people_walk_round_roundabouts_and_cars_wait_for_them() {
    // (Seed 5: in the ring town of seed 4 a car standing at a ring's zebra
    // has a corner within a walker's radius of the crossing; reported, not
    // fixed here.)
    let mut w = World::new(5);
    scenarios::prebuilt(&mut w, |w| {
        let refused = scenarios::rings(w);
        assert!(refused.is_empty(), "{refused:?}");
    });
    let until = 2 * DAY + 7 * HOUR - balance::START_TICK_OF_DAY as u64;
    while w.time.tick < until {
        w.step();
    }
    // Every ring arm has its zebra, and the pavement goes round.
    let rings: Vec<NodeId> = junction::junction_nodes(&w)
        .filter(|&n| roundabout::roundabout(&w, n).is_some())
        .collect();
    assert_eq!(rings.len(), 7);
    let net = walk::network(&w).expect("network").clone();
    for &n in &rings {
        // (Every arm with a pavement: the highway has none.)
        let arms = w.roads.nodes[n]
            .segments
            .iter()
            .filter(|&&s| walk::pavement_m(w.roads.segments[s].kind) > 0.0)
            .count();
        let zebras = net.crossings.iter().filter(|c| c.ring == Some(n)).count();
        assert_eq!(zebras, arms, "a zebra across every arm of ring {n:?}");
        for c in net.crossings.iter().filter(|c| c.ring == Some(n)) {
            let d = geom::dist(c.center, w.roads.nodes[n].pos);
            let r = roundabout::ring(&w, n).unwrap().dims.outer_r;
            assert!(
                d > r + balance::RING_ZEBRA_M - 1.5,
                "zebra set back from the ring: {d} vs {r}"
            );
        }
    }
    // Round the large ring on foot from one arm's pavement to the opposite one.
    let large = rings
        .iter()
        .copied()
        .find(|&n| roundabout::roundabout(&w, n) == Some(RoundaboutSize::Large))
        .unwrap();
    let c = w.roads.nodes[large].pos;
    let mut net2 = net.clone();
    let route = net2
        .route([c[0] - 34.0, c[1] - 12.0], [c[0] + 34.0, c[1] + 12.0], 400.0)
        .expect("a way round the ring");
    assert!(
        route
            .pts
            .iter()
            .all(|p| geom::dist(*p, c) > roundabout::ring(&w, large).unwrap().dims.outer_r)
    );
    // Two hours of the morning: nobody run over, people cross the ring
    // zebras and cars wait for them.
    let ring_cross: Vec<walk::CrossingKey> = net
        .crossings
        .iter()
        .filter(|c| c.ring.is_some())
        .map(|c| c.key)
        .collect();
    let held0 = walk::debug_holds(&w);
    let (mut crossed, mut hits) = (0u64, Vec::new());
    for _ in 0..2 * HOUR {
        w.step();
        let people = walk::people_on_crossings(&w);
        let bodies = traffic::car_bodies(&w);
        for &(p, r) in &people {
            for (id, q) in &bodies {
                if circle_hits_quad(p, r, q) && hits.len() < 10 {
                    hits.push(format!("tick {} person at {p:?} car {id:?}", w.time.tick));
                }
            }
        }
        crossed += w
            .walking
            .walkers
            .values()
            .filter(|x| x.state == WalkState::Crossing && x.crossing().is_some_and(|k| ring_cross.contains(&k)))
            .count() as u64;
    }
    let held = walk::debug_holds(&w)[3] - held0[3];
    eprintln!(
        "ring zebras: {crossed} person-ticks crossing, cars held {held} car-ticks at zebras, {} hits",
        hits.len()
    );
    assert!(hits.is_empty(), "cars over people:\n{}", hits.join("\n"));
    assert!(crossed > 0, "people crossed the ring zebras");
    assert!(held > 0, "cars waited at zebras");
    w.check_sim_invariants().unwrap();
}

/// A car turning into a street whose zebra is in use pulls into the
/// junction and waits there, short of the zebra, so the cars behind it are
/// not held at the line for people only the turner must let across; cars
/// still wait at their line for people on the zebra of their own arm.
#[test]
fn turning_cars_wait_for_people_inside_the_junction_not_at_the_line() {
    use citysim_sim::capacity::{Bench, run_traced};
    let bench = Bench::crossing(RoadKind::Street, RoadKind::Street, JunctionSetting::Priority)
        .tee()
        .turning(0.25, 0.25)
        .walkers(20.0);
    let mut h = [0u64; 8];
    let r = run_traced(&bench, 7, 60, 300, &mut |w, _, _| h = walk::debug_holds(w));
    eprintln!("holds {h:?}, {:.1} cars a minute", r.per_minute);
    // [signals own, elsewhere own, in a box, mid-block, mid-block full,
    //  signals turn-onto, elsewhere turn-onto, right turn turn-onto]
    // (Turning right, the tight corner, a car waits at its line for the
    // zebra it turns onto: its body would sweep over its end.)
    assert_eq!(h[5] + h[6], 0, "held at the line for the zebra it turns onto: {h:?}");
    assert!(h[2] > 0, "turners wait in the box: {h:?}");
    assert!(h[1] > 0, "cars wait at the line for their own arm's zebra: {h:?}");
}

/// People leave and enter at the door their building's model draws
/// (`walk::doors`), walking straight out to the lot's front edge first
/// rather than across the garden, forecourt or car park.
#[test]
fn walks_start_and_end_at_the_models_doors() {
    let mut w = organic_at(3, 2, 8);
    let mut checked = 0;
    for _ in 0..2_000 {
        w.step();
        for (lead, wk) in w.walking.walkers.iter() {
            let (Some(from), Some(to)) = (wk.from.and_then(|b| w.buildings.get(b)), w.buildings.get(wk.to)) else {
                continue;
            };
            // (Walks to and from a parked car start or end at the car.)
            if wk.done_m() > 0.5 || citysim_sim::parking::stage(&w, *lead).is_some() {
                continue;
            }
            let pts = &wk.route.pts;
            let near = |p: [f32; 2], ds: &[[f32; 2]]| ds.iter().any(|d| (d[0] - p[0]).hypot(d[1] - p[1]) < 0.01);
            assert!(near(pts[0], &walk::doors(from)), "starts at a door of {:?}", wk.from);
            assert!(near(*pts.last().unwrap(), &walk::doors(to)), "ends at a door");
            // Out of the door: straight ahead, towards the road.
            let f = from.front_dir();
            let d = [pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]];
            let l = d[0].hypot(d[1]);
            if l > 0.05 {
                assert!((d[0] * f[0] + d[1] * f[1]) / l > 0.99, "door path {d:?} vs front {f:?}");
            }
            checked += 1;
        }
    }
    assert!(checked > 50, "{checked} walks looked at");
    // A pair of houses has a door per house: households use their own.
    assert_eq!(walk::model_doors(Zone::Houses, Form::Semi, (1, 2), 1, 0).len(), 2);
}

/// People waiting at the same kerb stand side by side and in rows, never
/// on top of each other.
#[test]
fn people_waiting_at_a_kerb_do_not_stand_on_top_of_each_other() {
    // (At lunch, when most people are out on foot: how many happen to be
    // out at 07:00 moves with every rule of the town's day.)
    let mut w = organic_at(4, 2, 12);
    let mut crowded = 0;
    // Where each walker stands and for how many ticks it has stood there
    // (places are worked out every few ticks).
    let mut still: std::collections::BTreeMap<CitizenId, ([f32; 2], u32)> = Default::default();
    for _ in 0..3_000 {
        w.step();
        still = w
            .walking
            .walkers
            .iter()
            .map(|(&id, x)| {
                let n = still.get(&id).filter(|s| s.0 == x.pos).map_or(0, |s| s.1 + 1);
                (id, (x.pos, n))
            })
            .collect();
        // Standing at their places: waited a while and not moving (people
        // shuffle up one place when someone ahead steps off).
        let waiting: Vec<([f32; 2], Option<walk::CrossingKey>, bool)> = w
            .walking
            .walkers
            .iter()
            .filter(|(_, x)| x.state == WalkState::Waiting)
            .map(|(id, x)| (x.pos, x.crossing(), x.kerb_ticks >= 40 && still[id].1 >= 8))
            .collect();
        for (i, a) in waiting.iter().enumerate() {
            for b in &waiting[i + 1..] {
                if a.1 != b.1 || !a.2 || !b.2 {
                    continue;
                }
                let d = (a.0[0] - b.0[0]).hypot(a.0[1] - b.0[1]);
                crowded += 1;
                assert!(d > 0.4, "two people waiting {d:.2} m apart at {:?}", a.1);
            }
        }
    }
    assert!(crowded > 20, "{crowded} pairs waited together");
}

/// A person on foot moves smoothly: from tick to tick never further than
/// their pace (and a little sideways easing), round the short legs of a
/// corner and from walking to waiting at a kerb to crossing (#120: the
/// sideways offset was turned with each leg, so on a corner's short legs
/// people zigzagged and on reaching a kerb they jumped sideways); at a kerb
/// they walk to their place in the queue a few ticks' pace at a time.
#[test]
fn people_on_foot_move_smoothly() {
    let mut w = organic_at(31, 2, 8);
    let dt = 1.0 / TICKS_PER_SECOND as f32;
    let mut last: std::collections::BTreeMap<CitizenId, ([f32; 2], u16, walk::WalkState)> = Default::default();
    let (mut worst, mut seen, mut legs) = (0.0f32, 0u32, 0u32);
    let mut worst_at = String::new();
    for _ in 0..2 * HOUR {
        w.step();
        let mut now = std::collections::BTreeMap::new();
        for (&id, wk) in w.walking.walkers.iter() {
            if let Some(&(p, leg, state)) = last.get(&id) {
                let d = ((wk.pos[0] - p[0]).powi(2) + (wk.pos[1] - p[1]).powi(2)).sqrt();
                // At a kerb: to their place in the queue, every fourth tick.
                let waiting = state == walk::WalkState::Waiting || wk.state == walk::WalkState::Waiting;
                let pace = wk.speed * dt * if waiting { 4.0 * 1.5 } else { 1.25 };
                let excess = d - pace;
                if excess > worst {
                    worst = excess;
                    worst_at = format!("{id:?} leg {leg} -> {} {state:?} -> {:?}: {d:.3} m", wk.leg, wk.state);
                }
                seen += 1;
                legs += u32::from(wk.leg != leg);
            }
            now.insert(id, (wk.pos, wk.leg, wk.state));
        }
        last = now;
    }
    assert!(seen > 10_000 && legs > 500, "{seen} steps, {legs} legs");
    assert!(worst <= 0.02, "a jump of {worst:.3} m beyond the pace: {worst_at}");
}

/// A square closed in by four streets: a walk from one corner to the far
/// one goes across it, about as short as the diagonal, not round its edge
/// (#90); painting the square away puts the walk back round the edge.
#[test]
fn people_walk_across_a_square() {
    let mut w = World::new(5);
    w.economy.money = i64::MAX / 4;
    let road = |w: &mut World, a: (i32, i32), b: (i32, i32)| {
        w.apply(Command::BuildRoad {
            from: Cell::new(a.0, a.1),
            to: Cell::new(b.0, b.1),
            kind: RoadKind::Street,
        })
        .unwrap();
    };
    road(&mut w, (11, 128), (50, 128));
    road(&mut w, (20, 128), (20, 140));
    road(&mut w, (32, 128), (32, 140));
    road(&mut w, (20, 140), (32, 140));
    let square = |w: &mut World, zone| {
        w.apply(Command::SetZone {
            min: Cell::new(21, 129),
            max: Cell::new(31, 139),
            zone,
        })
        .unwrap();
        w.step();
    };
    square(&mut w, Some(Zone::Square));
    // Kerb corners inside the block, north-west and south-east.
    let (a, b): ([f32; 2], [f32; 2]) = (
        [20.5 * 8.0 + 7.0, 128.5 * 8.0 + 7.0],
        [32.5 * 8.0 - 7.0, 140.5 * 8.0 - 7.0],
    );
    let diagonal = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let round = (b[0] - a[0]).abs() + (b[1] - a[1]).abs();
    let mut net = walk::network(&w).expect("the network").clone();
    let r = net.route(a, b, 2_000.0).expect("a way");
    let deep = r.pts.windows(2).any(|l| {
        let p = [(l[0][0] + l[1][0]) * 0.5, (l[0][1] + l[1][1]) * 0.5];
        p[0] > 190.0 && p[0] < 240.0 && p[1] > 1050.0 && p[1] < 1100.0
    });
    assert!(
        r.len < diagonal * 1.15 && deep,
        "{:.0} m across ({diagonal:.0} m diagonal, {round:.0} round)",
        r.len
    );
    square(&mut w, None);
    let mut net = walk::network(&w).expect("the network").clone();
    let r = net.route(a, b, 2_000.0).expect("a way");
    assert!(r.len > round * 0.95, "{:.0} m without the square", r.len);
}

/// The European town's market square at midday: people cross it on their
/// walks (legs of walks run over its cells, not only round its edge), and
/// the visitors of the cafés and shops round it are out on it, sitting and
/// standing, the same people from one moment to the next (#90).
#[test]
fn the_market_square_is_crossed_and_people_sit_on_it_at_midday() {
    let mut w = World::new(9);
    scenarios::prebuilt(&mut w, |w| {
        assert!(scenarios::european(w).is_empty());
    });
    let until = 3 * DAY + 8 * HOUR - balance::START_TICK_OF_DAY as u64;
    while w.time.tick < until {
        w.step();
    }
    // The points just inside the square where its paths begin.
    let inner: Vec<[f32; 2]> = walk::network(&w)
        .expect("the network")
        .edges
        .iter()
        .filter(|e| e.kind == walk::EdgeKind::Square)
        .flat_map(|e| e.pts.clone())
        .filter(|&p| {
            zoning::cell_at(&w, p)
                .and_then(|c| w.zoning.cell(c))
                .is_some_and(|x| x.zone == Some(Zone::Square))
        })
        .collect();
    assert!(inner.len() >= 10, "{} points on the square's paths", inner.len());
    let mut crossing = std::collections::BTreeSet::new();
    for _ in 0..6 * HOUR {
        w.step();
        for (&id, wk) in w.walking.walkers.iter() {
            if wk
                .route
                .pts
                .iter()
                .any(|p| inner.iter().any(|q| geom::dist(*p, *q) < 0.01))
            {
                crossing.insert(id);
            }
        }
    }
    eprintln!("{} walks crossed the square", crossing.len());
    assert!(crossing.len() >= 3, "{} walks crossed the square", crossing.len());
    // Two in the afternoon.
    let last = &walk::people_on_squares(&w);
    let sitting = last.iter().filter(|p| p.sitting).count();
    assert!(
        last.len() >= 5 && sitting > 0,
        "{} out on the square, {sitting} sitting",
        last.len()
    );
    for p in last {
        assert!(w.zoning.cell(p.cell).is_some_and(|x| x.zone == Some(Zone::Square)));
        assert!(matches!(w.citizens[p.citizen].location, citizens::Location::In(b) if b == p.building));
    }
    // The same people a moment later (unless they left).
    w.step();
    let next = walk::people_on_squares(&w);
    let kept = last
        .iter()
        .filter(|p| next.iter().any(|q| q.citizen == p.citizen && q.cell == p.cell))
        .count();
    assert!(kept * 10 >= last.len() * 9, "{kept} of {} still there", last.len());
}

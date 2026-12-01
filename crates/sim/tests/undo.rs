//! Undo is exact: after any sequence of edits, taking all of them back
//! gives the world as it was. A seeded search applies random actions to
//! grown towns (roads of every kind drawn across each other and over
//! buildings and zoned land, splits, parts removed, areas bulldozed, kinds
//! changed, roundabouts set and removed, junction settings, buildings of the
//! catalogue placed, zoning), takes
//! them all back with `Command::Undo` and compares roads (ids, curves,
//! serials, the ids to come), junction settings and rings, zoning, buildings,
//! households, residents and money. A failure prints the seed and the
//! shortest prefix of the actions that fails.
//!
//! What is deliberately not compared (docs/simulation.md, "Undo"): cars
//! and people on foot a removed road cut off (their trip ended off screen),
//! so residents who were travelling are compared by who they are, not
//! where; households' car and trip state; the job-search queue.
//!
//! `UNDO_SEED=n` replays one sequence, `UNDO_SEQUENCES=n` sets how many.

mod common;

use std::collections::BTreeMap;

use citysim_sim::citizens::{Activity, Location};
use citysim_sim::*;
use common::*;

use common::actions::{ActionRng as Rng, base, command};

/// An action: one command, or now and then a few at once (a grid, a
/// chain), recorded as one.
fn action(w: &mut World, r: &mut Rng, log: &mut Vec<Command>) -> Option<EditRecord> {
    let before = w.clone();
    let n = if r.chance(0.15) { 2 + r.below(3) } else { 1 };
    let mut any = false;
    for _ in 0..n {
        let Some(cmd) = command(w, r) else { continue };
        if w.apply(cmd.clone()).is_ok() {
            log.push(cmd);
            any = true;
        }
    }
    any.then(|| EditRecord::new(&before, w, &before))
        .filter(|r| !r.is_empty())
}

// ------------------------------------------------------------- compare ----

/// The keys an `IdMap` hands out next (its free list, seen from outside).
fn next_keys<K: slotmap::Key, V: Clone>(m: &IdMap<K, V>, v: V) -> Vec<K> {
    let mut m = m.clone();
    (0..6).map(|_| m.insert(v.clone())).collect()
}

/// Where `a` (before) and `b` (after everything was taken back) differ.
fn differences(a: &World, b: &World) -> Vec<String> {
    let mut out = Vec::new();
    let mut d = |what: String| out.push(what);
    // Roads.
    if a.roads.nodes != b.roads.nodes {
        d("road nodes".into());
    }
    let seg = |w: &World| -> Vec<(SegmentId, NodeId, NodeId, RoadKind, Curve, u64)> {
        w.roads
            .segments
            .iter()
            .map(|(k, s)| (k, s.a, s.b, s.kind, s.curve, s.serial))
            .collect()
    };
    if seg(a) != seg(b) {
        d("road segments".into());
    }
    if let Some(s) = a.roads.segments.values().next()
        && next_keys(&a.roads.segments, s.clone()) != next_keys(&b.roads.segments, s.clone())
    {
        d("segment ids to come".into());
    }
    if a.roads.next_serial != b.roads.next_serial {
        d(format!("next serial {} / {}", a.roads.next_serial, b.roads.next_serial));
    }
    // Junctions.
    // (After a midnight an Auto junction's control follows the traffic.)
    let same_day = a.time.day == b.time.day;
    let js = |w: &World| -> BTreeMap<NodeId, (JunctionSetting, Option<RoundaboutSize>, Option<JunctionControl>)> {
        w.traffic
            .junction_states
            .iter()
            .filter(|(n, _)| w.roads.nodes.get(*n).is_some_and(|x| x.segments.len() >= 3))
            .map(|(n, j)| (n, (j.setting, j.ring, same_day.then_some(j.control))))
            .collect()
    };
    let (ja, jb) = (js(a), js(b));
    if ja != jb {
        let first = ja.iter().find(|(n, v)| jb.get(n) != Some(v));
        d(format!(
            "junctions: {first:?} now {:?}",
            first.and_then(|(n, _)| jb.get(n))
        ));
    }
    // Stops and lines (what lives on them, people waiting and the day's figures, is not the action's).
    let stops = |w: &World| -> Vec<(StopId, [f32; 2], SegmentId, f32, bool, u32)> {
        w.transit
            .stops
            .iter()
            .map(|(k, s)| (k, s.pos, s.segment, s.from_a, s.bay, s.seed))
            .collect()
    };
    if stops(a) != stops(b) {
        d(format!("stops ({} / {})", a.transit.stops.len(), b.transit.stops.len()));
    }
    type LineShape = (
        LineId,
        u16,
        u8,
        Vec<citysim_sim::transit::LinePoint>,
        bool,
        u8,
        u16,
        citysim_sim::transit::Fleet,
        citysim_sim::transit::LinePlan,
    );
    let lines = |w: &World| -> Vec<LineShape> {
        w.transit
            .lines
            .iter()
            .map(|(k, l)| {
                (
                    k,
                    l.number,
                    l.colour,
                    l.points.clone(),
                    l.looped,
                    l.vehicles,
                    l.fare,
                    l.fleet,
                    l.plan.clone(),
                )
            })
            .collect()
    };
    if lines(a) != lines(b) {
        let (la, lb) = (lines(a), lines(b));
        let first = la.iter().zip(lb.iter()).find(|(x, y)| x != y).map(|(x, y)| {
            if x.8 != y.8 {
                format!(
                    "plan: calls {:?} / {:?}, cut {:?} / {:?}",
                    x.8.calls, y.8.calls, x.8.cut, y.8.cut
                )
            } else {
                format!("{:?} / {:?}", (x.0, x.1, x.3.len(), x.5), (y.0, y.1, y.3.len(), y.5))
            }
        });
        d(format!(
            "lines ({} / {}): {first:?}",
            a.transit.lines.len(),
            b.transit.lines.len()
        ));
    }
    if let Some(l) = a.transit.lines.values().next()
        && next_keys(&a.transit.lines, l.clone()) != next_keys(&b.transit.lines, l.clone())
    {
        d("line ids to come".into());
    }
    if let Some(s) = a.transit.stops.values().next()
        && next_keys(&a.transit.stops, s.clone()) != next_keys(&b.transit.stops, s.clone())
    {
        d("stop ids to come".into());
    }
    // Land.
    if a.zoning.lattices != b.zoning.lattices {
        let k = (0..a.zoning.lattices.len().max(b.zoning.lattices.len()))
            .find(|&k| a.zoning.lattices.get(k) != b.zoning.lattices.get(k));
        let cell = k.and_then(|k| {
            let (la, lb) = (a.zoning.lattices.get(k)?.as_ref()?, b.zoning.lattices.get(k)?.as_ref()?);
            la.cells
                .iter()
                .find(|(ij, x)| lb.cells.get(ij) != Some(x))
                .map(|(ij, x)| (*ij, *x, lb.cells.get(ij).copied()))
        });
        d(format!("zoning lattice {k:?}: {cell:?}"));
    }
    if a.zoning.blocks != b.zoning.blocks {
        d("zone blocks".into());
    }
    // Buildings.
    if a.buildings != b.buildings {
        let first = a.buildings.iter().find(|(k, x)| b.buildings.get(*k) != Some(x));
        d(format!(
            "buildings ({} / {}): {:?} now {:?}",
            a.buildings.len(),
            b.buildings.len(),
            first.map(|(k, x)| (k, x.zone, x.uses, x.footprint.min)),
            first
                .and_then(|(k, _)| b.buildings.get(k))
                .map(|x| (x.uses, x.footprint.min)),
        ));
    }
    if let Some(x) = a.buildings.values().next()
        && next_keys(&a.buildings, x.clone()) != next_keys(&b.buildings, x.clone())
    {
        d("building ids to come".into());
    }
    // Households and residents.
    let travelling = |w: &World, c: CitizenId| {
        w.citizens
            .get(c)
            .is_some_and(|c| matches!(c.location, Location::Travelling(_)))
    };
    for (k, h) in a.households.iter() {
        let Some(g) = b.households.get(k) else {
            d(format!("{k:?} is gone"));
            continue;
        };
        let same = (h.home, &h.citizens, h.money, h.rent, h.kind, h.seed, h.cars)
            == (g.home, &g.citizens, g.money, g.rent, g.kind, g.seed, g.cars);
        if !same {
            d(format!("{k:?} differs"));
        }
    }
    if a.households.len() != b.households.len() {
        d(format!("households {} / {}", a.households.len(), b.households.len()));
    }
    for (k, c) in a.citizens.iter() {
        let Some(e) = b.citizens.get(k) else {
            d(format!("{k:?} is gone"));
            continue;
        };
        let who = (
            c.household,
            c.seed,
            c.age_days,
            c.stage,
            c.job.map(|j| (j.workplace, j.shift, j.wage, j.since_day)),
        );
        let now = (
            e.household,
            e.seed,
            e.age_days,
            e.stage,
            e.job.map(|j| (j.workplace, j.shift, j.wage, j.since_day)),
        );
        if who != now {
            d(format!("{k:?}: {who:?} now {now:?}"));
            continue;
        }
        if travelling(a, k) {
            continue;
        }
        let place = (
            c.activity,
            c.location,
            c.until_tick,
            &c.journal,
            c.hopeless_commutes,
            c.unemployed_days,
        );
        let place_now = (
            e.activity,
            e.location,
            e.until_tick,
            &e.journal,
            e.hopeless_commutes,
            e.unemployed_days,
        );
        if place != place_now {
            d(format!("{k:?}: {:?} now {:?}", place.0, place_now.0));
        }
    }
    if a.citizens.len() != b.citizens.len() {
        d(format!("citizens {} / {}", a.citizens.len(), b.citizens.len()));
    }
    // Money.
    if a.economy.money != b.economy.money {
        d(format!("money {} / {}", a.economy.money, b.economy.money));
    }
    out.truncate(6);
    out
}

/// How a sequence is run.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// Records taken from the world before and after each action.
    Exact,
    /// Records taken from scratch copies (`World::command_scratch`), as the
    /// interface's planner makes them, the people from the world.
    Scratch,
    /// Time passes between the actions and between the undos: the roads,
    /// junction settings and rings come back exactly, and the world holds
    /// together.
    Time,
}

/// Apply `actions` random actions (seeded) to `w0` and take them all back.
fn replay(w0: &World, seed: u64, actions: usize, mode: Mode) -> (Vec<Command>, Vec<String>) {
    let mut w = w0.clone();
    let mut r = Rng(seed);
    let mut recs = Vec::new();
    let mut log = Vec::new();
    let trace = std::env::var("UNDO_TRACE").is_ok();
    let mut befores = Vec::new();
    let mut problems = Vec::new();
    for _ in 0..actions {
        let w_before = trace.then(|| (w.clone(), log.len()));
        let rec = if mode == Mode::Scratch {
            let mut s = w.command_scratch();
            let before = s.clone();
            let real = w.clone();
            let mut rs = Rng(r.0);
            let mut slog = Vec::new();
            action(&mut s, &mut rs, &mut slog);
            for c in &slog {
                w.apply(c.clone())
                    .expect("what the scratch copy accepted the world accepts");
            }
            r = rs;
            log.extend(slog.iter().cloned());
            let rec = EditRecord::new(&before, &s, &real);
            (!slog.is_empty() && !rec.is_empty()).then_some(rec)
        } else {
            action(&mut w, &mut r, &mut log)
        };
        if rec.is_some()
            && let Some(b) = w_before
        {
            befores.push(b);
        }
        recs.extend(rec);
        if mode == Mode::Time {
            for _ in 0..r.below(600) {
                w.step();
            }
            // What is kept up to date where edits changed it is what making it again gives.
            if let Err(e) = w.check_derived() {
                problems.push(format!("derived state after {:?}: {e}", log.last()));
            }
        }
    }
    for rec in recs.into_iter().rev() {
        if let Err(e) = w.apply(Command::Undo(Box::new(rec))) {
            problems.push(format!("undo refused: {e}"));
        }
        if let Some((b, k)) = befores.pop() {
            let d = differences(&b, &w);
            if !d.is_empty() {
                eprintln!("undo of commands {k}.. {:?} differs: {d:?}", &log[k..]);
                break;
            }
        }
        if mode == Mode::Time {
            for _ in 0..r.below(200) {
                w.step();
            }
            if let Err(e) = w.check_derived() {
                problems.push(format!("derived state after an undo: {e}"));
            }
        }
    }
    if let Err(e) = w.check_invariants() {
        problems.push(format!("invariants: {e}"));
    }
    if let Err(e) = w.check_sim_invariants() {
        problems.push(format!("sim invariants: {e}"));
    }
    let diff = differences(w0, &w);
    if mode == Mode::Time {
        // The people and the money have lived on.
        problems.extend(diff.into_iter().filter(|d| {
            d.starts_with("road") || d.starts_with("segment") || d.starts_with("next") || d.starts_with("junctions")
        }));
    } else {
        problems.extend(diff);
    }
    (log, problems)
}

/// Run `sequences` random sequences of `actions` actions on each base town.
fn run(sequences: u64, actions: usize, mode: Mode) {
    let only: Option<u64> = std::env::var("UNDO_SEED").ok().and_then(|s| s.parse().ok());
    let sequences = std::env::var("UNDO_SEQUENCES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(sequences);
    let bases = par_map([0, 1], base);
    let seeds: Vec<(usize, u64)> = match only {
        Some(s) => vec![((s % 2) as usize, s)],
        None => (0..sequences).map(|k| ((k % 2) as usize, 1000 + k)).collect(),
    };
    let chunks: Vec<Vec<(usize, u64)>> = seeds
        .chunks(seeds.len().div_ceil(4).max(1))
        .map(|c| c.to_vec())
        .collect();
    let results = par_map(chunks, |chunk| {
        let mut out = Vec::new();
        for (b, seed) in chunk {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| replay(&bases[b], seed, actions, mode)));
            let Ok((log, problems)) = run else {
                out.push((0, Some(format!("UNDO_SEED={seed} ({mode:?}): panicked"))));
                continue;
            };
            if problems.is_empty() {
                out.push((log.len(), None));
                continue;
            }
            // The shortest prefix that fails.
            let n = (1..=actions)
                .find(|&n| !replay(&bases[b], seed, n, mode).1.is_empty())
                .unwrap_or(actions);
            let (short_log, short) = replay(&bases[b], seed, n, mode);
            out.push((
                log.len(),
                Some(format!(
                    "UNDO_SEED={seed} ({mode:?}): fails after {n} actions ({} commands): {}\n  last commands: {:?}",
                    short_log.len(),
                    short.join("; "),
                    &short_log[short_log.len().saturating_sub(3)..]
                )),
            ));
        }
        out
    });
    let results: Vec<_> = results.into_iter().flatten().collect();
    let commands: usize = results.iter().map(|r| r.0).sum();
    let failed: Vec<&String> = results.iter().filter_map(|r| r.1.as_ref()).collect();
    eprintln!(
        "undo ({mode:?}): {} sequences of {actions} actions, {commands} commands applied and taken back, {} failed",
        results.len(),
        failed.len()
    );
    assert!(
        failed.is_empty(),
        "{}",
        failed.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn undoing_random_edits_gives_the_world_back() {
    run(8, 12, Mode::Exact);
    run(4, 12, Mode::Scratch);
}

#[test]
fn undoing_many_random_edits_gives_the_world_back() {
    run(120, 25, Mode::Exact);
    run(60, 25, Mode::Scratch);
    run(40, 15, Mode::Time);
}

/// Sequences the search once found: an undo that rebuilds a roundabout
/// (set again, gone with its node, or left without room by the roads put
/// back) works the land around it out again, and that need not end where
/// the edits did; the cells the action never changed go back as they were.
#[test]
fn undo_leaves_the_land_round_a_rebuilt_ring_as_it_was() {
    let bases = par_map([0, 1], base);
    for seed in [1295u64, 1803] {
        let (log, problems) = replay(&bases[(seed % 2) as usize], seed, 25, Mode::Exact);
        assert!(problems.is_empty(), "UNDO_SEED={seed}: {problems:?}\n{log:?}");
    }
}

// ------------------------------------------------------- the issues ----

/// Apply `cmd` as one action and return its record.
fn act(w: &mut World, cmd: Command) -> EditRecord {
    let before = w.clone();
    w.apply(cmd).unwrap_or_else(|e| panic!("{e}"));
    EditRecord::new(&before, w, &before)
}

/// #37: a road that met a curve with a T split it; undo makes the curve one
/// piece again (same id, same curve, the node gone) and charges nothing:
/// the money is what it was to the dollar.
#[test]
fn undoing_a_road_merges_the_split_curve_and_costs_nothing() {
    let mut w = world();
    road(&mut w, (11, 128), (30, 128));
    w.apply(Command::BuildCurve {
        curve: Curve::through_corner(c(30, 128).center(), c(60, 128).center(), c(60, 100).center()),
        kind: RoadKind::Street,
    })
    .unwrap();
    w.economy.money = 100_000;
    let w0 = w.clone();
    let curve = w
        .roads
        .segments
        .iter()
        .find(|(_, s)| !s.curve.is_straight())
        .map(|(k, _)| k)
        .unwrap();
    let on = w.roads.segments[curve]
        .pose(w.roads.segments[curve].length * 0.5, 0.0)
        .pos;
    let rec = act(
        &mut w,
        Command::Clearing(Box::new(Command::BuildCurve {
            curve: Curve::straight(on, [on[0] - 60.0, on[1] - 60.0]),
            kind: RoadKind::Street,
        })),
    );
    assert!(
        w.roads.segments[curve].length < w0.roads.segments[curve].length,
        "the curve was split"
    );
    assert!(w.economy.money < w0.economy.money);
    // Walkers find their way again near what the undo changes.
    w.walking.redo = Some(Vec::new());
    let out = w.apply(Command::Undo(Box::new(rec))).unwrap();
    let mid = [on[0] - 30.0, on[1] - 30.0];
    let near = |b: &([f32; 2], [f32; 2])| {
        (b.0[0] - 1.0..=b.1[0] + 1.0).contains(&mid[0]) && (b.0[1] - 1.0..=b.1[1] + 1.0).contains(&mid[1])
    };
    assert!(
        w.walking.redo.as_ref().is_some_and(|r| r.iter().any(near)),
        "the removed road's area is noted for the walkers: {:?}",
        w.walking.redo
    );
    assert_eq!(out.cost, -(w0.economy.money - (w.economy.money + out.cost)));
    assert_eq!(
        w.economy.money, w0.economy.money,
        "undo charges nothing and refunds everything"
    );
    assert!(w.roads.nodes == w0.roads.nodes);
    assert_eq!(
        w.roads.segments[curve].curve, w0.roads.segments[curve].curve,
        "one piece again"
    );
    assert_eq!(w.roads.segments.len(), w0.roads.segments.len());
    assert_eq!(w.roads.next_serial, w0.roads.next_serial);
    w.check_invariants().unwrap();
}

/// #53: a road piece shorter than 4 m (left by earlier edits) that a
/// demolition took comes back on undo: undo does not build roads anew, so
/// the minimum length of a new piece does not apply.
#[test]
fn undo_puts_back_a_road_piece_shorter_than_four_metres() {
    let mut w = world();
    road(&mut w, (11, 128), (40, 128));
    // A 3 m piece at the far end (made by hand: no command leaves one).
    let s = w
        .roads
        .segments
        .iter()
        .find(|(_, s)| s.kind == RoadKind::Street)
        .map(|(k, _)| k)
        .unwrap();
    let l = w.roads.segments[s].length;
    w.roads.split_at(s, l - 3.0, None);
    w.roads_edited();
    let short = w
        .roads
        .segments
        .iter()
        .find(|(_, s)| s.length < 4.0)
        .map(|(k, _)| k)
        .unwrap();
    let w0 = w.clone();
    let rec = act(
        &mut w,
        Command::RemoveRoad {
            segment: short,
            from_m: 0.0,
            to_m: w0.roads.segments[short].length,
        },
    );
    assert!(!w.roads.segments.contains_key(short));
    w.apply(Command::Undo(Box::new(rec))).unwrap();
    assert!(
        w.roads.segments.contains_key(short),
        "the short piece is back under its id"
    );
    assert_eq!(w.roads.segments[short].curve, w0.roads.segments[short].curve);
    assert!(w.roads.nodes == w0.roads.nodes);
    assert_eq!(w.economy.money, w0.economy.money);
}

/// #26: homes demolished in the morning and put back by undo at noon: their residents come back where their day puts
/// them now (at work on shift, at home otherwise), nobody starts a trip
/// because of it.
#[test]
fn residents_put_back_later_are_where_their_day_puts_them() {
    let mut w = base(1);
    while w.time.hour() < 8.0 || w.time.hour() > 8.2 {
        w.step();
    }
    let homes: Vec<BuildingId> = w
        .buildings
        .iter()
        .filter(|(id, b)| {
            b.zone == Zone::Residential && w.people.places.get(*id).is_some_and(|p| !p.households.is_empty())
        })
        .map(|(k, _)| k)
        .take(12)
        .collect();
    let quads: Vec<[[f32; 2]; 4]> = homes
        .iter()
        .map(|&b| {
            let p = w.buildings[b].center();
            [
                [p[0] - 1.0, p[1] - 1.0],
                [p[0] + 1.0, p[1] - 1.0],
                [p[0] + 1.0, p[1] + 1.0],
                [p[0] - 1.0, p[1] + 1.0],
            ]
        })
        .collect();
    let before = w.clone();
    for q in quads {
        w.apply(Command::BulldozeArea { quad: q }).unwrap();
    }
    let rec = EditRecord::new(&before, &w, &before);
    let residents: usize = rec.buildings().map(|r| r.residents()).sum();
    assert!(residents > 10, "{residents}");
    // Three hours later: job seekers have taken the places they left.
    for _ in 0..3 * HOUR {
        w.step();
    }
    let pending = w.traffic.pending.len();
    let vehicles = w.vehicles.len();
    let hour = w.time.hour();
    // Their old places were all refilled meanwhile (the city has few free
    // jobs).
    let employed_before: Vec<CitizenId> = w
        .citizens
        .iter()
        .filter(|(_, c)| c.job.is_some())
        .map(|(k, _)| k)
        .collect();
    let jobs_before: BTreeMap<CitizenId, citysim_sim::citizens::Job> =
        w.citizens.iter().filter_map(|(k, c)| Some((k, c.job?))).collect();
    let rec_day = before.time.day;
    w.apply(Command::Undo(Box::new(rec.clone()))).unwrap();
    assert!(w.traffic.pending.len() <= pending, "no trips waiting to start");
    assert!(w.vehicles.len() <= vehicles, "no cars set off");
    // (Ids taken meanwhile by newcomers: found by who they are.)
    let by_seed: BTreeMap<u32, CitizenId> = w.citizens.iter().map(|(k, c)| (c.seed, k)).collect();
    let (mut at_work, mut at_home, mut employed, mut had) = (0, 0, 0, 0);
    for r in rec.buildings() {
        for m in r.households.iter().flat_map(|h| h.members.iter()) {
            let Some(&cid) = by_seed.get(&m.seed) else { continue };
            let c = &w.citizens[cid];
            had += usize::from(m.job.is_some());
            if let Some(j) = c.job {
                employed += 1;
                let old = m.job.expect("only old jobs come back");
                assert_eq!(
                    (j.workplace, j.work, j.since_day),
                    (old.workplace, old.work, old.since_day)
                );
            }
            assert!(!matches!(c.location, Location::Travelling(_)), "{cid:?} travelling");
            match c.activity {
                Activity::Working => {
                    at_work += 1;
                    assert_eq!(c.location.building(), c.workplace(), "{cid:?} at their own work");
                }
                _ => {
                    at_home += 1;
                    assert_eq!(c.location.building(), Some(w.households[c.household].home));
                }
            }
        }
    }
    eprintln!("at {hour:.1} h: jobs back {employed} of {had}, {at_work} at work");
    // Everyone gets their old job back (the workplaces all stand).
    assert_eq!(employed, had, "jobs back {employed} of {had}");
    // Whoever took one of those jobs meanwhile moved to another job, or
    // (none free) looks for work again; nobody else lost a job. (Homes grown
    // since on the lots go with the undo: their people leave.)
    let (mut moved, mut seeking) = (0, 0);
    for c in employed_before {
        let (Some(x), Some(was)) = (w.citizens.get(c), jobs_before.get(&c)) else {
            continue;
        };
        match x.job {
            Some(j) if j.workplace == was.workplace => {}
            Some(_) => moved += 1,
            None => {
                assert!(was.since_day >= rec_day, "{c:?}, hired before the action, lost the job");
                seeking += 1;
            }
        }
    }
    assert!(moved + seeking <= had, "{moved} moved, {seeking} seeking");
    eprintln!("newcomers who gave a job back: {moved} moved to another, {seeking} looking for work");
    assert!(
        at_home > 0 && (employed == 0 || at_work > 0),
        "at {hour:.1} h: {at_work} at work, {at_home} at home; jobs back {employed} of {had}"
    );
    w.check_invariants().unwrap();
    w.check_sim_invariants().unwrap();
    for _ in 0..HOUR {
        w.step();
    }
    w.check_sim_invariants().unwrap();
}

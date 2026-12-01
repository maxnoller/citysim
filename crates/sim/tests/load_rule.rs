//! The load rule (`docs/simulation.md`, "Saves"): for every world W the game
//! can reach, `load(save(W))` is W, and the two stay one world when both are
//! stepped for two days. A seeded search reaches worlds the way a player
//! does (grown towns, random edits of every kind between bursts of time,
//! `common::actions`), and checks each one; scripted towns of every layout
//! and the loaded fixtures are checked too. A failure names the seed and
//! the action.
//!
//! `LOAD_RULE_SEED=n` replays one sequence, `LOAD_RULE_SEED=a-b` those seeds.

mod common;

use citysim_sim::*;
use common::actions::{ActionRng, base, command};
use common::*;

/// `load(save(w))`, which must be `w`.
fn reloaded(w: &World, what: &str) -> World {
    let bytes = w.save();
    if let Ok(dir) = std::env::var("LOAD_RULE_DUMP") {
        let _ = std::fs::write(format!("{dir}/last.citysave"), &bytes);
    }
    let l = World::load(&bytes).unwrap_or_else(|e| panic!("{what}: its own save is refused: {e}"));
    assert!(l == *w, "{what}: load(save(W)) is not W: {}", diff(w, &l));
    l
}

/// `w` and its reload stepped side by side for `days`: the same world all
/// the way (compared every three hours, and byte for byte at the end).
fn side_by_side(w: &World, days: u64, what: &str) {
    let mut a = w.clone();
    let mut b = reloaded(w, what);
    for k in 1..=days * DAY {
        a.step();
        b.step();
        if k % (3 * HOUR) == 0 {
            assert!(a == b, "{what}: {} ticks after the reload: {}", k, diff(&a, &b));
        }
    }
    assert!(a.save() == b.save(), "{what}: the saves differ after {days} days");
}

/// One search: random actions on a grown town with time between them,
/// every world on the way reloaded; the last one stepped beside its
/// reload for two days.
fn search(seed: u64, actions: usize) {
    let mut w = base(seed as usize % 2);
    let mut r = ActionRng(seed);
    for k in 0..actions {
        let Some(cmd) = command(&w, &mut r) else { continue };
        let what = format!("seed {seed}, action {k} ({})", short(&cmd));
        let _ = w.apply(cmd);
        reloaded(&w, &what);
        for _ in 0..r.below(900) {
            w.step();
        }
        w = reloaded(&w, &format!("{what}, then time"));
    }
    side_by_side(&w, 2, &format!("seed {seed} after {actions} actions"));
}

fn short(cmd: &Command) -> String {
    let s = format!("{cmd:?}");
    s.chars().take(80).collect()
}

/// A town of each layout the scripted players build (`headless`'s
/// scenarios), with its player.
fn scripted(name: &str, seed: u64) -> (World, Option<scenarios::GridPlayer>) {
    let mut w = World::new(seed);
    let player = match name {
        "hierarchy" => Some(scenarios::GridPlayer::hierarchy()),
        "streets" => Some(scenarios::GridPlayer::new(&Zone::APART)),
        "organic" | "european" | "mixed_town" => {
            scenarios::prebuilt(&mut w, |w| match name {
                "organic" => assert!(scenarios::organic(w).is_empty()),
                "european" => assert!(scenarios::european(w).is_empty()),
                _ => scenarios::town_centre(w, true),
            });
            None
        }
        _ => unreachable!("{name}"),
    };
    (w, player)
}

/// Towns of every layout, grown by their players for a day and a half:
/// reloaded every four hours on the way, then stepped beside their reload
/// for two days (weekly: the edited towns of the ordinary suite hold every
/// kind of road, zone, ring and placed building already).
#[test]
#[ignore = "long: run with --run-ignored ignored-only --release (weekly workflow)"]
fn scripted_towns_load_as_they_were_saved() {
    par_map(["hierarchy", "streets", "organic", "european", "mixed_town"], |name| {
        let (mut w, mut player) = scripted(name, 7);
        while w.time.tick < DAY + 12 * HOUR {
            match player.as_mut() {
                Some(p) => p.act(&mut w),
                None => {
                    scenarios::keep_services(&mut w, 15_000);
                }
            }
            w.step();
            if w.time.tick % (4 * HOUR) == 0 {
                w = reloaded(&w, &format!("{name} at tick {}", w.time.tick));
            }
        }
        side_by_side(&w, 2, name);
    });
}

/// Every fixture, loaded (an older one fitted to today's rules on the way):
/// that world follows the rule like any other.
#[test]
fn loaded_fixtures_load_as_they_were_saved() {
    par_map(FIXTURES, |name| {
        let w = World::load(&fixture(name)).expect("loads");
        side_by_side(&w, 2, name);
    });
}

fn seeds(default: std::ops::RangeInclusive<u64>) -> Vec<u64> {
    match std::env::var("LOAD_RULE_SEED") {
        Ok(s) => match s.split_once('-') {
            Some((a, b)) => (a.parse().expect("a seed")..=b.parse().expect("a seed")).collect(),
            None => vec![s.parse().expect("a seed")],
        },
        Err(_) => default.collect(),
    }
}

#[test]
fn edited_towns_load_as_they_were_saved() {
    par_map(seeds(1..=4), |s| search(s, 24));
}

/// The searches that found a fault, each up to the action that showed it:
/// seeds 4 and 10, a block grid a load laid out again (#118) or did not
/// know (a grid whose roads had gone); 15, a car's stale destination node
/// that made the loader refuse the town's own save; 57, a ring an edit next
/// door would refuse now, dropped by the load; 41 and 7, a ring a new road
/// took away (or left no room for) whose junction kept the ring's arms and
/// turns until a reload built it again.
#[test]
fn searches_that_found_a_fault_load_as_saved() {
    par_map(
        [(4, 19), (10, 8), (15, 2), (57, 40), (41, 50), (7, 49)],
        |(seed, actions)| search(seed, actions),
    );
}

/// The same search, longer and on many more seeds (weekly, with the long
/// fuzz runs).
#[test]
#[ignore = "long: run with --run-ignored ignored-only --release (weekly workflow)"]
fn edited_towns_load_as_they_were_saved_long() {
    for chunk in seeds(5..=100).chunks(8) {
        par_map(chunk.to_vec(), |s| search(s, 60));
    }
}

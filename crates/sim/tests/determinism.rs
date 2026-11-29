//! Determinism: the state after a long scripted run is pinned, so any
//! change to the rules, to the order of random draws or float operations,
//! or to the save layout shows up here.

mod common;

use citysim_sim::World;
use citysim_sim::scenarios::GridPlayer;
use common::DAY;

/// FNV-1a over a save: a checksum of the whole state.
fn checksum(w: &World) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in w.save() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The state after a long scripted run is pinned: the simulation uses only
/// IEEE-exact arithmetic (`sqrt`, `+ - * /`) and the pure-Rust `libm` for
/// anything transcendental, so every machine must reproduce it bit for bit.
/// If a deliberate rule change moves it, update the constant.
#[test]
fn long_scripted_run_has_a_pinned_checksum() {
    let mut w = World::new(2024);
    let mut p = GridPlayer::hierarchy();
    // (A day: a town of European densities has some 800 residents by then.)
    for _ in 0..DAY {
        p.act(&mut w);
        w.step();
    }
    assert!(w.stats.population > 400);
    let sum = checksum(&w);
    eprintln!("checksum {sum:#018x} pop {}", w.stats.population);
    assert_eq!(sum, PINNED_CHECKSUM, "state checksum changed: {sum:#018x}");
}

/// The checksum of `long_scripted_run_has_a_pinned_checksum`. It moves with
/// any rule change, any change in the order of random draws or float
/// operations, and any change to the save layout: update it only together
/// with such a deliberate change (the history is in git).
const PINNED_CHECKSUM: u64 = 0xd3987c026b3f7df8;

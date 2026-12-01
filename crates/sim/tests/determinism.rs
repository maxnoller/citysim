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
    // (A day: a town of European densities has some 850 residents by then.)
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
/// (0xd0e9422e475f23cd: save blocks 20 public transport, 21 fire, police and health, 22
/// refuse and the services the player runs at 72 % of the old figure, on
/// the joined rules; services-5-waste alone on #138's rules sums to
/// 0x43a307334feb2835, transit-2-tram alone to 0xef8b69d39ba656eb.
/// 0x6ce64fe847a7f2df: schools and education, save block 24, the services
/// the player runs at 92 % of the old figure.)
const PINNED_CHECKSUM: u64 = 0x6ce64fe847a7f2df;

/// A world and its own reload step alike (the power and water networks, the
/// land fields and everything else): growing towns are saved, loaded and
/// stepped beside the original, compared every few ticks. (A building that
/// widened kept the road connection of its old drive point in the running
/// world's power network, while its reload found the new one: the two
/// summed their demand in different orders and drifted apart.)
#[test]
fn a_world_and_its_reload_step_alike() {
    use citysim_sim::services::{self, Service};
    let towns = common::par_map([(8u64, 13u64), (5, 7)], |(seed, hour)| {
        let mut w = World::new(seed);
        citysim_sim::scenarios::prebuilt(&mut w, |w| {
            let _ = citysim_sim::scenarios::organic(w);
        });
        let until = 3 * DAY + hour * common::HOUR - citysim_sim::balance::START_TICK_OF_DAY as u64;
        while w.time.tick < until {
            w.step();
        }
        let mut b = World::load(&w.save()).expect("its own save loads");
        assert!(w == b, "{}", common::diff(&w, &b));
        for t in 0..common::HOUR {
            w.step();
            b.step();
            if t % 20 == 0 || t + 1 == common::HOUR {
                assert!(
                    w.save() == b.save(),
                    "seed {seed}, tick {t} after the reload: {}",
                    common::diff(&w, &b)
                );
            }
        }
        (w, b)
    });
    for (w, b) in towns {
        assert_eq!(w.save(), b.save());
        // What it covers: networks with providers, the fields made.
        for s in [Service::Power, Service::Water] {
            assert!(services::totals(&w, s).supply > 0.0, "{s:?} supplied");
        }
        assert!(w.stats.population > 2_000);
    }
}

//! Vehicle classes: each vehicle has a class with its own length; queues,
//! stop lines and saves follow it.

mod common;

use citysim_sim::*;
use common::{DAY, HOUR};

fn rush_town() -> World {
    let mut w = World::new(9);
    let mut p = scenarios::GridPlayer::hierarchy();
    while w.time.tick < 3 * DAY + 8 * HOUR - balance::START_TICK_OF_DAY as u64 {
        p.act(&mut w);
        w.step();
    }
    w
}

#[test]
fn vehicles_of_every_road_class_queue_with_their_own_lengths_and_survive_a_save() {
    let mut w = rush_town();
    let mut seen = std::collections::BTreeSet::new();
    let mut checked = 0;
    for _ in 0..2 * HOUR {
        w.step();
        for v in w.vehicles.values() {
            seen.insert(v.class);
        }
        // Standing cars one behind another on a lane: bumper gaps, whatever
        // their lengths.
        let mut lanes: std::collections::BTreeMap<(SegmentId, bool, u8), Vec<(f32, f32)>> = Default::default();
        for v in w
            .vehicles
            .values()
            .filter(|v| v.junction.is_none() && v.lane_shift == 0.0)
        {
            lanes
                .entry((v.segment.unwrap(), v.forward, v.lane))
                .or_default()
                .push((v.progress, v.class.dims()[0] * 0.5));
        }
        for cars in lanes.values_mut() {
            cars.sort_by(|a, b| a.0.total_cmp(&b.0));
            for p in cars.windows(2) {
                let room = p[1].0 - p[0].0 - p[1].1 - p[0].1;
                assert!(room > balance::BUMPER_GAP_M - 0.3, "bumpers {room:.2} m apart");
                checked += 1;
            }
        }
    }
    eprintln!("classes seen {seen:?}, {checked} pairs");
    for c in [
        VehicleClass::Compact,
        VehicleClass::Car,
        VehicleClass::Estate,
        VehicleClass::Van,
    ] {
        assert!(seen.contains(&c), "{c:?} on the road");
    }
    assert!(seen.contains(&VehicleClass::Lorry) || seen.contains(&VehicleClass::LongLorry));
    assert!(checked > 1000);
    let back = World::load(&w.save()).unwrap();
    for (id, v) in w.vehicles.iter() {
        assert_eq!(back.vehicles[id].class, v.class);
    }
}

#[test]
fn a_household_always_drives_the_same_class_of_car() {
    for seed in 0..200u32 {
        let c = traffic::private_car(seed);
        assert_eq!(c, traffic::private_car(seed));
        assert!(matches!(
            c,
            VehicleClass::Compact | VehicleClass::Car | VehicleClass::Estate
        ));
    }
    let shares = (0..10_000u32)
        .filter(|&s| traffic::private_car(s) == VehicleClass::Compact)
        .count();
    assert!((3500..4500).contains(&shares), "{shares}");
}

/// Every class a household's own car can be fits a kerb bay with room to get
/// in and out, and a lot's row: the bay holds the vehicle that parks in it.
#[test]
fn household_cars_fit_the_kerb_bays_and_lot_rows() {
    use citysim_sim::{balance, traffic};
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..2_000u32 {
        seen.insert(traffic::private_car(seed.wrapping_mul(0x9e37_79b9)));
    }
    assert!(seen.len() >= 3, "{seen:?}");
    for class in seen {
        let [len, wid] = class.dims();
        assert!(
            len + 1.0 <= balance::KERB_SPOT_M,
            "{class:?} {len} m in a {} m bay",
            balance::KERB_SPOT_M
        );
        assert!(
            len <= balance::LOT_ROW_M,
            "{class:?} {len} m in a {} m row",
            balance::LOT_ROW_M
        );
        assert!(
            wid <= balance::KERB_BAY_W_M && wid + 0.4 <= balance::LOT_BAY_W_M,
            "{class:?} {wid} m wide"
        );
    }
}

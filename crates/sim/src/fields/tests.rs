//! The fields' rules on hand-made sources (no town needed).

use super::*;

/// A world whose fields run on their own: each cycle `put` adds what the
/// next one is fed (into `src_next`), then `cycles` whole cycles run.
fn run(w: &mut World, cycles: u64, mut put: impl FnMut(&mut Fields)) {
    for _ in 0..cycles * balance::FIELD_CYCLE_TICKS {
        w.time.tick += 1;
        if (w.time.tick + 1).is_multiple_of(balance::FIELD_CYCLE_TICKS) {
            put(&mut w.fields);
        }
        tick(w);
    }
}

fn world() -> World {
    let mut w = World::new(3);
    // (The fields only: no town, the clock moved by hand.)
    w.fields.ready();
    w
}

/// Cell `(x, y)`'s sources of the next cycle.
fn next(f: &mut Fields, x: i32, y: i32) -> (&mut Sources, usize) {
    let pos = [(x as f32 + 0.5) * FIELD_M, (y as f32 + 0.5) * FIELD_M];
    let (p, i) = f.piece_at(pos).expect("on the map");
    (&mut p.src_next, i)
}

fn db(level: f32) -> f32 {
    libm::powf(10.0, level / 10.0)
}

#[test]
fn a_row_of_buildings_keeps_the_noise_of_a_road_from_what_is_behind_it() {
    // A loud road along x = 40 (y 20..60); 3 cells away a closed row of
    // buildings on one side only (y 40..60), nothing on the other.
    let mut w = world();
    run(&mut w, 40, |f| {
        for y in 20..60 {
            let (s, i) = next(f, 40, y);
            s.noise[i] = db(72.0);
            if y >= 40 {
                let (s, i) = next(f, 43, y);
                s.marks[i][0] = 255;
            }
        }
    });
    let f = &w.fields;
    let open = f.get(Layer::Noise, 46, 30);
    let behind = f.get(Layer::Noise, 46, 50);
    assert!(open > 55.0, "the open side hears the road: {open}");
    assert!(
        open - behind > 10.0,
        "behind the row it is quieter by more than 10 dB: {open} against {behind}"
    );
    // And the road is as loud on both sides.
    assert!((f.get(Layer::Noise, 40, 30) - f.get(Layer::Noise, 40, 50)).abs() < 0.5);
}

#[test]
fn the_wind_carries_air_downwind_and_it_settles_out() {
    let mut w = world();
    let (cx, cy) = (64, 64);
    run(&mut w, 60, |f| {
        let (s, i) = next(f, cx, cy);
        s.air[i] = 10.0;
    });
    let d = wind(&w).dir();
    let at = |k: f32| {
        let (x, y) = (cx as f32 + 0.5 + d[0] * k, cy as f32 + 0.5 + d[1] * k);
        w.fields.get(Layer::Air, x.floor() as i32, y.floor() as i32)
    };
    let (down, up) = (at(10.0), at(-10.0));
    assert!(down > 5.0, "downwind: {down}");
    assert!(down > 8.0 * up.max(0.01), "downwind {down} against upwind {up}");
    // It thins out with distance.
    assert!(at(30.0) < down, "{} against {down}", at(30.0));
    // Once the source stops, the air clears.
    run(&mut w, 120, |_| {});
    assert!(w.fields.get(Layer::Air, cx, cy) < 0.5);
}

#[test]
fn the_wind_wanders_round_the_prevailing_direction_slowly() {
    let mut last = wind_at(9, 0);
    let mut seen = (f32::MAX, f32::MIN);
    for h in 1..24 * 20 {
        let w = wind_at(9, h * balance::TICKS_PER_HOUR as u64);
        let turn = (w.toward_rad - last.toward_rad).abs();
        assert!(turn < 0.1, "an hour turns it by {turn} rad");
        seen = (seen.0.min(w.toward_rad), seen.1.max(w.toward_rad));
        last = w;
    }
    let prevailing = balance::WIND_TOWARD_RAD;
    assert!(seen.0 > prevailing - balance::WIND_SWING_RAD - 0.01);
    assert!(seen.1 < prevailing + balance::WIND_SWING_RAD + 0.01);
    assert!(seen.1 - seen.0 > 0.4, "it does wander: {seen:?}");
}

#[test]
fn a_park_raises_the_value_of_the_land_round_it() {
    let mut w = world();
    run(&mut w, 120, |f| {
        for y in 60..64 {
            for x in 60..64 {
                let (s, i) = next(f, x, y);
                s.marks[i][1] = 255;
            }
        }
    });
    let f = &w.fields;
    let near = f.get(Layer::Value, 66, 62);
    let far = f.get(Layer::Value, 100, 62);
    assert!(near > far + 0.08, "beside the park {near}, far away {far}");
    assert!((f.get(Layer::Green, 66, 62) - 0.8).abs() < 0.1);
    assert_eq!(f.get(Layer::Green, 100, 62), 0.0);
}

#[test]
fn ground_pollution_stays_long_after_the_works_has_gone() {
    let mut w = world();
    run(&mut w, 96, |f| {
        let (s, i) = next(f, 30, 30);
        s.ground[i] = 0.5;
    });
    let full = w.fields.get(Layer::Ground, 30, 30);
    assert!(full > 30.0, "a day of works: {full}");
    // Five in-game days later most of it is still there.
    run(&mut w, 96 * 5, |_| {});
    let later = w.fields.get(Layer::Ground, 30, 30);
    assert!(later > 0.75 * full && later < full, "{full} then {later}");
}

#[test]
fn pieces_are_made_only_round_what_is_there() {
    let mut w = world();
    run(&mut w, 2, |f| {
        let (s, i) = next(f, 40, 40);
        s.air[i] = 1.0;
    });
    // The piece of (40, 40) and its neighbours, not the whole map.
    let n = w.fields.pieces().count();
    assert!(n <= 9, "{n} pieces");
    assert!(w.fields.has(40, 40) && !w.fields.has(120, 120));
}

/// Power and water raise the value of the land round the buildings they
/// serve (`land::Hooks::services`); a works or a placed plant next door
/// lowers it.
#[test]
fn power_and_water_raise_land_value_and_works_lower_it() {
    let mut w = world();
    run(&mut w, 120, |f| {
        for x in 40..44 {
            let (s, i) = next(f, x, 62);
            s.marks[i][6] = 255;
            let (s, i) = next(f, x, 90);
            s.marks[i][5] = 255;
        }
    });
    let f = &w.fields;
    let served = f.get(Layer::Value, 42, 63);
    let bare = f.get(Layer::Value, 100, 63);
    let beside_works = f.get(Layer::Value, 42, 91);
    assert!(served > bare + 0.05, "served {served}, without {bare}");
    assert!(
        beside_works < bare - 0.05,
        "beside a works {beside_works}, elsewhere {bare}"
    );
}

/// Untreated sewage let into the river fouls it downstream (the river flows
/// towards +y): the bank there loses the value a clean river gives it.
#[test]
fn a_fouled_river_lowers_the_value_of_its_bank_downstream() {
    let bank = |y: f32, foul: f32| {
        crate::land::value(&crate::land::LandParts {
            noise_db: balance::NOISE_FLOOR_DB,
            water: crate::land::water_at([10.0, y]),
            foul,
            ..Default::default()
        })
    };
    let river = [([0.0, 1000.0], balance::RIVER_FOUL_M3H)];
    let up = crate::land::foul_at(&river, [10.0, 900.0]);
    let down = crate::land::foul_at(&river, [10.0, 1100.0]);
    assert_eq!(up, 0.0);
    assert_eq!(down, 1.0);
    assert!(bank(900.0, up) > bank(1100.0, down) + 0.1);
    // Clean, it still raises the value over land far from it.
    assert!(
        bank(900.0, 0.0)
            > crate::land::value(&crate::land::LandParts {
                noise_db: balance::NOISE_FLOOR_DB,
                ..Default::default()
            })
    );
}

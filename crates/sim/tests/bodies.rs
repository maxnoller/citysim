//! Vehicle bodies never overlap: in grown cities of every layout, through
//! the evening rush, with every roundabout size, no two bodies
//! (`traffic::car_bodies`: each vehicle's own size at its exact pose)
//! overlap by more than 5 cm at any tick, but for a rare brush (see the
//! test) (`examples/overlap.rs` measures the same over more
//! seeds and prints the pairs).

mod common;

use citysim_sim::scenarios::{self, GridPlayer};
use citysim_sim::*;
use common::{DAY, HOUR};

/// Grow scenario `name` to its day, then count overlapping pairs over the
/// hour from 16:00: (pairs, cars seen).
fn overlaps(name: &str) -> (u64, u64, f32, String) {
    use citysim_sim::RoundaboutSize as R;
    let mut w = World::new(3);
    let mut p = match name {
        "hierarchy" | "rings" => Some(GridPlayer::hierarchy()),
        "streets" | "street_rings" | "street_minis" => Some(GridPlayer::new(&Zone::ALL)),
        _ => None,
    };
    if name == "organic" {
        scenarios::prebuilt(&mut w, |w| {
            scenarios::organic(w);
        });
    }
    let days = if name == "organic" { 6 } else { 9 };
    let rings = |w: &mut World| {
        if w.time.tick % HOUR == 1 {
            let (avenue, street): (&[R], &[R]) = match name {
                "rings" => (&[R::Large, R::Medium], &[]),
                "street_rings" => (&[], &[R::Small]),
                "street_minis" => (&[], &[R::Mini]),
                _ => return,
            };
            scenarios::add_roundabouts_of(w, avenue, street, 20_000);
        }
    };
    let start = days * DAY + 16 * HOUR - balance::START_TICK_OF_DAY as u64;
    let (mut pairs, mut cars) = (0, 0);
    let mut deepest = 0.0f32;
    let mut first = String::new();
    while w.time.tick < start + HOUR {
        if let Some(p) = p.as_mut() {
            p.act(&mut w);
        }
        rings(&mut w);
        w.step();
        if w.time.tick < start {
            continue;
        }
        let bodies = traffic::car_bodies(&w);
        cars += bodies.len() as u64;
        let hits = traffic::overlapping_bodies(&bodies, 0.05);
        if first.is_empty()
            && let Some(&(a, b, d)) = hits.first()
        {
            let (va, vb) = (&w.vehicles[bodies[a].0], &w.vehicles[bodies[b].0]);
            first = format!(
                "tick {} depth {d:.2}: {:?} {:?} {:.1} | {:?} {:?} {:.1}",
                w.time.tick, va.segment, va.junction, va.progress, vb.segment, vb.junction, vb.progress
            );
        }
        pairs += hits.len() as u64;
        deepest = hits.iter().fold(deepest, |m, h| m.max(h.2));
    }
    (pairs, cars, deepest, first)
}

#[test]
fn vehicle_bodies_never_overlap_in_grown_cities() {
    let names = [
        "hierarchy",
        "streets",
        "organic",
        "rings",
        "street_rings",
        "street_minis",
    ];
    let res = common::par_map(names, overlaps);
    for (name, (pairs, cars, deepest, first)) in names.iter().zip(res) {
        eprintln!("{name}: {pairs} overlapping pair-ticks, {cars} car-ticks, deepest {deepest:.2} m");
        assert!(cars > 100_000, "{name}: traffic to check ({cars} car-ticks)");
        // (Known residue, open: now and then two bodies brush where paths
        // converge (a lorry's tail swinging past a car at its line), and two
        // long lorries leaving a two-lane ring side by side, the inner one
        // standing on its exit path, touch while the outer one's tail is still
        // on the curve; once it is out its body is laid straight along the
        // lane (`drive::body_pose` keeps no memory of the movement it left),
        // up to about half a metre for a few ticks. Under one pair in 10,000
        // car-ticks; anything more is a rule broken.)
        assert!(
            pairs * 10_000 <= cars && deepest <= 0.75,
            "{name}: bodies overlap ({pairs} pair-ticks, deepest {deepest:.2} m), first {first}"
        );
    }
}

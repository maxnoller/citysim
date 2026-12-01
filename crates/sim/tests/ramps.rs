//! Ramps along the highway (#115): the highway built on from its stub, a
//! ramp leaving it at a shallow angle, traffic leaving the highway onto the
//! ramp from the kerb lane and joining it from the ramp, and no ramp traffic
//! turning back.

mod common;

use citysim_sim::*;

fn build(w: &mut World, a: [f32; 2], b: [f32; 2], kind: RoadKind) {
    w.apply(Command::BuildCurve {
        curve: Curve::straight(a, b),
        kind,
    })
    .unwrap_or_else(|e| panic!("{kind:?} {a:?} -> {b:?}: {e}"));
}

/// The stub's end, the highway built on east from it, an off-ramp to a
/// street south of it, the street back to the highway's new end.
fn interchange() -> (World, [f32; 2], [f32; 2], SegmentId) {
    let mut w = World::new(9);
    w.economy.money = 10_000_000;
    let end = w
        .highway_entry_cell()
        .offset(balance::HIGHWAY_STUB_CELLS - 1, 0)
        .center();
    let at = |dx: f32, dy: f32| [end[0] + dx, end[1] + dy];
    build(&mut w, end, at(600.0, 0.0), RoadKind::Highway);
    // A ramp off the highway 200 m on, at 14 degrees, down to a street.
    build(&mut w, at(200.0, 0.0), at(400.0, 50.0), RoadKind::Ramp);
    build(&mut w, at(400.0, 50.0), at(900.0, 50.0), RoadKind::Street);
    build(&mut w, at(600.0, 0.0), at(900.0, 0.0), RoadKind::Street);
    build(&mut w, at(900.0, 0.0), at(900.0, 50.0), RoadKind::Street);
    let ramp = w
        .roads
        .segments
        .iter()
        .find(|(_, s)| s.kind == RoadKind::Ramp)
        .map(|(id, _)| id)
        .expect("the ramp");
    (w, at(0.0, 0.0), at(700.0, 50.0), ramp)
}

#[test]
fn a_ramp_joins_the_highway_at_a_shallow_angle_with_kerb_lane_merges() {
    let (w, _, _, ramp) = interchange();
    let seg = &w.roads.segments[ramp];
    let n = seg.a;
    assert!(
        w.roads.nodes[n].segments.len() == 3,
        "the ramp meets the highway at a junction"
    );
    let mut w = w;
    w.step();
    let j = junction::junction(&w, n).expect("a junction state");
    let ra = j.arm_of(ramp).expect("the ramp's arm") as u8;
    for m in &j.movements {
        let (from, to) = (&j.arms[m.from_arm as usize], &j.arms[m.to_arm as usize]);
        assert_ne!(m.from_arm, m.to_arm, "no U-turn where a ramp meets the highway");
        // Leaving onto the ramp on the highway's right: from the kerb lane.
        if m.to_arm == ra && from.kind == RoadKind::Highway && m.turn == junction::Turn::Right {
            assert_eq!(m.from_lane, 0, "a diverge leaves from the kerb lane");
        }
        // Joining the highway in the direction that has the ramp on its
        // right: into the kerb lane.
        if m.from_arm == ra && to.kind == RoadKind::Highway && m.turn != junction::Turn::Left {
            assert_eq!(m.to_lane, 0, "a merge joins the kerb lane");
        }
    }
    // The highway goes straight through as the major road.
    assert!(j.arms.iter().filter(|a| a.kind == RoadKind::Highway).all(|a| a.major));
    assert!(!j.arms[ra as usize].major);
}

#[test]
fn traffic_from_the_highway_uses_the_ramp_and_back() {
    let (mut w, _, town, ramp) = interchange();
    let given_up = w.traffic.stuck_removed;
    let mut on_ramp = std::collections::BTreeSet::new();
    let start = w.roads.nodes[w.roads.entry.unwrap()].pos;
    for t in 0..(5 * 60 * 20) {
        if t % 60 == 0 && t < 3 * 60 * 20 {
            traffic::debug_request(&mut w, [start[0] + 4.0, start[1]], town);
            traffic::debug_request(&mut w, town, [start[0] + 4.0, start[1]]);
        }
        w.step();
        for (id, v) in w.vehicles.iter() {
            if v.segment == Some(ramp) {
                on_ramp.insert(id);
            }
        }
    }
    assert!(on_ramp.len() > 20, "{} cars took the ramp", on_ramp.len());
    assert_eq!(w.traffic.stuck_removed, given_up, "cars gave up");
    assert!(w.vehicles.len() < 8, "{} cars still on the way", w.vehicles.len());
}

/// The highway built on from the stub can be taken away again; the stub
/// cannot.
#[test]
fn only_the_stub_is_for_ever() {
    let (w, _, _, _) = interchange();
    let stub = w.roads.segments.keys().find(|&s| w.roads.is_stub(s)).expect("the stub");
    let built = w
        .roads
        .segments
        .iter()
        .find(|(s, x)| x.kind == RoadKind::Highway && !w.roads.is_stub(*s))
        .map(|(s, x)| (s, x.length))
        .expect("the highway built on");
    assert_eq!(
        w.preview(&Command::RemoveRoad {
            segment: stub,
            from_m: 0.0,
            to_m: w.roads.segments[stub].length
        }),
        Err(CommandError::InvalidRoadKind(RoadKind::Highway))
    );
    assert!(
        w.preview(&Command::RemoveRoad {
            segment: built.0,
            from_m: 0.0,
            to_m: built.1
        })
        .is_ok()
    );
}

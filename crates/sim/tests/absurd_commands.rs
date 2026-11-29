//! Commands with absurd input (non-finite or huge numbers, ids and cells
//! that do not exist) are refused or do nothing: never a panic, never an
//! endless loop. `preview` agrees with `apply` on each.

mod common;

use citysim_sim::*;
use common::*;

fn absurd_numbers() -> Vec<f32> {
    vec![
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        -f32::MAX,
        1e9,
        -1e9,
        0.0,
    ]
}

fn absurd_quads() -> Vec<[[f32; 2]; 4]> {
    let mut out = Vec::new();
    for x in absurd_numbers() {
        out.push([[x, x], [x, 0.0], [0.0, x], [x, x]]);
        out.push([[0.0, 0.0], [x, 0.0], [x, x], [0.0, x]]);
        out.push([[100.0, 100.0], [200.0, 100.0], [200.0, x], [100.0, 200.0]]);
    }
    // Degenerate and enormous but finite.
    out.push([[0.0; 2]; 4]);
    out.push([[-1e7, -1e7], [1e7, -1e7], [1e7, 1e7], [-1e7, 1e7]]);
    out
}

/// A command is refused or applied, and `preview` agrees with `apply`.
fn try_cmd(w: &mut World, cmd: Command) {
    let preview = w.preview(&cmd);
    let applied = w.apply(cmd.clone());
    assert_eq!(
        preview.is_ok(),
        applied.is_ok(),
        "{cmd:?}: preview {preview:?}, apply {applied:?}"
    );
    if let (Ok(p), Ok(a)) = (preview, applied) {
        assert_eq!(p, a, "{cmd:?}");
    }
}

#[test]
fn absurd_commands_are_refused_or_harmless() {
    let mut w = world();
    road(&mut w, (11, 128), (40, 128));
    road(&mut w, (40, 110), (40, 146));
    zone(&mut w, (12, 129), (39, 133), Zone::Residential);
    for _ in 0..2 * HOUR {
        w.step();
    }
    let seg = w
        .roads
        .segments
        .keys()
        .find(|&s| w.roads.segments[s].kind == RoadKind::Street)
        .unwrap();
    for quad in absurd_quads() {
        try_cmd(&mut w, Command::BulldozeArea { quad });
        try_cmd(
            &mut w,
            Command::ZoneArea {
                quad,
                zone: Some(Zone::Commercial),
            },
        );
        try_cmd(&mut w, Command::ZoneArea { quad, zone: None });
    }
    for x in absurd_numbers() {
        try_cmd(
            &mut w,
            Command::BuildCurve {
                curve: Curve::straight([100.0, 100.0], [x, 120.0]),
                kind: RoadKind::Street,
            },
        );
        try_cmd(
            &mut w,
            Command::RemoveRoad {
                segment: seg,
                from_m: x,
                to_m: 10.0,
            },
        );
        try_cmd(
            &mut w,
            Command::SetRoadKind {
                segment: seg,
                from_m: 0.0,
                to_m: x,
                kind: RoadKind::Avenue,
            },
        );
        try_cmd(&mut w, Command::SetTaxRate(x));
    }
    for v in [i32::MIN, i32::MAX, -1, 100_000] {
        try_cmd(
            &mut w,
            Command::SetZone {
                min: c(v, v),
                max: c(v.wrapping_neg(), v),
                zone: Some(Zone::Residential),
            },
        );
        try_cmd(
            &mut w,
            Command::Bulldoze {
                min: c(v, 0),
                max: c(0, v),
            },
        );
        try_cmd(
            &mut w,
            Command::BuildRoad {
                from: c(v, v),
                to: c(20, 20),
                kind: RoadKind::Street,
            },
        );
        try_cmd(
            &mut w,
            Command::ZoneCells {
                cells: vec![CellRef::new(zoning::LatticeId(u16::MAX), v, v), CellRef::world(c(v, v))],
                zone: Some(Zone::Industrial),
            },
        );
    }
    try_cmd(
        &mut w,
        Command::Refund {
            tick: u64::MAX,
            amount: i64::MAX,
        },
    );
    w.check_invariants().unwrap();
    w.check_sim_invariants().unwrap();
    for _ in 0..HOUR {
        w.step();
    }
    w.check_sim_invariants().unwrap();
}

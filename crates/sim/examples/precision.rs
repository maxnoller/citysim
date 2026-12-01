//! What position precision does at the far side of a large map: the same
//! road work (a street grid, curves crossing streets and each other, a T
//! onto a curve's middle, part of a curve taken out, a short street split
//! twice) is done at several distances from the origin on the largest map,
//! and its graph is compared with the same work near the origin.
//!
//! ```text
//! cargo run -p citysim_sim --release --example precision
//! ```
//!
//! Per site: nodes and segments made, junctions (nodes of three or more
//! arms), the commands refused, and `World::check_invariants`. A site whose
//! counts differ from the first, or whose invariants fail, is where `f32`
//! positions stop being enough for `geom::POS_EPS`.
use citysim_sim::*;

fn work(w: &mut World, o: [f32; 2]) -> (usize, usize, usize, Vec<String>) {
    let at = |x: f32, y: f32| [o[0] + x, o[1] + y];
    let cell = |x: f32, y: f32| Cell::from_pos(at(x, y));
    let mut refused = Vec::new();
    let mut run = |w: &mut World, what: &str, c: Command| {
        if let Err(e) = w.apply(c) {
            refused.push(format!("{what}: {e}"));
        }
    };
    // A street grid of 40 m blocks, 3 x 3, by cells.
    for k in 0..4 {
        let d = 40.0 * k as f32;
        run(
            w,
            "grid row",
            Command::BuildRoad {
                from: cell(0.0, d),
                to: cell(120.0, d),
                kind: RoadKind::Street,
            },
        );
        run(
            w,
            "grid column",
            Command::BuildRoad {
                from: cell(d, 0.0),
                to: cell(d, 120.0),
                kind: RoadKind::Street,
            },
        );
    }
    // Curves crossing the grid and each other at odd angles.
    for (a, b, c, d) in [
        ((-30.0, -17.3), (30.3, 41.9), (90.1, 101.3), (150.2, 163.7)),
        ((-30.0, 147.3), (50.7, 101.1), (90.9, 41.3), (153.1, -23.7)),
    ] {
        let curve = Curve::new(at(a.0, a.1), at(b.0, b.1), at(c.0, c.1), at(d.0, d.1));
        run(
            w,
            "curve",
            Command::BuildCurve {
                curve,
                kind: RoadKind::Street,
            },
        );
    }
    // A street ending on the middle of a curve (a T), found by its point.
    let curve = Curve::new(at(200.0, 0.0), at(240.3, 37.1), at(260.9, 81.7), at(300.0, 120.0));
    run(
        w,
        "curve for the T",
        Command::BuildCurve {
            curve,
            kind: RoadKind::Street,
        },
    );
    let mid = curve.point_at(curve.length() * 0.5, 0.0);
    run(
        w,
        "T onto the curve",
        Command::BuildCurve {
            curve: Curve::straight(at(200.0, 120.0), mid),
            kind: RoadKind::Street,
        },
    );
    // Part of a curve taken out.
    let s = w
        .roads
        .segments
        .iter()
        .filter(|(_, x)| !x.curve.is_straight())
        .max_by(|a, b| a.1.length.total_cmp(&b.1.length))
        .map(|(s, x)| (s, x.length));
    if let Some((s, len)) = s {
        run(
            w,
            "remove part",
            Command::RemoveRoad {
                segment: s,
                from_m: len * 0.31,
                to_m: len * 0.47,
            },
        );
    }
    // A short street split twice by streets across it.
    run(
        w,
        "short",
        Command::BuildCurve {
            curve: Curve::straight(at(320.0, 0.0), at(340.0, 0.0)),
            kind: RoadKind::Street,
        },
    );
    for x in [326.31, 333.77] {
        run(
            w,
            "across the short one",
            Command::BuildCurve {
                curve: Curve::straight(at(x, -15.0), at(x, 15.0)),
                kind: RoadKind::Street,
            },
        );
    }
    // Many curves over each other: crossings, splits and nodes found again
    // wherever they meet (the same shapes, relative to the site, at each).
    let mut seed = 0x2545_f491_u32;
    let mut r = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10_000) as f32 / 10_000.0
    };
    for _ in 0..300 {
        let p: Vec<[f32; 2]> = (0..4).map(|_| at(400.0 + r() * 500.0, 200.0 + r() * 500.0)).collect();
        let curve = Curve::new(p[0], p[1], p[2], p[3]);
        if let Err(e) = w.apply(Command::BuildCurve {
            curve,
            kind: RoadKind::Street,
        }) {
            refused.push(format!("random: {e}"));
        }
    }
    let junctions = w.roads.nodes.values().filter(|n| n.segments.len() >= 3).count();
    (w.roads.nodes.len(), w.roads.segments.len(), junctions, refused)
}

fn main() {
    let map = MapSize::new(MapSize::MAX_CELLS).expect("largest map");
    let m = map.size_m();
    println!("map {} m a side; geom::POS_EPS {} m", m, geom::POS_EPS);
    println!(
        "{:>9} {:>10} {:>6} {:>9} {:>10}  invariants / refused",
        "x (m)", "f32 ulp", "nodes", "segments", "junctions"
    );
    let mut first: Option<(usize, usize, usize)> = None;
    // (Every site on the same place of the cell lattice: the grid is laid
    // by cells.)
    for x in [64.0f32, 1024.0, 2040.0, 4096.0, 6200.0, 8304.0, 10_504.0, 11_304.0] {
        let mut w = World::new_on(3, map);
        w.economy.money = i64::MAX / 4;
        let n0 = (w.roads.nodes.len(), w.roads.segments.len());
        let o = [x, m * 0.25 + 3.3];
        let (n, s, j, refused) = work(&mut w, o);
        let counts = (n - n0.0, s - n0.1, j);
        let ulp = f32::from_bits(x.to_bits() + 1) - x;
        let inv = w.check_invariants().err().unwrap_or_else(|| "ok".into());
        let same = first.is_none_or(|f| f == counts);
        first.get_or_insert(counts);
        println!(
            "{x:>9.0} {:>8.2}mm {:>6} {:>9} {:>10}  {inv}{}{}",
            ulp * 1000.0,
            counts.0,
            counts.1,
            counts.2,
            if same { "" } else { "  (differs from the first site)" },
            if refused.is_empty() {
                String::new()
            } else {
                format!("; {} refused", refused.len())
            }
        );
    }
}

//! Tests of the edge of town's models: houses (detached and semi-detached),
//! the slab block, offices, the discount market and the works.
//!
//! * Every house stays inside its lot at every level of detail, for every
//!   seed, level and lot size (issue #89: a level-3 house on a one-cell lot
//!   reached past its lot's edge, so the houses zone drew every level with
//!   the level-1 seed).
//! * The middle and distant models keep within 10 % of the triangles they
//!   had before their restyle (the near model may grow), printed as a table:
//!   `cargo test -p citysim --bin citysim edge_triangle_budgets -- --nocapture`.

use citysim_sim::{Form, Zone};

use super::building_gen::{Lod, ModelKey, VARIANTS, generate};

/// Mean triangles over all variants of a key at a level of detail.
fn mean_tris(kind: Zone, form: Form, level: u8, cells: (u8, u8), lod: Lod) -> usize {
    let total: usize = (0..VARIANTS as u8)
        .map(|variant| {
            generate(
                ModelKey {
                    kind,
                    form,
                    cells,
                    level,
                    variant,
                    facility: None,
                    ends: 0,
                },
                lod,
            )
            .triangle_count()
        })
        .sum();
    total / VARIANTS as usize
}

/// (label, kind, form, level, cells, mean triangles before: near, mid, far).
type Case = (&'static str, Zone, Form, u8, (u8, u8), [usize; 3]);

#[rustfmt::skip]
const CASES: &[Case] = &[
    ("house L1 1x1", Zone::Houses, Form::Detached, 1, (1, 1), [592, 213, 91]),
    ("house L1 1x2", Zone::Houses, Form::Detached, 1, (1, 2), [1249, 360, 113]),
    ("house L1 2x1", Zone::Houses, Form::Detached, 1, (2, 1), [581, 219, 89]),
    ("house L1 2x2", Zone::Houses, Form::Detached, 1, (2, 2), [1185, 349, 108]),
    ("house L2 1x1", Zone::Houses, Form::Detached, 2, (1, 1), [592, 213, 91]),
    ("house L2 1x2", Zone::Houses, Form::Detached, 2, (1, 2), [1249, 360, 113]),
    ("house L2 2x1", Zone::Houses, Form::Detached, 2, (2, 1), [581, 219, 89]),
    ("house L2 2x2", Zone::Houses, Form::Detached, 2, (2, 2), [1185, 349, 108]),
    ("house L3 1x1", Zone::Houses, Form::Detached, 3, (1, 1), [592, 213, 91]),
    ("house L3 1x2", Zone::Houses, Form::Detached, 3, (1, 2), [1249, 360, 113]),
    ("house L3 2x1", Zone::Houses, Form::Detached, 3, (2, 1), [581, 219, 89]),
    ("house L3 2x2", Zone::Houses, Form::Detached, 3, (2, 2), [1185, 349, 108]),
    ("semi L1 1x1", Zone::Houses, Form::Semi, 1, (1, 1), [748, 250, 110]),
    ("semi L1 1x2", Zone::Houses, Form::Semi, 1, (1, 2), [1033, 312, 130]),
    ("semi L1 2x1", Zone::Houses, Form::Semi, 1, (2, 1), [1359, 471, 195]),
    ("semi L1 2x2", Zone::Houses, Form::Semi, 1, (2, 2), [2137, 584, 228]),
    ("semi L2 1x1", Zone::Houses, Form::Semi, 2, (1, 1), [1026, 319, 142]),
    ("semi L2 1x2", Zone::Houses, Form::Semi, 2, (1, 2), [1314, 383, 163]),
    ("semi L2 2x1", Zone::Houses, Form::Semi, 2, (2, 1), [1795, 585, 250]),
    ("semi L2 2x2", Zone::Houses, Form::Semi, 2, (2, 2), [2568, 692, 281]),
    ("semi L3 1x1", Zone::Houses, Form::Semi, 3, (1, 1), [1026, 319, 142]),
    ("semi L3 1x2", Zone::Houses, Form::Semi, 3, (1, 2), [1314, 383, 163]),
    ("semi L3 2x1", Zone::Houses, Form::Semi, 3, (2, 1), [1795, 585, 250]),
    ("semi L3 2x2", Zone::Houses, Form::Semi, 3, (2, 2), [2568, 692, 281]),
    ("slab L3 1x2", Zone::Residential, Form::Detached, 3, (1, 2), [1721, 441, 254]),
    ("slab L3 2x2", Zone::Residential, Form::Detached, 3, (2, 2), [3123, 712, 402]),
    ("office L3 1x2", Zone::Commercial, Form::Row, 3, (1, 2), [1615, 449, 198]),
    ("office L3 2x2", Zone::Commercial, Form::Row, 3, (2, 2), [2338, 761, 278]),
    ("market L1 2x2", Zone::Commercial, Form::Row, 1, (2, 2), [822, 291, 100]),
    ("works L1 1x1", Zone::Industrial, Form::Detached, 1, (1, 1), [615, 304, 155]),
    ("works L1 1x2", Zone::Industrial, Form::Detached, 1, (1, 2), [744, 389, 198]),
    ("works L1 2x1", Zone::Industrial, Form::Detached, 1, (2, 1), [839, 337, 157]),
    ("works L1 2x2", Zone::Industrial, Form::Detached, 1, (2, 2), [1090, 512, 234]),
    ("works L2 1x1", Zone::Industrial, Form::Detached, 2, (1, 1), [613, 319, 163]),
    ("works L2 1x2", Zone::Industrial, Form::Detached, 2, (1, 2), [761, 411, 210]),
    ("works L2 2x1", Zone::Industrial, Form::Detached, 2, (2, 1), [906, 358, 173]),
    ("works L2 2x2", Zone::Industrial, Form::Detached, 2, (2, 2), [1144, 540, 240]),
];

/// Every part of a house (every level of detail) lies inside its lot
/// (issue #89), at every seed, level and lot size.
#[test]
fn houses_stay_inside_their_lots() {
    let mut out = Vec::new();
    for form in [Form::Detached, Form::Semi] {
        for level in 1..=3u8 {
            for cells in [(1, 1), (1, 2), (2, 1), (2, 2)] {
                let (hw, hd) = (cells.0 as f32 * 4.0, cells.1 as f32 * 4.0);
                for variant in 0..VARIANTS as u8 {
                    let key = ModelKey {
                        kind: Zone::Houses,
                        form,
                        cells,
                        level,
                        variant,
                        facility: None,
                        ends: 0,
                    };
                    for lod in Lod::ALL {
                        let m = generate(key, lod);
                        let (mut x, mut z) = (0.0f32, 0.0f32);
                        for p in &m.pos {
                            x = x.max(p[0].abs() - hw);
                            z = z.max(p[2].abs() - hd);
                        }
                        if x.max(z) > 0.01 {
                            out.push(format!(
                                "{form:?} L{level} {cells:?} v{variant} {lod:?}: {x:.2} m across, {z:.2} m deep"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        out.is_empty(),
        "{} models reach past their lot:\n{}",
        out.len(),
        out.join("\n")
    );
}

#[test]
fn edge_triangle_budgets() {
    let mut over = Vec::new();
    println!(
        "{:<22} {:>7} {:>7} {:>7}   {:>7} {:>7} {:>7}",
        "model", "near0", "mid0", "far0", "near", "mid", "far"
    );
    for &(label, kind, form, level, cells, before) in CASES {
        let now: Vec<usize> = Lod::ALL
            .iter()
            .map(|&lod| mean_tris(kind, form, level, cells, lod))
            .collect();
        println!(
            "{label:<22} {:>7} {:>7} {:>7}   {:>7} {:>7} {:>7}",
            before[0], before[1], before[2], now[0], now[1], now[2]
        );
        for l in 1..3 {
            if now[l] as f32 > before[l] as f32 * 1.10 {
                over.push(format!("{label} {:?}: {} > {} + 10 %", Lod::ALL[l], now[l], before[l]));
            }
        }
    }
    assert!(over.is_empty(), "over budget: {over:#?}");
}

/// A form to print: its name, zone, form, level and lot cells.
type PrintCase = (&'static str, Zone, Form, u8, (u8, u8));

#[test]
#[ignore = "prints today's figures for CASES"]
fn print_triangles() {
    let cases: Vec<PrintCase> = [
        ("house", Zone::Houses, Form::Detached),
        ("semi", Zone::Houses, Form::Semi),
    ]
    .into_iter()
    .flat_map(|(n, k, f)| (1..=3u8).flat_map(move |l| [(1, 1), (1, 2), (2, 1), (2, 2)].map(move |c| (n, k, f, l, c))))
    .chain([
        ("slab", Zone::Residential, Form::Detached, 3, (1, 2)),
        ("slab", Zone::Residential, Form::Detached, 3, (2, 2)),
        ("office", Zone::Commercial, Form::Row, 3, (1, 2)),
        ("office", Zone::Commercial, Form::Row, 3, (2, 2)),
        ("market", Zone::Commercial, Form::Row, 1, (2, 2)),
    ])
    .chain(
        (1..=2u8).flat_map(|l| {
            [(1, 1), (1, 2), (2, 1), (2, 2)].map(move |c| ("works", Zone::Industrial, Form::Detached, l, c))
        }),
    )
    .collect();
    for (n, k, f, l, c) in cases {
        let t: Vec<usize> = Lod::ALL.iter().map(|&lod| mean_tris(k, f, l, c, lod)).collect();
        println!(
            "    (\"{n} L{l} {}x{}\", Zone::{k:?}, Form::{f:?}, {l}, ({}, {}), [{}, {}, {}]),",
            c.0, c.1, c.0, c.1, t[0], t[1], t[2]
        );
    }
}

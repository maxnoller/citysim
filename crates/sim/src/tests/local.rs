//! Work that an edit does only where it changed answers as the full work it
//! replaced (`docs/scale.md`, stage 1).

use crate::scenarios::{self, GridPlayer};
use crate::{World, Zone};

/// A town of either kind, about 2,000 residents.
fn grown(organic: bool) -> World {
    let mut w = World::new(5);
    let mut p = GridPlayer::new(&Zone::ALL);
    if organic {
        scenarios::prebuilt(&mut w, |w| {
            scenarios::organic(w);
        });
    }
    while w.stats.population < 2_000 && w.time.day < 6 {
        if !organic {
            p.act(&mut w);
        }
        w.step();
    }
    w
}

/// The junction tables searched by runs of poses are those of trying every
/// pair, bit for bit, at every junction of a grid town, an organic town and
/// the roundabouts' and avenues' layouts.
#[test]
fn pruned_junction_tables_match_every_pair() {
    let mut worlds = vec![grown(false), grown(true)];
    let mut rings = World::new(3);
    scenarios::prebuilt(&mut rings, |w| {
        scenarios::rings(w);
    });
    worlds.push(rings);
    let mut junctions = 0;
    for w in &worlds {
        for (_, j) in w.traffic.junction_states.iter() {
            if j.movements.is_empty() {
                continue;
            }
            let ways: Vec<bool> = j.arms.iter().map(|a| a.kind.pedestrian()).collect();
            let a = crate::junction::build_tables(&j.movements, &ways);
            let b = crate::junction::build_tables_all(&j.movements, &ways);
            assert_eq!(a.len(), b.len());
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x.0, y.0);
                let bits = |v: &[f32]| v.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
                assert_eq!(bits(&x.1), bits(&y.1));
            }
            junctions += 1;
        }
    }
    assert!(junctions > 100, "{junctions} junctions");
}

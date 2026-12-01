//! What the player's big edits cost in a grown city (#127): bulldozing a district, undoing it, and a grid of a
//! hundred blocks of streets committed at once. Each is timed against copying the same city (`World::clone`, which
//! grows with it as an edit that redoes the whole map does, so the bounds hold on a slower machine), and must stay
//! far below what it cost when every edit redid the whole map.

mod common;

use std::time::Instant;

use citysim_sim::scenarios::GridPlayer;
use citysim_sim::*;

/// The avenue city grown to `pop` residents.
fn grown(pop: u32) -> World {
    let mut w = World::new(3);
    let mut p = GridPlayer::hierarchy();
    while w.stats.population < pop && w.time.day < 40 {
        p.act(&mut w);
        w.step();
    }
    assert!(w.stats.population >= pop, "the city grew to {}", w.stats.population);
    // Into the morning, money to spend.
    while w.time.tick_of_day != 7 * balance::TICKS_PER_HOUR {
        p.act(&mut w);
        w.step();
    }
    w.economy.money = w.economy.money.max(100_000_000);
    w
}

/// Microseconds of `f` on a fresh copy of `w`, the fastest of `n`.
fn best(w: &World, n: usize, mut f: impl FnMut(&mut World)) -> f64 {
    (0..n)
        .map(|_| {
            let mut c = w.clone();
            let t = Instant::now();
            f(&mut c);
            t.elapsed().as_secs_f64() * 1e6
        })
        .fold(f64::INFINITY, f64::min)
}

/// The middle of the city's buildings.
fn centre(w: &World) -> [f32; 2] {
    let n = w.buildings.len().max(1) as f32;
    w.buildings
        .values()
        .fold([0.0f32; 2], |a, b| [a[0] + b.center()[0] / n, a[1] + b.center()[1] / n])
}

/// The streets of a grid of `n` x `n` blocks of 40 m in free land beside the city, every one buildable in turn.
fn grid_beside(w: &World, n: u32) -> Vec<Command> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for x in w.roads.nodes.values() {
        lo = [lo[0].min(x.pos[0]), lo[1].min(x.pos[1])];
        hi = [hi[0].max(x.pos[0]), hi[1].max(x.pos[1])];
    }
    let c = centre(w);
    let wd = n as f32 * 40.0;
    let snap = |v: f32| (v / CELL_SIZE).round() * CELL_SIZE;
    let sides: [([f32; 2], [f32; 2], [f32; 2]); 4] = [
        ([hi[0], c[1] - wd * 0.5], [0.0, 1.0], [1.0, 0.0]),
        ([c[0] - wd * 0.5, lo[1]], [1.0, 0.0], [0.0, -1.0]),
        ([c[0] - wd * 0.5, hi[1]], [1.0, 0.0], [0.0, 1.0]),
        ([lo[0], c[1] - wd * 0.5], [0.0, 1.0], [-1.0, 0.0]),
    ];
    for (a, u, v) in sides {
        for step in [1.0f32, 2.0, 4.0, 8.0] {
            let a = [
                snap(a[0] + v[0] * step * CELL_SIZE),
                snap(a[1] + v[1] * step * CELL_SIZE),
            ];
            let at = |i: f32, j: f32| [a[0] + (u[0] * i + v[0] * j) * 40.0, a[1] + (u[1] * i + v[1] * j) * 40.0];
            let mut cmds = Vec::new();
            for j in 0..=n {
                cmds.push(Command::BuildCurve {
                    curve: Curve::straight(at(0.0, j as f32), at(n as f32, j as f32)),
                    kind: RoadKind::Street,
                });
            }
            for i in 0..=n {
                cmds.push(Command::BuildCurve {
                    curve: Curve::straight(at(i as f32, 0.0), at(i as f32, n as f32)),
                    kind: RoadKind::Street,
                });
            }
            let mut s = w.command_scratch();
            if cmds.iter().all(|c| s.apply(c.clone()).is_ok()) {
                return cmds;
            }
        }
    }
    panic!("no free land beside the city for a grid");
}

#[test]
fn big_edits_cost_a_few_steps_not_the_whole_map() {
    let w = grown(6_000);
    // Copying this city: the median of 15.
    let mut copies: Vec<f64> = (0..15)
        .map(|_| {
            let t = Instant::now();
            let c = std::hint::black_box(w.clone());
            let us = t.elapsed().as_secs_f64() * 1e6;
            drop(c);
            us
        })
        .collect();
    copies.sort_by(f64::total_cmp);
    let step = copies[copies.len() / 2].max(1.0);
    // A district bulldozed (220 m x 160 m in the middle of the town), and undone with the record the interface
    // takes from copies before and after.
    let c = centre(&w);
    let (lo, hi) = ([c[0] - 110.0, c[1] - 80.0], [c[0] + 110.0, c[1] + 80.0]);
    let district = Command::BulldozeArea {
        quad: [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]],
    };
    let before = w.command_scratch();
    let mut after = before.clone();
    after.apply(district.clone()).expect("the district can be bulldozed");
    let rec = EditRecord::new(&before, &after, &w);
    let bulldoze = best(&w, 3, |x| {
        x.apply(district.clone()).expect("bulldozed");
    });
    let mut gone = w.clone();
    gone.apply(district.clone()).expect("bulldozed");
    let undo = best(&gone, 3, |x| {
        x.apply(Command::Undo(Box::new(rec.clone()))).expect("undone");
    });
    // A grid of 10 x 10 blocks beside the town, every street of it at once (as the benchmark commits it).
    let grid = grid_beside(&w, 10);
    let streets = best(&w, 3, |x| {
        for cmd in &grid {
            x.apply(cmd.clone()).expect("a street of the grid");
        }
    });
    eprintln!(
        "{} residents: a copy {step:.0} us; district {bulldoze:.0} us ({:.1} copies), its undo {undo:.0} us ({:.1}), \
         {} streets of the grid {streets:.0} us ({:.1})",
        w.stats.population,
        bulldoze / step,
        undo / step,
        grid.len(),
        streets / step
    );
    // When every edit redid the whole map these cost about 49, 85 and 224 copies of this city; after #127 about 4,
    // 3 and 43.
    assert!(
        bulldoze < 15.0 * step,
        "bulldozing a district costs {:.1} copies",
        bulldoze / step
    );
    assert!(undo < 15.0 * step, "undoing it costs {:.1} copies", undo / step);
    assert!(
        streets < 120.0 * step,
        "a grid of streets costs {:.1} copies",
        streets / step
    );
}

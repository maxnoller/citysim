use citysim_sim::*;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut w = World::load(&std::fs::read(&a[0]).unwrap()).unwrap();
    w.step();
    w.economy.money = 1_000_000_000;
    for k in 0..4 {
        let x = 1000.0 + 40.0 * k as f32 + 4.0;
        let cmd = Command::Clearing(Box::new(Command::BuildCurve {
            curve: Curve::straight([x, 800.0], [x, 1200.0]),
            kind: RoadKind::Street,
        }));
        let mut c = w.clone();
        prof::take();
        prof::enable(true);
        let t = std::time::Instant::now();
        let r = c.apply(cmd);
        let dt = t.elapsed().as_secs_f64() * 1e3;
        prof::enable(false);
        let mut p: Vec<_> = prof::take();
        p.sort_by(|a, b| b.2.cmp(&a.2));
        println!(
            "{} {:.1} ms, buildings {} -> {}",
            r.is_ok(),
            dt,
            w.buildings.len(),
            c.buildings.len()
        );
        for (n, _, ns) in p.iter().take(12) {
            println!("    {n:<28} {:.2}", *ns as f64 / 1e6);
        }
    }
}

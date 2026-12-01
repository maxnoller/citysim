//! No save file can crash the game: valid saves of every format and
//! extension block that loads today, damaged in seeded ways (flipped bits,
//! truncation, absurd lengths and counts anywhere and in each extension
//! block, chunks spliced in from elsewhere), always load as `Ok` or a
//! `LoadError`: never a panic, never an endless loop, never a huge
//! allocation. A damaged save that loads must also survive being played.
//!
//! `DAMAGE_SEED=n` replays a run, `DAMAGE_CASES=n` sets how many damaged
//! files each valid save gives (the quick test makes a few, the long one
//! many). A failure prints the seed, the save and the case number;
//! `DAMAGE_DUMP=dir` writes each file that crashed or hung there. Loads
//! run one at a time, so the peak memory measured is that load's.

mod common;

use std::time::{Duration, Instant};

use citysim_sim::*;
use common::*;

// -------------------------------------------------------------- memory ----

/// Resident memory now and at its peak since the last reset, bytes (Linux;
/// elsewhere 0). A huge allocation shows as a peak far above the save's
/// size (or fails the test outright when it cannot be had).
fn memory() -> (usize, usize) {
    let Ok(s) = std::fs::read_to_string("/proc/self/status") else {
        return (0, 0);
    };
    let field = |name: &str| {
        s.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            * 1024
    };
    (field("VmRSS:"), field("VmHWM:"))
}

/// Start measuring the peak afresh (Linux: write 5 to `clear_refs`).
fn reset_peak() {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
}

/// Most memory one load (and its play) may add, bytes.
const MEMORY_LIMIT: usize = 1 << 30;

// ------------------------------------------------------------------ rng ----

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

// --------------------------------------------------------------- saves ----

/// A valid save, and where its extension block starts (formats 6 and 7).
struct Source {
    name: String,
    bytes: Vec<u8>,
    ext_at: Option<usize>,
}

/// A small town with everything a save carries: straight roads and
/// curves (strips), a block grid, a roundabout, zoning, buildings,
/// households, cars and people on foot, a booked day.
fn rich_town() -> World {
    rich_town_with(save::EXTENSION_VERSION)
}

/// [`rich_town`] with only what extension block `block` can carry, as a
/// build writing that block would have made it: the town centre from 9,
/// houses from 11, narrow and pedestrian streets and a square from 12.
fn rich_town_with(block: u32) -> World {
    let (houses, centre) = match block {
        11.. => (Zone::Houses, Zone::Mixed),
        9..=10 => (Zone::Residential, Zone::Mixed),
        _ => (Zone::Residential, Zone::Commercial),
    };
    let streets = block >= 12;
    let kind = |k: RoadKind| if streets { k } else { RoadKind::Street };
    let mut w = World::new(11);
    scenarios::prebuilt(&mut w, |w| {
        road(w, (11, 128), (40, 128));
        road(w, (40, 128), (70, 128));
        road(w, (40, 110), (40, 146));
        build(w, (24, 128), (24, 146), kind(RoadKind::Narrow)).unwrap();
        road(w, (24, 146), (40, 146));
        build(w, (48, 112), (48, 128), kind(RoadKind::Pedestrian)).unwrap();
        let curve = Curve::through_corner(
            [70.5 * 8.0, 128.5 * 8.0],
            [90.5 * 8.0, 128.5 * 8.0],
            [90.5 * 8.0, 108.5 * 8.0],
        );
        w.apply(Command::BuildCurve {
            curve,
            kind: RoadKind::Street,
        })
        .unwrap();
        let node = w.roads.node_at(c(40, 128).center()).unwrap();
        w.apply(Command::SetRoundabout {
            node,
            size: Some(roundabout::RoundaboutSize::Small),
        })
        .unwrap();
        // A ramp off the highway stub down to the narrow street (#115) and
        // a ring where the straight street meets the curve (two arms,
        // #135).
        w.apply(Command::BuildCurve {
            curve: Curve::straight(c(3, 128).center(), c(24, 142).center()),
            kind: kind(RoadKind::Ramp),
        })
        .unwrap();
        let joint = w.roads.node_at(c(70, 128).center()).unwrap();
        w.apply(Command::SetRoundabout {
            node: joint,
            size: Some(roundabout::RoundaboutSize::Small),
        })
        .unwrap();
        zone(w, (12, 129), (39, 140), Zone::Residential);
        zone(w, (25, 129), (39, 145), houses);
        zone(w, (41, 120), (54, 127), centre);
        zone(w, (55, 120), (69, 127), Zone::Commercial);
        zone(w, (41, 129), (69, 135), Zone::Industrial);
        if streets {
            zone(w, (49, 120), (52, 123), Zone::Square);
        }
        let cells = zoning::cells_in_quad(w, &[[560.0, 900.0], [760.0, 900.0], [760.0, 1100.0], [560.0, 1100.0]]);
        w.apply(Command::ZoneCells {
            cells,
            zone: Some(Zone::Residential),
        })
        .unwrap();
        if block >= 16 {
            // Placed buildings of every kind that stands without a milestone.
            for (f, x, y) in [
                (services::Facility::WaterPump, 13, 131),
                (services::Facility::GasPlant, 60, 132),
                (services::Facility::CarPark, 32, 131),
                (services::Facility::Well, 20, 125),
                (services::Facility::Outfall, 14, 125),
            ] {
                let (cell, facing) = services::snap(w, f, c(x, y).center(), 0).expect("a road side");
                w.apply(Command::Place {
                    facility: f,
                    cell,
                    facing,
                })
                .unwrap_or_else(|e| panic!("{f:?}: {e}"));
            }
        }
        if block >= 20 {
            // A depot and a line: buses, stops, people waiting and riding.
            assert!(scenarios::transit::ensure_depot(w), "a depot");
            w.cache_roads();
            let stops = scenarios::transit::stop_places(w, 60.0);
            assert!(
                scenarios::transit::draw_line(w, &stops[..stops.len().min(6)]).is_some(),
                "a line over {stops:?}"
            );
        }
        if block >= 24 {
            let f = services::Facility::PrimarySchool;
            let (cell, facing) = services::snap(w, f, c(30, 141).center(), 0).expect("a road side");
            w.apply(Command::Place {
                facility: f,
                cell,
                facing,
            })
            .unwrap_or_else(|e| panic!("{f:?}: {e}"));
        }
        if block >= 22 {
            // (A depot unlocks with the town's size: as if it had grown.)
            w.stats.population = 1_000;
            for (f, x, y) in [
                (services::Facility::WasteDepot, 43, 140),
                (services::Facility::Landfill, 35, 114),
            ] {
                let (cell, facing) = services::snap(w, f, c(x, y).center(), 0).expect("a road side");
                w.apply(Command::Place {
                    facility: f,
                    cell,
                    facing,
                })
                .unwrap_or_else(|e| panic!("{f:?}: {e}"));
            }
        }
        if block >= 21 {
            let f = services::Facility::FireStation;
            let (cell, facing) = services::snap(w, f, c(56, 131).center(), 0).expect("a road side");
            w.apply(Command::Place {
                facility: f,
                cell,
                facing,
            })
            .unwrap_or_else(|e| panic!("{f:?}: {e}"));
        }
    });
    while w.time.tick < DAY + 9 * HOUR {
        w.step();
    }
    assert!(w.stats.population > 50, "{}", w.stats.population);
    if block >= 21 {
        // Every record block 21 carries: calls (one answered, two waiting
        // for want of a station), a run on the road, a patient, damage, a
        // ruin, crime, a station's log.
        let homes: Vec<BuildingId> = w
            .buildings
            .iter()
            .filter(|(_, b)| b.has_homes() && b.residents() > 0)
            .map(|(id, _)| id)
            .collect();
        services::incidents::raise(&mut w, services::IncidentKind::Fire, homes[0]).unwrap();
        services::incidents::raise(&mut w, services::IncidentKind::Crime, homes[1]).unwrap();
        services::incidents::raise(&mut w, services::IncidentKind::Illness, homes[2]).unwrap();
        for _ in 0..200 {
            w.step();
        }
        let c0 = w.citizens.keys().next().unwrap();
        let civic = &mut w.services.civic;
        civic.sick.insert(
            c0,
            services::Sick {
                until: w.time.tick + 2_000,
                bed: None,
                bed_until: 0,
                treated: false,
            },
        );
        civic.damaged.insert(homes[3], w.time.tick);
        civic.crime.insert((7, 16), 1.5);
        let b = &w.buildings[homes[4]];
        civic.ruins.push(services::Ruin {
            footprint: b.footprint,
            facing: b.facing,
            zone_index: 4,
            form: b.form,
            level: b.level,
            seed: b.seed,
            tick: w.time.tick,
        });
        assert!(
            w.services.civic.runs.values().any(|r| r.vehicle.is_some()),
            "a run on the road"
        );
    }
    if block >= 22 {
        // Every record block 22 carries: streets emptied, a round, a
        // landfill's fill, the day's room, the grid.
        for _ in 0..8000 {
            w.step();
            if w.services.waste.rounds.values().any(|r| r.vehicle.is_some()) {
                break;
            }
        }
        let lf = w
            .buildings
            .iter()
            .find(|(_, b)| b.placed.is_some_and(|p| p.facility == services::Facility::Landfill))
            .map(|(id, _)| id)
            .expect("a landfill");
        let ws = &mut w.services.waste;
        ws.filled.insert(lf, 12.0);
        ws.taken.insert(lf, 3.0);
        ws.grid.insert((7, 16), 0.8);
        assert!(!ws.rounds.is_empty(), "a round");
    }
    if block >= 24 {
        // Every record block 24 carries: pupils (the nights gave them places).
        assert!(!w.services.schools.pupils.is_empty(), "pupils");
    }
    w
}

/// A town of the first formats' kind (straight roads on the cell grid,
/// zoning, a day grown) for the version-3 and -4 writers.
fn grid_town() -> World {
    let mut w = World::new(12);
    scenarios::prebuilt(&mut w, |w| {
        road(w, (11, 128), (40, 128));
        road(w, (40, 110), (40, 146));
        road(w, (24, 128), (24, 146));
        zone(w, (12, 129), (39, 140), Zone::Residential);
        zone(w, (41, 120), (50, 140), Zone::Commercial);
        zone(w, (12, 120), (39, 127), Zone::Industrial);
    });
    while w.time.tick < DAY + 9 * HOUR {
        w.step();
    }
    w
}

fn sources(rich: &World) -> Vec<Source> {
    // Each block with a town it can hold (blocks before 9 the oldest).
    let mut towns = par_map(vec![0, 9, 11], rich_town_with).into_iter();
    let (plain, centre, houses) = (towns.next().unwrap(), towns.next().unwrap(), towns.next().unwrap());
    let mut out = Vec::new();
    let mut add = |name: String, bytes: Vec<u8>| {
        let v = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let ext_at = (v >= 6).then(|| save::body_end(&bytes)).flatten();
        if let Err(e) = World::load(&bytes) {
            panic!("{name} does not load undamaged: {e}");
        }
        out.push(Source { name, bytes, ext_at });
    };
    for name in FIXTURES {
        add(format!("fixture {name}"), fixture(name));
    }
    let grid = grid_town();
    add("v3 town".into(), save::v3::save_as_v3(&grid));
    add("v4 town".into(), save::v4::save_as_v4(&grid));
    for ext in 0..=6 {
        add(
            format!("v6 town, block {ext}"),
            save::save_with_extension(&plain, 6, ext),
        );
    }
    for ext in 0..=save::EXTENSION_VERSION {
        let town = match ext {
            12.. => rich,
            11 => &houses,
            9..=10 => &centre,
            _ => &plain,
        };
        add(format!("v7 town, block {ext}"), save::save_with_extension(town, 7, ext));
    }
    out
}

// -------------------------------------------------------------- damage ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Damage {
    /// A few bits flipped anywhere.
    Flips,
    /// Cut off anywhere.
    Truncated,
    /// A huge length or count (varint) written anywhere.
    Huge,
    /// Huge lengths and counts written inside the extension block.
    HugeInBlock,
    /// Small counts (0..=3) and odd bytes written inside the extension block.
    SmallInBlock,
    /// A chunk of the file copied over another place.
    Spliced,
}

const DAMAGES: [Damage; 6] = [
    Damage::Flips,
    Damage::Truncated,
    Damage::Huge,
    Damage::HugeInBlock,
    Damage::SmallInBlock,
    Damage::Spliced,
];

/// Varints postcard reads as an absurd length or count (u32 and u64).
const HUGE: [&[u8]; 4] = [
    &[0xff, 0xff, 0xff, 0xff, 0x0f],
    &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
    &[0x80, 0x80, 0x80, 0x40],
    &[0xff, 0xff, 0x7f],
];

fn damage(src: &Source, kind: Damage, rng: &mut Rng) -> Vec<u8> {
    let mut b = src.bytes.clone();
    let n = b.len();
    // Leave magic and version alone (those are refused cleanly anyway).
    let body = 8..n;
    let block = src.ext_at.unwrap_or(8)..n;
    let pick = |rng: &mut Rng, r: &std::ops::Range<usize>| r.start + rng.below(r.end - r.start);
    match kind {
        Damage::Flips => {
            for _ in 0..1 + rng.below(8) {
                let at = pick(rng, &body);
                b[at] ^= 1 << rng.below(8);
            }
        }
        Damage::Truncated => b.truncate(pick(rng, &body)),
        Damage::Huge | Damage::HugeInBlock => {
            let r = if kind == Damage::Huge { &body } else { &block };
            for _ in 0..1 + rng.below(3) {
                let v = HUGE[rng.below(HUGE.len())];
                let at = pick(rng, r);
                for (k, &x) in v.iter().enumerate() {
                    if at + k < n {
                        b[at + k] = x;
                    }
                }
            }
        }
        Damage::SmallInBlock => {
            for _ in 0..1 + rng.below(4) {
                let at = pick(rng, &block);
                b[at] = if rng.below(2) == 0 {
                    rng.below(4) as u8
                } else {
                    rng.next() as u8
                };
            }
        }
        Damage::Spliced => {
            let len = 1 + rng.below(64);
            let from = pick(rng, &body);
            let to = pick(rng, &body);
            let chunk: Vec<u8> = b[from..(from + len).min(n)].to_vec();
            for (k, x) in chunk.into_iter().enumerate() {
                if to + k < n {
                    b[to + k] = x;
                }
            }
        }
    }
    b
}

// ------------------------------------------------------------------ run ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Result_ {
    Refused,
    Loaded,
    /// Loaded, then panicked while played.
    PlayPanicked,
    LoadPanicked,
    TimedOut,
    /// Took more than `MEMORY_LIMIT`.
    Huge,
}

/// Longest a load (and its play) may take: an endless loop shows as this.
const LIMIT: Duration = Duration::from_secs(60);

fn try_one(bytes: Vec<u8>, play_ticks: u32) -> (Result_, String) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let loaded = std::panic::catch_unwind(|| World::load(&bytes));
        let out = match loaded {
            Err(p) => (Result_::LoadPanicked, panic_text(p)),
            Ok(Err(e)) => (Result_::Refused, e.to_string()),
            Ok(Ok(mut w)) => {
                let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for _ in 0..play_ticks {
                        w.step();
                    }
                    // Commands on it too: the tools' checks and a demolition.
                    let _ = w.preview(&Command::SetZone {
                        min: c(0, 0),
                        max: c(255, 255),
                        zone: Some(Zone::Residential),
                    });
                    let _ = w.apply(Command::Bulldoze {
                        min: c(20, 120),
                        max: c(60, 140),
                    });
                    w.step();
                    w.save()
                }));
                match played {
                    Ok(_) => (Result_::Loaded, String::new()),
                    Err(p) => (Result_::PlayPanicked, panic_text(p)),
                }
            }
        };
        let _ = tx.send(out);
    });
    match rx.recv_timeout(LIMIT) {
        Ok(r) => r,
        Err(_) => (Result_::TimedOut, String::new()),
    }
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>()
        .cloned()
        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// Damage every source `cases` times per kind of damage and load each; a
/// file that loads is played for `play_ticks`.
fn run(cases: usize, default_seed: u64, play_ticks: u32) {
    let seed = std::env::var("DAMAGE_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default_seed);
    let cases = std::env::var("DAMAGE_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(cases);
    let rich = rich_town();
    let srcs = sources(&rich);
    // Quiet panics: they are counted and printed below
    // (`DAMAGE_LOUD=1` prints each with its backtrace).
    let loud = std::env::var("DAMAGE_LOUD").is_ok();
    if !loud {
        std::panic::set_hook(Box::new(|_| {}));
    }
    let mut failures = Vec::new();
    // Per kind: (files, refused, loaded and played).
    let mut table = std::collections::BTreeMap::<Damage, (usize, usize, usize)>::new();
    let started = Instant::now();
    let mut worst = Duration::ZERO;
    let mut peak_extra = 0usize;
    for (si, src) in srcs.iter().enumerate() {
        for kind in DAMAGES {
            let no_block = src.ext_at.is_none_or(|e| e >= src.bytes.len());
            if matches!(kind, Damage::HugeInBlock | Damage::SmallInBlock) && no_block {
                continue;
            }
            for case in 0..cases {
                let mut rng = Rng(seed ^ ((si as u64) << 40) ^ ((kind as u64) << 32) ^ case as u64);
                let bytes = damage(src, kind, &mut rng);
                reset_peak();
                let (base, _) = memory();
                let t = Instant::now();
                let dump = std::env::var("DAMAGE_DUMP").ok().map(|d| (d, bytes.clone()));
                let (mut res, mut text) = try_one(bytes, play_ticks);
                if let Some((dir, b)) = dump
                    && !matches!(res, Result_::Refused | Result_::Loaded)
                {
                    let _ = std::fs::write(format!("{dir}/damaged-{si}-{kind:?}-{case}.citysave"), b);
                }
                worst = worst.max(t.elapsed());
                let extra = memory().1.saturating_sub(base);
                peak_extra = peak_extra.max(extra);
                if extra > MEMORY_LIMIT {
                    (res, text) = (Result_::Huge, format!("{:.0} MB", extra as f64 / 1e6));
                }
                let e = table.entry(kind).or_default();
                e.0 += 1;
                match res {
                    Result_::Refused => e.1 += 1,
                    Result_::Loaded => e.2 += 1,
                    bad => failures.push(format!(
                        "{bad:?}: {} / {kind:?} / case {case} (DAMAGE_SEED={seed}): {text}",
                        src.name
                    )),
                }
            }
        }
    }
    eprintln!(
        "damaged saves: {} valid saves, seed {seed}, {:.0} s, slowest load {:.2} s, most memory one load added {:.0} MB",
        srcs.len(),
        started.elapsed().as_secs_f32(),
        worst.as_secs_f32(),
        peak_extra as f64 / 1e6,
    );
    eprintln!("{:<14} {:>6} {:>8} {:>8}", "damage", "files", "refused", "loaded");
    for (k, (n, r, l)) in &table {
        eprintln!("{:<14} {n:>6} {r:>8} {l:>8}", format!("{k:?}"));
    }
    if !loud {
        let _ = std::panic::take_hook();
    }
    assert!(
        failures.is_empty(),
        "{} damaged saves crashed or hung:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn damaged_saves_load_or_are_refused() {
    run(3, 0x5eed, 30);
}

#[test]
fn many_damaged_saves_load_or_are_refused() {
    run(40, 0xda4a6e, 600);
}

/// A strip lattice (the zoning of a curved road's side) with fewer than
/// two frames has no column: a save holding one is refused, not loaded to
/// panic the first time the strip is used.
#[test]
fn a_strip_without_a_column_is_refused() {
    let w = rich_town();
    let strip = w
        .zoning
        .lattices()
        .find(|(_, l)| l.is_strip())
        .map(|(id, _)| id)
        .expect("the town has a curved road");
    for frames in [0, 1] {
        let mut bad = w.clone();
        let l = bad.zoning.lattices[strip.0 as usize].as_mut().unwrap();
        l.strip.as_mut().unwrap().frames.truncate(frames);
        match World::load(&bad.save()) {
            Err(LoadError::Corrupt(c)) => {
                assert_eq!(c.kind, save::Damage::Zoning, "{c}");
                // (A save writes block 24.)
                assert_eq!(c.part, save::SavePart::Extension(24), "{c}");
            }
            other => panic!("{frames} frames: {:?}", other.map(|_| ())),
        }
    }
    // Non-finite frames too.
    let mut bad = w.clone();
    let l = bad.zoning.lattices[strip.0 as usize].as_mut().unwrap();
    l.strip.as_mut().unwrap().frames[0].0 = [f32::NAN, 0.0];
    assert!(matches!(World::load(&bad.save()), Err(LoadError::Corrupt(_))));
    // And the undamaged town loads as it was.
    let loaded = World::load(&w.save()).unwrap();
    assert!(loaded == w);
}

/// A save of a larger map (block 23) loads as the world it was; a damaged
/// map size, or the block cut short, is refused, never a panic.
#[test]
fn a_larger_map_loads_and_its_size_is_checked() {
    use citysim_sim::MapSize;
    let map = MapSize::new(512).unwrap();
    let mut w = World::new_on(7, map);
    w.economy.money = i64::MAX / 4;
    // A road on the half of the map the standard map does not reach.
    let e = w.highway_entry_cell();
    assert!(
        w.apply(Command::BuildRoad {
            from: e.offset(11, 0),
            to: e.offset(11, 0).offset(400, 0),
            kind: RoadKind::Street,
        })
        .is_ok()
    );
    for _ in 0..200 {
        w.step();
    }
    let bytes = w.save();
    let back = World::load(&bytes).expect("a larger map loads");
    assert_eq!(back.map, map);
    assert_eq!(back, w);
    assert_eq!(back.save(), bytes);
    // The map size is block 23's last field: written as something no build
    // makes, the save is refused.
    let bytes = save::save_with_extension(&w, 7, 23);
    assert_eq!(World::load(&bytes).expect("block 23 loads").map, map);
    let end = bytes.len();
    for bad in [[0x80u8, 0x02], [0x01, 0x00]] {
        let mut b = bytes.clone();
        // (postcard writes 512 as a zigzag varint: two bytes at the end.)
        b[end - 2..].copy_from_slice(&bad);
        assert!(World::load(&b).is_err(), "map size bytes {bad:?}");
    }
    for cut in [1, 2, 5, 40] {
        assert!(World::load(&bytes[..end - cut]).is_err() || cut > end);
    }
}

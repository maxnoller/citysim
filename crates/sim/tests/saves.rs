//! Old saves: the first format (version 3) still loads, its grid-era
//! buildings merged onto the lots of today's zoning.

mod common;

use citysim_sim::*;
use common::*;

#[test]
fn version_3_saves_load_and_second_row_buildings_are_merged() {
    // A format-3 town with a building in the second row behind a house.
    let mut w = World::new(6);
    // (A world laid out as format-3 towns were: one row per road.)
    w.use_old_reserves();
    build(&mut w, (11, 128), (30, 128), RoadKind::Street).unwrap();
    scenarios::zone(&mut w, (12, 126), (29, 127), Zone::Residential);
    for _ in 0..DAY / 2 {
        w.step();
    }
    // A front cell and the one behind it, both still free.
    let x = (12..30)
        .rev()
        .find(|&x| {
            [c(x, 127), c(x, 126)]
                .iter()
                .all(|&cell| w.grid_view().get(cell).unwrap().occupant == Occupant::Empty)
        })
        .expect("a free front lot");
    let (front, back) = (c(x, 127), c(x, 126));
    let mk = |cell: Cell, w: &mut World| {
        let id = w.buildings.insert(Building {
            zone: Zone::Residential,
            footprint: citysim_sim::Footprint::world(CellRect::single(cell), Facing::PlusY),
            level: 1,
            uses: citysim_sim::Uses::of(&[citysim_sim::UseSlot {
                kind: citysim_sim::Use::Homes,
                capacity: 4,
                occupied: 0,
            }]),
            facing: Facing::PlusY,
            seed: 1,
            created_tick: 0,
            form: citysim_sim::Form::Detached,
            placed: None,
        });
        citysim_sim::growth::place_cells(w, id);
        w.growth.meta.insert(id, Default::default());
        id
    };
    let f = mk(front, &mut w);
    let b = mk(back, &mut w);
    let hh = w.households.insert(Household::without_citizens(b, 2, 3));
    w.buildings[b].slot_mut(citysim_sim::Use::Homes).unwrap().occupied = 2;
    w.versions.buildings += 1;
    w.versions.grid += 1;
    let old = citysim_sim::save::v3::save_as_v3(&w);
    assert_eq!(&old[4..8], &3u32.to_le_bytes());
    let mut loaded = World::load(&old).expect("format-3 save loads");
    assert!(!loaded.buildings.contains_key(b), "second-row building merged");
    let fb = &loaded.buildings[f];
    assert_eq!(fb.footprint.rect(), CellRect::from_corners(back, front));
    assert_eq!((fb.home_capacity(), fb.residents()), (8, 2));
    assert_eq!(loaded.households[hh].home, f);
    assert_eq!(loaded.growth.legacy_lots_merged, 1);
    loaded.check_invariants().unwrap();
    loaded.check_sim_invariants().unwrap();
    // It keeps running, and saves in the new format.
    for _ in 0..HOUR {
        loaded.step();
    }
    loaded.check_sim_invariants().unwrap();
    let new = loaded.save();
    assert_eq!(&new[4..8], &save::FORMAT_VERSION.to_le_bytes());
    assert!(World::load(&new).unwrap() == loaded);
}

#[test]
fn a_real_version_3_save_still_loads() {
    // Written by the first released build (commit b848ce3, format 3): a town of ~1,150
    // residents in the morning rush, cars on the road.
    let bytes = include_bytes!("data/v3_town.citysave");
    let mut w = World::load(bytes).expect("format-3 save loads");
    assert!(w.stats.population > 500, "{}", w.stats.population);
    assert!(!w.vehicles.is_empty());
    w.check_invariants().unwrap();
    w.check_sim_invariants().unwrap();
    let pop = w.stats.population;
    for _ in 0..2 * HOUR {
        w.step();
    }
    w.check_sim_invariants().unwrap();
    assert!(w.stats.population > pop / 2);
    assert!(junction::junction_nodes(&w).count() > 0);
}

/// A load builds the state that is otherwise built lazily (the junctions'
/// remembered inputs, the driving tables, the clearing tables) up front.
/// Road edits and steps after a load go exactly as in the world that was
/// never saved: the first edit rebuilds only the junctions it touches.
#[test]
fn a_loaded_world_edits_and_steps_in_lockstep_with_the_original() {
    let mut a = World::new(21);
    let mut p = scenarios::GridPlayer::hierarchy();
    while a.stats.population < 1_500 && a.time.day < 10 {
        p.act(&mut a);
        a.step();
    }
    let mut b = World::load(&a.save()).unwrap();
    assert!(a == b);
    // A street across the first block and a piece of the trunk removed.
    let edits = [
        Command::Clearing(Box::new(Command::BuildRoad {
            from: c(25, 128),
            to: c(25, 133),
            kind: RoadKind::Street,
        })),
        Command::Bulldoze {
            min: c(34, 128),
            max: c(36, 128),
        },
    ];
    for cmd in edits {
        let (ra, rb) = (a.apply(cmd.clone()), b.apply(cmd));
        assert!(ra.is_ok(), "{ra:?}");
        assert_eq!(ra, rb);
        assert!(a == b, "after an edit: {}", diff(&a, &b));
        for _ in 0..600 {
            a.step();
            b.step();
        }
        assert!(a == b, "after steps: {}", diff(&a, &b));
    }
    assert_eq!(a.save(), b.save());
}

/// A town's own save after a whole-map bulldoze loads, and loads as the
/// same world (#113): the job-seeker queue still holds the ids of the
/// people who left (dropped at night), walkers whose people have gone are
/// still on the pavement (dropped at their next look), and side tables
/// hold empty slots at their end.
#[test]
fn a_bulldozed_towns_own_save_loads_as_it_was() {
    let mut w = World::new(201);
    let mut player = scenarios::GridPlayer::new(&Zone::APART);
    while w.time.tick < 2 * DAY + 9 * HOUR {
        player.act(&mut w);
        w.step();
    }
    assert!(w.citizens.len() > 300, "{} citizens", w.citizens.len());
    w.economy.money += 1_000_000;
    w.apply(Command::Bulldoze {
        min: c(0, 0),
        max: c(255, 255),
    })
    .expect("the whole map bulldozed");
    for _ in 0..10 {
        w.step();
    }
    let stale = w
        .people
        .seekers
        .iter()
        .filter(|&&id| !w.citizens.contains_key(id))
        .count();
    assert!(
        w.people.seekers.len() > 4 * w.citizens.len() + 64 && stale > 0,
        "{} seekers ({stale} gone) for {} citizens",
        w.people.seekers.len(),
        w.citizens.len()
    );
    // People who were walking when their house went are dropped from the
    // pavement a moment later.
    assert!(
        w.walking.walkers.len() > w.citizens.len(),
        "{} walkers",
        w.walking.walkers.len()
    );
    let loaded = World::load(&w.save()).expect("the town's own save loads");
    assert!(loaded == w, "{}", diff(&w, &loaded));
}

/// A town saved before roads took their real width (#35) loads as it was:
/// with no block 18 every road keeps the old reserve, so the same lots, zones
/// and blocks; it steps exactly as the town would have; a road upgraded from
/// then on takes the land its new kind needs, and only that road.
#[test]
fn a_town_saved_before_road_widths_loads_with_its_lots_and_widens_only_what_is_rebuilt() {
    let mut w = World::new(5);
    // The town as an older build laid it out: every road a row of cells wide.
    w.use_old_reserves();
    scenarios::prebuilt(&mut w, |w| {
        let _ = scenarios::european(w);
    });
    while w.time.tick < DAY + 10 * HOUR {
        w.step();
    }
    assert!(w.buildings.len() > 200, "{}", w.buildings.len());
    // What an older build wrote: block 17, no road widths.
    let old = save::save_with_extension(&w, 7, 17);
    let mut l = World::load(&old).expect("loads");
    assert!(l.roads.segments.values().all(|s| s.legacy_reserve));
    assert!(l == w, "{}", diff(&w, &l));
    for _ in 0..2 * HOUR {
        w.step();
        l.step();
    }
    assert!(l == w, "{}", diff(&w, &l));
    // Its own save keeps the old reserves (block 18).
    let again = World::load(&l.save()).expect("its own save loads");
    assert!(again == l, "{}", diff(&l, &again));
    // The straight street with the most homes along it becomes an avenue
    // and takes the land of those within the avenue's reserve.
    let (s, len) = l
        .roads
        .segments
        .iter()
        .filter(|(_, s)| s.kind == RoadKind::Street && s.curve.is_straight() && s.length > 40.0)
        .max_by_key(|(_, s)| l.buildings_in_reserve(&s.curve, RoadKind::Avenue).len())
        .map(|(s, seg)| (s, seg.length))
        .unwrap();
    let others: Vec<SegmentId> = l.roads.segments.keys().filter(|&x| x != s).collect();
    let out = l
        .apply(Command::Clearing(Box::new(Command::SetRoadKind {
            segment: s,
            from_m: 0.0,
            to_m: len,
            kind: RoadKind::Avenue,
        })))
        .expect("the upgrade clears its way");
    assert!(!out.buildings.is_empty(), "the avenue takes the land it needs");
    assert!(!l.roads.segments[s].legacy_reserve);
    assert!(
        others
            .iter()
            .filter_map(|&x| l.roads.segments.get(x))
            .all(|x| x.legacy_reserve),
        "the other roads keep theirs"
    );
    l.check_invariants().unwrap();
}

# Performance: rules and targets

The game must hold its frame rate in a city of 20,000 residents on the owner's machine (GTX 1080). It should also
stay ready for a much larger map. These are the rules that keep it there. The measurements and their tools are in
[`dev-tools.md`](dev-tools.md): the windowless benchmark `CITYSIM_BENCH`, `scripts/perf-check.sh`, and the sim's
`bench` and `planbench` examples.

## Targets (checked by `scripts/perf-check.sh`, release build, 1920x1080, High)

| figure | target |
|---|---|
| a graphics quality switch | <= 50 ms frame |
| any scripted player action (build, zone, bulldoze, signals, overlays, city window, a car selected, 12x, zoom, save / load) | <= 33 ms frame |
| tool work per frame while a plan is pending (`tools_ms` + `sim_cmds_ms` + `tool_draw_ms`) | <= 4 ms at 10,000 and 13,800 residents; <= 8 ms at 20,000 with a 20 x 20 grid |
| the average frame at 20,000 residents | 60 fps |
| the simulation at 12x against 1x | < 2 ms more a frame |

Frame times only mean something on a quiet machine with a real GPU. A software renderer, as on the cloud sandboxes,
can measure CPU times of the game's own systems and the simulation, and the deterministic counts:
`camera_triangles_k`, entities, meshes, draw calls.

## Rules

**Simulation**
- A step's cost must not grow with things that did not change. Known exceptions are listed in
  [`architecture.md`](architecture.md), section 2, item 6, for whoever takes them on:
  - a road edit still visits every node once (`traffic::sync_junctions` resets every junction's queue, cheap per
    node), every car's route (`traffic::sync_network`'s `concerns`) and every walker's legs (`walk::reroute`), each
    well under 1 ms at 77,000 residents; everything else an edit changes is redone where it touched (the walking
    network, kerb spaces and lots, driving tables, zoning's connected land and indices, `blocks::resolve`'s context,
    the service networks: `changes::touched_since` and the change log), checked against a rebuild by
    `World::check_derived` in the undo and fuzz tests; but an edit in a grid of lots redoes every road of that grid
    (one grid can hold hundreds of blocks in a dense city: 0.2-1.4 s on the 8 km yardstick);
  - `parking::ensure` checks every building's lot whenever any building changed (every growth event of a growing
    town); the services' sharing-out (`services::round`, every `ROUND_TICKS`) visits every consumer;
  - `drive::step` visits every node for signals.
- Per-building work is redone only for what changed: growth's look for a free cell (not again until a cell is let
  go), the services' consumer order (the touched buildings re-sorted in), the stats' building sums (by the buildings
  version), which shops face a square (`Derived::plazas`), road access of places (`traffic::resolve_cached`).
- No table the size of the map is filled afresh each tick: a tick's per-lane tables are reset lazily
  (`drive::queues::LaneTable`). In a spread-out city the step is bound by memory, not instructions: compare cycles
  and cache misses as well as instructions (`perf stat -e cycles:u,instructions:u,cache-misses:u`).
- Measure the rush hours, not only the day: `bench` reports 07:00-09:00 and 16:00-18:00 beside the day's average
  (the demo cities stand at 08:00, and a player at top speed sits in the rush).
- The fields (`fields::tick`) cost a fixed slice a tick per 512 m piece that exists (cells) plus one building slot in
  `FIELD_CYCLE_TICKS` (the buildings' sweep) and the cars every 20 ticks: about 9 µs at 20,000 residents and 25 µs
  at 180,000. Land far from the town has no piece and costs nothing; nothing in them walks the whole road network.
- Measure with the scale yardstick (`--example scale`, `docs/dev-tools.md`): it reports a tick, an edit, a preview
  and a load phase by phase at 20,000 to about 77,000 residents (the 2 km map holds no more at today's densities;
  356,000 before the European building forms). One road edit there costs 4-5 ms (apply plus the next step's extra;
  37 ms before the local edits of #94), a load 0.66 s (3.9 s). Compare two
  builds by instructions per step on the same save (`--example step_cost`): wall time on a shared machine swings by
  10 % and more, instruction counts by well under 1 %, and its state hash shows the behaviour stayed the same.
- A change that only makes the step faster leaves the pinned checksum, the scenario CSVs and the saves exactly as
  they were. Sorting by one integer key (`drive::rules::total_order_bits` for floats in `total_cmp`'s order) gives
  the same order as a tuple comparison and costs far less; a stable sort that starts from last tick's order finds
  it nearly done.
- Lazily rebuilt indices (`world.cache`, `walking.net`, the driving tables) are keyed on version counters. Bump the
  counter when you change what they derive from, never rebuild them by hand.
- Previews run on the frame for the junction tool (cached). Other plans are checked on ui's planner thread.

**Interface (ui)**
- Nothing waits on the planner for more than `planner::WAIT` (1 ms) a frame. The last checked plan is shown until
  the next one is ready, dimmed after `STALE_DIM_S` (0.15 s).
- A checked plan's commands go out about `SEND_BUDGET_MS` (3 ms) of estimated applying time a frame, at least one,
  with `SimClock::hold` set so nothing steps between the parts.
- Shared feedback resources are written with `set_if_neq`, so gfx re-draws only what changed.

**Graphics (gfx)** (details in [`graphics.md`](graphics.md))
- Never change a material asset that many meshes use. Bevy re-extracts and re-specialises every mesh using it,
  giving 30-60 ms frames. Per-mesh variation goes through vertex tags, `MeshTag` and the shared `DayParams` buffer.
- No frame rebuilds the whole city:
  - **A quality switch** applies at once; the other levels' pipelines are compiled on hidden warm-up cameras
    after the scene is shown, one level at a time (loading waits only for the level in use). What depends on quality follows `scene::QualityApplied` a few chunks a frame.
  - **What an edit changed** is redone from the simulation's change log, only where it changed
    (`gfx/follow.rs`, `docs/graphics.md`), within one shared `follow::RebuildBudget` of `follow::REBUILD_MS` (3 ms)
    a frame for buildings, roads, yards, trees and land fits together. A newly loaded world is meshed all at once,
    behind the loading card. The road layout, its chunk hashes, the junction furniture, the greens' face walk (16
    roads at a time, `greens::WALK_MS` a frame), the land fits, zones and lots follow only what changed; buildings take
    their frame's chunks one by one while the share lasts (at most 16 new models a frame). A single chunk of
    buildings, trees, yards or roads can still take 3-7 ms on its own in a dense city (measured at 77,000 residents:
    `CITYSIM_BENCH_SCRIPT=edits`).
  - **Chunk re-meshing after a quality switch** (roads, trees, the trees outside the map) shares one
    `scene::QUALITY_REMESH_MS` (2 ms) a frame between them (`gfx/budget.rs`, `SharedRemesh`), at least a chunk each.
  - **The city window's pages** are laid out once at start-up, their figures' glyphs drawn ahead (`city::warm_pages`):
    a page's first opening otherwise took a 10-16 ms frame.
  - **A road edit** refits only the buildings near the 64 m buckets of `RoadEdges` that changed.
  - **A loaded world's buildings** spawn `FILL_PER_FRAME` a frame, nearest the camera first.
  - **The zone land cache** (`land::FitCache`) fills `land::WARM_MS` (1.5 ms) a frame in the background.
- Meshes of buildings, sites and vehicles are GPU-only. Read their triangle counts with `mesh_util::mesh_triangles`.

## Open performance issues

See the issue tracker (label `performance`). At the time of writing:
- one road edit takes a 31-48 ms frame (#32);
- a large grid or district bulldozed is still one long frame (#60);
- the step at midnight only books the day (#29: payday is in the night review; growth, abandonment, the services'
  rounds and the parking sweep keep off it): about as long as an ordinary step at 20,000 and 356,000 residents, up to
  twice one at 100,000-200,000 (the people statistics' gathering, demand and the junctions' daily review of their
  control still fall on it);
- pedestrians cost about 18 % of the step (#54);
- the scale to a million residents is #40.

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

## The frame budget (checked by `scripts/frame-budget.sh`, no graphics card needed)

A frame's cost on the main thread follows the number of entities and meshes Bevy walks every frame (visibility,
visibility ranges, extraction, batching), and the card's memory follows the meshes. Those can be measured on any
machine, software renderer included, so a change is held to them before the owner's card sees it.
`scripts/frame-budget.sh [BASE [HEAD]]` builds both commits (each in a worktree of its own), runs the release game
windowless on the avenue city of 20,000 residents (`hierarchy`, seed 3) on High with the simulation paused, a small
image, 600 frames (a software renderer held to three threads and 256-texel shadow maps), and `scripts/frame-budget.py` prints the table from the benchmark's `budget` section
(`CITYSIM_BENCH` writes it in every report):

| figure, per 1,000 residents | budget | before #86 (7a66954) | `main` before this budget | with it |
|---|---|---|---|---|
| entities | <= 750 | 722 | 2,182 | 498 |
| entities with a mesh | <= 450 | 379 | 1,551 | 263 |
| mesh assets | <= 375 | 110 | 317 | 344 |
| mesh memory (MB) | <= 27.5 | 22.0 | 37.3 | 26.0 |
| main thread a frame (20,000 residents) | the base's x 1.05 + 0.15 ms | 4.2 ms | 7.3 ms | 5.9 ms |

(Measured on an 8-core cloud machine with a software renderer: the counts are exact; the main thread's times are
the medians of 600-frame runs with the renderer limited to three threads and vary by about 10 % from run to run.)
The 27.5 MB and 450 mesh entities per 1,000 residents are the 550 MB and 9,000 of the 20,000 city; the budget's mesh
assets count the merged chunks and every model's middle and distant meshes, which stay loaded.

Held to it, the two changes that grew the frame would both have failed (`scripts/frame-budget.sh BASE HEAD`, this
machine): the European densities (#124, d9b0542 against 9f99e63) on entities (2,186 per 1,000 residents),
entities with a mesh (1,544) and mesh memory (31.4 MB); the town's look (#125, b4bc77f against d9b0542) on those
and on the main thread (11.05 ms against a limit of 9.78).

The script exits 1 when the head is over any of them. The main thread's figure is the average of the frames (its
parts as the benchmark names them: `pre`, `input`, `tools`, `sim_cmds`, `render_set`, `post`) against the base run in
the same session; on a shared machine run it twice. Change a budget here and in `frame-budget.py` together, with the
measurement that justifies it in the commit.

Frame times only mean something on a quiet machine with a real GPU. A software renderer, as on the cloud sandboxes,
can measure CPU times of the game's own systems and the simulation, and the deterministic counts:
`camera_triangles_k`, entities, meshes, draw calls.

## Rules

**Simulation**
- A step's cost must not grow with things that did not change. Known exceptions are listed in
  [`architecture.md`](architecture.md), section 2, item 6, for whoever takes them on:
  - every road edit rebuilds the walking network and the connected-cell sets (`Derived::ensure_zoning`), and
    zoning's `blocks::resolve` still scans every block and building for its context;
  - `parking::ensure` checks every building's lot whenever any building changed (every growth event of a growing
    town);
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
  and a load phase by phase at 20,000 to 183,000 residents (356,000 before the European building forms). Compare two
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
    behind the loading card. Still whole-network on every road edit: the road layout and its chunk hashes, the greens'
    face walk, the junction furniture, the land shapes (`LandShapes::new`); a single chunk (256 m of yards or trees)
    can take longer than the budget on its own.
  - **Chunk re-meshing after a quality switch** (roads, trees, the trees outside the map) shares one
    `scene::QUALITY_REMESH_MS` (2 ms) a frame between them (`gfx/budget.rs`, `SharedRemesh`), at least a chunk each.
  - **The city window's pages** are laid out once at start-up, their figures' glyphs drawn ahead (`city::warm_pages`):
    a page's first opening otherwise took a 10-16 ms frame.
  - **A road edit** refits only the buildings near the 64 m buckets of `RoadEdges` that changed.
  - **A loaded world's buildings** spawn `FILL_PER_FRAME` a frame, nearest the camera first.
  - **The zone land cache** (`land::FitCache`) fills `land::WARM_MS` (1.5 ms) a frame in the background.
  - **The zone overlay** keeps its cells as the city changes (0.5 ms a frame while hidden) and meshes what changed
    `zones::ZONE_MS` (3 ms) a frame, nearest the camera first: its first showing in the 20,000 city gathered and
    meshed every chunk in one frame (70 ms).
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

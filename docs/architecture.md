# CitySim architecture

This document has four parts:
1. How the game is built. This part is kept current: it describes the code as it is.
2. An assessment of the structure as it stood on `main` before the refactor pass (commit `81c8add`).
3. The plan for that pass.
4. What the pass did, and what it left for later.

Parts 2 and 3 are a record: their numbers and paths are those of commit `81c8add`.

## 1. How it is built

### Crates

```text
                      +--------------------------------------------------------------+
                      |  crates/game  (binary `citysim`, Bevy 0.20)                  |
                      |                                                              |
                      |   main.rs  builds the App: SharedPlugin, GfxPlugin, UiPlugin,|
                      |            DevPlugin (features `gfx`, `ui`, both default)    |
                      |                                                              |
                      |   +--------+     shared/     +--------+                      |
                      |   |  gfx/  | <-------------> |  ui/   |   never import       |
                      |   | 3D,    |  resources,     | HUD,   |   each other         |
                      |   | camera |  messages,      | tools, |                      |
                      |   +--------+  coordinates    | input, |                      |
                      |        \         |           | saves  |                      |
                      |         \        |           +--------+                      |
                      |          \       |            /                              |
                      |      dev/ (demo towns, stills, autoshot, control channel)    |
                      +----------------------------|---------------------------------+
                                                   | owns one `World`; sends `Command`s,
                                                   | calls `World::step()`, reads fields
                                                   | and view functions
                      +----------------------------v---------------------------------+
                      |  crates/sim  (`citysim_sim`: no Bevy, deterministic, serde)  |
                      |  World = all state;  apply(Command) / preview(cmd) / step()  |
                      +--------------------------------------------------------------+
```

- **`crates/sim`** holds all state and all rules. It is pure Rust with serde and postcard, and has no Bevy dependency.
  - The only randomness is `world.rng`.
  - No hash-map iteration order ever reaches the state.
  - Float maths that feeds the state goes through `libm`.
  - Determinism is pinned by `long_scripted_run_has_a_pinned_checksum`: a hash of the save bytes after a day of a scripted city.
- **`crates/game`** is the Bevy front end. It is one binary with four parts:
  - **`shared`**: the contract.
  - **`gfx`**: drawing and the camera.
  - **`ui`**: interface, tools, input and save/load.
  - **`dev`**: demo towns, windowless stills, autoshot, the scripted control channel.
  - Features `gfx` and `ui` let either half be built alone. The ownership check is clippy on each.

### The simulation crate

The modules, grouped by job. A module that grew past one concern is a directory whose `mod.rs` holds its types
and entry points; its submodules hold one job each, and the old public paths still work through re-exports.

| group | modules | job |
|---|---|---|
| state | `world`, `idmap`, `side`, `rng`, `time`, `derived` | `World`, its entry points (`apply`, `preview`, `step`, the post-edit sequence `after_edit`, `command_scratch`) and invariant checks; generational id maps that save their free lists, side tables, the RNG, the clock, lazily rebuilt indices (`world.cache`, not saved) |
| commands and roads | `command/` (`plan`, `execute`), `build/` (`clear`, `remove`, `distance`), `roads`, `curve`, `geom`, `grid`, `restore`, `undo` | the `Command` / `CommandError` / `Preview` API, its validation and execution, road planning, buildings in a road's way, removal; the road graph and Bézier pieces; putting buildings back, exact undo of an action (`EditRecord`, `Command::Undo`) |
| land | `zoning/` (`strip`, `query`, `frontage`, `shape`, `check`), `blocks/` (`straight`, `strip`, `grids`, `index`, `polys`, `resolve`, `shape`), `faces/` (`perimeter`), `lots`, `growth`, `buildings`, `fields/` (`sources`), `land` | lattices of zone cells along road sides, their regeneration after road edits, one grid per enclosed block; lots (the one place that reads and writes which cells a building holds); buildings and their uses; growth deciding when and what to build; air, noise and ground pollution and land value on a 16 m grid in 512 m pieces, and what they do (`land::desirability`, the one place growth asks) |
| services | `services/` (`catalogue`, `place`, `network`, `effects`, `civic`, `cover`, `incidents`, `fleet`, `waste`, `education`) | buildings the player places, the one model of providers and consumers, what going without does; fire, police and health: stations' reach, calls, service vehicles; refuse rounds and tips |
| public transport | `transit/` (`lines`, `route`, `bus`, `ride`, `choose`, `table`, `undo`, `view`) | stops, lines and their plans, line vehicles, riders, the ride on offer, derived tables, undo of line commands, read functions |
| people | `citizens`, `households/` (`members`, `leaving`, `arrivals`, `legacy`), `life/` (`money`, `jobs`, `night`, `homes`, `happiness`), `day/` (`schedule`, `estimate`, `choose`: where to go, how to travel, when an off-map trip arrives; `decide`, `trip`, `arrive`), `errands`, `people`, `demand`, `economy`, `stats` | residents and households, life events, each citizen's day and trips, goods trucks, bookkeeping, RCI demand, money |
| movement | `traffic/` (`share`, `routing`, `sync`, `depart`, `loads`, `debug`), `drive/` (`queues`, `fronts`, `entry`, `boxes`, `motion`, `waits`; `tables`, `rules`, `signals`, `lanes`), `junction/` (`geometry`, `control`, `signal`, `pocket`, `view`, `shape`), `roundabout/` (`size`, `geometry`, `fit`, `rules`), `path`, `walk/` (`net`, `poly`, `walkers`, `crossings`) | trips and vehicles, per-tick car movement, junction geometry, control and signals, rings, A* routing, people on foot |
| views | `inspect/` (`city`, `citizen`, `place`, `vehicle`, `lane_path`), `junction::junction_view`, `drive::vehicle_pose`, `drive::body_pose`, `walk::walker_of`, `demand::jobs_view`, `economy::budget_now` | read-only answers for the interface (`inspect::city` also gathers the city statistics each step) |
| persistence | `save/` (`mod`: format and extension blocks; `v3`, `v4`: frozen layouts of formats 3 and 4; `frozen`: their grid-era types) | the save format |
| tooling in the library | `scenarios/` (`rings`), `capacity`, `balance/` (one file per topic, constants addressed as `balance::NAME`) | scripted players and towns for tests, examples and the game's demos; the junction bench; every tunable number |

Private modules (reached through the crate's re-exports only): `buildings`, `errands`, `grid`, `idmap`, `path`,
`restore`, `rng`, `roads`, `side`, `stats`, `time`, `world`, and `blocks`, `build`, `day`. Tests that need crate
access are in `src/tests/`; integration tests in `crates/sim/tests/` by topic (the pinned checksum in
`determinism.rs`).

#### A step

`World::step()` (`world.rs`) runs the phases below in this order. The order is the model: moving a phase moves the pinned checksum.

```text
 0  roads edited directly since the last step?  -> blocks::sync, growth::remove_buildings
 1  time.advance()                                   (new day? hour?); services::ensure_cover (stations' and
                            schools' reach, the schools' land-value grid)
 2  demand::tick            every 20 ticks
 3  growth::tick            abandonment (hourly at half past); every 10 ticks, off by 5, spawn / upgrade (RNG)
 4  economy::end_of_day     only on a new day: stats, the day's budget, fiscal state (RNG); payday is in
                            each household's night review (phase 6), the step at midnight only books (#29)
 5  economy::hourly         a 24th of yesterday's net each hour
    services::tick          every ROUND_TICKS, half a round off the hour: service networks up to date, supply
                            shared out (nearest first)
    services::civic_tick    every INCIDENT_CHECK_TICKS: calls drawn, deadlines, runs (work done, legs off the
                            map), waiting calls sent, beds; refuse: rounds sent (WASTE_CHECK_TICKS), lorries
                            on (every check), the hour's grid and fires
    parking::ensure         kerb spaces for these roads, lot spaces of changed buildings, occupancy
 6  households::tick        indices, legacy adoption, life::night (with each member's school review),
                            job matching (education asked), arrivals,
                            day::tick (each citizen's next step), inspect::gather (city stats)
 7  errands::tick           goods deliveries, every 10 ticks
 8  walk::prepare           walking network up to date, crossing states gathered
 9  traffic::tick           sync with the road graph, drive::step (cars move), re-plans,
                            departures, segment loads, trips that ended
    transit::tick           line vehicles leave the depot, running costs, the day's figures (vehicles at stops
                            are handled at the end of drive::step: transit::arrived)
10  walk::tick              walkers move, cross, arrive
    day::parking_tick       cars looked after (a sixteenth of the households every CAR_SWEEP_TICKS / 16, never on
                            the hour), drivers who turned back look for a space
    fields::tick            air, noise, ground, land value: a slice of the cells and of the buildings,
                            the cars every 20 ticks, a new cycle every FIELD_CYCLE_TICKS
11  stats::update           HUD figures
```

`drive::step` (phase 9) is itself a sequence of phases, one module each:

```text
 0  lost cars leave; lane changes every other tick      lanes
 1  who is where: lanes front first, boxes, rears       queues
 2  the front car of each lane near its stop line       fronts
 3  signals advance (fronts, people waiting)            fronts, signals
 4  entry: who may enter which box (rings: give way)    entry
 5  cars in boxes move and hand off to their out-lane   boxes
 6  ghosts: cars easing out of a lane, zip-merge gaps   motion
 7  cars on lanes: target speed, advance, enter, arrive motion
 8  waits: re-plan, give up, box deadlocks              waits
```

#### A command

`apply(cmd)` runs in this order:
1. `command::plan(&World, &cmd)` validates the command. It changes nothing.
2. `command::execute` mutates the world and bumps `versions.roads` / `grid` / `buildings`.
3. The post-edit sequence:
   - `blocks::sync`, which regenerates the zone blocks of changed roads; buildings now under a road go.
   - `traffic::sync_network`, which re-anchors cars on split or removed segments and re-plans their routes.
   - `households::trip_ended` for the trips that could not go on.
   - `stats::update`.

`preview(cmd)` is `plan` followed by `Plan::preview`. It neither clones the world nor runs a dry run. That is why "`preview` is Ok exactly when `apply` is Ok" holds by construction: both run the same `plan`.

The other derived state follows lazily, keyed on the version counters:

| derived state | key | rebuilt by |
|---|---|---|
| zone blocks (`zoning.roads_version`) | `versions.roads` | `blocks::sync` (after every command, and at the start of a step) |
| road index, cell sets, places, access fields (`world.cache`) | versions and lengths | `Derived::ensure_*` at use |
| junction states (`traffic.junction_states`), per-node inputs (`cache.junction_inputs`) | `versions.roads`, per node | `traffic::sync_junctions`: only nodes whose inputs changed, every ring |
| driving tables: setbacks, pockets, route delays, heuristic bound | junction and control versions | `drive::ensure_tables`: the slots of roads and junctions the edits touched |
| walking network (`walking.net`) | `versions.roads`, the cells of squares | `walk::ensure_net`: the parts of the roads and junctions the edits touched (the rest keep their slots; everything when there are squares), then the walkers near what changed (`Walking::redo`) re-routed |
| kerb spaces, lot spaces, occupancy (`world.parking`) | roads and buildings versions | `parking::ensure`: the streets and junctions touched, the lots near them, the cars on spaces that went |
| service networks (`services.net`) | roads and buildings versions | `services::network::ensure` (at each sharing-out): links near changed roads and buildings, distances, the consumers whose key moved |

What an edit touched is said twice, both kept in `world.cache` and never saved: the change log
(`World::changes_since`, boxes by kind, for renderers and the service networks; a note joins a recent one of its kind
when both fit in 128 m) and the touch log (`changes::touched_since`, the segments and nodes of each road edit,
filled when `traffic::sync_network` takes the edit's `RoadChange`). A reader that cannot be told (a load, a scratch
copy for commands, a reader too far behind) makes its structure afresh. `World::check_derived` (tests) compares
every structure kept this way with one made afresh.

#### Saves

```text
"CSIM" | format version u32 LE (7) | postcard(World)            fields marked #[serde(skip)] are absent
                                   | postcard((24, ExtensionV24)) optional; older readers ignore trailing bytes

ExtensionV13 { v12: ExtensionV12 { v11: ExtensionV11 { v10: ExtensionV10 { v9: .. { v1: ExtensionV1 { .. } .. }, walk_redo }, forms, houses .. }, kinds, squares }, parking }
ExtensionV14 { v13: ExtensionV13 { .. }, classes, walk_lanes, walk_boxed }
ExtensionV16 { v14: ExtensionV14 { .. }, services, service lines }   (15 is not written)
ExtensionV17 { v16: ExtensionV16 { .. }, fields, happiness (surroundings, health), statistics' extra parts }
ExtensionV18 { v17: ExtensionV17 { .. }, face_lattices, band_links }
ExtensionV19 { v18: ExtensionV18 { .. }, roads that keep the old reserve }
ExtensionV20 { v19: ExtensionV19 { .. }, transit, rides, transit budget lines }
ExtensionV21 { v20: ExtensionV20 { .. }, civic (fire, police, health), civic budget lines }
ExtensionV22 { v21: ExtensionV21 { .. }, waste (refuse) }
ExtensionV23 { v22: ExtensionV22 { .. }, map_cells }   (written for larger maps only before block 24)
ExtensionV24 { v23: ExtensionV23 { .. }, schools (pupils, the school days) }
  block 1 budgets, unreachable_since      block 6 walkers, crossing timers, walk stats
  block 2 junction minor-road counters    block 7 roundabouts and their upkeep
  block 3 traffic losses, trip times      block 8 buildings of several uses, each job's use
  block 4 strips of curved roads          block 9 the town centre, trips by mode
  block 5 per-day traffic losses, advanced_today   block 10 where roads changed since the walkers found their way
  block 11 building forms, the houses zone             block 12 narrow and pedestrian streets, squares
  block 13 household cars, where they stand, car trips   block 14 vehicle classes, the zebras' cars
  block 16 city services: placed buildings, supply, towers, the day's bill, service budget lines
  block 17 the fields (air, noise, ground, land value), residents' surroundings and health
  block 18 which lattices are block grids and how their bands join
  block 19 the roads laid out under the reserve of saves from before road widths
  block 20 public transport: stops, lines, line vehicles, riders, the rides' journeys, transit budget lines
  block 21 fire, police and health: calls, runs, patients, damage, ruins, crime, stations' records
  block 22 refuse: streets emptied, rounds, landfills, bunkers, the overdue grid
  block 23 the map's size (larger maps only)
  block 24 schools: pupils (school, level, days attended), today's and yesterday's school days
```

#### The map's size

`World::map` (`MapSize`, 256 to 1,536 cells a side) is set when a world is made (`World::new_on`) or loaded, and
copied to where structures need it without the world (`World::set_map`: `RoadNetwork::map`, `Fields::map`,
`Derived::map`; none is saved). What changed shape for it, once:
- whole-map arrays became sized by the world's map (`Derived`'s access tiles, the walking network's and the kerb
  index's 32 m buckets, `grid::GridView`, the fields' and the connected land's pieces): the same counts as before on
  the standard map, so their clamping at the edges is unchanged;
- the road cell index keeps only the cells that hold a road (a road edit moves only the changed segments);
- `blocks::index`'s tiles and mask, and `spatial`'s indices, keep only the tiles with something in them (the
  spatial indices clamp at the largest map: every query there is followed by an exact test);
- the highway stub enters at the middle of the west edge; the scripted towns laid out by cells follow it
  (`scenarios::layout_offset`), those drawn with curves stay on the standard map.

- **Versions 3 and 4** decode into frozen copies of their own types (`save::v3`, `save::v4`, sharing the frozen grid types of `save::frozen`, which on `main` was misnamed `save::v5`) and are upgraded. Households get generated citizens.
- **Version 5** is refused.
- **Version 6** decodes as the current body; its zoning is made again.
- **Version 7** is current.
- **The load rule:** for every world W the game can reach, `load(save(W))` is W, and the two stay one world when both
  are stepped (`docs/simulation.md`, "Saves"; held by `tests/load_rule.rs`). A load re-derives only what is a pure
  function of the saved state; what a running world builds up step by step is saved. An older save is fitted to
  today's rules on load, and `World::load_with_report` says what was done (the game shows it in a toast).
- **Compatibility rule:** a field added to the state goes into a new extension block, never into the body. That keeps saves loadable both ways.
- **`World::load` checks what it trusts** (`save/check.rs`: references, sizes, ranges and numbers before anything is built
  from them, the world's own invariants once it is made) and returns a typed `LoadError` instead of panicking
  (`tests/damaged_saves.rs` damages valid saves of every format and block and loads them). It must never refuse a
  state the simulation reaches: queues the simulation cleans lazily (job seekers, re-plans, restocks, the night's
  households, walkers whose people have gone, routes a road edit broke) hold ids that have gone since, so their bounds
  are by slots, not by who is left (`tests/fuzz.rs::fuzz_a_busy_city_with_reloads` bulldozes a busy city whole and
  reloads it, in the ordinary suite).

### The game crate

#### A frame

```text
First        shared::fixed_rate            fixed rate = TICKS_PER_SECOND x fixed_per_tick(speed)
FixedUpdate  SimStep: shared::step_sim     World::step() x steps_per_tick (none while paused or held)
             gfx: sample_vehicles, then sample_people (a pose sample after each update that moved the sim)
Update       GameSet::Input   ui: pointer over UI, keys; dev scripts inject input
             GameSet::Hover   shared: HoveredCell / HoveredPoint from the WorldCamera ray
             GameSet::Tools   ui: tool state machine -> planner thread -> SimCommand; gfx: camera control
             GameSet::Sim     shared: apply_commands (World::apply), LastCommand, CommandTime
             GameSet::Render  gfx: re-mesh what changed (keyed on SimWorld::key(versions.*)), place cars
                              and figures (DrawnSet), routes, guides; ui: HUD, panels, RouteView
PostUpdate   ui: leader line placed with this frame's camera; Bevy UI layout, transforms, rendering
```

#### `shared/`, the contract between gfx and ui

Details, and the table of who writes and reads each item: `docs/game-contract.md` and `shared/mod.rs`.

These are resources and messages, each with one writer:
- **The sim driver.** `SimWorld` (the world, plus a `generation` that changes when the world is replaced), `SimClock`, `SimCommand` → `LastCommand`, `CommandTime`.
- **Hover.** `HoveredCell` / `HoveredPoint`, which shared computes. `PointerOverUi`, `CameraInputBlocked` and `ScriptPointer` come from ui and dev.
- **Tool feedback, written by ui and drawn by gfx.** `ActiveTool`, `ToolModes`, `RoadChoice`, `SnapFeedback`, `CurveToolView`, `ToolPreview`, `WorldHighlight`.
- **Selection.** `RouteView` from ui. `DrawnPoses` from gfx: where the selected and followed things are drawn this frame.
- **Camera.** `WorldCamera` (gfx), `CameraPose` / `CameraOverride` (dev), `CameraFollow` and `CameraGoTo` (ui).
- **Settings.** `OverlayMode`, `GraphicsQuality`, `DisplaySettings`, `PerfProbe`, `SceneReady`.
- **Coordinates.** `sim_to_world`, `world_to_sim`, `cell_center`, `world_to_cell`.

#### gfx

- **Plugins.** `GfxPlugin` is about 27 sub-plugins, one per thing drawn. Each module keeps its own caches keyed on `SimWorld::key(world.versions.*)` and rebuilds only what changed:
  - roads in 128 m chunks;
  - land fitting through `land::RoadEdges` and `FitCache`;
  - zones, lots, yards, greens and trees in chunks;
  - buildings refit only near changed 64 m buckets.
- **Spreading work over frames.** Large work is spread by per-frame budgets (`QUALITY_REMESH_MS`, `FILL_PER_FRAME`, the fit warm-up).
- **Models.** They are generated in code (`building_*`, `vehicle_gen`, `lorry_gen`, `person_gen`) in three levels of detail, all drawn with one shared vertex-coloured `CityMaterial`.
- **Moving things.** Cars and people on foot are sampled after every fixed update and drawn at one continuous moment one update behind (`vehicles::DrawClock`).

#### ui

- **Tools.** The tools are a state machine in `tools.rs`:
  1. Input becomes a pending shape (`shapes`: drafts, grids, stretches) snapped by `fsnap`.
  2. That becomes a plan of `Op`s (`plan`), checked on a scratch copy of the world on a worker thread (`planner`).
  3. Each frame waits at most 1 ms for the check.
  4. A click sends the plan's commands a few milliseconds a frame, with `SimClock::hold` set.
- **Undo.** Each action's `EditRecord` (taken from the planner's world before and after it); Ctrl+Z sends `Command::Undo`.
- **HUD.** The HUD (`bar`, `top`, `tray`, `city`, `panel`, `menu`, `settings`) is built from `theme` and `widgets` and drawn with `plate` materials.

#### dev

- **Tooling.** `dev/` holds scripted demo towns (cached as saves, keyed on a hash of the sim's sources from `build.rs`), windowless stills, autoshot, and a file control channel for `scripts/play.py`.
- **Tooling inside the halves.** The benchmark and its scripts, the video recorder, the model sheet and the graphics dev aids drive gfx internals and live in `gfx/dev/`; the UI captures and the follow demo drive ui internals and live in `ui/dev/`. Nothing there runs unless its environment variable is set (`docs/dev-tools.md`).

### Where the determinism rules bite

Everything that reaches the state in a step or a command must be the same on every machine and every run:
- iteration order over `IdMap`s (slot order);
- the order of RNG draws, including draws inside filters;
- the float expression order: the same arithmetic, `libm` for transcendental functions;
- the order of the phases above.

The save bytes are part of the pinned checksum, so field order in serialised types matters too. Caches (`world.cache`, `walking.net`) are rebuilt from the state, never saved. Two worlds that compare equal after a load step in lockstep (`busy_city_save_load_lockstep`). The game may use any order it likes for drawing.

## 2. What is wrong with it (assessment of `main`, ranked by what it costs the next person)

1. **The documentation is shaped by history, not by subject.**
   - `CLAUDE.md` has grown to 470 dense lines and is loaded into every agent's context. It mixes build commands, contracts, dev flags, Bevy traps and per-round notes.
   - `docs/r4-sim-contract.md` (1068 lines) is a changelog by date and round ("r5-zoning", "r7-walk"). To learn how roundabouts work you read four sections in three places.
   - Module docs carry stale history. Some of it is false:
     - `save/mod.rs` says the body "keeps exactly the version-3 layout".
     - `lib.rs` describes "People (round 3)".
     - `traffic.rs` describes single-file lanes and a constant that no longer exists.
     - `citizens.rs` says pedestrians are still to come.
   - The cost: every newcomer reads hundreds of lines to find one fact, and some of what they read is wrong.

2. **Modules past what one mind holds.**
   - Sizes:

     | crate | modules |
     |---|---|
     | sim | `walk` 2138, `drive` 1954, `junction` 1911, `blocks` 1601, `traffic` 1454, `day` 1364, `roundabout` 1322, `zoning` 1288, `command` 1104, `build` 1054 |
     | ui | `tools` 2680, `tray` 1956, `panel` 1945, `shots` 1770, `perf` 1734, `city` 1687 |
     | gfx | `road_geom` 1564, `bench` 1563 |

   - Each of these mixes four to seven concerns. Examples:
     - `drive.rs` holds routing tables, entry rules, box motion, lane motion, lane changes and signals.
     - `walk.rs` holds the network build, its own A*, walker motion and crossing rules.
     - `tools.rs` holds tool options, pending shapes, planning and sending, junction clicks, picking and publishing.
   - `drive::step` is one function of about 1,100 lines.

3. **Road-edit propagation is kept in step by hand in many places.**
   - The post-edit sequence (`blocks::sync`, `remove_buildings`, `sync_network`, the `trip_ended` drain, `stats::update`) is written out three times in `world.rs`.
   - The `trip_ended` drain appears a fourth time in `traffic.rs` and a fifth in `roundabout.rs`.
   - Junction inputs are refreshed or invalidated from six modules.
   - In gfx there is no one place that knows what a road edit touches. Sixteen modules each key on `versions.*` in their own `Local`.
   - Each gfx module handles "a new world arrived" its own way.
   - There are four separate per-frame budget mechanisms.

4. **Layering leaks.**
   - `ui/plan.rs::scratch` builds a partial `World` field by field: "the parts commands read". If the sim adds a field that commands read, the copy silently breaks the guarantee that a preview equals the result.
   - `ui/route.rs` re-implements the sim's lane and movement choice from `traffic.junction_states`.
   - `traffic.trips` is read directly in eight places of ui, gfx and dev.
   - About 3,100 lines of dev tooling live inside gfx:
     - the benchmark's timer is a parameter of four drawing systems;
     - tree placement asks the model sheet, which reads an environment variable for every tree;
     - gfx imports `crate::dev`.
   - Other dev tooling lives in the ui plugin's module list: UI shots and the follow demo.

5. **Duplicated logic.** These are the copies whose divergence would be a bug:
   - Choosing where to go:
     - home samplers: five;
     - venue and shop samplers: three in `day`, two in `errands`;
     - a car trip's mode: decided in three styles.
   - Off-screen arrival time is computed four ways in `day.rs`, one of them halved. That is a rule question, not a refactor.
   - Within `drive::step` itself, these blocks are written twice:
     - recording a denial;
     - the box-exit hand-off;
     - the "committed" test.
   - gfx:
     - sampling and interpolation of cars versus people (`lerp_angle`, the teleport reset, the new-world reset, publishing drawn poses);
     - the same chunk diff-and-remesh loop in five modules.
   - ui: `tone_color` three times, `mood_color` twice, `dist` three times, two different `day_label`s.

6. **Costs that grow with the city where they need not.** These matter for a map many times larger and a million residents:
   - **Every tick:**
     - `stats::update` walks every segment (its sums over the buildings are kept by the buildings version);
     - `traffic::update_loads` walks every segment twice;
     - `tick_signals` walks every node;
     - (`drive`'s per-lane tables are sized to every segment slot but kept from tick to tick and reset lazily,
       `drive::queues::LaneTable`: filling them afresh each tick cost a quarter of the rush-hour step at 20,000).
   - **Every road edit:**
     - every car is queued for a re-plan;
     - the walking network is rebuilt;
     - every walker is re-routed;
     - every ring re-fits against every segment.
   - **Every preview:** previews scan every node, segment and building, because `plan` takes `&World` and cannot use the lazy indices. The 1-metre spacing check rebuilds a curve's arc table for every metre.
   - **Every load:** `RoadNetwork::validate` is O(segments × nodes + nodes²); `derive_faces` is O(segments × blocks).
   - **Zoning lookups** (`cell_at`, `building_at`, `find_strip`) loop over every lattice.
   - **The map is a constant.** `MAP_CELLS`, the highway stub at a fixed cell and trees iterating `MAP_CELLS / CHUNK` are assumed everywhere.
   - **No level-of-detail seam for citizens.** Every citizen is stepped by `day::tick` (a tenth of the slots per tick) the same way.

7. **The public API grew by accretion.**
   - The sim exports 35 public modules and about 1,180 `pub` items, and re-exports about 110 names.
   - Modules that nothing outside reaches by path are still `pub`: `derived`, `idmap`, `grid`, `rng`, `time`, `restore`, `stats`, `world`.
   - Some `pub` functions are used nowhere: `geom::on_segment_interior`, `geom::chebyshev`, `curve::total_turn`, `roads::ensure_node`, `GridPlayer::waiting_for_money_ticks`, …
   - The junction bench (`capacity`) and the scripted players (`scenarios`) sit in the library API beside the rules.

8. **Rules not readable as rules.**
   - 27 constants in `balance.rs` are referenced nowhere. Four of them are documented as live rules (`JUNCTION_CLEARANCE_S`, `YELLOW_GO_SPEED`, `EXIT_MOVING_SPEED`, `DELAY_HOPELESS_FACTOR`).
   - `balance.rs` carries a running changelog ("Round 3: no longer used").
   - Meaningful numbers sit at their point of use: the congestion threshold `0.8` in `stats.rs` and `traffic.rs` (the game has its own `CONGESTION_JAM`), lane offsets in `roads.rs`, ring sizes, happiness coefficients.

9. **History in the names.**
   - `tests/round2.rs` holds the pinned checksum.
   - `save/v5.rs` holds the round-1 to round-3 grid types that v3 and v4 decode through; version 5 itself never loads.
   - Test names: `round1_saves_…`, `round2_saves_…`.
   - `shared.rs` sections are headed "Round 2/4/5/7".
   - Contract sections are named by round and date.
   - `legacy_*` handles round-1 saves on every tick.

10. **Tests.**
    - Helpers are duplicated across files: `town()` byte-identical in three files, `road()` / `zone()` in five, `c()` in three.
    - A simulation test compiles game source (`tests/walking.rs` does `include!("../../game/src/dev/rings.rs")`). So does an example.
    - Determinism and save/load lockstep are each tested in four places.
    - File names are history (`round2`, `sim`, `regressions`).
    - Slow tests are well marked, in the `quick` tier of `.config/nextest.toml`.

11. **Examples that are really probes.** Of 31 examples, about 15 are one-off investigations of past rounds (`dfsplit`, `follow`, `sigcity`, `happy`, `midnight`, `walkspots`, …). Several duplicate others (`traffic_video` and `topdown video`, `sigtrace` and `pocketdiag`). They compile against the API and make every API change cost more.

12. **Errors by string.**
    - `LoadError::Corrupt(String)` and the invariant checkers return text.
    - ui decides layout by matching row labels ("Length", "Price") and colours (`context.rs::tag_of`).
    - Undo keeps an error's text and trims its full stop.

13. **Panics that real input can reach** (see the bug list in the refactor report):
    - a strip with fewer than two frames from a damaged save;
    - a non-finite quad in `BulldozeArea`.

The good parts are worth stating, because the plan keeps them:
- One deterministic sim behind a narrow mutation API.
- A pinned checksum that catches every rule change.
- A save format that has stayed backward and forward compatible through seven versions.
- A clear gfx/ui split with an explicit contract.
- Lazy derived state keyed on version counters.
- Real-input test scripts and windowless renders.
- A test suite with a quick tier.

## 3. The refactor plan

Behaviour does not change: the pinned checksum, the headless CSVs, the save bytes, the bench counts and the step time are checked after every stage against recordings on `main`. The stages are a chain of branches, each green and mergeable alone.

1. **`refactor-1-sim`**: the simulation's structure.
   - This document.
   - Dead code and dead constants out.
   - One post-edit sequence (`World::after_edit`) and one trip-ended drain.
   - The largest modules split into directories along their seams (`walk`, `drive`, `junction`, `traffic`, `day`, `command`, `build`, …), each with a small `pub` surface and the old paths kept by re-export.
   - Test modules inside `src/` grouped.
   - Integration tests organised by topic, with shared helpers in `tests/common`. The pinned checksum moves to `tests/determinism.rs`.
   - The rings layout used by a sim test moves out of the game's source into `scenarios`.
   - One-off example probes removed; the remaining examples documented as tools.
   - History out of names (`save/v5.rs` → `save/frozen.rs`).
2. **`refactor-2-game-contract`**: the contract between the game's parts.
   - `shared.rs` becomes `shared/`, by concern. Each item says who writes it and who reads it. Unread fields go.
   - The sim gains the view and helper functions the game was re-implementing. The first is `World::command_scratch` for the planner's scratch copy.
   - Dev tooling inside gfx and ui moves into `gfx/dev/` and `ui/dev/`.
   - Environment flags are read once.
3. **`refactor-3-ui`**: `tools`, `tray`, `panel` and `city` split along their seams, and the duplicated helpers merged.
4. **`refactor-4-gfx`**:
   - `road_geom` and `land` split.
   - One shared module for sampling and interpolating what moves.
   - One per-frame budget helper.
5. **`refactor-5-docs`**:
   - `CLAUDE.md` rewritten as a short entry point.
   - Reference material moved to `docs/` by area: simulation contract by subject, graphics, interface, dev tools and flags, performance rules. Every statement is checked against the code.
   - A stricter clippy set where it finds real problems.

### Left alone, and why

- **Algorithms and rule unifications that change results.**
  - These include one sampler for every destination search, one off-screen arrival formula, and merging the ring and non-ring entry branches of `drive::step`.
  - Each moves the checksum, so each is a rule change for a rules round.
  - Recommendations are in the report.
- **Spatial indices for previews and zoning lookups.** They are the right next step for a bigger map. They must reproduce today's tie-breaks (lowest slot, first found) exactly, and are best done with a perf goal and the checksum as the judge, not inside a pure refactor.
- **The cost of every road edit:** re-planning every car, rebuilding the walking network, re-routing walkers. This is the same kind of change: the structure now has one place for it (`World::after_edit`, `walk::ensure_net`), but making it incremental changes RNG order and results.
- **gfx's per-module caches.** Turning them into one dependency graph or chunk framework would change mesh order and therefore pixels. Shared helpers come first; one graph is a follow-up with picture comparisons.
- **The model generators** (`building_*`, `vehicle_gen`, `lorry_gen`, `person_gen`). They are large but one-concern, and their random draw order is the look.

### Where the project is going, and what the structure must allow

| direction | what the structure needs |
|---|---|
| Mixed-use zoning in a Western European look | done in the first part: a `Building` holds several uses (`Uses`), the rules ask what it has; the land code has a lot API (`lots`), so zoning and blocks no longer reach into growth |
| A map many times larger, up to a million residents | per-tick and per-edit costs independent of city size (section 2, item 6); citizens stepped at more than one level of detail, so `day` needs one place that decides who is simulated in detail; spatial indices; gfx streaming by chunk |
| Buildings placed by hand, with coverage and budgets | a `Command` per placement (the command / plan / execute split is ready); coverage as derived state keyed on versions, like `derived`; budgets as lines in `economy::Budget` |
| Land value and pollution as fields | a field type over cells, rebuilt lazily like `derived`, saved in an extension block if it carries history |
| Public transport lines | trips that change mode: a trip has one mode, chosen in one place (`day::mode`), where a transit mode would go |
| Unique buildings | a building kind outside zoning growth; the restore and clearing rules already treat buildings by record |

## 4. What the pass did (branches `refactor-1-sim` … `refactor-5-docs`)

Behaviour did not change. After every stage these were compared with recordings on `main`:
- the pinned checksum;
- the headless CSVs: three seeds each of the avenue city, the streets city and the organic town, byte-identical
  except the wall-clock step-time column;
- the save bytes, both ways;
- the demo worlds;
- the bench counts;
- the step time;
- windowless stills and every UI capture, which differ only where two runs of `main` differ: moving traffic, cloud
  shadows, clocks.

1. **Simulation.**
   - One post-edit sequence: `World::after_edit` and `day::end_trips`.
   - The large modules are directories, as in section 1.
   - `balance` has one file per topic.
   - Dead code is gone: 24 constants, about a dozen functions, values thrown away. 12 internal modules are private.
   - Tests are organised by topic, with shared helpers.
   - The rings demo town moved into `scenarios`.
   - 17 one-off examples are removed.
   - History is gone from names and comments.
2. **Game contract.**
   - `shared/` is organised by concern, with the writer/reader table. Unread fields are gone.
   - `World::command_scratch` replaces two hand-kept copies.
   - The lane route tracer is a simulation view (`inspect::vehicle_path`, `planned_path`).
   - Dev tooling lives in `gfx/dev/` and `ui/dev/`.
   - The model sheet's environment flag is read once.
3. **Interface.**
   - `tools`, `tray`, `panel`, `city`, `perf`, `context` and `people` are split along their seams.
   - Tone and mood colours are once, in `theme`; one `dist`, one eased share.
4. **Graphics.**
   - `road_geom` and `land` are split.
   - `motion.rs` holds what cars and people share; `budget.rs` is the one per-frame budget.
   - The tests are in files of their own.
5. **Documents.**
   - `CLAUDE.md` is a short entry point.
   - The reference material is in `docs/` by area; the old contract organised by round is replaced by
     `docs/simulation.md`.

Still as described in section 2, for later rounds (`drive::step` has since been split into phases):
- (Since done: road edits redo the walking network, parking, driving tables, zoning indices and service networks
  only where they touched, #94; see `docs/performance.md`.)
- Previews scan only what is near (spatial indices since the scale work).
- (Since done: one destination sampler, one mode choice and one off-map arrival rule in `day/choose.rs`, #75.)
- gfx's per-module caches have no single dependency graph.
- `LoadError::Corrupt(String)` and undo trimming an error's text (the interface's own decisions by label, colour
  and message are typed since: `readout::Role`, `Tone`, `people::LinkKind`, `LoadFailure`).

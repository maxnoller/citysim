# Development tools and flags

The reference for CitySim's development tooling: environment variables the game reads, the scripts in `scripts/`
and the simulation's examples. Times are measured on the owner's 12-core desktop unless they say otherwise.

Set variables before the game starts. A flag that switches something on is off when unset, empty or `0`. Sizes are
`WxH` in pixels. A camera pose is `x,z,yaw,pitch,dist`: focus in sim metres, angles in radians, distance in metres.

**Settings in development runs.** A windowless or scripted run (stills, the benchmark, the recorder, autoshot, the
control channel, UI shots and the UI tour, the follow demos, the camera tour, the tool demos, `CITYSIM_FRAME_STEP`;
the list is `dev::SCRIPTED_FLAGS`) starts from the default settings and never writes the player's `settings.cfg`.
With `CITYSIM_CONFIG_DIR` it reads and writes that folder instead (`scripts/perf-check.sh` gives each run its own).
The `CITYSIM_GFX_QUALITY`, `CITYSIM_UI_SCALE` and `CITYSIM_PERF` flags still set their choice over either.

Where the code lives:

- `crates/game/src/dev/`: tooling owned by neither gfx nor ui. `scenario.rs` (demo towns, their cache), `shapes.rs`
  (the `shapes` town), `sheet.rs` (the model sheet's layout and named views), `stills.rs`, `autoshot.rs`, `control.rs`
  (the control channel). `crates/game/build.rs` computes the sim fingerprint for the demo cache.
- `crates/game/src/gfx/dev/`: `bench.rs`, `bench_script.rs`, `record.rs`, `model_sheet.rs`, `stats.rs`.
- `crates/game/src/ui/dev/`: `shots.rs` (UI captures and the UI tour), `follow_demo.rs`.
- `scripts/`: setup, CI, performance and follow checks, real-input play scripts. `crates/sim/examples/`: sim tools.

## Which tool for which job

| Job | Tool | Display |
|---|---|---|
| Look at the 3D scene and HUD | `CITYSIM_STILLS` | none |
| A grown town to look at | `CITYSIM_DEMO=...` | - |
| Every generated model side by side | `CITYSIM_DEMO=models` + stills | none |
| Interface states with hover or tools | `CITYSIM_UI_SHOTS` | Xvfb |
| Frame times, hitches, tool cost | `CITYSIM_BENCH`, `scripts/perf-check.sh` | none |
| Video, follow-camera measurements | `CITYSIM_RECORD`, `scripts/follow-check.sh` | none |
| Play with real OS input | `CITYSIM_CONTROL` + `scripts/play.py` | Xvfb |
| Balance numbers, traffic, renders without Bevy | `cargo run -p citysim_sim --release --example NAME` | none |

## Checkout setup, tests and CI

- `scripts/dev-setup.sh` prepares a checkout; safe to run again. Plain: write `.cargo/config.toml` and warm `target/`
  from the seed. `--build`: then build the game and every test, and save a seed if the machine has none for these
  Cargo files. `--build-release`: the same plus the release game. `--save-seed`: save this checkout's compiled
  dependencies as the seed. `--check`: print the config it would write, change nothing.
  - Linker: it finds rustc flags that link here (disables lld with `-C linker-features=-lld` where the toolchain's
    `rust-lld` wrapper is broken) and uses mold when installed (a dev build links in about 1 s instead of 17-20 s).
    The flags and `build.jobs` go into the git-ignored `.cargo/config.toml`; never commit it.
  - Seed: the compiled dependencies (about 400 crates, the 10-25 minute part of a cold build) are kept once per
    machine in `~/.cache/citysim/seed/<key>` and copied into a fresh `target/`. Cargo checks each copied artifact by
    its fingerprint, so a stale seed only costs a rebuild. Each checkout gets its own copy.
  - `DEV_JOBS` sets `build.jobs` (default half the cores). `CITYSIM_SEED_DIR` moves the seeds.
- The script refuses a shared `CARGO_TARGET_DIR`: each checkout builds in its own `target/` (no waiting on another
  checkout's build lock; seeds hold dependencies only, never the workspace crates).
- `--features bevy/dynamic_linking` (command line only, never a default) builds a second copy of Bevy; with mold the
  static dev build relinks in about a second, so it buys little.
- Assets: the asset root is `crates/game/assets` both for `cargo run -p citysim` and for the binary started
  directly (`main.rs`, `asset_root`); `assets` next to the binary otherwise.
- `scripts/ci-local.sh` runs what `.github/workflows/ci.yml` checks, in the same order, stopping at the first failure.
  `sim` or `game` runs one job; `--full` adds clippy on the game in all three feature sets. Sim tests run through
  cargo-nextest when installed, else `cargo test` (or with `CI_LOCAL_CARGO_TEST=1`).
- `headless --seeds n --first-seed k` runs seeds `k..k + n` (a sweep in pieces).
- `.config/nextest.toml` has two tiers for the sim. `cargo nextest run -p citysim_sim` runs every test in parallel;
  `-P quick` leaves out the tests that take 10 s or more in a debug build (grown cities, long fuzz runs). Add a new
  slow test to the `quick` profile's filter. Tests with a wall-clock limit run alone. A test is reported as slow
  after 60 s but never killed. `cargo test` still runs everything, as CI does.
- The long searches are ignored tests, one per seed (`tests/fuzz.rs`: `fuzz_long_100`..`111`,
  `fuzz_determinism_long_21`..`23`, `fuzz_busy_cities_long_200`..`215`; `tests/load_rule.rs`:
  `edited_towns_load_as_they_were_saved_long`, `scripted_towns_load_as_they_were_saved`):
  `cargo nextest run -p citysim_sim --cargo-profile release --run-ignored ignored-only -E 'binary(fuzz) |
  binary(load_rule)'` (≈6 min on 4 cores, the load-rule search the longest; the fuzz alone ≈1.5 min). Run them after
  a change to saves, zoning, parking, walking or the bulldozer. `.github/workflows/fuzz.yml` runs them every Monday and
  on demand (Actions, "Long fuzz", "Run workflow"), apart from the pull-request CI. Their short versions
  (`fuzz_a_busy_city_with_reloads`, `edited_towns_load_as_they_were_saved`) are in the ordinary suite.
  `LOAD_RULE_SEED=n` replays one load-rule search (`=a-b` those seeds), `LOAD_RULE_DUMP=dir` writes the last save it checked there.

## Demo towns: `CITYSIM_DEMO`

`CITYSIM_DEMO=NAME` (or `--demo NAME`) starts the game in a real town. The sim's scripted players build it through
commands (`citysim_sim::scenarios`) and it is fast-forwarded before the first frame.

| Name | Town | Grows until (`CITYSIM_DEMO_POP`) |
|---|---|---|
| `town` | `GridPlayer` | 1,500 |
| `city` | `GridPlayer`, streets only | 5,000 |
| `hierarchy` | `GridPlayer::hierarchy`: avenues as arterials (≈50 s to build) | 10,000 |
| `organic` | `scenarios::organic`: curved avenue, turned grid, ring, cul-de-sacs (8-13 s; ends near 4,300) | 3,800 |
| `rings` | `scenarios::rings`: roundabouts of every size (ends near 3,300) | 3,000 |
| `shapes` | gfx's road-shape test town (`dev/shapes.rs`, below) | 3,000 |
| `european` | `scenarios::european`: a German-style town: an old core of shops below flats in a ring road, a market square where five streets meet and a pedestrian street to it, 19th-century blocks and houses round it, workshops by the highway, laid out `EUROPEAN_SCALE` (2.4) times the size it is drawn at, roundabouts at the market, the west and east gates and the foot of the road in (street view: down the pedestrian street to the square) | 10,000 |
| `works_upwind`, `works_downwind` | `scenarios::works_and_homes`: the same town with its works upwind (west) or downwind (east) of the homes | day 3 (`CITYSIM_DEMO_DAYS`) |
| `gateway` | `dev/scenario.rs::gateway`: the highway built on 640 m past its stub, a ramp off it to a grid of streets 80 m apart, a street across the grid at 45° cutting its blocks into wedges and triangles, workshops and shops along an avenue (`CITYSIM_DEMO_POP=0`: zoned and empty, for watching it fill) | 3,000 |
| `jam` | `two_districts(grid = false)`: every commuter through one junction, on its third day | - |
| `models` | the model sheet (below); paused, never cached | - |

- `shapes`: a curved avenue from the highway, a grid turned 25° north of it meeting a straight grid south of it, a
  ring road with a street through it, curved cul-de-sacs, a five-arm junction, a street leaving the avenue at 30°
  and a T on the outside of a bend. The `CITYSIM_GFX_TOOLDEMO` samples are placed on it.
- `CITYSIM_DEMO_HOUR=h`: the fast-forward stops at this hour (default 8, the morning rush).
- `CITYSIM_DEMO_TRANSIT=1`: once grown, the scripted transit player lays out lines (a depot, lines through the
  centre) and the town runs on `CITYSIM_DEMO_TRANSIT_HOURS` (30) more hours; with `CITYSIM_DEMO_TRAMS=1` the first
  line across the centre is a tram line (track along it, a reserved strip on avenues, a tram depot). All three are in
  the cache key.
- `CITYSIM_DEMO_MAP=cells`: the town on a larger map (512, 768, 1,024 or 1,536 cells a side: 4 to 12 km; the
  highway enters at the middle of its west edge and the town lies about it). Only the towns laid out by cells (`town`,
  `city`, `hierarchy`, `jam`, `works_*`); the others are drawn for the standard map and are built there. Cached apart
  (`-map<cells>` in the cache's name).
- `CITYSIM_DEMO_SAVE=file`: that save is loaded instead of the town being built (a city grown elsewhere, such as the
  scale yardstick's `city-76272.citysave`); the demo's kind still places the camera and the benchmark's sites.
- `CITYSIM_DEMO_AVENUES=1` (`town`, `city`, `hierarchy`): the main road (`y = 128`) is upgraded to an avenue.
- Fast-forwarding stops after 70 in-game days if the target is never reached.
- `CITYSIM_SEED=n` (default 1) sets the world seed. `hierarchy` reaches 10,000 fastest with seed 3.

Demo cache: a built world is saved to `~/.cache/citysim/demos` (`$XDG_CACHE_HOME/citysim/demos`), shared by all
checkouts, and loads in well under a second. `CITYSIM_DEMO_CACHE=dir` uses another folder; `=0` or `=off` builds
every time. The file name holds the kind, seed, population target, hour, avenue flag and `CITYSIM_SIM_FINGERPRINT`.
That fingerprint is a compile-time hash from `crates/game/build.rs` of `crates/sim/src`, `crates/sim/Cargo.toml`,
`Cargo.lock`, `dev/scenario.rs` and `dev/shapes.rs`, so a sim edit rebuilds the demo once (≈8 s extra for stills).
Files unused for a week are deleted.

## Windowless stills: `CITYSIM_STILLS`

`CITYSIM_STILLS=dir` renders off screen with no window, no display and no Xvfb, takes several shots from one start
and exits 0 once every file is written (with an error after 120 s).

```sh
CITYSIM_DEMO=organic CITYSIM_GFX_HOUR=21 CITYSIM_STILLS=/tmp/s \
  CITYSIM_STILLS_LIST="w=wide;s=street;t=close+traffic" target/debug/citysim
```

| Variable | Meaning | Default |
|---|---|---|
| `CITYSIM_STILLS_LIST` | `name=view[+zones\|+traffic\|+parking\|+air\|+noise\|+value\|+power\|+water\|+transit];...`, each saved as `dir/name.png` | `wide=wide` |
| `CITYSIM_SHOT_SIZE` | image size; the HUD is laid out as in a window of that size | `1920x1080` |
| `CITYSIM_STILLS_SETTLE` | seconds between moving the camera and the capture (at least 20 frames) | 0.75 |
| `CITYSIM_SHOT_DELAY` | seconds after the scene is ready before the first shot | 1 |
| `CITYSIM_STILLS_HUD` | `0`: the 3D scene without the interface | on |

A view is `wide`, `street` or `close` (the demo's autoshot presets), a pose `x,z,yaw,pitch,dist` (as
`CITYSIM_GFX_POSE`), a model-sheet view name, or `trip:movein|moveout|lorry|delivery` (close behind a vehicle on such
a trip; a moving household nearest its new home first) or `trip:walker` (close to a person walking), `trip:bus`
(a bus at a stop where people wait, from ahead along the street), `trip:bay` (one in a bay), `trip:lane` (one
stopped in its lane on a street, a car waiting behind it), `trip:stop` (the stop with most people waiting),
`trip:tram` (a tram at a stop), `trip:tramstrip` (one running on a reserved strip), `trip:tramstreet` (one on track
in the street), `trip:tramsignal` (one about to cross a signalled junction). The time of day is the demo's
(`CITYSIM_DEMO_HOUR`) or `CITYSIM_GFX_HOUR`.

About 7 s for one shot and 10 s for four with the demo cached; 4-5 s of that builds the render pipelines. There is no
cursor, so nothing is hovered: states with hover or tools need `CITYSIM_UI_SHOTS`.

## Model sheet: `CITYSIM_DEMO=models`

`dev/sheet.rs` lays it out and names the views; `gfx/dev/model_sheet.rs` draws it. On an empty map with a small
signalled junction (avenues and a street, so lamps, signals and road furniture show): every building kind, level and
lot size in 8 seeds, once per level of detail, and the forms the zones' defaults do not show (houses, pairs, the
slab block); every vehicle (near, mid and far, half of them braking); trees and bushes; props; building sites; the
street furniture on a strip of pavement (the continental signs, a near-side signal, the lamps by road kind, bollards,
cycle stands, a bench and bin, a tree in its grate, the bus stop, a square's fountain and market cross); the services'
buildings the player places (the stations, the refuse service's buildings, the schools: no named views, the poses are
in `docs/graphics.md`). Models skip `VisibilityRange`, so every level shows at any distance. The world is held
paused so nothing moves between shots.

Town streets west of the others (`sheet::TOWN_STREETS`) show the town fabric as it stands in a town: six streets, each
two sides of joined buildings facing each other (town terraces L1-L3, block rows L1 and L3, town centre houses L1-L3,
shop rows L1-L2, free-standing shops L2), rows ending in a corner building at both ends; town centre and shop streets
front a pedestrian street (cafés' tables out).

Named still views: `sheet`, `res`, `com`, `ind`, `town`, one row `r1 r1w r2 r2w r3 r3w c1 c1w c2 c2w c3 c3w m1 m1w m2
m2w m3 m3w i1 i1w i2 i2w` (`w` = the wide lot; `m` the town centre), `t1`..`t6` (the town streets, from the street;
from above at `-mid`/`-far`), `cars`, `cars-close`, `trucks`, `green`, `props`, `sites`, `junction`, `furniture` (the
furniture row) and `fur-NAME`, a close view of one piece (`give-way priority zone-30 pedestrian-zone parking signal
mast arm-lamp lantern bollards bike-stands bench tree-grate bus-stop fountain market-cross`). The edge of town's
forms have a block of their own south of the kinds' (`sheet::EDGE_ROWS`, the levels of detail side by side): `edge`
(the block), the houses zone's detached houses `h1s h1 h2 h2w h3 h3w h3s` and pairs `s1 s1w s2 s2w s3 s3w` (the digit
is the level; `s` after it a one-cell lot) and the slab block `slab slabw`. A `-mid` or `-far` suffix on a building
view shows that level of detail. Take at most about 30 shots per run (the 120 s budget).

## UI captures: `CITYSIM_UI_SHOTS`

Runs in a window (under Xvfb). `CITYSIM_UI_SHOTS=dir` walks through the interface states with a synthetic cursor
and forced tool state, saves `dir/NN-name.png` for each and exits. Best on `CITYSIM_DEMO=organic` (`ring-existing`
wants `rings`); with the demo cached a run of a few states takes about 10 s.

- `CITYSIM_UI_SHOTS_ONLY=name,name` picks states. The names are in `steps()` in `ui/dev/shots.rs`, for example
  `place-ok`, `place-refused`, `place-water` (the placing tool), `carpark-before`, `carpark-after` (a garage in the
  district with most cars out of sight, two hours later, on the parking map; best on `european`), `power-plants`,
  `power-short`, `power-dark` (every station at half funding; with `CITYSIM_DEMO_HOUR=20` a brown-out),
  `power-budget`, `water-works`, `water-map`, `water-foul` (the river below an outfall), the `safety-*` states (a
  fire station, police station, clinic and hospital placed near the middle if the town has none, a fire and a patient
  raised by hand: `safety-station` with its engines out, `safety-engine` and `safety-ambulance` followed with their
  panels, `safety-hospital`, `safety-page`, `safety-fire-map`, `safety-police-map`, `safety-health-map`,
  `safety-home` (a home's panel), `safety-drawer` (the fire station's card and tooltip), `safety-budget`,
  `safety-toast` (a fire's alarm), `safety-patient` (the ambulance's patient)), the `waste-*` states (a depot and a
  landfill placed near the middle if the town has none, the town stepped until a lorry drives its round, and for
  `waste-landfill`, `waste-page` and `waste-budget` until one has tipped its load: `waste-depot`, `waste-landfill`,
  `waste-map`, `waste-page`, `waste-lorry` (a lorry followed with its panel), `waste-home` (the building whose refuse
  has waited longest), `waste-drawer` (the landfill's card and tooltip), `waste-budget`), the `school-*` states (a
  primary and a secondary school placed near the middle if the town has none, the town stepped until some pupils are
  in the primary one: `school-panel`, `school-pupil` (the panel of a pupil there), `school-page`, `school-map` (the
  education map, its legend and the card of the home with a child without a place nearest the middle),
  `school-drawer` (the primary school's card and tooltip), `school-home` (that home's panel)), `road-curve`,
  `people-person`, `people-mixed` (the panel of a shop with flats), `inspect-mixed`, `zone-mixed`,
  `maps-zones`, `maps-air`, `maps-noise`, `maps-value`, `land-home` (the panel of the home on the worst land;
  `CITYSIM_SHOT_LAND=best` the best), `ring-fits`, `ring-refused`, `ring-buildings`, `ring-existing`, `zone-cut` (the
  fill tool over a cut cell), `people-lunch` (a driver on a lunch trip, with `CITYSIM_DEMO_HOUR=12`), `people-to-car` (someone walking to their
  parked car), `people-parking` (a driver looking for parking, best on `european`), `1440p`,
  `road-chain-refused` (a chain through homes whose live piece is refused: nothing marked), `road-upgrade-homes`,
  `road-upgrade-homes-done` (the straight street with the most homes an avenue would take down, being upgraded: the
  marked homes; then the avenue built), `zone-grid-avenues`, `zone-grid-streets` (a 3 x 3 grid built on open land
  and the zone tool over it; `CITYSIM_SHOT_GRID=spacing,degrees`, 100 and 45; `CITYSIM_SHOT_ZONE_FIRST=1` builds the
  first road and zones beside it before the rest), `zone-fill-new-world`
  (right after `zone-fill`: another world with the same version counters under the fill tool), `tight-roads`,
  `tight-zones` (the widest drawer pages just above the compact width), `min-roads`, `min-zones` (at 1280x720 and
  130 %). The last four resize the window themselves.
- `CITYSIM_SHOT_SIZE=WxH` sets the window size (default 1280x720; `1920x1080` for full-size pictures).
  `CITYSIM_UI_SCALE=0..3` captures at another interface size. The folder must exist before the run.
- The `save-load` step saves and loads only when `CITYSIM_SAVE_DIR` is set, never over the player's save.
- `CITYSIM_UI_TOUR=1`: instead of shots, a scripted walk through the tools for videos (a curved avenue drawn across
  open land, zoning beside it, a building selected).

## Autoshot: `CITYSIM_AUTOSHOT`

`CITYSIM_AUTOSHOT=out.png` (or `--autoshot out.png`) opens a window (run it under Xvfb), takes one screenshot and
exits 0. Prefer `CITYSIM_STILLS`. `CITYSIM_SHOT_VIEW=wide|street|close` (default `wide`), `CITYSIM_SHOT_DELAY=s`
(default 3; seconds from when the scene first draws; `CITYSIM_AUTOSHOT_DELAY` is an older name read when it is
unset), `CITYSIM_SHOT_OVERLAY=none|zones|traffic`, `CITYSIM_SHOT_SIZE=WxH` (the window). It times out 60 s after
the delay. Without a demo it first builds a small sample city through commands.

```sh
CITYSIM_DEMO=town CITYSIM_AUTOSHOT=/tmp/t.png CITYSIM_SHOT_DELAY=25 cargo run -p citysim
```

## Benchmark: `CITYSIM_BENCH`

`CITYSIM_BENCH=out.json` runs windowless (no winit, no `DISPLAY`). The world camera renders off screen along a fixed
camera path with the simulation running, and the render world keeps two GPU frames in flight, as a swapchain would.
Use it with a demo and `CITYSIM_GFX_QUALITY` (default `high`); use a release build for real figures.

| Variable | Meaning | Default |
|---|---|---|
| `CITYSIM_BENCH_SIZE` | image size | `1920x1080` |
| `CITYSIM_BENCH_FRAMES` | measured frames of the plain path (a script decides its own length) | 1500 |
| `CITYSIM_BENCH_WARMUP` | frames before measuring (120 lets tree and road chunks finish meshing) | 240 |
| `CITYSIM_BENCH_PAUSED` | `1`: the simulation stands still | off |
| `CITYSIM_BENCH_SPEED` | index into `SPEEDS`; 3 = 12x | 0 |
| `CITYSIM_BENCH_POSE` | a fixed camera pose instead of the path | path |
| `CITYSIM_BENCH_UI` | `1`: the interface is drawn into the image (else there is no UI without a window) | off |
| `CITYSIM_BENCH_GPU` | `0`: GPU pass timing only while the performance panel is full, as in a game | on |
| `CITYSIM_BENCH_SHOTS` | `frame=path;...`: save the image at those measured frames | none |
| `CITYSIM_BENCH_SCRIPT` | `quality`, `actions`, `tools` or `edits` (below) | plain path |
| `CITYSIM_BENCH_SWITCHES` | switches of the `quality` script (at most 10) | 10 |
| `CITYSIM_BENCH_SCRIPT_SCALE` | every frame count of `actions` / `tools` times f (0.1 on a software renderer) | 1 |
| `CITYSIM_BENCH_END` | measure at most n frames of `actions` / `tools` (its first acts alone) | all |
| `CITYSIM_BENCH_GRID` | `NUxNV` blocks of the tool acts' street grid | `8x13` |
| `CITYSIM_SAVE_DIR` | needed for the save / load action (else skipped, tagged in the report) | unset |

With `CITYSIM_BENCH_UI=1`, `CITYSIM_PERF=off|small|full` measures the performance panel's own cost.

The report: frame time average, median, p99 ("worst 1 %") and worst; GPU ms per render pass; triangles in the main
and shadow passes; entity, mesh, material, light and draw-call counts; sim step time; `camera_triangles_k` (what the
world camera draws after culling and LOD; deterministic, unlike a software renderer's pipeline statistics),
`visible_triangles_k` (with shadow casters), `mesh_mb` and `mesh_triangles_k` (all geometry, GPU-only included).
Hitches: every frame is recorded with the main world's and the render thread's CPU time, GPU wait, sim time, meshes
and materials changed, pipelines created and still compiling, and tags for what happened (a script action, the sim
changing roads, zones or buildings, a quality switch applied). The report lists the 20 slowest frames with their
tags and counts frames over 33 and 50 ms; every frame goes to `<out>.frames.csv`. Tail figures only mean something
on a quiet machine with a real GPU (other builds double them).

Scripts (`gfx/dev/bench_script.rs`):

- `quality`: one view, the quality switched ten times (every pair of levels both ways), each time waiting until
  `scene::QualityApplied` and one more second. Per switch: frames and ms until applied, the worst frame, frames over
  33 / 50 ms, pipelines created (`new_pipelines`) and those created once it had applied (`pipelines_after_applied`,
  each described in `late_pipelines` and the log: label, MSAA, depth and target format, shader defs). A prepared
  switch should create none.
- `actions`: during the camera path, a fixed round of player actions through real commands, resources and keys:
  build a street out of the city, zone along it, put a junction on signals, each overlay, day to night and back, the
  city window (keys U, P, Esc; needs the `ui` feature), select a car, 12x for a while, a fast zoom from street level
  to the whole map and back, save and load (F5, F9), bulldoze the street. Then the tool acts: a street grid beside
  the city drawn through the real tools (`ScriptPointer`, mouse buttons, keys), pending while the camera pans and
  zooms and while the pointer moves, built and undone; a chain of a dozen curves; zone fill and marquee; the area
  bulldozer over a district; each undone. The sim's own events (buildings, signals) are tagged where they happen.
- `tools`: the tool acts alone.

- `edits`: road edits of three sizes, each followed for 240 frames: a street built, every street of a 10 x 10 grid
  of 40 m blocks beside the town committed in one frame, a district of the town bulldozed (`BulldozeArea`). With it,
  every gfx system that follows the world records its CPU time per frame (`gfx/dev/systimes.rs`; also on with
  `CITYSIM_SYSTEM_TIMES=1`), written to `<out>.systems.csv` (`frame,act,system,ms`; `sim_commands` is the commands
  applied that frame). On a software renderer use a small `CITYSIM_BENCH_SIZE` (320x180) and, for the 10,000 city,
  `CITYSIM_BENCH_SCRIPT_SCALE=0.5`; CPU times are valid there, frame times are not.

Per action the report gives its worst frame and `tools_ms` (`GameSet::Tools`), `sim_cmds_ms` (`GameSet::Sim`),
`tool_draw_ms` (gfx drawing tool feedback, `bench::ToolDrawTime`) and `tool_total_ms`. The sim side of checking a
grid alone: the `planbench` example.

### `scripts/perf-check.sh [dir]`

Builds the release game and runs the benchmark windowless on `hierarchy` (seed 3) at 1920x1080 on High, with
settings and saves in a temporary folder. Runs: `quality`; `actions10k`; `actions20k` (20,000 residents, a 20 x 20
grid); `tools14k` (the tool acts alone at 13,800); `speed1` / `speed12` (the plain path at 1x and 12x); `plain20k`.
`scripts/perf-summary.py DIR` then prints one table: target, result, PASS / FAIL and where the worst frame went.
Targets: quality switch <= 50 ms; any action <= 33 ms (information only at 20,000); tool work per frame <= 4 ms at
10,000 / 13,800 and <= 8 ms at 20,000; 60 fps average at 20,000; 12x less than 2 ms over 1x. About 6 min; the first
run builds the demo cities (about a minute for 10,000, a few for 20,000). `PERF_CHECK_ONLY=quality,actions10k` picks
runs, `PERF_CHECK_SIZE` and `PERF_CHECK_QUALITY` override. Results go to `dir` (default
`/tmp/citysim-perf-<time>`).

## Video recording: `CITYSIM_RECORD`

`CITYSIM_RECORD=dir` runs windowless and saves `dir/frame_00000.png`... Time advances exactly one video frame per
update, so the sim, cars and day run as live however slow the rendering. On a software renderer a 1080p frame takes
about 0.3 s in release: record long flights in pieces of about 400 frames. Join the frames with
`ffmpeg -framerate 30 -i dir/frame_%05d.png -c:v libx264 -pix_fmt yuv420p out.mp4`.

| Variable | Meaning | Default |
|---|---|---|
| `CITYSIM_RECORD_PATH` | Catmull-Rom keyframes `t,x,z,yaw,pitch,dist[,speed];...` (seconds first; at least two) | - |
| `CITYSIM_RECORD_SIZE` | frame size | `1920x1080` |
| `CITYSIM_RECORD_FPS` | frames per second of video | 30 |
| `CITYSIM_RECORD_HOURS` | `a,b`: the drawn hour moves from a to b over the path | sim's |
| `CITYSIM_RECORD_FOLLOW` | `t0,t1`: the focus follows a person walking (to work if any, nearest the focus) | off |
| `CITYSIM_RECORD_FOLLOW_SIREN` | `t0,t1`: the focus follows a vehicle with its siren on (a fire engine if any, nearest the path's focus at `t0`), eased in and out over 1.5 s; where it stops, the focus stays | off |
| `CITYSIM_RECORD_SPEED` | `1\|3\|6\|12`: sim speed | 1 |
| `CITYSIM_RECORD_DT` | `8,25`: frame times in ms to cycle through instead of 1/fps | - |
| `CITYSIM_RECORD_PAUSE` | `a,b`: paused from a to b seconds | - |
| `CITYSIM_RECORD_SAVE` | `0`: write no frames (measurements only) | on |
| `CITYSIM_RECORD_UI` | `1`: the HUD in the frames | off |
| `CITYSIM_RECORD_OVERLAY` | `zones`, `traffic`, `parking`, `power`, `water` or `sewage`: that map over the recording | none |
| `CITYSIM_RECORD_LOG` | per-frame CSV of the follow marks and camera focus (below) | - |
| `CITYSIM_RECORD_FOLLOW_DIST` | camera distance once following (m) | 70 |
| `CITYSIM_RECORD_SECONDS` | seconds recorded from the start of a follow | 15 |
| `CITYSIM_RECORD_FRAMES` | `a,b`: write only frames `a..=b` (earlier ones are run without drawing; the camera starts 8 frames before `a`), to record a long video in pieces | all |

A keyframe's seventh value sets the sim speed from there on (index into `SPEEDS`). The log has, per frame, the
followed car's drawn body, the sim's point for it, the ring, the diamond, the off-map traveller's marker and the camera
focus, each with its position on a 1920x1080 screen.

Follow demos (`ui/dev/follow_demo.rs`, also in a window): `CITYSIM_FOLLOW=car|arrive|walker|foot` picks something
near the middle of the view and follows it as a player would (click, then F). `CITYSIM_FOLLOW_AFTER` frames (90)
after the scene is ready it looks `CITYSIM_FOLLOW_SECONDS` (15) real seconds ahead at the current speed on a copy of
the world. `car`: on the map the whole time, through a junction, stops and starts at least once. `arrive`: a car
with an owner that arrives in the second half (the view hands over to them). `walker`: a person under way off the
map the whole time. `foot`: a person walking on the map with the most way ahead. `CITYSIM_FOLLOW_GOODS=1` keeps `car`
and `arrive` to lorries and delivery trucks. `cartrip`: a person walking to their parked car, followed through
the drive, the search for a space and the walk to the door (the view stays on their parked car while they set off);
`CITYSIM_FOLLOW_PERSON=n` takes only the citizen in slot `n`. A follow starts a few frames earlier or later from one
run to the next, so pieces recorded with `CITYSIM_RECORD_FRAMES` are joined where a frame matches exactly (record a
short overlap round each join). `CITYSIM_FOLLOW_LOG=f.csv` logs the leader line's dot as laid out. With
the recorder, the first keyframe is the view until the follow starts; then the player's camera records.

`scripts/follow-check.sh [bin] [dir] [run...]` (default `target/debug/citysim`, `/tmp/follow-check`) records twelve
follow runs on `organic` at 320x180 on Low without saving frames, two at a time: a car at 1x and 12x at 1/60 s,
1/144 s and alternating 8 / 25 ms frames, a pause, a walker off the map, a hand-over, a person on foot at 1x (two
frame rates) and 12x. `scripts/follow_stats.py` (run through `uv` with numpy) prints marker-to-body px, the body's
frame-to-frame movement on screen and the camera focus' speed changes. About 14 min. The game test
`gfx::follow_tests` checks the same on a scripted clock.

## Scripted play with real input

`CITYSIM_CONTROL=dir` opens a file control channel (`dev/control.rs`). A script appends `SEQ COMMAND ARGS` lines to
`dir/cmd`; the game polls ten times a second and appends `SEQ ok|err TEXT` to `dir/reply`. The channel only reads
numbers, frames the camera, fast-forwards, finds things and takes screenshots; all play goes through real OS input
(xdotool).

| Command | Reply / effect |
|---|---|
| `ready` | ok once the scene draws (shaders built) |
| `screen X Y` / `screenm X Y` | window px of a cell's centre / a point in metres, `inside\|outside` |
| `hover` | the hovered cell, pointer over UI |
| `preview-road X1 Y1 X2 Y2` | `ok COST`, `blocked X Y` or the sim's error, without building |
| `camera X Z YAW PITCH DIST`, `look CX CY ...`, `camera off` | set (metres / cells) or clear `CameraOverride` |
| `shot PATH` | window screenshot, replies once written |
| `stats` | `key=value` line: tool modes (`road_mode=`), route (`route=`, `route_points=`, `traveller=`, `focus=`) |
| `counts`, `fps`, `zonestats` | entities, meshes, materials, vehicles, step time; FPS; zoning numbers |
| `turbo N` | N extra sim steps per fixed tick (0 off) |
| `until-pop N [T]`, `until-day N [T]`, `until-hour H [T]` | T extra steps a tick (`turbo`, else 30) until reached |
| `find-home` | cell of a home whose first resident leaves for work within 1.5 h |
| `find-car [MIN]` | window px of a slow car near the middle with MIN m (300) to go |
| `find-ring-car X Y` | window px of a car heading through the junction at cell X Y |
| `find-bus [bay|lane|riders]` | sim position, heading and a rider aboard of a line's bus at a stop (in a bay, in its lane on a street, carrying someone who changes) |
| `find-walker [S]` | a home whose first resident is off the map with S real seconds (10) to go |
| `find-building` | window px and residents of the fullest home on screen |
| `node PREFIX` | window px of the first visible UI node whose `Name` starts with PREFIX |
| `window [W H]` | resize the window / its size |
| `money N`, `quit` | set the money (test beds only); exit |

Fast-forwarding fails while paused.

`scripts/play.py` (stdlib only; see its docstring) drives the debug build (`--release` for the other), with
`--ctl DIR` (default `/tmp/ctl`), `--display :N` (default `:0` or `PLAY_DISPLAY`), `--quality` (default `low`),
`--demo NAME`, `--env K=V` (repeatable), `--frame s` (seconds per input step, 0.35). Phases: `launch` (waits for
`ready`), `start` (first road and zones, unpause), `grow --until-pop N [--max-blocks N] [--turbo 30]` (progress kept
in `<ctl>/play_state.json`), `road X1 Y1 X2 Y2` (presses Enter to build), `zone r|c|i|none ...`, `bulldoze ...`,
`curve X1 Y1 X2 Y2 X3 Y3`, `follow`, `look`, `camera-off`, `shot`, `stats`, `counts`, `fps`, `key NAME...`,
`cmd 'until-day 5'`, `quit`. It switches tool modes with Tab. `checks [--shots DIR]`, right after `launch` in a new
game, runs eight awkward cases (fast clicks, drag off the window, UI to map, two snaps, a self-crossing loop, zoom
and rotate mid-draw, curve and undo, step back) and prints PASS / FAIL.

Other play scripts (all `--ctl DIR --display :N PHASE`, built on `play.py`):

- `scripts/zplay.py`: the zoning test bed (the same layout as `topdown zonebed`): awkward roads on an empty map,
  zoned in every mode. Phases `launch EXE [load]` (`load` presses F9), `roads`, `zone`, `modes OUT N0`, `hood`,
  `video DAYS`, `grow DAYS`, `shots`, `site NAME`, `stats`. `ZPLAY_HOUR` (11), `ZPLAY_DEMO`, `ZPLAY_SKIP_FIRST`.
- `scripts/bplay.py`: hand-drawn blocks street by street (squares, rectangles, trapezoids, a triangle, an L, an
  avenue side, rings). Phases `launch EXE [load]`, `roads`, `zone`, `grow DAYS`, `shots`, `owner`, `paint`, `guide`,
  `video`, `site NAME [top|low|street]`, `shot`, `stats`.
- `scripts/cplay.py`: roads through grown buildings (after `play.py launch --demo organic`); points in sim metres.
  Phases `view`, `draw`, `curve`, `upgrade`, `build`, `cancel`, `undo`, `shot`. `CPLAY_FRAME=0.9` on a software
  renderer. Lines to try come from the `clearprobe` example.
- `scripts/rplay.py`: the roundabout video on `rings` (the avenue crossing at cell 80, 128 made a medium ring, a car
  followed round). `launch` (with `CITYSIM_FRAME_STEP=30`), `record OUT.mp4` (plays while capturing the screen),
  `join RAW OUT` (drops repeated frames, plays the rest at 30 fps).
- `scripts/lplay.py`: the land value video on `works_upwind`: the air map over the town, the works dezoned and
  cleared, homes zoned there, an industrial quarter built east of the town (downwind), the days run on with the air
  and land value maps. `[--display :N] [--ctl DIR] all OUT.mp4` launches, plays, records (x11grab) and squeezes the
  capture into 55 s (`join RAW OUT [SECONDS]`).

- `scripts/tplay.py`: public transport with real input (after `play.py launch --demo european --env
  CITYSIM_DEMO_TRANSIT=1`); points in sim metres. Phases `view`, `tool` (X), `stops X1 Y1 ...`, `via X Y`, `hover`,
  `build`, `click X Y`, `map`, `undo`, `esc`, `shot PATH`; `TPLAY_FRAME` sets the pace.

## Graphics dev aids

| Variable | Meaning |
|---|---|
| `CITYSIM_GFX_POSE=x,z,yaw,pitch,dist` | exact camera; beats `CameraOverride` |
| `CITYSIM_GFX_TOUR=1` | a scripted camera flight for videos; `=4` flies it four times slower |
| `CITYSIM_GFX_STATS=1` | entity, mesh, material, model, tree, light and visible-triangle counts every 5 s |
| `CITYSIM_GFX_QUALITY=low\|medium\|high` | starting `GraphicsQuality`, over the saved one |
| `CITYSIM_GFX_HOUR=h` | pin the drawn time of day |
| `CITYSIM_GFX_TOOLDEMO=1\|2\|3\|7` | gfx-only build, fixed tool feedback (list below) |
| `CITYSIM_GFX_TOOLDEMO=4\|5\|6` | the free-form road tool's view from real previews on `shapes` |
| `CITYSIM_GFX_SHOWCASE_SITES=x,z` | building sites with cranes at a spot |
| `CITYSIM_GFX_PEOPLE_SHOWCASE=x,z` | every figure build standing and walking at a spot |
| `CITYSIM_PEOPLE_TIMING=1` | people sync CPU time, logged every 5 s |
| `CITYSIM_GFX_CIVIC=1\|x,z` | fire, police and health in a demo town for stills: stations, a fire fought and one the engines drive to, a ruin, a damaged building, a break-in, an illness (changes the world: dev only) |
| `CITYSIM_GFX_CIVIC_ALARM=s[,x,z]` | with it, for a video of a call: instead of the two fires, one fire raised `s` s of game time after the scene is ready (in the building nearest `x,z`, else one near the spot), every other fire put out first; `civic alarm:` lines log the call and the engine's position every 2 s. With the recorder the fire comes `s - 3` s into the video at 30 fps (the 90 warm-up frames), and the same `s` gives the same call in every piece |
| `CITYSIM_GFX_CIVIC_MAP=fire\|police\|health\|waste\|education` | with it (or `CITYSIM_GFX_WASTE`, `CITYSIM_GFX_SCHOOL`), hold that service's map on |
| `CITYSIM_GFX_CIVIC_DARK=1` | with it, the lamps west of the spot dark (the brown-out grid at night) |
| `CITYSIM_GFX_WASTE=1\|x,z` | refuse in a demo town for stills: five days of refuse at the fronts, a depot, a recycling yard, a smoking incinerator and a half-full landfill near the spot, a lorry held at a stop (changes the world: dev only; `CITYSIM_SHOT_DELAY=25`) |
| `CITYSIM_GFX_SCHOOL=1\|x,z` | schools in a demo town for stills: a primary school, a secondary school and a college near the spot, the town run to the next school day and paused at the minute between 7:30 and 8:45 (`CITYSIM_GFX_SCHOOL_HOURS=a,b`, game hours) with the most children walking near the primary school (the recorder runs on from there); `school showcase:` lines give each school's lot, places taken and a pose looking at its front (changes the world, empties the bins first: dev only) |

`CITYSIM_GFX_TOOLDEMO` fills the ui-owned tool feedback with a fixed example round `CITYSIM_GFX_TOOLDEMO_AT=x,z`
(default 900,1150, a spot of `shapes`), so its drawing can be checked without input: 1 a hovered junction and the
nearest building selected, 2 the bulldozer's area with the roads and buildings it would remove, 3 zoning a marquee
commercial, 7 de-zoning the zoned cells round the spot.

## Other flags

| Variable | Meaning |
|---|---|
| `CITYSIM_PERF=off\|small\|full` | the performance panel's starting size, over the saved one |
| `CITYSIM_UI_SCALE=0..3` | interface size 85 / 100 / 115 / 130 %, over the saved one |
| `CITYSIM_SEED=n` | world seed (default 1) |
| `CITYSIM_CONFIG_DIR=dir` | settings folder (`settings.cfg`); the only one a scripted run uses |
| `CITYSIM_SAVE_DIR=dir` | save folder (keeps scripts off the player's quick save) |
| `CITYSIM_NO_TREES=1` | no trees (on a large map the trees of every chunk take more memory than a 16 GB machine has; for measuring the rest there) |
| `CITYSIM_LOG_FPS=1` | log frame time and FPS every second (meaningless under Xvfb: use `CITYSIM_BENCH`) |
| `CITYSIM_FRAME_STEP=fps` | every frame advances exactly 1/fps of game time (smooth video of play on a slow renderer) |
| `CITYSIM_ROUTE_STATS=1` | log route searches per second (`ui/route.rs`) |
| `CITYSIM_PLANNER_DELAY_MS=n` | every plan check takes n ms longer (a slow machine: stale previews, waiting clicks) |

The performance panel (F3, `ui/perf/`) measures frames, the game update, sim steps and the process (`sysinfo`, on a
worker thread, once a second); its graph is a `UiMaterial` (`assets/ui/shaders/perf_graph.wesl`). `UiState::perf` is
the form on screen, `perf_choice` the player's: the full panel shows as its strip while the city window is open and
fewer than 880 px remain beside it (`city::place::perf_room`).

## Running with a display: Xvfb and software rendering

Never open a window on the owner's desktop. Use the windowless modes (stills, bench, record) or Xvfb:

```sh
xvfb-run -a -s "-screen 0 1920x1080x24" env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE target/debug/citysim
```

It renders on the GPU and presents at 12-16 fps. The play scripts remove the Wayland variables themselves. On a
software renderer: `CITYSIM_BENCH_SCRIPT_SCALE=0.1`, `CPLAY_FRAME=0.9`, `CITYSIM_FRAME_STEP` for smooth play videos.

## Simulation examples

`cargo run -p citysim_sim --release --example NAME -- ARGS`. No Bevy, no display.

- `headless [SCENARIO...]`: balance runs of scripted cities through commands. One line per in-game day, hourly CSVs
  in `target/headless/<scenario>.csv` (`CITYSIM_HEADLESS_OUT`). Scenarios: `hierarchy rings street_rings minis
  street_minis streets rescue bypass single_artery grid upfront res_only two_grid artery artery_fixed european mixed_town
  apart_town short_industry
  short_industry_fixed organic overbuilt hierarchy_unserved` (the avenue city building no power station). The
  static towns keep their services up through `scenarios::keep_services`. A seed run's summary line ends with the
  delay factor, cars given up as a share of trips, the placed buildings, buildings short of power now and at the
  worst, the power bought in, and yesterday's power and per-resident services costs and net. `--seeds N` runs each for seeds 1..=N, one per core
  (`CITYSIM_HEADLESS_THREADS=n` for fewer; `--seed-from K` starts at seed K, a sweep split over several runs), and
  writes `<scenario>_seed<k>_days.csv` and `_hours.csv`; each seed's line ends with its fire, police and health
  figures (calls, in time, unanswered, damaged, burnt out, deaths, mean responses, stations, cover shares); `--days N`
  sets the length (the avenue and streets-only cities run 22 days, the avenue city to about 18,000 residents). The
  daily CSV also has the day's parkings by kind (`parked_lot`, `parked_kerb`, `parked_far`, `parked_gave_up`), the
  household cars and the hourly mean and peak share of them out of sight for want of a space (`unseen_mean`,
  `unseen_peak`), and the lot land of housing and of all buildings (`housing_ha`, `lots_ha`). "min" is real minutes
  at 2.5x on average. Ten avenue cities take ≈8 min on 8 cores (`--seeds 10 hierarchy`). `CITYSIM_HEADLESS_SAVES=dir` also writes each seed run's final save and the same world
  loaded and saved again (byte comparisons between builds). Charts: `plot_headless.py DIR out.png [title] [before_dir]` (`PLOT_ONLY=a,b`);
  `plot_sweep.py OUT.png "before=DIR_A" "after=DIR_B" [--scenarios ...]` (`uv run --with matplotlib --with numpy`).
- `giveups [SCENARIO] [SEED] [DAYS]` (european, 1, 10): grows a scripted town (`organic`, `european`, `hierarchy`,
  `streets`) and prints the car trips given up by the kind of road they stood on, the ten junctions the most of them
  waited for, and the cars on pedestrian streets from 12:00 to 17:00 of the last day by why they are there.
- `scale grow [max_pop]` / `scale measure [SAVE...]`: the scale yardstick, what a tick, one road edit, one preview and
  a load cost phase by phase as the city grows. `grow` builds the benchmark city (`GridPlayer::dense_map`: the
  hierarchy layout's 10 x 5-cell blocks over the whole map, 1,104 blocks, every piece of land zoned, laid out nearest
  the highway first as land runs short, grown with demand held high and growth at four times its pace, power, water
  and sewage kept as the scripted players keep them, `scenarios::keep_services`) and writes
  snapshots when the population passes 20,000, 50,000, 100,000, 150,000, 200,000, 300,000, 356,000, ... (`city-<k>.citysave` at
  06:00 and `city-<k>-night.citysave` the tick before midnight) into `target/scale` (`CITYSIM_SCALE_DIR`). The map
  holds about 77,000 residents this way at today's densities (22,500 buildings, 2,281 road pieces; 356,000 before the
  European building forms); growing it takes ≈8 min on 8 cores,
  so `CITYSIM_SCALE_SECONDS=s` stops at the first whole hour after `s` seconds with a checkpoint the next `grow`
  carries on from (deterministic: the snapshots are the same). `measure` loads each snapshot (best of 3, by phase),
  previews a 100-cell street through grown blocks, applies sample road edits (streets removed and built across blocks,
  after one warm-up edit reported as `first_edit`; each on a clone, `World::apply` by phase plus what the next step
  costs beyond a step without the edit), times the morning rush (06:00-08:00, mean and 99th percentile by phase) and
  the midnight step (a day after the night snapshot, best of 3), and writes `measure.csv`
  (`city,population,citizens,buildings,segments,nodes,vehicles,walkers,metric,phase,us`). Phases are
  `citysim_sim::prof` spans (`step.*`, `traffic.*`, `households.*`, `day.*`, `edit.*`, `roads.*`, `blocks.*`,
  `resolve.*`, `preview.*`, `load.*`, and the driving step's phases `drive.prepare`, `drive.lanes`, `drive.queues`,
  `drive.fronts`, `drive.signals`, `drive.entry`, `drive.boxes`, `drive.motion`, `drive.waits`; a parent includes
  its children). Chart:
  `plot_scale.py out.png "title" DIR_OR_CSV [BEFORE]` (`uv run --with matplotlib --with numpy`). For a profiler:
  `scale steps SAVE` (the next step on 20 clones), `scale edits SAVE`, `scale previews SAVE`. `scale commands SAVE...`
  times the commands of #127 on each save: a load, one street built and bulldozed, a 10 x 10 grid of streets beside
  the town (when there is free land), a district bulldozed and its undo, each on a clone, by phase
  (`commands.csv` beside the snapshots).
- `land dump SCENARIO DAYS DIR [SEED]` (`hierarchy`, `streets`, `european`, `organic`, `short`, `upwind`,
  `downwind`): grows the town and writes its fields (`SCENARIO_cells.csv`, every layer of every cell), its buildings
  with their land (`SCENARIO_buildings.csv`) and the wind, and prints the layers over homes, shops and works;
  `plot_land.py DIR/SCENARIO out.png` maps them. `land stats SAVE` (that summary of a save), `land prof SAVE [TICKS]`
  (the step's phases), `land district` (the district-up-front player of `tests/balance.rs`, hour by hour).
- `million memory SAVE... | density SAVE... | flows [N] | routes [KM]`: the measurements behind `docs/scale.md`:
  memory per resident, building and road piece (RSS before and after loading, record sizes); residents per hectare of
  a grown city; the prototype of citizens as counts in flows (12 bytes each, a day of N stepped by the minute); A* on a
  street grid KM wide against routing by 1 km districts.
- `step_cost SAVE [STEPS] [WARM]`: what a step costs on a saved city, for comparing two builds: loads the save, runs
  `WARM` steps, times `STEPS` (1,600 by default; `CITYSIM_PROF=1` adds the spans per step) and prints a hash of the
  save after them as its last line (two builds that should behave alike print the same; an optimisation that moves it
  changed behaviour). Instructions per step, which do not swing like wall time: `perf stat -e instructions:u` of a run
  with `STEPS` and one with 0, the difference over `STEPS`. By function: `valgrind --tool=callgrind
  --toggle-collect='*World*step*'` on the release build (the driving phases are kept out of line, so
  `callgrind_annotate --inclusive=yes` reads them by phase). By source line: the `profiling` profile (release with
  line tables): `cargo build -p citysim_sim --profile profiling --example step_cost`; valgrind reads its binary only
  when linked without the setup's linker flags (build it on the side, never with the flags exported).
- `citysim_sim::prof`: the span profiler behind it. `prof::enable(true)` on a thread, run steps or commands,
  `prof::take()` for `(name, calls, ns)`; off, a span costs one thread-local read and nothing reaches the state.
- `bench [population] [cars]`: step timing over a day in a big city (default 20,000 citizens; extra trips through
  the rush if fewer than `cars`, 2,500, are on the road at the peak); slow steps re-timed on clones (best of 5);
  the rush hours (07:00-09:00 and 16:00-18:00: mean, p99, worst, steps of 4 ms or more) beside the day's average.
  `CITYSIM_BENCH_CITY=file` reuses the grown city (written on the first run);
  `CITYSIM_BENCH_TIMES=file` writes every step time (µs).
- `planbench [pop] [nu] [nv]`: the cost of checking a street grid (default 8 x 13 blocks of 40 m) beside the
  hierarchy city (default 13,800 residents) as the road tool checks it. The city is kept in
  `/tmp/planbench-<pop>.citysave`.
- `density [days]`: buildings, lots, homes and jobs per hectare, metres of street per home and homes per 100 m by
  zone, form and level, in the avenue city and the European town after `days` (6).
- `simint`: traffic diagnostics. `build <hierarchy|streets|single_artery|grid|organic|european> SEED POP OUT` grows and saves a
  city at the first midnight after POP (`SIMINT_NOW=1`: at once); `day SAVE [hours]` replays it and prints per hour
  trips, cars given up, commutes and where cars spent their time, then the worst junctions (`SIMINT_FROM=h` skips to
  an hour, `SIMINT_RESET_BUSY=1` decides auto control afresh); `node SAVE X Y` (a junction's arms, movements,
  conflicts); `flow street|avenue none|signal|priority|minor`; `cross street|avenue auto|signal|priority [turn]`
  (`TRACE=1` traces one minute); `controls SAVE`; `bypass SAVE OUT` (adds gateway relief roads).
- `topdown MODE [out] [...]`: top-down renders through `ffmpeg` (on the PATH). `signal` (signal aspects), `lots`
  (grown hierarchy blocks; `CITYSIM_TOPDOWN_DBG=x,y,scale` also writes `/tmp/dbg.png`), `zonebed out.png [days]`
  (the zoning test bed, 6 days), `video out.mp4 [s]` (the avenue at the morning rush; `CITYSIM_TOPDOWN_POP`, 6,000),
  `day out.mp4 [s]` (a town through a day; `CITYSIM_TOPDOWN_POP` 5,000, `CITYSIM_TOPDOWN_LAYOUT=hierarchy`,
  `CITYSIM_TOPDOWN_VIEW=width,x,y,scale`), `watch out [hierarchy|streets|single_artery] [pop] [x] [y] [every]`,
  `organic [days]`, `european out.png [days]` (zones shown, a fraction of a day for an hour; prints refused roads
  and zoned cells), `lotsheet out.png [days]` (the hand-drawn blocks of `scripts/bplay.py` and three odd blocks, an
  acute wedge, a block with a curved side and five streets meeting at a small square, zoned and grown 4 days: cells by
  lattice beside zones and buildings; `CITYSIM_TOPDOWN_ONLY=NAME,NAME` those panels alone, larger;
  `CITYSIM_TOPDOWN_TITLE`; `CITYSIM_TOPDOWN_SAVE=path` also writes the grown world's save), `ringexit out.png [skip]` (a van or lorry leaving a ring on a curve, rings town seed 2 from 16:00 of day 2: six ticks round its exit, its body as drawn now and, outlined red, the old pose with the tail straight back along the lane, #28), `organic-zoom`, `organic-video`, `curve`, `junctions`, `blocks`, `lattices`, `queue`, `rings
  [secs]`, `save out.png SAVE HOUR X Y PX_PER_M [title]`, `savewatch out.png SAVE HOUR X Y TICKS`, `loadpanel out.png SAVE file|load
  HOURS X Y PX_PER_M [title]` (a town as the file holds it, or loaded and played; zoned cells with their lattice, the
  file's buildings that are gone outlined red, those cut off from the highway orange), `squarewalk out.png
  european|grid HOUR X Y PX_PER_M [title]` (the walking network round a square, its paths across it yellow, people on
  foot red, people out on squares blue; `HOUR` from the start of the second day), `rush [s]`
  (evening rush; `CITYSIM_TOPDOWN_POP` 10,000, `CITYSIM_TOPDOWN_LAYOUT=streets`, `CITYSIM_TOPDOWN_RED`,
  `CITYSIM_TOPDOWN_VIEW`).
- `clearprobe SAVE [N]` (debug build is fine): roads through grown buildings in a saved city and what each takes
  down, in sim metres for `scripts/cplay.py`. `CLEARPROBE_LINE=x1,y1,x2,y2` lists one line's buildings;
  `CLEARPROBE_LONG=1` adds long roads at angles.
- `rebuildprobe [days] [seed]` (4, 7): grows `organic`, checks overlapping buildings, and that every road can be
  built again right after it is removed.
- `jbench [csv] [only=NAME]`: cars a minute through one junction of each kind, saturated from every approach.
  `jbench rings [csv]`: give-way, signals and every roundabout size at three crossings and three turning shares
  (`JBENCH_ONLY=compact,grand` picks controls by name),
  with the mean wait at moderate demand; `JBENCH_WALKERS=n` people a minute walking past.
- `people [days] [out_dir] [hierarchy]` (5, `target/people`): a grid city grown, then a day recorded: `days.csv`,
  `activity.csv`, `trips.csv`, `timeline.csv`, `samples.txt`, `week.txt`, `sanity.txt`, `households.csv`. Charts:
  `python3 crates/sim/examples/plot_people.py DIR PREFIX`.
- `overlap [scenario..] [--days N] [--hour H] [--seeds N]`: vehicle bodies never overlap, measured. Grows `organic`,
  `hierarchy`, `streets`, `rings`, `minis`, `street_rings`, `street_minis`, `demo` (the rings demo town), `european`,
  `grand` (grand and compact rings, funded) and `compacts` (compact rings in the streets city) side by
  side, then counts overlapping pairs of bodies (`drive::body_pose`, real sizes) every tick for two in-game hours from
  07:00, by where they happen (lanes, boxes, rings) and their depth; `OVERLAP_DETAIL=1` prints every pair with both
  vehicles' movements and classes. `tests/bodies.rs` asserts none in grown cities.
- `ringjam [jam|rings] [x y] [hour]`: the jam town's junction (20, 128) or a `rings` junction (default 80, 128) at the
  morning rush (from 07:00 on day 3), as it is and as each roundabout size that fits: queues and throughput a minute.

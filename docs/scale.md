# A city of a million: the design

The owner asked for cities of about a million residents (issue #40). This document says how to get there from the
game as it is, stage by stage, and backs each claim with a measurement. It is a design: nothing in it is built yet
beyond the groundwork of the `scale-1-sim` and `scale-2-edits` branches (the yardstick, spatial indices, edits that
touch only what is near, the change log and the gfx framework that follows it).

Every figure below comes from a command in this repository, run on an 8-core cloud machine (release build; that
machine's speed swings by up to 50 % between identical runs, so times are given as ranges or as instruction counts
where it matters). The tools:
- `cargo run -p citysim_sim --release --example scale -- grow|measure` (the yardstick, `docs/dev-tools.md`);
- `cargo run -p citysim_sim --release --example million -- memory|density|flows|routes` (the measurements and
  prototypes of this document);
- `CITYSIM_BENCH_SCRIPT=edits` (the game's reaction to an edit, per gfx system).

## 1. Where it stands

The scale yardstick grows one city over the whole of today's 2 km map (the hierarchy layout's blocks, every piece of
land zoned) and measures it as it grows. Before the European building forms the map held about 356,000 residents
that way (22,424 buildings, 2,281 road pieces): the map was the limit, not the simulation; the table below is from
then. With the European forms the same land held about 183,000 (at 183,000, 06:00, a step was 15.2 M instructions
before the driving rework of #109, 18.0 M after it and 14.8 M after the work on #112), and with land value deciding
how far a building levels up, 131,000 where works stood among the homes.

Under today's rules (`GridPlayer::dense_map`: industry zoned apart in the four columns furthest from the highway,
downwind; town housing with a row of shops in eight; power, water and sewers kept as the scripted player keeps them;
a house to each household) the map has places for about **124,000 residents** (14,162 rows and 2,891 corners of
perimeter blocks at level 3, 23,455 buildings) and the yardstick grows to about **100,700** before it stops (less
than 1 % in three days: the last free places are ones and twos in flats, and a household moves only into a home
with room for all of it). There, 06:00-08:00, a step is 10.3 M instructions, 1.1-1.2 ms on the development machine.

| at 356,000 residents | `main` before the scale work | after `scale-1-sim` |
|---|---|---|
| a tick, 06:00-08:00 (mean) | 2.5-3.4 ms; 15.3 M instructions | 2.0-3.0 ms; 14.1 M instructions (-8 %) |
| the step at midnight | 42 ms | 20-25 ms (payday is 13-16 ms of it); since #29 about 5 ms, as long as a step |
| one road edit (apply and next step's extra) | 36-46 ms | 10-11 ms |
| previewing a 100-cell street | 0.9 ms | 0.08 ms |
| loading | 180 ms (quadratic checks) | 175 ms, linear (decoding is 110 ms) |

A tick costs 7-10 ns per resident at 356,000 against 20-24 ns at 20,000: what grows with the city is the traffic (cars
are capped, `VEHICLES_PER_1000`), the people's days (`day::tick`, a tenth of the citizens a tick) and the bookkeeping.
A million detailed residents would cost about 7-9 ms a tick by the same slope (2.5 ms at 356,000 plus 7-10 ns per
extra resident): at 12x, 16 ticks a frame, 144 ms a frame. **Every citizen simulated in full is out of reach; levels of
detail are needed (section 4).**

## 2. The map

### How large

Residents per hectare (ha = 100 m x 100 m), measured in today's game (`million density`) and taken from Western
European towns:

| | residents / ha |
|---|---|
| the game today, level-3 housing, per ha of residential zoning (hierarchy city, 18,000) | 1,088 |
| the same, per ha of the built-up area (roads, jobs, parks included) | 411 |
| the dense yardstick city (356,000), per ha of the whole built-up box | 1,025 |
| perimeter blocks of 4-5 storeys round courtyards (Gründerzeit, Haussmann), net | 300-600 |
| post-war slab blocks in green space, net | 150-300 |
| rendered terraces, net | 80-150 |
| semi-detached houses, net | 30-60 |
| whole cities: Paris 210, Munich 47, Berlin 41 (their whole area, forests included) | |

The game's housing was two to four times as dense as the European forms it should look like (an 8 m cell of level-3
housing held 18 residents: 2,800 per hectare of building). Since stage 8 (#101) each form is inside its European
range on the lot it grows on: rows of a perimeter block about 530 residents per hectare net, terraces 120-165, houses
90-130 on the scripted grid's shallow lots and 40-60 on garden lots; the avenue city holds about 300 per hectare of
zoned housing land, and a town of 10,000 stands on 38 ha of housing lots instead of 11 (`docs/simulation.md`,
"Densities"). The owner's look (perimeter blocks in town, terraces and
semis at the edge, a share of slabs in green space) gives, for a million residents:

| form | share of residents | net density | residential land |
|---|---|---|---|
| perimeter blocks | 45 % | 400 / ha | 1,125 ha |
| slab blocks in green | 15 % | 250 / ha | 600 ha |
| terraces | 25 % | 120 / ha | 2,083 ha |
| semis | 15 % | 45 / ha | 3,333 ha |
| | | | 7,141 ha |

Housing is about 45 % of a European city's built-up land (streets about 20 %, work and shops 20 %, parks and public
land 15 %), so the city needs about 15,900 ha: **a map of about 12.5 km x 12.5 km** (63 residents per ha gross,
between Munich and Paris). That is **1,536 x 1,536 cells of 8 m, 36 times
today's area**. At today's game densities the same million would fit on 5 km x 5 km; the densities are a balance
decision (`europe-*` stages), the map size follows them.

### Terrain, cells, coordinates

- **Cells**: 2.36 million world cells. Since stage 2 (#95) the map's size is the world's (`World::map`, saved in block
  20); the road cell index and the block and spatial tiles keep only what holds something, the other whole-map arrays
  are sized by the world's map and none is made again whole on an edit (`docs/architecture.md`, "The map's size").
- **Coordinates**: sim metres in `f32`. The spacing of `f32` is 0.24 mm at 2 km, 0.49 mm at 6 km and 0.98 mm at 12 km,
  while `geom::POS_EPS`, the tolerance of "same position" and "on a segment", is 1 mm. Measured (`examples/precision`:
  a street grid, curves crossing streets and each other, a T onto a curve's middle, part of a curve removed, a short
  street split twice and 300 random curved streets, laid at 0.06, 1, 2, 4, 6, 8.3, 10.5 and 11.3 km on the largest
  map): the same graph at every site with the 1 mm tolerance, so nothing failed. Built: positions stay `f32` with a
  tolerance that scales (`geom::pos_eps`, three units in the last place, never below 1 mm: unchanged up to 2.8 km,
  4.4 mm at 12.3 km) as a margin for what the measurement did not try; piece-local positions are not needed for
  these maps. The determinism rules are unaffected (`libm`, fixed order). The renderer works in
  `f32` too (Bevy's `Transform`); at 12.5 km that is 1 mm, enough for drawing (jitter starts at tens of km).
- **Terrain**: flat today, one river (`gfx/water.rs`). A larger map is the place for a heightfield per piece; it is
  not needed for the scale itself and is left out of the stages.

### 2.2 The map in pieces

One grid of **pieces of 512 m (64 x 64 cells): 24 x 24 = 576 pieces** organises the simulation's derived state, the
drawing and the save:

![The 12.3 km map in 512 m pieces, today's 2 km map, a detail area and its ring](scale/map-pieces.png)

- **Simulation**: today's tile indices (`spatial::TileIndex`, 32 m tiles) and derived arrays become per piece; an edit
  rebuilds the pieces it touched (the change log of `scale-2-edits` already says which). The rules see one map.
- **Drawing**: road and land chunks (128-256 m) group into pieces; a piece far from the camera is drawn as one merged
  mesh (section 6); pieces stream in and out of the caches by distance.
- **Saving**: the save keeps one body (compatibility), the per-piece parts are extension blocks (section 8).

## 3. What scale-1 and scale-2 already give

- Spatial indices for previews, clearing, bulldozing and zoning lookups visit only what is near (in id order, so
  results did not move).
- An edit re-plans only the cars and walkers near it, keeps junction inputs, driving tables and arc tables across a
  load, and re-samples only changed road pieces.
- `World::changes_since` says what each change touched; `gfx/follow.rs` turns it into dirty chunks per cache and one
  shared, ordered rebuild budget (`follow::REBUILD_MS`).
- Since stage 1 (#94, #127) a road edit redoes only what it touched: the walking network by road and junction part,
  kerb and lot spaces, driving tables, zoning's connected land and the road index, `blocks::resolve`'s context
  through the spatial indices, the service networks, and in graphics the road layout, chunk hashes, junction
  furniture, land fits and the greens' faces (`docs/performance.md`). On the yardstick's largest city (77,000
  residents since the European forms) one edit went from 37 ms to 4-5 ms of simulation time (apply plus the next
  step's extra), a load from 3.9 s to 0.66 s.
- Since stage 3 (scale-6-lean) the grids of lots are local too: an edit redoes the roads of a grid only when one of
  them leaves it (7 roads an edit instead of the 2,300 of a whole standard-map grid or 17,000 on the 8 km map), and
  the blocks, grids and lattices near an edit are found through kept indices; growth's candidate lists follow the
  cells that changed; only the junctions whose roads changed (and the rings) are built again, and only the queues
  that hold cars are emptied; the scripted player looks for river sites only near the river. One edit (apply):
  standard map 55 to 2.3 ms at 78,000, 8 km map 191 to 4 ms at 104,000 and 913 to 7 ms at 306,000. What still
  visits everything per edit: a check of each segment and node slot's signature (`Derived::ensure_roads`, the
  junctions' and zoning's record of what changed), the roads' blocks bookkeeping (`blocks::sync`'s comparison of
  every road with what its blocks were made for), and a light look at every car (its route against the changed
  pieces, by slot) and every walker (the box round the changed places first): under 1 ms each at 306,000.

- The fields (air, noise, ground pollution, land value: `crates/sim/src/fields`) already live in the 512 m pieces of
  2.2: 32 x 32 cells of 16 m each, made only round what is built, a fixed slice of each piece's cells a tick. On a
  12 km map the cost follows the built city, not the map; the cell count per tick is fixed per piece that exists.

## 4. Citizens at more than one level of detail

`day::tick` steps every citizen the same way today. A million needs three levels:

![Citizens at three levels of detail](scale/levels-of-detail.png)


| level | who | what is kept | cost measured |
|---|---|---|---|
| **0, on the street** | households in the **detail area** (the pieces round the focus, about 3 x 3 km) | everything as today: citizens, cars and walkers with bodies, trips on the road | today's sim: 7-24 ns per resident a tick, 435 B per resident |
| **1, individual, off the street** | households in a ring round the detail area | the citizen records (`Citizen`, `Household`), days and life events as today, every trip timed off screen (the "off screen" trips the game already has) | the same records (224 B a citizen, 304 B a household), no car or walker; `day::tick` cost only |
| **2, a count in a flow** | everyone else | per citizen 12 bytes: home and work district, the minutes they leave for work and for home, the commute's length, where they are | prototype: 26 B a citizen with its departure index; a day of a million in 14-19 ms, under 1 µs a tick on average, 0.45-0.55 ms at the busiest minute |

The prototype (`million flows`) keeps the level-2 citizens in arrays, indexes their departures by minute and, each
minute, moves those leaving into a flow between districts and schedules their arrival; the flows are the traffic they
put on the main roads (section 5).

- **Who decides**: the detail area is **state**, set by a command (`Command::SetFocus { piece }`, sent by the game
  when the camera settles somewhere else), taking effect at the next whole hour. It is in the save and in a replay, so
  the simulation stays deterministic whatever the camera does; two machines given the same commands agree.
- **Moving between levels without the totals jumping**: what the player sees as totals is owned by the household,
  whatever its level: money and its ledger, the job (a job place counts as filled at every level), membership,
  ages. Going down (0 to 1 to 2) only forgets what is not totals: positions, the car and walker bodies (a trip under
  way finishes off screen, as `day::continue_off_screen` already does), schedules (replaced by the household's two
  minutes). Going up regenerates the individuals deterministically from the household's seed and its compact record
  (the generation code of `households::adopt`, which already turns old member counts into citizens), places them where
  their schedule says, and lets them start trips at their next departure. The traffic a level-2 commute puts on a
  road is the same expected load whether it is a body or a flow (section 5), so congestion does not jump either.
- **What is deterministic**: levels change only at hour boundaries and only by state; level-2 stepping is integer
  counting in a fixed order; regeneration draws from per-household seeds, not from `world.rng`'s running stream.
- **The seam in the code**: `day::tick`, `life::night` and `households::arrivals` gain a level check per household;
  `inspect` answers for level-2 households from their record. The first stage (8.3) adds the level field with every
  household at level 0, which must leave the checksum where it is.

## 5. Traffic at that size

- **Route planning** (`million routes`): on a 2 km street grid, A* between random points costs 20 µs and 482
  expansions; on a 12 km grid, 754 µs and 17,820 expansions, more than seven ticks of today's budget
  (`PATH_EXPANSIONS_PER_TICK` 2,500) for one trip. Through 1 km districts (A* to the edge of the first district, a
  search over the 144-district graph, A* from the last district's edge) it costs 20 µs and 555 expansions whatever
  the size. Plan: **two-level routing**, districts of about 1 km with their crossing times kept up to date from the
  segment loads (per piece, after edits), streets only at the ends. A trip of level 0 uses it; level 1 and 2 trips
  never plan streets at all.
- **Loads**: a million residents make about 2.5 million trips a day, 130 a tick. Only level-0 trips (the detail area,
  some 5-10 % of the city) become cars with bodies (today's cap of 125 per 1,000 residents applied to the detail
  area). Flows of levels 1 and 2 are assigned to the district graph's main links (avenues and highways) as cars per
  hour, added to `RoadSegment::load` as background traffic that routing costs and the traffic overlay see.
- **Junctions**: full junction simulation (signals, gaps, boxes) only in the detail area; elsewhere a junction's delay
  is a volume-delay function of its flows (the same `ROUTE_*` waits routing uses now).
- **Far away**: a district's traffic is its flows; drawn as cars spawned along the main roads near the camera's view
  from the flow rates (no route, no rules), so a busy avenue far away looks busy.

## 6. Drawing it

![What is drawn at which distance](scale/draw-distances.png)


| distance | buildings | roads and land | trees | cars and people |
|---|---|---|---|---|
| 0-150 m | near models (today: `near_distance` 150 / 110 / 0 m by quality) | chunks, full detail | near | near models; people to 130 m |
| 150-450 m | middle models | chunks | near | far models; people to 420 m |
| 450 m-1.5 km | far models (today `LOD_DISTANCE` 430-470 m) | chunks | far (600-650 m) | far cars on main roads only |
| 1.5-5 km | one merged mesh per 512 m piece: footprints extruded to height, roofs by colour, no windows | merged per piece, no markings | one textured canopy mesh per piece | none |
| over 5 km | piece silhouettes and the ground | ground by use | none | none |

- **How many of the million are on screen**: measured shares in the yardstick city in the morning rush: 1.9 % of
  residents on foot, 0.7 % in cars. At the planned 63 residents per hectare, the land within 420 m of the camera
  (0.55 km², as far as people are drawn) holds about 3,500 residents: some 65 people and 25 cars, whatever the size
  of the city. Cars on main roads are drawn to 1.5 km (7 km², 44,000 residents, about 300 cars). So **people and cars
  on screen stay in the hundreds**; what
  grows is buildings (about 100,000 at a million) and land.
- **Budget on a mid-range card (GTX 1080)**: today 90 fps at 20,000 residents drawing about 7,000 buildings as
  instances in a few hundred shared meshes. A million keeps the near and middle bands as today (they hold the same
  number of buildings at the same density) and adds at most 576 merged piece meshes: one draw call each, built once
  per piece version and rebuilt within `follow::REBUILD_MS` after an edit there.
- **Streaming**: the gfx caches keep only pieces within the far band in memory and build them nearest first, with the
  rebuild budget, as the camera moves (the same dirty-chunk mechanism, marked by distance instead of by edits).

## 7. Memory

![Routing, memory and step cost measured](scale/measurements.png)

Measured (`million memory`, the yardstick's snapshots):

| | today |
|---|---|
| per resident, everything that comes with one (slope from 25,000 to 356,000) | 435 B in memory, 151 B in the save |
| `Citizen` / `Household` / `Building` / `RoadSegment` / `RoadNode` / `Vehicle` / `Walker` records | 224 / 304 / 88 / 112 / 32 / 120 / 144 B, plus what they point to |
| the 356,000 city | 166 MB in memory, 55 MB save |

A million detailed: about 450 MB and a 150 MB save. With levels: detail area of about 60,000 residents at 435 B
(26 MB), a ring of 150,000 at level 1 (65 MB), 790,000 at level 2 at 26 B (21 MB), about 100,000 buildings (9 MB plus
models shared), 50,000 road pieces (6 MB): **about 130 MB in memory and a save under 40 MB** (level 2 saves its 12
bytes a citizen; the departure index is rebuilt on load).

### Memory by part (scale-6-lean)

Measured by heap bytes under a counting allocator (`World::drop_part` drops one part after another and the bytes
each frees are counted; the probe lives outside the workspace, which forbids `unsafe`), after a load and 1,200 steps,
on the standard yardstick's last snapshot (80,700 residents, 2,281 road pieces) and the 8 km map at 305,600:

| part | 80,700: MB | B/resident | 305,600: MB | B/resident |
|---|---:|---:|---:|---:|
| citizens | 36.8 | 456 | 144.2 | 472 |
| households | 17.4 | 216 | 69.5 | 228 |
| junctions (geometry, movements, signals) | 8.9 | 110 | 67.9 | 222 |
| parking (spaces, occupancy, car trips) | 6.9 | 86 | 50.7 | 166 |
| walking network | 4.7 | 58 | 39.1 | 128 |
| zoned land: connected land (derived) | 3.2 | 40 | 32.7 | 107 |
| junction tables worked out | 19.8 | 245 | 28.5 | 93 |
| services | 4.3 | 53 | 27.6 | 90 |
| zoning: lattices, cells, blocks | 2.1 | 27 | 26.0 | 85 |
| people (statistics, records) | 5.2 | 64 | 21.0 | 69 |
| road cell index (derived) | 2.2 | 27 | 17.9 | 59 |
| buildings (and their growth records) | 4.8 | 60 | 25.2 | 82 |
| fields | 1.1 | 13 | 14.1 | 46 |
| other derived (buildings' index, driving lanes, junction inputs, route tables, ...) | 4.2 | 52 | 30.8 | 102 |
| walkers, vehicles, trips, roads | 3.1 | 36 | 13.3 | 43 |
| **all** | **106.7** | **1,322** | **513.6** | **1,681** |

- A load used to work out every junction's tables for every pair of vehicle sizes (225 MB, 737 B a resident at
  305,000; 409 B at 80,000). It now works out those of the junctions vehicles are in or coming to, and the others the
  first time the driving step asks (pure functions of the junction, so nothing else changes): 22 MB after the load,
  28.5 MB after 1,200 steps (6,907 of 94,140 tables), none made in the first step and at most 8 in any later one.
- The 435 B a resident of the table above is out of reach for residents in full detail: the citizen and household
  records with what they hold are already about 680-700 B a resident (a `Citizen` is 232 B in its slot plus its own
  lists; a household 304 B plus its lists, one for about two residents), and they are the save's body, which keeps its
  layout. The 435 B was a resident-set slope, which under-counts (freed memory is reused). Getting near it needs the
  levels of detail of section 4 (levels 1 and 2 keep a few bytes per citizen off the street), not a leaner level 0.
- Cheap next steps not taken: the road cell index as one sorted list instead of a hash map of lists (about 40 of its
  59 B), the connected land's per-front counts packed (about half of its 107 B).

### The game on the 8 km map (scale-6-lean, software renderer)

Runs of the game on the 8 km snapshots ended the sandbox: the kernel's out-of-memory killer took the game at
10.2 GB private and 4.6 GB shared memory on a 16 GB machine. Heap profiles (`heaptrack`) of the windowless benchmark:

- at 104,000, High: 7.9 GB of tree meshes (`gfx/trees.rs`: near and far meshes for every chunk of the whole map, and
  an 8 km map is mostly open land);
- at 306,000 (with `CITYSIM_NO_TREES=1`, High or Low): 8.1 GB of road meshes within 8 s of the start, nearly all
  street furniture (`road_geom::road_detail`), every chunk built at once while the scene loads;
- at 104,000 without trees the game holds 10.2 GB resident, 2.1 GB of it in 11,500 meshes (150,000 mesh entities,
  17 million triangles).

Frame CPU at 104,000 (no trees, 320 x 180, `CITYSIM_SYSTEM_TIMES`, the first frames after the scene is ready): a
frame takes about 7.4 s, nearly all of it the software rasteriser (`render_graph`); the main thread 122 ms (the
simulation 51 ms of it: the 8 km city's step), the render thread 39 ms. By system, mean (most of it the first
frames' remaking): `roads::rebuild_roads` 441 ms (3.5 s in one frame), `buildings::sync_buildings` 189 ms,
`signals::sync_junctions` 24 ms, `greens::update_greens` 18 ms, `greens::parks` 15 ms, `buildings::swap_near` 6 ms,
`roads::update_layout` 5 ms, `cells::warm_fits` and `cells::follow_fits` 4 ms each. At 306,000 the game does not fit
in memory on this machine. Drawing a large map needs section 6 first: meshes by distance (pieces streamed in and
out), furniture and trees only near the camera, and the CPU copies of uploaded meshes dropped.

## 8. The order to build it in

Each stage leaves the game playable, has a measurable goal on the yardstick, and is written as an issue to file. The
first two can start now and in parallel; the rest follow in order.

1. **Every road edit local on any map size.** The passes that are still whole-network on a road edit become per piece
   or incremental: the walking network (update the pavements and crossings of changed pieces; keep the numbering of
   the rest), `Derived::ensure_zoning` and the road index's per-map arrays, `blocks::resolve`'s context (persistent
   indices beside blocks and buildings), the greens' face walk, the road layout and chunk hashes in gfx, junction
   furniture, `LandShapes`. Goal: one road edit under 1 ms of simulation time and every gfx frame within
   `follow::REBUILD_MS` at 356,000 residents on the yardstick, and the same on a map four times larger.
2. **The map size as a world parameter.** `MAP_CELLS` becomes the world's (saved in an extension block, 256 for old
   saves); the highway stub, tile counts, buckets and whole-map arrays follow it; positions become piece-local or the
   tolerances scale with the map (section 2). Goal: an 8 km map (1,024 cells) that loads, grows a yardstick city of
   1 million at today's densities and steps with per-tick costs per resident no higher than at 356,000; all saves of
   today load unchanged.
   *Built (#95):* the map is `World::map` (block 23), positions keep `f32` with `geom::pos_eps`, a new game offers 2 to
   12 km. Measured on the 8 km map (`CITYSIM_SCALE_MAP=1024`, release, 8-core sandbox): the yardstick grew to 306,000
   residents, not a million (about 30,000 a game day and a game day of 8-9 minutes of computing at that size: the
   million would have taken some ten hours more); a tick costs 32.9 ns per resident at 104,000 (a city still laying
   out land), 23.8 ns at 204,000 and 24.4 ns at 306,000, against 23.7 ns at the standard map's largest city (77,000);
   memory 2.2 KB per resident (659 MB at 306,000, about 230 MB of it junction tables worked out at load); one road
   edit there costs 0.2-1.4 s, because an edit redoes every road of a grid of lots and the yardstick's grids reach
   hundreds of blocks (`docs/performance.md`).
3. **The level-of-detail seam for citizens.** A level per household (all at level 0), the focus as state
   (`SetFocus`), level 1 (records without trips on the street). Goal: the pinned checksum does not move with every
   household at level 0; with a focus of 3 x 3 km on the 1-million yardstick city, a tick under 3 ms on average and the
   midnight step under 1.5 times the average.
4. **Level 2: citizens as flows.** The prototype's representation in the simulation, promotion and demotion at hour
   boundaries, totals owned by households. Goal: a million residents in under 150 MB, a tick under 2 ms on average,
   money, jobs and trip counts continuous across a focus change (a test moves the focus every hour for a week and
   compares the totals with a run that never moves it, within 1 %).
5. **Traffic by district.** Two-level routing over 1 km districts, flows on main links as background load, junction
   delays from flows outside the detail area. Goal: route planning under 50 µs a trip on a 12 km map; commute times of
   the hierarchy scenario within 5 % of today's at today's size.
6. **Saves in pieces.** Per-piece extension blocks, level-2 households in their compact form, the body kept loadable
   by older builds (they see the detail area's households and an empty rest). Goal: the 1-million city saves in under
   40 MB and loads in under 2 s; every save of today loads.
7. **Drawing far pieces.** Merged piece meshes for 1.5-5 km, silhouettes beyond, caches streamed by distance with the
   rebuild budget, ambient traffic on far main roads from flows. Goal: 60 fps on a GTX 1080 viewing the whole
   12.5 km map of a million at High; no frame over 33 ms while the camera crosses the map.
8. **European densities.** Capacities per form (perimeter blocks, terraces, semis, slabs) tuned to the net densities
   of section 2 (with the `europe-*` work). Goal: the hierarchy scenario's residents per hectare of residential land
   within the European ranges.

## 9. What must change in the save format

- A world map size (extension block; 256 when absent).
- Per-household level and, for level 2, the compact record (12 bytes a citizen: home and work district or building,
  schedule minutes, commute length, place); level-2 households have no citizens in the body.
- The focus (`SetFocus`) and the time its level changes take effect.
- Per-piece blocks for what is large (cells, buildings, households by piece), so a load can decode in parallel.
- The rule of `save/mod.rs` holds: new fields go into new extension blocks; an older build loads a newer save with
  what it knows (the detail area's households in the body).

## 10. Risks

- **Totals at the seams.** Jobs, money and traffic must not jump when the focus moves. The test of stage 4 is the
  judge; the design keeps every total on the household so no level computes it differently.
- **Rules that need neighbours.** Shopping, errands and deliveries pick places by distance today (`day::choose`); at
  level 2 they become flows by district. Places of level-0 people may be in level-2 districts: they must still find
  shops open and stocked (shop stock is a building total, kept at every level).
- **Floating-point positions on a big map** (section 2): changing to piece-local positions touches every geometry
  function; doing it before the map grows avoids chasing tolerance failures later.
- **Save compatibility.** Older builds must keep loading newer saves; with most citizens outside the body they load a
  much smaller city. That is allowed by the rule but should be said in the release notes.
- **Picture changes.** Merged far meshes and streaming change pixels at a distance; they need picture comparisons and
  a look at the far band from typical camera heights.
- **The machine.** These figures are from a cloud machine whose speed varies; the GPU budget of section 6 needs the
  owner's card (`scripts/perf-check.sh`).

## 11. Issue #40, split

The stages of section 8, as issues to file (title, then the paragraph to paste):

1. **Every road edit local on any map size** — section 8.1.
2. **The map size as a world parameter** — section 8.2.
3. **A level-of-detail seam for citizens (detail area as state)** — section 8.3.
4. **Citizens as flows outside the detail area** — section 8.4.
5. **Traffic by district: two-level routing and background flows** — section 8.5.
6. **Saves in pieces with compact households** — section 8.6.
7. **Drawing far pieces as merged meshes; caches streamed by distance** — section 8.7.
8. **European densities by building form** — section 8.8.

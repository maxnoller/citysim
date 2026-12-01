# The simulation

`crates/sim` (`citysim_sim`) holds all game state and every rule. This page is the contract between it and the game's
graphics (`gfx`) and interface (`ui`): what the state means, which commands change it, and which read functions to
use. Numbers in `balance::NAME` live in `crates/sim/src/balance/<topic>.rs` and are re-exported as `balance::NAME`.
Module paths are the public ones (`junction::junction_view`, `walk::walker_of`, `drive::vehicle_pose`, ...); the
modules are directories with submodules, re-exported at the old paths.

## The model in short

- `World` holds everything: `seed`, `rng`, `time`, `roads`, `buildings`, `households`, `vehicles`, `citizens`,
  `economy`, `demand`, `stats`, `versions`, `traffic` (trips, junction states, queues), `growth`, `people`
  (population bookkeeping and statistics), `zoning`, `walking` (people on foot), `parking`, `services` (city
  services: who lacks what, the networks), `fields` (air, noise and ground pollution, land value) and a private cache
  of derived indices
  (not saved, ignored by `==`).
- State changes only through `World::apply(Command)` and `World::step()`. `World::preview(&cmd)` validates a command
  without changing anything; it is `Ok` exactly when `apply` would be, and reports the same cost and cells
  (`Outcome` is `Preview`). A refused command changes nothing.
- `World::step()` advances one tick, in this order: zone blocks follow roads edited directly, the clock advances,
  the stations' reach up to date (`services::ensure_cover`), demand, growth, midnight booking (on a new day), the hourly
  money, city services shared out (`services::tick`, every `ROUND_TICKS`), fire, police and health
  (`services::civic_tick`, every `INCIDENT_CHECK_TICKS`), parking spaces up to date (`parking::ensure`),
  households and citizens, goods errands, `walk::prepare`, traffic, `walk::tick`, cars looked after
  (`day::parking_tick`), the fields (`fields::tick`, a slice of the map), statistics.
- `World::command_scratch()`: a copy of the parts commands read and change (roads, zoning, buildings, growth
  bookkeeping, money, clock) without people or traffic, for checking a plan of several commands ahead; previews and
  results on it are what they would be on the world. A field that commands start to read must be copied there too.
- `World::roads_edited()`: call after changing `world.roads` directly (tools, tests); bumps `versions.roads` and
  remakes the zone blocks (buildings now under a road go).
- Determinism: no Bevy; the only randomness is `world.rng`. Identical inputs give identical worlds on every machine.
  `IdMap` (slotmap-like) serialises its free list, so a loaded world hands out the same ids as the original. The
  pinned checksum in `crates/sim/tests/determinism.rs` moves with any rule change, any change in the order of random
  draws or float operations and any save-layout change: update it only together with such a deliberate change.
- `World::check_invariants()` (road graph, blocks, cells, buildings on their cells with frontage) and
  `check_sim_invariants()` (households, citizens, occupancy, money, vehicles) are for tests and debugging.

## Map, coordinates and time

- The map is `World::map` (`MapSize`) cells square of `CELL_SIZE` (8 m): the standard map `MapSize::STANDARD` is
  `MAP_CELLS` (256) cells, `MAP_SIZE_M` = 2,048 m; a new world may be larger (`World::new_on(seed, map)`, a multiple of
  64 cells from 256 to `MapSize::MAX_CELLS` 1,536, `MapSize::CHOICES` 2 to 12 km). Every index, check and bound
  follows the world's size (`MapSize::contains`, `Cell::in_map`, `CellRect::clamp_to`); `MAP_CELLS` and `MAP_SIZE_M`
  mean the standard map only. Cell `(x, y)` has its centre at `((x + 0.5) * 8, (y + 0.5) * 8)` m. Sim `(x, y)` is
  Bevy `(x, 0, y)`.
- Positions are `f32` metres everywhere. "The same position" and "on a segment" (`geom::same_pos`, `on_segment`)
  allow `geom::pos_eps`: 1 mm (`POS_EPS`) up to 2.8 km from the origin, three units in the last place beyond (4.4 mm at
  12.3 km). `examples/precision.rs` lays the same road work at 0.06 to 11.3 km on the largest map and finds the same
  graph everywhere.
- Traffic drives on the right. The right of a unit direction `d` is `(-d.y, d.x)` (`junction::right_of`). Headings
  are `atan2(dy, dx)` in sim axes.
- A new world has a highway stub entering at the middle of the west edge (`World::highway_entry_cell`), cells
  `(0, 128)..=(11, 128)` on the standard map (`balance::HIGHWAY_STUB_CELLS` 12); `roads.entry` is its outer node. It cannot be removed or rebuilt; the highway can be built on from it (#115).
- One tick is 1/20 s (`TICKS_PER_SECOND` 20). Anything that moves (cars, people on foot) moves in real time: speeds
  are real m/s.
- The calendar is compressed: a day is `balance::DAY_MINUTES` (16) real minutes at 1x, `TICKS_PER_DAY` 19,200,
  `TICKS_PER_HOUR` 800 (40 real seconds). A drive of 40-90 s is 1-2¼ in-game hours on the clock; the interface
  shows a trip's duration as travel time (below). New games start at 09:00 (`START_TICK_OF_DAY`).
- **Two times, on purpose** (#50). Movement is real time, so it looks right on screen and a trip takes as long as in
  life (a 300 m walk at 1.75 m/s, 2 min 50 s; a 1 km drive across town about 2 minutes). The calendar is the day's
  rhythm, 90 times faster, so a city grows at a playable pace and its routines (shifts, lunch, evenings) fit a
  16-minute day; meanwhile that walk moves the clock on by 4 h 17 min. No walking pace or day length makes both read
  right: a pace fast enough for the clock looks like sprinting, a day long enough for the walk halves the traffic a
  layout must carry per real minute and slows growth. So: trips are shown and judged in travel time (the interface
  shows "2 min 50 s", `ui::people::travel`; commute happiness and the delay factor were already in vehicle seconds),
  the clock shows when people leave and arrive, and people plan by the clock (they leave early enough; walks are
  limited to what fits a day: `WALK_MAX_H`, `WALK_COMMUTE_MAX_H`, `LUNCH_WALK_MAX_TRIP_H` in-game hours at their
  pace, besides `WALK_MAX_M`).
- `DAY_SCALE` (4) is the day's length over an earlier 4-minute day: every per-day amount of money and every rate that
  sets the city's pace (growth, moving in, wages, rents, taxes, upkeep, services, exports) is scaled by it, so the
  pace per real minute stays the same (a sensible player reaches about 5,000 residents in about 30 real minutes at
  2.5x). Routines stay per day.
- One in-game day is one year of age (`DAYS_PER_YEAR` 1); a week is 7 days. Daily things (taxes, upkeep, wages, rent,
  abandonment, households giving up) happen at midnight; demand, growth and moving in run continuously.
- `SimTime { tick, day, tick_of_day }`, `hour()` (0..24), `seconds()`.

## Version counters: what renderers rebuild on

`world.versions` (each starts at 1 and is bumped on change):

- `roads`: the road graph, curves or kinds changed; also a roundabout set or removed (its junction is rebuilt).
  Junction geometry, turn pockets, the walking network, zebras and ring geometry all follow it.
- `grid`: any zone cell or block changed (zone, occupant, blocked state).
- `buildings`: a building added, removed, or a drawn field changed (kind, footprint, level, facing, seed); occupancy
  changes do not bump it.

Other change markers: `traffic.control_version` (a junction's control changed; routing costs follow),
`walk::network(world)` returns `None` until the network is built for the current roads. Signal aspects, vehicles and
walkers are live state: read them every frame. Segment ids can vanish on road edits (a split keeps the id for the `a`
half): always re-check ids held across frames.

## Curves (`curve`, re-exported `Curve`, `Pose`)

- `Curve { p: [[f32; 2]; 4] }`: a cubic Bézier in sim metres (start, two handles, end); a straight road is a straight
  curve. `Curve::straight(a, b)`, `Curve::new(..)`; tool constructors `from_tangents(start, start_dir, end, end_dir)`
  (arc fit, `None` for an S-bend), `through_corner(start, corner, end)`, `continuing(start, dir, end)`.
- Lengths are arc lengths. `length()`, `pose_at(d, offset) -> Pose { pos, dir }` (`d` metres along, `offset` metres
  to the right), `point_at`, `nearest(p) -> (d, distance, point)`, `split_at(d)`, `sub(d0, d1)`, `reversed()`,
  `intersections(&other)`, `self_intersection()`, `min_radius() -> (radius, d)`, `start_dir()`, `end_dir()`,
  `is_straight()`, `bounds()`.
- For meshing: `flatten(tol)` (centre-line polyline within `tol` m) and `flatten_offset(offset, tol) -> Vec<(d,
  point)>` (kerbs, lane lines, pavements).

## Roads

### Kinds (`RoadKind::{Street, Highway, Avenue}`)

| | Street | Avenue | Highway (stub only) |
|---|---|---|---|
| Lanes each way (`lane_count`) | 1 | 2, plus a left-turn pocket lane 2 | 2 |
| Lane centres, m right of the centre line (`lane_offset_m`) | 1.4 | 5.125 (kerb), 2.375; pocket 0.0 | 4.35, 1.55 |
| Half carriageway width (`half_width_m`) | 2.75 | 6.5 (2 m median, ±1 m) | 6.0 (2.8 m lanes: two lorries side by side) |
| Speed limit | 11.1 m/s (40 km/h) | 16.7 m/s (60 km/h) | 27.8 m/s (100 km/h) |
| Build, $ per cell (8 m) | 45 (`ROAD_COST_PER_CELL`) | 52 (`AVENUE_COST_PER_CELL`) | - |
| Upkeep, $ per cell per day | 4 | 6 | 4 |
| Tightest centre-line radius (`min_radius_m`) | 12 m | 24 m | 24 m |
| Pavement each side (`walk::pavement_m`) | 1.25 m | 1.5 m | none |

- Lane 0 is the kerb lane; higher indices are further left. Lanes beyond `lane_count` clamp to the leftmost lane,
  except an avenue's pocket lane (`pocket_lane()` = `Some(2)`), which lies in the median
  (`median_half_width_m()`: avenue 1.0, else 0).
- `reserve() -> Reserve { left, right }` (#35): the land a road keeps clear of buildings and zoning, kerb line to
  centre line on each side of travel `a -> b`: its real width, carriageway, kerb bays, pavements and cycle tracks.
  Street 6 m each side (12 m: 5.5 m carriageway, 2 m bays, 1.25 m pavements), narrow street 4 m on its left and 6 m
  on its right where its one row of bays is (10 m), pedestrian street 4 m (8 m), avenue 9.1 m (18.2 m: 13 m
  carriageway, 1.5 m pavements, `AVENUE_CYCLE_M` 1.1 m cycle tracks), highway 6.5 m (`HIGHWAY_SHOULDER_M`). Zoning's
  first row starts at the kerb line and a building nearer stands in the road's way, so lots end where the drawn
  pavement does (gfx no longer fits them clear of the road). `Reserve::band(curve)` is the reserve's middle line,
  `half()` its half width (what `buildings_in_reserve` and the cells under a road measure from).
- `RoadSegment::reserve()`: the kind's, or `Reserve::LEGACY` (4 m each side: a road on the cell lattice takes one row
  of cells, as every road did) for a road of a save from before road widths (`RoadSegment::legacy_reserve`, saved in
  block 19; a save without it has every road so). Such a road keeps that reserve, and the pieces a split makes of it
  too, until it is rebuilt or changes kind, so an older town loads with exactly the lots it had; a face with such a
  road on it is laid out as before (a grid or per-road lattices, never rows along every side). gfx fits lots clear
  of the drawn road beside these roads only. `World::use_old_reserves()` (tests of the world grid's rules and of the
  older formats) lays every road out so.
- Roads are priced and kept up by the metre (`cost_per_m`, `upkeep_per_m` = per cell / 8). Upgrading a street to an
  avenue costs the price difference; downgrading is free (no refund). `rank()`: street 0, avenue 1, highway 2 (higher
  wins priority). Variants are only ever appended (saves store the index).

- The highway and ramps (#115). `RoadKind::Highway` is buildable (`HIGHWAY_COST_PER_CELL` 140): the player builds it
  on from the stub. Only the stub (the highway piece at `roads.entry`, `RoadNetwork::is_stub`) can never be removed,
  bulldozed or changed; highway built on can. `RoadKind::Ramp` (appended; written as `Street` in the body, block 12
  keeps it as kind 5): a 3.5 m lane each way and a shoulder, 60 km/h, `RAMP_COST_PER_CELL` 90, priority rank 1,
  nothing grows beside it, no pavements. A ramp may meet another road at `RAMP_MIN_ANGLE_DEG` (12°) where other kinds
  need `MIN_ARM_ANGLE_DEG`. Where a ramp meets the highway (`junction::build_geometry`): no U-turns and no ramp into
  another; a highway direction with the ramp on its right leaves onto it from its kerb lane only (diverge), and the
  ramp's traffic joins that direction into its kerb lane (merge), giving way as a minor road; with no bridges, ramp
  traffic may also cross to the far carriageway and the far carriageway turn onto the ramp, giving way. The highway
  arms are the major road. Nothing assumes one stub: the stub's end is an ordinary node (a two-road joint takes a
  grand ring, #135; three roads or more any control).
- European street kinds (appended; the save body writes them as `Street`, block 12 keeps them):
  - `RoadKind::Narrow`, the narrow residential street: one 4.5 m carriageway shared by both directions (lane centre
    1.1 m), 30 km/h, 1.75 m pavements, $32 a cell, upkeep $3, tightest radius 10 m;
  - `RoadKind::Pedestrian`: paved wall to wall, a 4 m way in the middle for the cars that reach its buildings (3 m/s),
    2 m pavements, $55 a cell; routes pay `PEDESTRIAN_THROUGH_S` (240 s) for every pedestrian street they pass along
    (`drive::build_route_delays`), so through traffic goes round and only trips to and from its buildings use it.
    Who may drive along it to its buildings is decided by a time window (#114, `traffic::routing::may_use_way`): a
    household's car to or from its home there and people moving in or out always, deliveries from 06:00 to 11:00
    (`DELIVERY_WINDOW_H`), nobody else. Any other car trip ending on it (`routing::resolve_end`, on departure and at
    every replan) ends 12 m into the nearest other road at the end nearer its door, where it parks; its people walk
    the rest. Where its way meets a junction a car turning in and one coming out are checked against each other at
    their real size, without the conflict tables' margins (`junction::build_tables(movements, ways)`), so the two
    right turns, whose paths do not cross, pass side by side as they do along the street.
  - Their reserves are their real widths (below). Priority rank 0, like a street.
  - Which zones grow fronting each kind: `RoadKind::grows(zone)`: streets and avenues every zone; narrow streets
    housing, houses, the town centre, shops and squares (no workshops); pedestrian streets the town centre, shops and
    squares. Growth candidates and lots follow it (`Derived::front_grows`).

### The graph (`roads`)

- `RoadNetwork { nodes, segments, entry, next_serial }`. `RoadNode { pos, segments }` (degree = `segments.len()`).
- `RoadSegment { a, b, kind, curve, serial, length, speed_limit, capacity: [f32; 2], load: [f32; 2] }`; per-direction
  arrays are `[a -> b, b -> a]` (`RoadSegment::dir(forward)`), `congestion_in(forward)` = load / capacity,
  capacity = length × lanes / `VEHICLE_SPACING_M` (6 m). `curve` runs from `a`'s position to `b`'s; `length` is its
  arc length; `serial` is build order (lower is older; split halves keep it).
- `speed_limit` is the kind's limit, lower on tight curves: `sqrt(CORNER_ACCEL × r)` (2.5 m/s²), never below
  `JUNCTION_SPEED` (9 m/s) (`roads::curve_speed_limit`).
- Helpers: `pose(from_a, offset)`, `pose_dir(forward, progress, offset)` (along travel), `nearest(p)`,
  `dir_from(node)`; `RoadNetwork::curve(s)`, `segment_ends(s)` (node positions: draw `curve`, not the chord),
  `nearest_segment(pos, max_dist) -> Option<(segment, from_a, distance)>`, `node_at(pos)`, `add_curve`, `split_at`.
- Draw roads from `world.roads` only.

### Road commands (`Command`, `Clone`, not `Copy`)

- `BuildCurve { curve, kind }`: a road anywhere, at any angle or curve. An end within `SNAP_NODE_M` (1.5 m) of a node
  joins it; an end within `SNAP_ROAD_M` (0.75 m) of a road splits it into a T, unless it lies within
  `CONTINUE_SNAP_M` (8 m) of that road's end and the new road leaves along the road towards it (under
  `MIN_ARM_ANGLE_DEG`): then it continues from that end (a click a little short of the end of the road it continues); every crossing splits both roads into a
  junction (diagonals may cross between cell centres). A straight curve laid exactly along a straight road changes
  that stretch's kind (redrawing a built piece as the other kind upgrades or downgrades it).
- `BuildRoad { from, to, kind }`: shorthand for a straight road between two cell centres (horizontal, vertical or
  45°). It alone produces `NotStraight`, `ZeroLength`, `OutOfBounds`, `BlockedByBuilding(Cell)`.
- `SetRoadKind { segment, from_m, to_m, kind }`: upgrade or downgrade part (`from_m..to_m` metres from `a`) or all
  (`0..=length`) of a segment, split at interior ends.
- `RemoveRoad { segment, from_m, to_m }`; `RemoveRoads { parts }` removes several parts (at most one per segment) as
  one road change, so zoning, junctions and indices follow once (undo of a large road goes in batches). Removal is
  never refused for money; the highway cannot be removed.
- `Bulldoze { min, max }` (world-cell rectangle) and `BulldozeArea { quad }` (convex quad, sim metres, either
  winding; `OffMap` for a corner that is not finite or lies more than a map's width off it, as for `ZoneArea`):
  road parts whose centre line runs inside and buildings overlapping it. Never refused for money;
  `BULLDOZE_COST_PER_CELL` ($1) per road or lot cell cleared (removing a road you just built also pays it).
- `Clearing(Box<Command>)` around `BuildRoad`, `BuildCurve` or `SetRoadKind`: see "Roads through buildings".
- `Refund { tick, amount }`: gives back, once, a payment a road command (or a roundabout) made for its road at `tick`.
  `economy.receipts` keeps the session's latest `RECEIPTS_KEPT` (512) payments, never saved, ignored by `==`; refused
  with `NoSuchReceipt` otherwise.
- Refusals carry the place (`CommandError::at() -> Option<[f32; 2]>`; `Display` gives the reason): `TooShort { at,
  length, min }` (any piece or split leftover under `MIN_SEGMENT_M` 4 m), `TooTight { at, radius, min }`, `SharpAngle
  { at, degrees, min }` (arms under `MIN_ARM_ANGLE_DEG` 25°), `TooManyArms { at, arms }` (over `MAX_NODE_ARMS` 6),
  `TooClose { at }` (closer than `MIN_ROAD_SPACING_M` 8 m beside another road away from where they meet),
  `SelfCrossing`, `BuildingInTheWay { at, building }`, `OffMap`, `InsufficientFunds { cost, money }`, `NoSuchRoad`,
  `NotANode`, `InvalidRoadKind` (the highway). `DiagonalCrossing` is never produced (kept for old matches).
- `Preview` for roads: `cost`, `road_cost` (the part paid for road, refundable), `demolition_cost`, `pieces:
  Vec<PlannedPiece { curve, kind, change: PieceChange::{New, Upgrade, Downgrade} }>` (the road as it will be, split at
  its nodes), `nodes: Vec<PlannedNode { pos, change: NodeChange::{End, Join, Split, Crossing} }>`, `length_m` (new
  metres), `new_pieces` / `upgraded` / `downgraded` (lengths in cells, rounded), `removed: Vec<Curve>`, `buildings`
  (demolished, id order), `cells` (world cells), `zone_cells` (zone cells on any lattice). `rings`: the roundabouts nearby the edit shrinks
  or turns back into junctions (see Roundabouts).
- A road command needs the money; daily costs may push money negative, and while money is below a command's cost the
  command fails (bulldozing and removal excepted).

### Roads through buildings

- `Building::gives_way_to_roads()`: the one rule for which buildings make way for road land. Every building grown on
  zoned land does (every building today); buildings a player places by hand would not. Anything that takes buildings
  down for road land asks it (roads, roundabouts).
- `World::buildings_in_reserve(curve, kind)`: the buildings whose lot footprint comes closer than
  `Reserve::half() - 0.05` to the reserve's middle line (`Reserve::band`), in id order, measured exactly as a road command measures what
  is in its way.
- `Command::Clearing(inner)`: the buildings in the new road's reserve that give way are taken down with it as the
  bulldozer takes them (residents leave the city, staff lose their jobs, the lot's cells under the road lose their
  zone, the rest of the lot keeps it), at the bulldozer's price (part of `cost`, `Preview::demolition_cost`;
  `Preview::buildings` lists exactly what goes). It needs the money for road and demolitions together. A building that
  does not give way still refuses it (`BuildingInTheWay`); any other inner command: `NotARoadCommand`. The plain
  commands are unchanged: a building in the way refuses them. A change of kind (`SetRoadKind`, or a straight road
  drawn along one) clears where the new kind's reserve reaches beyond the road's own (`Reserve::wider_than`): an
  upgrade from a street to an avenue takes down the buildings within 9.1 m of the centre line, listed in the preview
  as for a new road; its blocks are made again at the new kerb line. A downgrade needs nothing cleared and gives the
  land back: the blocks move in to the narrower kerb line and the cells there are zoneable again.
- A building whose yard alone is in the way stays: its lot keeps its front rows, as many as stay clear of the new
  road's reserve and at least the `BUILT_DEPTH` rows the building stands on (the cells behind are free again, their
  zone kept; those under the road lose it). `Preview::shortened: Vec<(BuildingId, Footprint)>` lists those lots with
  the lot each keeps; only buildings whose built part is in the way are in `Preview::buildings` and paid for.
  Shortening is free and does not change the building's capacity.
- Lots stay clear of every road's reserve (growth and restore move a rectangle over curved cells off the road,
  `growth::placed`), so a road that stood can always be built again while nothing else changed.

## Junctions (`junction`)

### Geometry

- Every node has one arm per attached segment, in `node.segments` order: `Arm { segment, dir, kind, setback, lanes_in,
  lanes_out, major, opposite }`; `dir` is the curve's tangent at the node. Junction state is kept per node in
  `traffic.junction_states`; `junction::junction(world, n)` returns it for nodes with three or more arms, and for a
  roundabout where two roads join.
- An arm's stop line sits `setback` metres from the node. At a junction (three or more arms) it lies
  `JUNCTION_MARGIN_M` (2.5 m) beyond the crossing carriageways, room for the zebra; at a bend `BEND_MARGIN_M` (0.5 m).
  Two pieces meeting at a kink of more than about 1.8° (`BEND_KINK_COS`) get a bend box sized to it. A degree-2 node
  where the lane count or the kind changes (highway end, avenue to street) gets a short merge box
  (`LANE_MERGE_TAPER_M` 14 m, split between both sides). A smooth join has no box: its path is a 0.5 m straight hop.
- A movement (`Movement { from_arm, to_arm, from_lane, to_lane, turn: Turn::{Straight, Right, Left, UTurn},
  preferred, curve, length }`) is a path from the stop line on an in-lane to the box edge on an out-lane, lane
  offsets included. Paths exist from every in-lane; `preferred` marks the lanes drivers use (kerb lane for right
  turns, inner lane for left turns, any lane straight on): draw only those for turn arrows. On multi-lane approaches
  lane `l` turns into lane `l` (double turns). Use `Movement::pose_at(d)` / `points(step)` for drawing.
- Conflicts are swept bodies (`junction::geometry::Sweep`): the body of a vehicle on a movement, as the chord between
  its front and rear on the path every 0.5 m (`Movement::chord_at`) from the line until its rear leaves the box, with
  `SWEEP_MARGIN_LEN_M` (0.35 m) and `SWEEP_MARGIN_W_M` (0.15 m) of room. Two movements conflict when those bodies can
  touch anywhere, merge into one out-lane, or one is a U-turn (a U-turn also conflicts with itself). Movements from
  one lane share its queue: they conflict only where a car following onto the other movement a body behind could
  touch the one ahead, and then follow each other in the box (clear distance 0). Tables come per pair of vehicle
  tiers (`drive::Body::tier`: cars, vans, long vehicles; 9 tables, `ClearTable::pairs`): a lorry's turn sweeps where a
  car's does not. A car on movement `o`, `dist` along it, blocks `m` until it is a step past the last place their
  bodies could meet (`JunctionState::blocks(o, dist, m, tier_o, tier_m)`, `conflict_for(a, b, tier_a, tier_b)`;
  `clear_after` is derived, built on load and with the junction), so two conflicting cars may share a box, never while
  both are still in each other's way.
- Set-back stop lines (`JunctionState::lane_hold(arm, lane)`, `build_wait_limits`): where a long vehicle's turn sweeps
  over the spot where cars wait in another lane, that lane's line is further back (as far as needed, at most
  `MAX_STOP_SETBACK_M` 6 m), for everyone. Only the movements long vehicles make count (preferred movements, never from
  a pocket, left from the inner lane where the arm has a pocket, never to or from a pedestrian street: deliveries there
  come by van); the waiting spot faces along its lane. A lorry that
  could not reach its lane and drives a movement lorries do not make enters only while no car stands in the lanes it
  sweeps beyond their lines, and those lanes' cars keep back while it is in the box (`JunctionState::sweep_hold`).
- `junction::junction_shape(world, node, extra) -> Option<JunctionShape { node, pos, arms: Vec<ArmCut>, outline }>`
  for meshing: `ArmCut { segment, setback, center, dir, left, right, half_width }` is where that arm's road surface
  ends (draw the segment between its two cuts); `outline` is the junction surface, counter-clockwise. `extra` widens
  the kerbs beyond the carriageway (0 for asphalt, the pavement width for the pavement). `None` for dead ends and
  nodes without a box. Kinked bends and merge boxes return a shape.
- `junction::setback(world, n, s)`, `drive::drivable_range(world, s, forward)` (stop line to stop line along travel).
- The incremental junction sync keys each junction on its inputs (`JunctionInputs`: node position and each arm's id,
  ends, kind, curve, length): a junction whose own roads are unchanged only has its control re-resolved and queues
  reset. Roundabout junctions are always rebuilt (their land depends on their neighbours).
- Saves made before turn pockets get today's geometry on load (`traffic::upgrade_junction_geometry`).

### Turn pockets

- `junction::turn_pocket(world, segment, forward) -> Option<TurnPocket { node, segment, forward, lane, start_m,
  stop_m, offset_m, half_width_m }>`: the left-turn pocket cut into an avenue's median before the junction at the end
  of travel `a -> b` (`forward`) or `b -> a`. `start_m..stop_m` are metres along travel (`stop_m` is the stop line);
  `TurnPocket::from_a(length)` gives the range from the `a` end. Draw the median only between pockets, the pocket's
  edges, a left-only arrow and a stop bar. Pockets depend on the road graph and stop lines only.
- Every avenue approach into a junction of three or more arms with a left exit gets one if the block leaves at least
  `POCKET_MIN_M` (11 m); up to `POCKET_LONG_M` (40 m), and up to `POCKET_MAX_M` (60 m) only where it takes at most
  half of the block's drivable length. A pocket alone leaves the `NO_LANE_CHANGE_AFTER_BOX_M` (10 m) behind the box
  before it clear. Two pockets on one segment share it with `POCKET_GAP_M` (6 m) of median between them; when both do
  not fit, the end with more arterial arms gets one (neither when they are alike).
- Vehicles in a pocket have `lane` 2; `drive::vehicle_pose` already places them. Left turners and U-turners move in
  from the inner lane once past `start_m`; a left turner finding the pocket full waits in the inner lane at its entry
  (`POCKET_ENTRY_M` 4 m in), so queues spill back. The inner lane keeps a fallback left turn.

### Control

- `JunctionControl::{Signal, Priority, Roundabout}` is the control in force; `JunctionSetting::{Auto, Signal,
  Priority}` is the player's choice (`Command::SetNodeControl { node, control }`, or `SetJunctionControl { cell,
  control }` for a node at a cell centre). Nodes with fewer than three arms are always `Priority` (no lights).
- Major road: the highest-class opposite pair (the straight-through road), else the two highest-class arms. When two
  pairs are equally good (a crossing of equal streets) no arm is major: an all-way junction, first come, first served.
- `Auto` gives signals where arterials meet (three or more avenue or highway arms, two that are not one through road,
  or an avenue ending at a crossing of streets) and at busy junctions; elsewhere priority, so streets joining or
  crossing an avenue give way to it until busy. Busy is judged at midnight from yesterday's busiest minute: vehicles
  let in plus those still queued at its end. All-way junctions become signals from `AUTO_SIGNAL_PER_MINUTE` (30) and go
  back below `AUTO_PRIORITY_PER_MINUTE` (18); junctions with a major road count their minor approaches only
  (`AUTO_SIGNAL_MINOR_PER_MINUTE` 30 / `AUTO_PRIORITY_MINOR_PER_MINUTE` 18; `JunctionState::minor_*`).
- Give-way: a car on a minor approach enters on a gap of `GIVE_WAY_GAP_S` (3.5 s) to the major road; permissive left
  turns (and cars of the same class) leave `PERMISSIVE_GAP_S` (2.5 s). A lower-precedence car never slips in ahead of
  a conflicting car with precedence waiting at its line only for the box to clear. Courtesy: a minor-road car that has
  stood at its line `COURTESY_WAIT_S` (20 s) goes as if it had priority while every conflicting priority car creeps
  slower than `COURTESY_SPEED` (4 m/s).
- All-way: a car stops (slower than 1 m/s within 1.5 m of the line) for `STOP_DWELL_S` (1 s); the one that has stood
  longest goes, nobody jumps a conflicting car's turn, the next sets off `ALL_WAY_REACTION_S` (1.2 s) after the box
  empties. A car let go keeps its turn while it pulls up to its line and in.

### Signals

- Plan (`SignalPlan { phases, coordinated, cycle_s, offset_s, main }`): opposite approaches share a phase, the main
  road first. Phases (`SignalPhase { arms, left_only, min_green_s, max_green_s }`): through phases carry permissive
  left turns; approaches with turn pockets get a protected left phase (`left_only`) before their through phase
  (`POCKET_LEFT_PHASES`). Plain protected left phases are off (`SIGNAL_LEFT_PHASES` false: in a grid of short blocks
  they lengthen every cycle). The other road's right turns run beside a left-arrow phase (`RIGHT_TURN_OVERLAP`).
- Timings (seconds of vehicle time): minimum green 4 (`SIGNAL_MIN_GREEN_S`), maximum 20 for the main road and 15 for
  side roads; pocketed through phases up to 40 (`POCKET_MAIN_MAX_GREEN_S`), 30 while one of their pockets is full; left
  phases up to 14 (`POCKET_LEFT_MAX_GREEN_S`), called only once `POCKET_CALL_CARS` (3) stand in a pocket (fewer clear
  out permissively at the end of green). Yellow 2.5, all-red 1.0 (it does not wait for the box: cars let in yield to
  those still in it). Two avenues crossing are both main roads, served alike.
- Actuation: a green is held only for cars within `SIGNAL_PASSAGE_S` (3 s) of the line; cars within
  `SIGNAL_DETECT_M` (40 m) call their phase; phases nobody waits for are skipped. Arrival times count acceleration, so
  a discharging queue keeps its green. Pressure gap-out: once its own standing queues are down to
  `SIGNAL_DISCHARGED_CARS` (1), a through green ends after its minimum when another approach has
  `SIGNAL_SWITCH_QUEUE_CARS` (4) standing, unless a car near the line is still pulling away (slower than
  `SIGNAL_DISCHARGE_SPEED` 7 m/s) or its own cars near the line, times `SIGNAL_SWITCH_RATIO` (2), are at least as many
  as those standing elsewhere. A car whose exit lane is jammed does not call for green.
- Queue order (`SIGNAL_BY_QUEUE`): signals that are not coordinated serve next the phase with the most cars standing
  for it (pocket cars count `SIGNAL_POCKET_WEIGHT` 3 times); a phase whose front car has waited `SIGNAL_STARVED_S`
  (60 s) goes first; roads take turns; a left phase whose pocket holds `SIGNAL_LEFT_FIRST_CARS` (4) runs before its
  own through phase.
- Coordination: where the main road is an avenue pair met by lesser roads, the avenue's green starts at a fixed point
  of a common `SIGNAL_COORD_CYCLE_S` (60 s) cycle, offset by distance along it at `SIGNAL_PROGRESSION_SPEED` (14 m/s): a
  green wave. Avenues crossing each other and street crossings are served on demand.
- People waiting at a crossing call the phase that lets them cross (see "People on foot"). There is no separate
  pedestrian phase.

### Read functions

- `junction::junction_view(world, n) -> Option<JunctionView { node, control, setting, approaches, phase, phase_count,
  peak_per_minute }>`; `ApproachView { segment, aspect, left_aspect, left_protected, time_to_change_s, queue, major,
  setback }`. `aspect` follows straight-on movements (it stays red while a right turn runs beside a left arrow);
  `left_aspect` is green also for a permissive left; `left_protected` while a left arrow is green.
- `junction::signal_aspect(world, n, approach)`, `movement_aspect(world, n, from, to)`, `junction_control(world, n)`,
  `junction_nodes(world)` (nodes with three or more arms), `junction_at(world, cell)` (only at cell centres: prefer
  node ids and `world.roads.node_at`).

## Roundabouts (`roundabout`)

- A roundabout is a setting of a junction node, not road pieces: `JunctionState::ring: Option<RoundaboutSize>`. The
  road graph, the zoning lattices and the save body stay as they are. The arms end at give-way lines
  `RING_GIVE_WAY_OUTSIDE_M` (1 m) outside the outer kerb, or outside the slip lanes where there are any
  (`RingDims::give_way_r`, `Arm::setback`), and every movement is a ring path
  (`roundabout::RingPath`: an entry curve onto a ring lane, an arc of that lane, an exit curve onto the out-lane;
  `Movement::ring_path()`). `Movement::curve` then only joins the path's ends: draw ring movements with
  `Movement::points`, never `curve`. (One-way ring road pieces would need one-way roads, grow zoning frontage on the
  ring and cut blocks.)
- Traffic drives on the right, so the island is on the driver's left: in sim axes the angle round the centre decreases
  along the circulation (counter-clockwise on screen).
- `JunctionControl::Roundabout` is the control in force (signals, plans and auto control do not apply);
  `JunctionState::setting` is what the junction returns to without the ring.

| Size | Outer kerb radius | Lanes (width) | Island | Price / upkeep a day |
|---|---|---|---|---|
| Mini | 8.5 m | 1 (5.0 m) | 3.5 m, mountable dome | $1,200 / $15 |
| Small | 13 m | 1 (5.5 m) | 6 m + 1.5 m apron | $3,000 / $25 |
| Compact | 15 m | 2 (4.0 m) | 6 m + 1 m apron | $5,000 / $32 |
| Medium | 19 m | 2 (4.5 m) | 8.5 m + 1.5 m apron | $6,500 / $40 |
| Large | 27 m | 2 (4.75 m) | 16 m + 1.5 m apron | $11,000 / $60 |
| Grand | 30 m, slip lanes to 36.5 m | 3 (4.25 m) + a slip lane per arm (4.5 m) | 15.25 m + 2 m apron | $24,000 / $110 |

- Sizes are ordered by the land they take (`RoundaboutSize::rank`, `ALL` smallest first: mini, small, compact,
  medium, large, grand); saves keep each by its place in the enum, new sizes at its end.
- Compact: a town's two-lane ring on the land of a small one, for a dense grid where an avenue meets streets (it fits
  where the medium ring does not; narrower lanes, slower round).
- Grand: three lanes, lane by exit in the turbo manner (each ring lane leads to its exits and nobody changes lanes on
  the ring; the lane lines are drawn solid), and a slip lane outside the ring for every right turn
  (`RingDims::slip_r`, a 2 m splitter island between; ring lane index `lanes` is the slip lane:
  `RingDims::lane_radius`, `is_slip`). A slip lane leaves its arm at the give-way line and joins the next arm's kerb
  out-lane; its one conflict point is where it merges with cars leaving the ring for that lane, and it gives way to
  them there by the ring's entry rule. The only size that takes the highway (`RingProblem::Highway` names it for the
  others).

- `RoundaboutSize::dims() -> RingDims { outer_r, inner_r, island_r, lanes, lane_r, lane_w, mountable, pavement_m,
  slip_r }`,
  `cost()`, `upkeep_per_day()` (`balance::ROUNDABOUT_COST`, `ROUNDABOUT_UPKEEP_PER_DAY`; upkeep is part of road
  upkeep). Land taken: a disc of `RingDims::reserve_r()` = outer kerb (the slip lanes' outer edge where there are
  any) + `RING_PAVEMENT_M` (2.5) + `RING_VERGE_M` (0.5).
  Ring lane speed `sqrt(RING_LATERAL_ACCEL × r)` (2.4 m/s²), at least `RING_MIN_SPEED` (3 m/s), times the vehicle
  class's turn factor (`VehicleClass::turn_factor`).
- Which sizes fit: `roundabout::sizes(world, node)` (each size with `Ok` or its `RingProblem`), `plan_ring(world,
  node, size)` (the ring as it would be built, for the tool's preview). `RingProblem` (`Display`, `at()`):
  `TooFewArms` (a road's end: a ring needs two arms or more; a bend, a straight joint of two kinds and the highway's
  end with the first road take one, #135), `TooManyArms` (over `RING_MAX_ARMS` 6), `Highway` (only a grand ring takes the highway),
  `AvenueOnMini` (minis are for streets only),
  `ArmsTooClose { degrees, at }` (an arm's entry and the next arm's exit need room round the ring), `NeighbourTooClose
  { at }` (each arm keeps `RING_MIN_ARM_M` 10 m of road between its give-way line and the next junction's box),
  `RoadInTheWay { at }`, `OffMap`, `AlreadyThatSize`, `NotARoundabout`. The other sizes are limited by geometry only:
  in practice small rings suit streets and an avenue T, compact and medium an avenue meeting streets (compact in a
  dense grid), large avenues crossing, grand avenues crossing with room and where the highway meets them.
- `Command::SetRoundabout { node, size: Option<RoundaboutSize> }` (`None`: an ordinary junction again). Refused with
  `CommandError::Roundabout(RingProblem)`, `InsufficientFunds`, or `BuildingInTheWay` for a building on its land that
  does not give way. `Preview::roundabout: Option<RoundaboutChange { node, before, after }>`, `buildings` (taken down
  the bulldozer's way), `zone_cells` (lose their land), `road_cost` (the size's price; a receipt is issued, so
  `Refund` can give it back), `demolition_cost`, `cost`. A change of size pays the new size; removal refunds nothing
  and is never refused for money.
- On apply: the buildings on its land go, the junction is rebuilt (`versions.roads`), zone cells under the disc become
  `Blocked::Road` (zone cleared), cars standing past the new give-way line go back to it one behind another, by their
  real lengths (pocket cars into the inner lane); cars in the box or ring finish on their out-lanes, which are cleared
  for them. A short arm moves its cars back onto the road behind it; no car is taken off the road.
- A road edit that leaves a ring less room (a new junction on an arm too near, a new arm) rebuilds it at the largest
  size that still fits (`roundabout::size_after`), or makes it an ordinary junction again when none does, and gives
  the land it no longer needs back. Previews say so: `Preview::rings: Vec<RoundaboutChange>` lists every ring within
  150 m that the edit would shrink or remove (`after: None`), worked out on a scratch copy of the world
  (`World::rings_after`); `Outcome::rings` the same after apply.
- Rules of the ring: an entering front car gives way to every car whose path passes its merge points (on the ring,
  entering upstream, or let in this tick): it goes only when that car reaches the point at least `RING_SAFETY_S`
  (0.8 s) after its own rear has cleared it, from both cars' distance, speed and acceleration (about a 3.5 s critical
  gap from a stand). It needs exit room as at any junction (cars in the ring heading there count), the ring just
  beyond its merge not standing, and the start of its own path free. On the ring cars follow whatever their path runs
  into, tested with car boxes along the path (`RING_FRONT_GAP_M` 1 m ahead, `RING_SIDE_GAP_M` 0.3 m aside), headway
  `RING_HEADWAY_S` 1.0 s; they stop only behind a car. Every car's nose and tail are obstacles (`RingCar::obstacle`),
  so a long vehicle's body keeps others off it all the way round. Entries from neighbouring lanes of one arm onto
  crossing ring lanes wait for each other's bodies (`Ring::arm_clear`); only an entry onto the inner ring lane also
  checks bodies against bodies on the outer lane it crosses, and a standing ring car short of a crossing does not
  hold it. A long vehicle entering from an inner lane swings over the lanes to its right as it turns in (ring entries
  have no set-back lines): it waits while a vehicle in a lane to its right stands within `RING_LONG_SWEEP_M` (12 m)
  of the line (`drive::entry`).
- Lane by exit on two- and three-lane rings: the first exit, and any exit onto a road with one lane out, from the
  outer lane (on a grand ring the kerb lane's first exit is its slip lane); later exits from an avenue's inner lane
  use an inner ring lane (on three lanes the middle one for the second exit, the innermost for later ones; straight
  on from both lanes where the exit has two); an avenue exit takes two ring lanes side by side. A car leaving from an
  inner lane across the outer one waits for a gap there (`RING_CROSS_SAFETY_S`).
- Capacity (`jbench rings`, saturated from every approach, cars a minute; 10 / 30 / 50 % of cars turning, half each
  way; `-`: does not fit):

  | Crossing | Give way | Signals | Mini | Small | Compact | Medium | Large | Grand |
  |---|---|---|---|---|---|---|---|---|
  | Street × street | 24 / 26 / 26 | 32 / 29 / 28 | 29 / 28 / 27 | 35 / 33 / 30 | 37 / 36 / 34 | 40 / 39 / 38 | 44 / 42 / 42 | 40 / 38 / 35 |
  | Avenue × street | 101 / 76 / 63 | 92 / 67 / 54 | - | 37 / 33 / 31 | 57 / 51 / 48 | 55 / 55 / 50 | 62 / 56 / 55 | 57 / 58 / 54 |
  | Avenue × avenue | 33 / 30 / 36 | 130 / 107 / 97 | - | - | 71 / 61 / 59 | 80 / 67 / 62 | 86 / 72 / 68 | 97 / 78 / 72 |

  (A give-way avenue × street counts the avenue running free; its side street gets a few cars a minute. Signals carry
  most where two avenues cross straight on; rings carry turning traffic with short waits at moderate demand.)
- Routing charges `ROUTE_RING_S` (2.5 s) to enter plus the time round the ring.
- Read: `roundabout::roundabout(world, n)` (size), `roundabout::ring(world, n) -> Option<&Ring { size, center, dims,
  arms: Vec<RingArm { segment, kind, setback, angle, splitter }> }>`. `junction_shape` of a ring node joins the arm
  cuts with kerb fillets onto the outer kerb circle; the island is not cut out (draw it over).
- Money: `RunningCosts::{roundabouts, roundabout_count}`.

## Traffic and driving (`traffic`, `drive`)

### Vehicles and trips

- `Vehicle { pos, heading, segment, progress, forward, speed, route, destination, household, seed, lane, lane_shift,
  junction: Option<JunctionMove>, braking, go, class }`. `pos` is on the centre line (inside a box: the exact point on the
  turn path); `progress` is metres from the node it entered by; `lane_shift` is the part of a lane change still to
  cover, in lanes (eases to 0 over `LANE_CHANGE_S` 1.2 s; renderers add it to `lane`); `stopped()` = slower than
  `WAIT_SPEED` (0.5 m/s). `drive::vehicle_pose(world, v)` gives the exact lane pose (`drive::lane_offset` the offset).
- `JunctionMove { node, from, to, to_forward, movement, turn, from_lane, to_lane, distance, length }` while in a box;
  `segment` / `progress` then stay at the end of the segment it left.
- Trips: `world.traffic.trips.get(id) -> Trip { purpose, from, to, dest, requested_tick, started_tick, citizen,
  owner, from_building, to_building, party, cargo, .. }`. `TripPurpose::{ToWork, ToHome, MoveIn, MoveOut, Shopping,
  Goods, Leisure, Service}`; `Goods` is a truck; `Service` a city service's vehicle on a run (outside `ALL` / `COUNT`,
  the people's purposes the statistics count; saves write it as `MoveOut` and block 21 gives it back). `party` counts people aboard who are no longer citizens (a household leaving
  drives out); citizens aboard: `inspect::occupants`. `Place::{Entry, At(pos)}`.
- Vehicle classes (`traffic::VehicleClass`, `Vehicle::class`, chosen at departure by `traffic::class_for`): a driver
  takes the household car they hold (`parking::car_of`; its class by the car's looks seed, `traffic::private_car`:
  `PRIVATE_CAR_SHARES` 40 % compact, 30 % car, 30 % estate, so a car is the same parked and driving; every one fits a
  kerb bay, `KERB_SPOT_M`, and a lot row, `LOT_ROW_M`), households moving go in a
  van, goods in town in a lorry or (`DELIVERY_VAN_SHARE` 50 %, and always to or from a pedestrian street) a van, goods
  to or from the highway in a van, a lorry or a long lorry (`IMPORT_VAN_LORRY_SHARES` 30 %, 30 %, the rest).
  The class seed is a hash of the trip (no random draw). Each class has its real body, acceleration and speed through
  turns (`dims()`, `acceleration()`, `turn_factor()`; `VEHICLE_BODY_M`, `VEHICLE_ACCELERATION`, `VEHICLE_TURN_SPEED`):

  | Class | Length × width | Acceleration | Turn speed |
  |---|---|---|---|
  | `Compact` | 4.05 × 1.76 m | 3.5 m/s² | 1.0 |
  | `Car` | 4.6 × 1.84 m | 3.5 | 1.0 |
  | `Estate` | 4.8 × 1.86 m | 3.3 | 1.0 |
  | `Van` | 5.5 × 2.0 m | 3.0 | 0.95 |
  | `Lorry` | 6.6 × 2.35 m | 2.7 | 0.9 |
  | `LongLorry` | 7.6 × 2.45 m | 2.4 | 0.85 |
  | `Bus` (a line's, `transit`) | 12.0 × 2.55 m | 1.3 | 0.75 |
  | `ArticBus` (a line's, articulated) | 18.0 × 2.55 m | 1.1 | 0.7 |
  | `FireEngine` | 7.4 × 2.5 m | 2.4 | 0.85 |
  | `PoliceCar` | 4.9 × 1.86 m | 3.8 | 1.05 |
  | `Ambulance` | 6.0 × 2.2 m | 3.0 | 0.95 |
  | `RefuseLorry` (later) | 7.5 × 2.5 m | 2.2 | 0.8 |

  Renderers draw each class at its size. `drive::Body { half_len, half_w }` (`body_of(class)`, `vehicle_body(world,
  id)`) is what the rules keep apart; `drive::body_pose(world, id, v)` is where a vehicle's body is: the chord between
  its front and rear on its way (through a box, round a ring, across a lane change: the yaw follows the lateral shift;
  just out of a box, its tail on the movement it left until the tail is out too, #28: the cache keeps the movement each
  vehicle last left a box by, `Derived::left_box`, not saved).
  `traffic::car_bodies(world)` and `overlapping_bodies(..)` check them (`examples/overlap`, `tests/bodies.rs`).

### Routing

- A trip starts at the road point nearest its origin building (or the highway entry) and ends at the one nearest its
  destination. The route is an A* path over expected travel time: each segment at its speed limit slowed by a
  volume-delay curve of its load (speed / (1 + x²), x = load / capacity), plus the expected wait at its far junction
  by control (`ROUTE_MAJOR_S` 0.5, `ROUTE_GIVE_WAY_S` 4, `ROUTE_ALL_WAY_S` 5, `ROUTE_SIGNAL_MAIN_S` 3,
  `ROUTE_SIGNAL_SIDE_S` 8, `ROUTE_RING_S` 2.5) and `ROUTE_QUEUE_COST_S` per queued car. Turns cost extra
  (`drive::build_route_turns`): a left turn per oncoming lane it must find gaps in (`ROUTE_LEFT_PER_LANE_S` 8; half
  from a pocket, `ROUTE_POCKET_LEFT_SHARE`), crossing or turning out of a minor road per major lane, a right turn
  `ROUTE_RIGHT_S` 1, a U-turn 30 (only when nothing else works). The heuristic assumes the fastest non-highway road.
- One search serves every caller (`traffic::search_route`: from the start access, both directions, to the end access
  over the current tables): departures, re-plans and the route the interface shows for a planned trip
  (`inspect::planned_route_between(world, from: Place, to: Place)`, `planned_route(world, from, to)` between
  buildings), highway trips included, so the route shown is the route driven (`tests/routes.rs`).
- Searches are budgeted (`PATH_EXPANSIONS_PER_TICK` 2,500; re-plans first, departures at least half) and at most
  `DEPARTURES_PER_TICK` (24) waiting departures are tried per tick.
- Road edits re-anchor cars by position; broken routes are re-planned; cars whose road vanished are removed and their
  trip ends off screen. Only the cars an edit concerns are looked at and queued for a new route (`blocks::sync` notes
  the change, `derived::RoadChange`: segments made, changed or removed, their nodes, rings set or taken away, and the
  boxes of their old and new centre lines; a junction whose arms or turns come out different when it is built again,
  as after a change of kind, joins it with its node and arms; `Command::Undo`, which puts the land back itself, notes
  what it put back the same way): a car on, in a junction of, or routed over a changed piece, routed through
  a node a changed road meets, or bound for a place within the access search (`ACCESS_SEARCH_CELLS` + 1 cells) of a
  changed piece. Broken routes go to the front of the queue. Cars elsewhere keep their routes (a new road far from
  them is not considered until their next trip). A road change not made by a command and not noted (none today)
  queues every car. A car in a junction box the edit changed keeps its movement if the new junction has it (at its
  line, as far in as before) or is put back at the line it came from; the cars behind it on that lane are moved back
  as far as its body needs (`traffic::sync`, `make_room`: a ring built under traffic).

### Driving rules

- Car following: allowed speed `(bumpers - BUMPER_GAP_M) / headway` (`drive::follow_speed`; the room between the
  rear of the car ahead and its own front, both at their real lengths; `BUMPER_GAP_M` 1 m standing), headway
  `FOLLOW_HEADWAY_S` (1.1 s) on avenues and the highway, `STREET_FOLLOW_HEADWAY_S` (2.7 s) on streets. Acceleration by
  class, comfortable braking 4 m/s², turns at `JUNCTION_SPEED` 9 m/s times the class's turn factor, U-turns 3 m/s,
  each driver ±8 % of the allowed speed (from its seed). Lorries do not use turn pockets: they turn left from the inner
  lane.
- Lane choice is made every other tick: cars move into the lane their next turn needs within `LANE_PREPARE_M`
  (150 m) of the line (twice that for a pocket, and nobody overtakes or keeps right out of the lanes the next turn
  needs within it), otherwise keep right unless a slow queue can be overtaken; straight-on cars avoid a lane whose
  next car turns left, and cars a lane whose next vehicle is a lorry (slow away from the line); a lorry keeps its
  lane rather than moving over to an emptier one. No lane changes and no pulling out within `NO_LANE_CHANGE_AFTER_BOX_M` (10 m) after a box. Zip
  merging: a car slower than `MERGE_ASK_SPEED` in the wrong lane asks the car behind in the lane it needs for a gap
  (`MERGE_ROOM_M`), unless within `MERGE_MIN_LINE_M` of the line. Lane changes see a car that just entered a box as
  still in the lane it left.
- Entering a box: the front car decides from `DECIDE_DISTANCE_M` (45 m, or its braking distance). It may enter only
  when no car in the box is on a conflicting movement still in its way, the control allows it (green; yellow only
  when too close to stop), and its out-lane has room beyond the box (nobody enters a junction they cannot leave). It
  may enter behind a moving out-lane if the room its last car frees within `EXIT_LOOKAHEAD_S` (2 s) suffices and the
  out-lane still has storage for `EXIT_STORAGE_MARGIN_CARS` (1) more. Cars are processed in precedence order and each
  entry counts at once, so two conflicting cars never enter together; a car let in keeps its turn over cars of the
  same class until it is in.
- Stop lines: a waiting car stands with its front bumper `STOP_LINE_M` (0.5 m) behind the line (further at a
  set-back line); its centre is `drive::stop_back_m(class)` = half its body + 0.5 m before it. A car whose nose is past
  its line (let go, then held) counts as in the box for the others and goes on as soon as nothing physical is in its
  way: a car in the box, no room beyond, people on the zebras it is crossing. Cars just out of a box with their rear
  still in it hold the movements onto their lane. Two lanes merging (a two-arm merge box) take turns, the one that
  has waited longer first; merge paths are S-curves (`Movement::cubic`).
- Narrow carriageways: where a road's two lane centres are closer than two of the widest bodies (narrow streets
  2.2 m, pedestrian streets 2.0 m), a vehicle drives onto it, from a junction or a driveway, only while no oncoming
  vehicle on it (or in a box heading onto it, or let on this tick) is too wide to pass it; it waits before the
  street (`drive::rules::passes_oncoming`). Two cars pass on a narrow street; two lorries do not.
- Mid-block zebras: a car stops short of one for people on it, and behind a car standing on or just past it (keep it
  clear); a moving queue is followed across.
- Departures: a car pulls out only with no car within `SPAWN_CLEARANCE_M` (6 m, more for longer bodies) of the spot
  in that lane and no
  standing queue within `SPAWN_QUEUE_M` (25 m) ahead; never with its nose over a stop line, and its driveway is
  checked where it really starts (outside the box). A trip whose car could not start within `MAX_DEPARTURE_WAIT_S`
  (40 s) happens off screen and counts as a hopeless commute.
- Giving up: a car waiting `REPLAN_AFTER_WAIT_S` (10 s) looks for a new route; after `STUCK_REMOVE_AFTER_S` (60 s) of
  waiting it is removed (`traffic.stuck_removed`): its people make the rest of the way off screen from where the car
  stood, and the commute counts as hopeless. At a red light the timer runs at half speed (twice as long, longer than
  any cycle). A car not moving inside a box for `BOX_DEADLOCK_S` (20 s) is taken off the road the same way
  (`deadlocks_resolved`; only road edits cause it).
- A car pulling into a kerb bay stands in its lane `KERB_PARK_DWELL_S` (3 s) first (the cars behind wait); any other
  arriving car is gone at once (`PARK_DWELL_S` 0). See "Parking".

### How much traffic is drawn

- Vehicle budget: at most `traffic::vehicle_budget(world)` cars on the road and waiting to start, 125 per 1,000
  residents (`VEHICLES_PER_1000`), at least 150, at most `MAX_VEHICLES` (2,500); `traffic::has_room(world)`. A car
  trip over it happens off screen. It rarely binds.
- Car share (`traffic::car_share`): below `CAR_SHARE_FROM_POP` (1,500 residents) every citizen's car trip is a car on
  the road; above it the share falls linearly to `CAR_SHARE_LARGE` (0.4) at `CAR_SHARE_TO_POP` (5,000). Which
  citizens drive on screen is fixed per citizen (the same person always does). The share is fixed whatever the
  traffic: congestion is not hidden, the layout decides how well the network carries it. Moves in and out follow the
  same share. Lunch trips are drawn at most at `LUNCH_CAR_SHARE` (0.4) whatever the town's size. Goods vehicles are
  drawn at `TRUCK_SHARE` (0.5) of the car share (`traffic::truck_share`); an undrawn delivery arrives at once.
- Delay factor (`traffic::delay_factor(world)`, at least 1): a moving average of commuting car trips' door-to-door
  time over their free-flow estimate (straight-line distance × 1.3 at 10 m/s + 6 s), each weighted by its length,
  capped at `DELAY_FACTOR_MAX` (8). One rule times every trip off the map (`day::offmap_s`, `day::offmap_arrival`):
  the free-flow time of its mode (by car the estimate; without a car `CARLESS_TIME_FACTOR` (1.8) times it; on foot the
  walk), anything on the roads times the delay factor whatever the trip is for, so a jammed town makes everyone late,
  and at most `OFFSCREEN_MAX_TRIP_H` (2.5 in-game hours), longer in proportion to `delay_factor / DELAY_OK_FACTOR` when
  traffic is bad. A trip that leaves the map part-way (its car given up, removed or lost, a walker without a way)
  arrives by the rest of its way from where it was, or, where that is unknown, the whole way less the time already
  under way. An empty city forgets its delay factor and average commute.
- Statistics: `traffic.avg_commute_s` (moving average of commutes driven on the road, door to door; residential
  demand follows it), `avg_speed` (mean speed of the cars moving this tick), `stopped_share` (share of cars on the
  road standing: at a light, in a queue, giving way), `congestion_share` (share of segments with a direction above
  `JAMMED_CONGESTION` 0.8), `peak_today` / `peak_yesterday`, `trips_today`.
- Debugging (not saved): `traffic::debug_denials`, `debug_node_denials`, `debug_gave_up`, `debug_gave_up_reasons`,
  `debug_turns`, `trip_of`, `destination_pos`.

## People on foot (`walk`)

- The walking network (`walk::WalkNet`, derived from the roads when `versions.roads` changes, not saved;
  `walk::network(world)` once built for the current roads): a pavement along both sides of every street and avenue at
  `half_width + pavement / 2` (none along the highway), kerb corners round every node, a zebra across each junction
  arm where it fits, and mid-block zebras. `WalkNet { points, edges, crossings }`, `crossing(key)`, `on_segment(s)`,
  `at_arm(node, arm)`, `route(from, to, limit) -> Route { pts, marks, len }` (A*, each crossing costs
  `WALK_CROSSING_COST_M` 8 m extra; ends snap to the nearest pavement within 45 m).
- Squares (`walk::squares`): the cells of squares (zoned `Square`, covered, not under a road) within 30 m of each
  other are one square. From the pavement in front of each of its front-row cells (one entry every cell, at most 40) a
  step leads just inside it, and between every two entries on different stretches of pavement a straight path where
  it stays on the square or on open land beside it (no road, no building, no other zone); from the far pavement of a
  pedestrian street in front, a path straight across onto it (no kerb). Pavement edges are split where the paths join
  them (`EdgeKind::Square`, no crossing cost); the paths and the split pieces are ordered after every road's and
  junction's parts. The network is made again when the cells of squares change (`WalkNet::squares`, compared once
  `zoning.zones_version` or the blocks change); walkers under way keep their ways, walks set out from then on use the
  new paths. A network with squares (before the edit or after) is always made afresh on a road edit, never in parts:
  the paths split pavements of many roads.
- Junction zebras: only on arms whose stop line stands at least `ZEBRA_WIDTH_M + 1` (2.75 m) from the node, not across
  the highway, not overlapping another arm's; centre line at `walk::zebra_line(setback)` = setback −
  `ZEBRA_INSET_M` (0.4) − half of `ZEBRA_WIDTH_M` (1.75). Mid-block zebras on stretches of at least `MIDBLOCK_MIN_M`
  (150 m) between stop lines, one per `MIDBLOCK_SPACING_M` (130 m), evenly spaced: `walk::midblock_positions(world, s)`
  (metres from `a`; renderers draw these). Roundabouts: a pavement round the outside of the ring at `outer_r +
  pavement / 2` and a zebra across each arm with its middle `RING_ZEBRA_M` (6.2 m) out from the give-way line;
  `walk::zebra_line_at(world, node, segment)` gives any arm's crossing line.
- `Crossing { key: CrossingKey { segment, at }, node, arm, from_a, center, dir, kind, half_width, ends, points, ring
  }`, `outline()` for drawing. Ring zebras have `node: None`, `ring: Some(node)` and count as mid-block zebras.
- Doors: people step out and in at the doors the building's model draws. `walk::doors(building)` (sim metres, on the
  ground at the facade; four for a terrace, one per house) reads `walk::model_doors(kind, (width, built rows), level,
  variant)`, a table written from the game's models (`walk/door_table.rs`, by the game's ignored test
  `write_door_table`; `the_simulation_knows_where_every_model_has_its_doors` checks they agree; variant =
  `seed % DOOR_VARIANTS` (32)). `walk::door_for(building, who)`: the door a household uses (the same each time);
  `walk::door_path(..)`: the door and the point straight out from it on the lot's front edge, where a walk joins the
  pavements (people do not cut across gardens, forecourts or car parks). The model's fit squeezing a building beside
  a curved road is not known to the sim: there the drawn door may be up to about a metre off.
- Spread: each person walks at a personal offset across the pavement (`walk::base_offset`, `WALK_OFFSET_M` −0.35 to
  0.42 m right of its middle line) and keeps it across a zebra. People waiting at one kerb of a crossing stand
  `KERB_SLOT_ACROSS` (3) abreast `KERB_SLOT_GAP_M` (0.55 m) apart across the crossing's width, further arrivals in rows
  `KERB_ROW_M` (0.5 m) behind, up to `KERB_ROWS` (3) deep and then further along the kerb, those waiting longest at
  the front; they walk to their places and step off from there
  (`along` below zero while waiting: behind the kerb).
- Walkers: `world.walking.walkers` (`Walkers`: keyed by the leading citizen; `get`, `iter`, `len`, ...). `Walker {
  party, from, to, route, leg, along, speed, offset, seed, pos, heading, state: WalkState::{Walking, Waiting,
  Crossing}, walked_m, .. }`, `done_m()`, `left_m()`, `ahead()` (the rest of the way from `pos`), `crossing()`.
  `walk::walker_of(world, citizen) -> Option<(leader, &Walker)>` for a leader or a party member. A walking citizen's
  `Journey` has `mode: Walking` and `arrive_tick: None` while walked on the map; party members (children with the
  adult) carry `driver: Some(leader)`.
- Pace (`walk::pace`): `WALK_SPEED` 1.75 m/s, ±`WALK_SPEED_SPREAD` (10 %) by person, by stage `WALK_STAGE_FACTOR`
  (children 0.82, teens 1.04, adults 1, seniors 0.78); a party walks at its slowest member's pace.
- Who walks: a trip from a building is walked when a pavement route exists no longer than `WALK_MAX_M` (650 m) and than
  the person's pace covers in `WALK_MAX_H` (4 in-game hours; to work `WALK_COMMUTE_MAX_H` 3, to lunch
  `LUNCH_WALK_MAX_TRIP_H` 1.5), and the person's draw is below `walk::walk_share(len, senior)`: `WALK_SHARE_NEAR`
  (0.95) up to `WALK_NEAR_M` (120 m), falling by 1/e every `WALK_DECAY_M` (200 m); seniors use `WALK_SENIOR_RANGE`
  (0.7) of the distances; commutes are multiplied by `WALK_COMMUTE_FACTOR` (1). The draw is a habit for commutes and
  daily otherwise. Children walk only with an adult; a worker may walk to lunch though the car is at work.
- At most `walk::walker_budget(world)` people walk on the map at once (`WALKERS_PER_1000` 300 per 1,000 residents,
  200-8,000); beyond it walks are timed off screen. A walked commute plans by the walking time, counts as a fine
  commute for happiness and loses no business tax to traffic.
- After a road edit the walkers whose way ahead, position or door comes within `REDO_REACH_M` (50 m) of a changed
  piece find their way again from where they stand, the first time the walking network is made for the new roads
  (`Walking::routes_for`; the changed boxes gather in `Walking::redo` until then, saved in block 8; `None`, every
  walker, when not known); without a way they finish off screen. `walking.stats` (`WalkStats`: walks today / yesterday and by hour against other trips,
  `share()`).
- Cars give way: a car does not enter a junction while someone is on, or stepping onto, the zebra of its own arm on its
  half of the road; at junctions without signals a turning car pulls into the box and waits there, short of the zebra
  it turns onto, while someone is on its half of it (the cars behind it are not held at the line for people only the
  turner must let across); at signals it waits at its line for that zebra too (a car left in the box when the green
  ends would hold the next phase), and so does a car turning right anywhere (on that tight corner its body sweeps over
  the end of the zebra by the kerb before its front reaches it); a car
  stops short of a mid-block zebra with someone on it and does not enter it without room beyond. A car leaving a ring stops
  between ring and zebra (blocking the ring by at most a car length).
- People never step in front of a car that cannot stop: braking distance plus two ticks plus `PED_SAFETY_M` (1.5 m),
  or a car over the zebra. A standing car can stop. At a ring zebra they watch the cars in the ring that will leave by
  their arm.
- Signals: people cross an arm during a through phase that sends no traffic from that arm (not in left-only phases),
  stepping on only in the first `WALK_INTERVAL_S` (6 s) of that green and only with time to cross before its maximum
  (`walk::signal_walk`; `walk::walk_signal(world, node, arm)` for the walk light). People waiting call the phase;
  turning cars give way to them.
- Without signals (give-way and all-way junctions, mid-block): people wait for a gap long enough to cross before the
  next moving car, a crawling queue within 8 m or a car just let into the junction arrives, for up to
  `PED_PATIENCE_S` (40 s; on a main road `PED_MAIN_PATIENCE_S` 40 s), then step out and the cars stop. Later arrivals
  join a group within `PED_GROUP_S` (2 s); once a car has waited `CAR_PATIENCE_S` (3 s), people let the cars go for
  `CAR_TURN_S` (6 s) (`CrossTimers`, saved by `CrossingKey`).
- Per tick: `walk::prepare` before the cars (who holds which half of which zebra, signal calls), `walk::tick` after
  them (which zebras a car is over or cannot stop for, then the walkers move).
- Junction-bench walkers: `capacity::Bench::walkers(per_min)` / `walk::bench_walk` (no citizen behind them, never
  saved, gone on arrival). Tests: `walk::people_on_crossings(world)`, `walk::debug_holds(world)`.

## Public transport (`transit`)

Lines the player draws over the roads, stops on the kerb, a depot, buses and trams that are real vehicles in traffic,
tram track along the roads, and the people who ride them. All of it is `world.transit` (`Transit`), saved in
extension block 20.

- **Stops** (`Stop { pos, segment, from_a, bay, seed, queue }`, `StopId`): a point on a street or avenue (not the
  highway; buses keep off pedestrian streets) at least `STOP_CLEAR_M` (14 m) beyond a junction's stop line
  (`transit::stop_room`). A stop is served on the kerb of each direction a line calls at it in (`stop_sides`; traffic
  drives on the right: `a -> b` travel uses the right-hand kerb of `a -> b`). Where the player asked for a bay and the
  street has a parking lane past the stop (`bay_room`: half the vehicle and `BAY_EXTRA_M` either way), the bus pulls
  into it out of the lane (`BAY_LANE`, drawn at `drive::bay_offset`); else it stops in its lane and the cars behind
  wait (on an avenue they pass in the other lane). Kerb parking keeps clear of every stop (half the longest vehicle
  calling and `STOP_KERB_CLEAR_M`; cars standing there park again nearby: `parking::ensure`). Names are invented
  (`stop_name`).
- **Lines** (`Line { number, colour, points, looped, vehicles, fare, fleet, plan, today, yesterday }`, `LineId`): the
  stops and via points in the order drawn (`LinePoint::{Stop, Via}`), a loop or there and back, `Fleet::{Bus,
  Articulated, Tram}` (capacity `FLEET_CAPACITY` 80 / 125 / 240), vehicles (`MAX_LINE_VEHICLES` 40) and the fare in cents. Its
  plan (`LinePlan { calls, legs, cut, at_s, cycle_s }`) is worked out when the line is drawn or changed: the direction
  each stop is served in (the round of least time over both directions at every point), the route of every leg along
  the roads (`route::way_between`: quickest by the speed limits, off roads the fleet may not use, turning back only
  where nothing else works) and the timetable (each leg's drive times `SCHEDULE_DRIVE_FACTOR` plus
  `SCHEDULE_STOP_S` a stop). `headway_s` = round / vehicles. A new line starts with buses for about
  `NEW_LINE_HEADWAY_S` (120 s).
- **Commands** (`Command::Transit(TransitCommand)`; refusals `CommandError::Transit(LineProblem)`): `SetLine { line:
  Option<LineId>, points: Vec<PointRef>, looped, fleet }` draws a new line of `fleet` or a line's route anew (it keeps
  its fleet) (a point is an existing
  stop, a new one where clicked, `StopRef::New { pos, bay }`, merged with a stop within `STOP_MERGE_M` on the same
  road, or a via point); `SetService { line, vehicles, fare, fleet, colour }` (between bus sizes; a tram line stays
  one: `OtherFleet`); `RemoveLine`; `SetBay { stop, bay }`; `LayTrack { points, kind: Option<TrackKind> }` (below).
  Stops no line calls at go. Prices: `LINE_PRICE`, `STOP_PRICE`, `BAY_PRICE`, `FLEET_PRICE` a vehicle more.
  `Preview::line` (`LinePreview { legs, stops, cycle_s, length_m, vehicles }`) is what the tool draws. Refusals say
  where: `BadStop { point, at, why: StopWhy::{NoRoad, Highway, Pedestrian, Junction, NoTrack} }`, `NoWay { from, to,
  at, pedestrian }` (only a pedestrian street joins them), `NoTrack { from, to, at }` (a tram line), `TooFewStops`,
  `NothingToChange` (track already so), ...
- **Track** (`transit::track`; `Transit::tracks: BTreeMap<SegmentId, Track { kind, length }>`): a property of a road
  piece, `TrackKind::Street` (the tram shares its lane with cars: the only lane of a street, the inner lane of an
  avenue: `drive::tram_lane`) or `Reserved` (on an avenue only: the strip is its two inner lanes and the median; cars
  keep to the outer lanes there, `drive::lanes`, and cross the strip only to turn left at the junction ahead). Laid
  with `LayTrack { points, kind }`: the shortest way along the roads from point to point (either direction, never the
  highway; pedestrian streets too), each piece as `kind` fits it (`TrackKind::on`: a strip off an avenue is track in
  the street), at `TRACK_PRICE_PER_M` (45 / 70 a metre); `kind: None` lifts it (free) and the tram lines over it are
  planned again or cut. Upkeep `TRACK_UPKEEP_PER_M` a metre a day (`TransitLines::track`). Road edits
  (`track::follow_roads`, from `roads_changed`, through the change log): track on a piece that went is gone, a strip
  on a piece no longer an avenue becomes street track, and a split piece (shorter than when the track was laid; the
  `a` half keeps the id) gives its track to the new pieces straight on from its new `b` end, as far as it was
  shortened. `track::check_tracks` is part of `transit::check`.
- **Trams** (`Fleet::Tram`, `VehicleClass::Tram`: 30 m × 2.65 m, `FLEET_COST_PER_HOUR` 6.6, `FLEET_PRICE` 3,400):
  the same lines, stops, riders, figures and choice as buses; a tram line's stops and legs are on track only
  (`Fleet::may_use`; `plan_holds` checks it), no bays. Trams come out of a tram depot (`Facility::TramDepot`, 5 × 4,
  $14,000, $300 a day) reached by track. In drive they keep to `tram_lane` (also to arrive at a stop: on a strip the
  stop is an island platform in the middle) and have priority at signals: a tram within detection holds the green
  that serves it up to `TRAM_PRIORITY_EXTEND_S` past the phase's longest, and ends a red against it once the running
  phase's shortest green is over (`junction::tick_signal`, `ArmDemand::tram`). No exhaust, a little noise.
- **Road edits** (`roads_changed`, from `traffic::sync_network`): only the stops and lines on the pieces the edit
  changed are looked at (`table::Cache` indexes them by road). A stop still on its road where it was stays as it is;
  else it is found on the nearest road again, or lost (gone from its lines: `NoticeKind::StopLost`). A line whose plan
  still runs keeps it (as a car keeps its route); a broken one is planned again (`Rerouted`), or cut until a road
  joins its stops again (`Cut`, `Mended`; its vehicles go home meanwhile). `transit.notices` tell the player.
- **Vehicles** (`Bus { line, call, state: BusState::{ToLine, Running, AtStop, ToDepot}, aboard, until, due, in_bay,
  depot, left }`, `transit.buses` by `VehicleId`): ordinary vehicles of class `Bus` / `ArticBus` with a trip
  (purpose `Goods`, no household) to the next call. A line short of vehicles sends one out of the nearest depot
  every `DEPOT_SPACING_S`, heading for the call in the widest gap of the timetable; extra ones go home. At a call:
  people off, then on (longest waiting first, up to the capacity: the rest are left behind), doors open
  `DWELL_BASE_S` + `DWELL_PER_PERSON_S` each (at most `DWELL_MAX_S`; 0.5 s with nobody), longer when more than
  `HOLD_EARLY_S` ahead of its time (`HOLD_MAX_S`). A vehicle at a stop is not counted as stuck. Out of a bay when the
  lane behind is clear (`BAY_PULL_OUT_M`). Then the leg's route (or a way found from where it is). Taken off the road
  by the traffic (stuck, road gone): its people go on off the map, the line sends another.
- **Riders** (`Rider { to, legs: Vec<RideLeg { line, board, alight }>, leg, stage: RideStage::{ToStop, Waiting,
  Riding, FromStop}, since }`, `transit.riders`): the travel choice (`day::mode`) asks `transit::offer` for the best
  ride between the two doors: stops within `STOP_WALK_MAX_M` of each, the stop-to-stop table with one change at most
  (`table::Rides`: felt time of half the headway's wait times `WAIT_WEIGHT`, the timetable's ride, a change's
  `TRANSFER_PENALTY_S`), walks at the person's pace (`WALK_WEIGHT`). `transit::takes`: nobody rides longer than
  `RIDE_MAX_S` door to door (the walks are in real time on a compressed day: a longer ride eats the day); someone with
  a car to hand rides by a draw (a habit for commutes) against `TRANSIT_SHARE_MAX / (1 + e^((ride - car)/s))` over
  `CHOICE_SPREAD_S`, the car's felt time being the drive in today's traffic, `CAR_PARK_S`, `CAR_COST_PER_KM` and the
  destination's parking fee (`PARK_FEE` by zone) in `SECONDS_PER_DOLLAR`; someone without rides when it feels no
  worse than `CARLESS_RIDE_FACTOR` times their way without a car. Children travel with an adult (not by bus). A
  rider walks to the stop (on the map within the drawn share of walks, `day::walks_drawn`, else timed), waits in its
  queue (`patience`: `GIVE_UP_HEADWAYS` headways, at least `GIVE_UP_MIN_S`; then they go on off the map, still a ride
  judged by its timetable), boards a vehicle of their line at their call, gets off at theirs (a change: into the
  queue there), walks on, and arrives. One ticket a trip (the household pays it). Workers who rode to work plan their
  departure by the ride (`transit.commuters`; up to `RIDE_MAX_S`).
- **What it does**: land within `STOP_VALUE_M` of a stop gains value (`land::Hooks::transit` from `transit::Cover`,
  full near a stop with a bus every `GOOD_HEADWAY_S`); buses are loud (`fields::class_emission`). Money: fares are
  income (`Budget::transit_fares`), vehicles in service cost `FLEET_COST_PER_HOUR` and the depots their upkeep
  (`Budget::transit_costs`; `economy::TransitLines { fares, running, depots }`, `RunningCosts::transit`,
  `DaySummary::transit`).
- **The depot** is a placed building (`Facility::BusDepot`, `Group::Transit`, 4 × 4, $9,000, $220 a day): bus lines
  need one to run, tram lines a tram depot (`NoticeKind::NoDepot`).
- **Undo**: `EditRecord` holds the stops and lines an action changed and the track before and after
  (`transit::TransitBack`): undo puts them back exactly (ids and the ids to come, points, plans, service, track by
  piece), what lives on them (queues, the day's figures, vehicles)
  stays; riders and vehicles whose calls are gone go on without (`transit::mend`). Refused with
  `UndoProblem::LinesChanged` when the lines are not as the action left them.
- **Read**: `stop_view` (name, lines, waiting by side, the next vehicles), `bus_view` (line, load, next stop,
  lateness), `ride_view` (a rider's legs and stage), `line_path` / `leg_points` (a line's way along its roads),
  `line_vehicles`, `coverage`, `kerb_point`, `where_is`; `Transit::{today, yesterday}` (`TransitDay { offered, trips,
  boardings, fares, running, gave_up, ride_s, rides, missed }`) and each line's `LineDay` (riders, fares, cost, the
  fullest load and where, lateness, left behind, gave up). `transit::check` is part of `check_sim_invariants`.
- **Scripted player** (`scenarios::transit::TransitPlayer`): a depot near the highway, then lines across the town
  through its centre (`radial_layouts`, stops every `STOP_GAP_M` on long legs: `densify`), laid out again (routes
  anew, buses kept) when the town has grown by half; a bus more on lines that ran full, one less on nearly empty
  ones. With `trams`, once it has `TRAM_MONEY` beyond its reserve, also a tram line (tried once a day until one runs:
  `make_tram_line`: track along `tram_corridor`, the straightest long road run nearest the centre, stops about
  `TRAM_STOP_GAP_M` apart; a tram depot near an end, joined by track). The `headless`
  example runs it in `hierarchy` and `european` (from 2,500 residents, with trams); `*_no_transit` are the same towns
  without.

## Parking (`parking`)

Every household car is a real car (`world.parking.cars`, keyed `(household, number)`, `CarKey`): it stands on a
parking space (`CarAt::Spot`), drives as a vehicle (`CarAt::Road`), or is out of sight (`CarAt::Away`: on a trip made
off the map, or left where no space could be found: a garage or car park not on the map). A space holds at most one
car; a car is in one place; a space is taken only by the car standing on it or by a car trip holding it, and a hold
the car does not end on is let go (`parking::check`, part of `World::check_sim_invariants`, so the fuzz, undo and
damaged-save searches check it). A resident leaving the city, or put back by undo, ends any car trip of theirs
(`day::drop_car_trip`).

- **Kerb bays** (`parking::kerb_bays(world, segment) -> [Vec<(from, to)>; 2]`, metres from `a`, side 0 left of
  `a -> b`, 1 right): parallel bays `KERB_BAY_W_M` (2 m) beside the carriageway of streets (both sides) and narrow
  streets (the right side only: one row beside the shared carriageway); none on pedestrian streets, avenues or the
  highway. Between the corners: none within `KERB_CLEAR_M` (5 m) of a junction's zebra or stop line or of a
  mid-block zebra, runs of at least two cars. The pavement steps out round each run (`parking::bay_out(runs, d)`: 0
  outside, `KERB_BAY_W_M` along it, a ramp of `KERB_RAMP_M`): the walking network's pavement follows it, and gfx
  draws the bays and the stepped kerb from it. Junction geometry keeps the narrow street (bays end before the
  corners: build-outs). One space per `KERB_SPOT_M` (5.8 m), named `SpotKey::Kerb { segment, side, k }`; their poses
  and the pavement point beside each: `parking::kerb_spot(world, key) -> KerbSpot { pos, heading, walk }`, all of
  them `world.parking.index.spots` (derived, rebuilt with the roads).
- **Car parks and garages** the player placed (`services`): rows of bays across the whole lot (a row along the front,
  then rows back to back with an aisle between each pair), on every deck of a garage (`parking::spot_height`: the
  deck, `DECK_M` 3 m apart). Their spaces are public: they are in the kerb index after the kerb spaces
  (`KerbIndex::kerb_count`), found by the same search within `PARK_PUBLIC_WALK_M` (120 m, longer than a kerb's), and
  reached on foot from the car park's door. Still keyed `SpotKey::Lot { building, k }`.
- **Lot spaces** (`parking::lot_spots(world, building)`, `SpotKey::Lot { building, k }`): the spaces the building's
  model has (a house's driveway, the marked bays of a supermarket or a block of flats: `walk::model_spots`, written
  from the game's generators like the doors), then a car park in the yard of a shop or office (rows of
  `LOT_BAY_W_M` bays `LOT_ROW_M` deep, an aisle between two rows, up to `WORK_YARD_ROWS` rows) or of a works (its first
  yard row; `WORKS_YARD_ROWS` 2), or a courtyard row (`COURTYARD_ROWS` 1) behind a level-3 row or corner of a
  perimeter block and a town-centre building from level 2. Used by trips to that building (residents, staff,
  customers).
- **Garages** (#107): spaces out of sight that come with a building, `parking::garage_spaces(b)`
  (`GARAGE_PER_CELL` per built cell by level, less the spaces the building's model draws): rows and corners of a perimeter block [0, 0, 1.5] (underground), the
  town centre [0.5, 1, 1.5], shops and offices [0, 1, 2], works [0.5, 1, 1] (the staff car park), houses 1 (the
  garage or carport beside the house); terraces none (their cars stand at the kerb). They are lot spaces after those one can
  see (`SpotKey::Lot { building, k }`, `k` from `lot_spots(..).len()`; `parking::in_garage(world, space)`), stand at
  the building's door (a car there is reached at once) and are not drawn (`parking::parked` leaves them out).
  `ParkingTotals::garage` counts them (they are part of `lot`). Car parks and garages the player places are public
  spaces of their own (#110, below); a placed building has no garage of this kind. An older build reads a car
  in a garage as standing on a space that is gone and parks it again near the building.
- **Choosing a space** (`parking::choose`): a free space on the destination's lot, else the nearest free kerb space
  within `PARK_WALK_OK_M` (40 m) of the door (one across the street counts `PARK_ACROSS_M` 30 m further: people
  park on their own side), else within `PARK_WALK_MAX_M` (80 m: "further away when full"), else none: the car goes
  out of sight on arrival and the trip goes on (`ParkingStats::gave_up`). Short because people walk in real time on
  a compressed clock (80 m is about an hour of the day). Nobody circles: the space is chosen when the car sets off
  and held for it, and the car is routed there once.
- **A car trip drawn on the map** (`world.parking.trips`, `CarTrip { car, leg, to, depart, then }`, legs
  `Leg::{ToCar, Driving, Searching(space), GaveUp, FromCar}`): the driver takes their car (the one they hold, else a
  free one of the household nearest the door: `take_car`), walks to it with everyone coming along (a walker; a car
  within `CAR_AT_DOOR_M` 30 m of the door, or on the lot, is reached at once), the car pulls out from its space, drives
  to the space held near where they are going, parks, and they walk to the door. The walks are drawn for everyone up
  to `CAR_WALK_FULL_POP` (5,000) residents and for a share falling to `CAR_WALK_SHARE_LARGE` (0.3) at
  `CAR_WALK_LARGE_POP` (20,000), the same people each time (the rest reach the car at once): a level of detail like
  the car share. A trip made off the map takes the car away when they set off and parks it near where they arrive;
  so does a car trip that goes off the map on the way (its departure cancelled while the car still stood on its space,
  its road taken away, the walk to the car finished off screen: `day::car::abandon_off_map`), except a car already
  parked at the end of the drive.
  Back home, the car stays where it stands, free for the household. Parking's part of the mode choice
  (`day::mode`): someone who could drive (their car with them, or a free household car from home) and whose car
  stands within `CAR_AS_FAR_M` (40 m) of as far away as where they are going walks there instead, whatever the day's
  draw, if the way is within how far they ever walk (`parking::car_walk`). A household's cars are made, parked near home,
  as it gets them, and go with it (every `CAR_SWEEP_TICKS`, a `CAR_SWEEP_PARTS` part of the households at a time,
  by slot, never on the hour); a car left out of sight while nobody has it out comes
  back to a free space near home at the next sweep. How many cars a household owns follows where it lives
  (`CAR_SHARES`, "Citizens and households"): about 0.6 a household in the town centre, 0.75 in flats, 1.1-1.4 in
  houses. In the scripted cities at 20,000-22,000 residents about 5 % of cars stand out of sight at the busiest hour
  (55-75 % before), most of them at work.
- **What a full district costs**: drivers park further away (up to `PARK_WALK_MAX_M`) and walk; the walk is part of
  the door-to-door commute (happiness, lateness, the hours a business is paid for); a car that finds nothing is out
  of sight (`ParkingStats::gave_up`), which the parking map's "Cars out of sight" shows. The answer is denser
  building with garages (perimeter blocks, the town centre), and, when it comes, car parks and public transport.
  Money: the time a driver spends on the way to the space held for them and the 3 s kerb stop count as traffic loss
  like any time on the road beyond `TRAFFIC_FREE_FACTOR` times free flow (a business loses the output whatever kept
  its staff on the road, and the budget page then shows a jammed or full district as lost tax); the walks between car
  and door do not (they are part of the free-flow estimate, `CarTrip::walk_s`: walking is not lost in traffic).
- **Read**: `parking::stage(world, citizen) -> Option<CarStage::{WalkingToCar, Driving, LookingForParking,
  WalkingFromCar}>` (looking for parking over the last `PARK_SEARCH_M` 120 m to the door), `parked(world)` (every
  parked car: key, centre, heading, looks seed; re-read when `world.parking.version` changes),
  `car_on_road(world, vehicle)`, `segment_use(world, segment)` and `lot_use(world, building)` (spaces taken, all),
  `taken(world, space)`, `spot_pose(world, space)`, `world.parking.stats` (`ParkingStats { lot, kerb, far, gave_up,
  walked_m }`).

## City services and placed buildings (`services`)

Buildings the player places by hand, and the services they provide. Everything else that later services, schools and
special buildings need is here too: one catalogue, one placing rule, one model of providers and consumers, one place
for what going without does.

- **The catalogue** (`services::CATALOGUE`, `Facility::spec() -> &Spec`; `Facility` variants are only appended): name,
  blurb, `group` (`Group::{Power, Water, Parking, Safety, Health, Waste, Education}`, the drawer's pages), lot `size` in cells `[width along the front,
  depth]`, where its `door` and its drive (`access`: the road connection) are along the front (0 left, 1 right, seen
  from the road), `price`, `upkeep` a day at full funding, `provides: Option<(Service, amount)>`, `needs: &[(Service,
  amount)]`, `store` (water towers), `fuel_per_unit` (dollars per unit-hour made), `pollution` (for the land-value
  fields; no reader yet), `site: Site::{Road, River}` (river sites within `RIVER_SITE_M` 120 m of the west edge),
  `unlock` (residents needed: the milestone), `storeys`. Units (`Service::unit`): power MW, water and sewage m³/h,
  parking spaces.

  | Facility | Lot | Price / upkeep | Provides | Needs | Site, unlock |
  |---|---|---|---|---|---|
  | `GasPlant` | 3 × 3 | $6,000 / $150 | 6 MW, fuel $42/MWh, smoke | | road |
  | `WindTurbine` | 2 × 2 | $5,500 / $110 | up to 2.5 MW | | road |
  | `SolarField` | 4 × 3 | $8,000 / $140 | up to 4 MW | | road, 600 |
  | `CoalPlant` | 5 × 5 | $42,000 / $2,000 | 45 MW, fuel $30/MWh, more smoke | | road, 4,000 |
  | `WaterPump` | 2 × 2 | $5,000 / $260 | 180 m³/h | 0.4 MW | river |
  | `Well` | 1 × 1 | $2,400 / $70 | 24 m³/h | 0.05 MW | road |
  | `WaterTower` | 1 × 1 | $4,500 / $60 | stores 400 m³ | | road, 800 |
  | `TreatmentWorks` | 4 × 3 | $12,000 / $380 | 200 m³/h of sewage cleaned | 0.6 MW | river, 1,000 |
  | `Outfall` | 1 × 1 | $1,500 / $30 | sewage into the river untreated | | river |
  | `CarPark` | 3 × 3 | $3,200 / $40 | 24 spaces | | road |
  | `Garage` | 3 × 3 | $12,000 / $160 | 96 spaces on 4 decks | 0.05 MW | road, 3,000 |

- **A placed building** is a `Building` with `placed: Some(Placed { facility, funding })` (`Building::is_placed`). Its
  `zone` is `Zone::Square` (nothing grows or levels up), its `uses` empty, its `form` `Detached`; its lot is the whole
  footprint (no yard). It is never abandoned, does not give way to roads (`gives_way_to_roads` is false: a road or a
  roundabout through it is refused with `BuildingInTheWay`), and the bulldozer takes it down like any building.
- **Placing**: `Command::Place { facility, cell, facing }` lays the lot out from front cell `cell` (the middle of the
  front, rounded left), its width along the front, its depth behind (`services::plot`, which `preview` and `apply`
  both run). Every cell must be usable land of the lattice (zoned or not) with no building on it, not a square, its
  front cells must face a road on `facing`'s side, a river site must be by the river, and the town must have
  `unlock` residents. Refusals: `CommandError::CannotPlace(PlaceProblem::{Locked { needs }, NoLand { at }, NotFacingRoad
  { at }, InTheWay { at, building }, AwayFromRiver { at }, OnSquare { at }})`, or `InsufficientFunds`. Paid at `price`.
  `Preview::placed` is the footprint, `zone_cells` the cells. The tool's helpers: `services::snap(world, facility, pos,
  turn) -> Option<(CellRef, Facing)>` (the lot whose middle is nearest the pointer among the road sides within reach;
  `turn` picks another side or corner), `layout` (the footprint whether or not it fits: the ghost), `in_the_way` (the
  buildings on it). Its seed comes from where and when (no random draw), so the planner's scratch copy places the same
  building.
- `Command::SetFunding { building, percent }` (`FUNDING_MIN..=FUNDING_MAX`, 50-150 %): capacity and upkeep scale with
  it (`Placed::share`, `Placed::upkeep`). Refused with `CannotPlace(NotPlaced | BadFunding)`.
- **Capacity, coverage and need, one model.** A provider serves consumers within its `Reach`:
  - `Reach::Network` (power, water, sewage): every road carries the service; the networks are the components of the
    road graph. A building is on the network of the road its drive meets (`services::drive_point`, found by the
    access search). The providers of a network pool what they can give (`available`: capacity at funding, nothing
    while they lack the power they run on); the city's connection at the highway is a provider on its network
    (`IMPORT_CAPACITY` [5 MW, 50 m³/h, 50 m³/h] at `IMPORT_PRICE` [$55/MWh, $2.6/m³, $2.2/m³]: enough for the first
    3,000-4,000 residents, dearer than making it). Consumers are
    served nearest first by road distance from the providers; once one does not fit, it and everyone further go
    without (a brown-out hits the far end first). What is used is drawn from the cheapest providers first (free ones,
    then by fuel, the import last; for sewage the works before outfalls, outfalls before the highway); spare power that is cheaper to make than `POWER_EXPORT_PRICE` ($32/MWh) is sold at
    the highway up to `POWER_EXPORT_MAX` (20 MW). Towers fill from spare water and give it back in a shortfall
    (`TOWER_RATE_M3H` 120 m³/h each). Sewage is the water a building got times `SEWAGE_SHARE` (0.9); works treat it,
    outfalls let it into the river untreated (`services.river`: where and how much), and a pumping station drawing
    downstream of untreated sewage (the river runs south, so further south: larger `y`) gives dirty water to the
    buildings its network serves (`Lack::DIRTY_WATER`, `NetworkStat::dirty`). Water a building draws: per resident at
    home `WATER_M3H_PER_RESIDENT` 0.008 m³/h (about 190 litres a day), per job place of a shop floor 0.004, offices
    0.003, works 0.012, times `services::water_curve` (homes: a breakfast peak of 1.7 around 6:30, the evening 1.3,
    0.3 at night; workplaces as for power). A 10,000-resident town draws about 100 m³/h, 170 at breakfast.
  - `Reach::Road(m)` and `Reach::Area(m)`: `services::coverage_by_road(world, from, p, reach)` and
    `coverage_by_area(providers, p, reach)`, for parks to come (fire, police, health, refuse depots and schools use
    `Reach::Response`: below).
  - `Reach::Spaces`: car parks and garages offer their spaces to everyone through `parking` (below).
  - Who needs what is `services::need(world, building, service, hour)`: placed buildings their `needs`; every other
    building with uses draws power by use (`POWER_KW_PER_RESIDENT` 0.5 kW per resident at home,
    `POWER_KW_PER_SHOP_JOB` 0.6, `POWER_KW_PER_OFFICE_JOB` 0.5, `POWER_KW_PER_INDUSTRY_JOB` 1.0 per job place),
    `POWER_PER_LEVEL` (15 %) more per level, times the use's curve over the day (`services::day_curve`: homes low at
    night, a breakfast bump, the evening peak at 1.4 around 19:00-21:00; shops 8:00-20:00, offices 8:00-18:00, works
    through two shifts and 60 % at night). A 10,000-resident town draws about 7-8 MW, 10-11 MW at its evening peak.
    `effects::consumes` decides who is on a service's list.
  - Weather (no random draw): `services::wind(world)` 0.05-1 of a turbine's most, smooth over hours from the clock
    and the seed; `services::sun(world)` from 6:00 to 20:00, highest at 13:00, a little less when the wind is up.
  - `services::emitters(world)`: each smoking station (`Spec::pollution`) and how much it gives off at its output
    now. The hook for the pollution and land-value fields (#43, #44), which are not on `main` yet: nothing reads it.
  - Derived, never saved: networks, road connections and distances are worked out again only when the roads or the
    placed buildings change, the consumers' order when the buildings change (version counters). Supply is shared out
    every `ROUND_TICKS` (200 ticks, a quarter of an in-game hour), half a round off the hour (so never on the step at
    midnight): `services::tick` after the hourly money.
- **What going without does** (`services::effects`, the one place): a building that lacks anything does not level up
  (`can_upgrade`); a shop floor without power has no customers (`open_for_customers`, in `day::destination`); a home
  without power, water or sewers, or with dirty water, loses housing happiness (`LACK_COMFORT` [0.6, 0.7, 0.5],
  `DIRTY_WATER_COMFORT` 0.4); the worst unmet share lowers demand (`demand_penalty`, `SHORTAGE_DEMAND_WEIGHT` 1.2); at
  midnight a day counts as short for a building that went without for `SHORT_DAY_SHARE` (25 %) of it, and households
  whose home was short `SHORT_LEAVE_DAYS` (2) days in a row move away with `SHORT_LEAVE_CHANCE` (0.3) a night.
- **Read**: `world.services.lack(b) -> Lack` (a bit per networked service: `has(s)`, false for any other service;
  `dirty_water()`, `services()`), `supply_of(b) -> Supply {
  lack, short_rounds, short_days }`, `services::facility_view(world, b) -> FacilityView { placed, spec, output: Output
  { available, used }, capacity, upkeep, stored, spaces, lack, connected }`, `totals(world, s) -> NetworkStat {
  supply, demand, served, consumers, short, import, export, stored, store, providers, connected, dirty }`,
  `road_network(world, s, segment)` (the network a road is on), `consumes(world, b, s)`, `served(world, b, s)`,
  `coverage(world, b)` (0..1: the hook land value reads), `world.services.networks`, `output`, `stored`, `today: Bill`,
  `unmet`, `river`, `version` (bumped every sharing-out).
- Saved in extension block 16 (`ServicesSave`): which buildings are placed (facility index, funding), every
  building's supply record, water in towers, providers' output, the networks, the day's bill, the river; and the
  budget's service lines. A save without it is a town with the highway connection and no placed buildings.
- **Staff.** Every placed building gives jobs: a `Use::Public` slot of `Spec::staff` places at its funding
  (`services::staff_places`; a lower funding takes places away only as people leave). Public jobs pay no business tax,
  count in `Stats::jobs` (neither trade) and in residential demand as free jobs; tier skilled, office hours. In the
  body a placed building is written empty (its staff travel in the blocks).

### Fire, police and health (`services::civic`, `cover`, `incidents`, `fleet`)

- **Stations** (`Group::Safety`, `Group::Health`; `Spec::vehicles`, `beds`, `care_m`, `staff`):

  | Facility | Lot | Price / upkeep | Vehicles, beds | Unlock |
  |---|---|---|---|---|
  | `FireStation` | 3 × 3 | $9,000 / $1,400 | 2 fire engines | 0 |
  | `FireHq` (main fire station) | 4 × 4 | $26,000 / $3,600 | 5 fire engines | 4,000 |
  | `PoliceStation` | 3 × 2 | $8,000 / $1,300 | 3 police cars | 400 |
  | `Clinic` | 2 × 2 | $6,000 / $900 | 1 ambulance, 8 beds, care 450 m | 300 |
  | `Hospital` | 5 × 4 | $30,000 / $4,200 | 4 ambulances, 60 beds, care 1,000 m | 3,000 |

  Vehicles at funding: `round(vehicles × share)`, at least one. Their upkeep is a budget line each
  (`ServiceLines::civic` `[fire, police, health, waste, schools]`); `SERVICES_RUN_BY_PLAYER` (0.92) is the share of
  the old per-resident services figure the placed services now stand for (power 20 %, water and sewage 15 %, fire
  10 %, police 8 %, health 7 %, refuse 12 %, schools 20 %).
- **Cover** (`Reach::Response(s)`, `cover`): a station's reach is the road travel time from its drive to every
  junction within `COVER_SEARCH_S` (600 s): each road at its limit times `SIREN_SPEED_FACTOR` (1.2), `COVER_NODE_S`
  (2.5 s) a junction. A response estimate is that time times the station's measured slowdown (`StationLog::slowdown`:
  a moving average of what its runs took over the free-flow estimate, `COVER_SLOWDOWN_WEIGHT` 0.2, starting at 1.25,
  saved) plus `TURNOUT_S` (8 s): a jammed town's stations cover less. Covered: within `FIRE_COVER_S` 120 s,
  `POLICE_COVER_S` 150, `HEALTH_COVER_S` 180. The free-flow reach is derived, never saved: worked out when a station
  is placed, again for the stations whose reach box a road edit's area touched (the change log; all of them when the
  log cannot say, the same answer), never on a whole-map pass. Read: `services::response_to(world, s, b)`,
  `covered`, `segment_response(world, s, segment)`, `cover_s(s)`, `cover::reach_count`.
- **Calls** (`incidents`): every `INCIDENT_CHECK_TICKS` (40) each kind owes draws at its rate times its highest risk;
  each draw picks one building (fires) or citizen (the rest) at random and keeps it with its risk over the highest
  (rejection sampling: a few draws a check, never a pass over the buildings). Rates: `FIRE_PER_BUILDING_DAY` 0.001,
  `CRIME_PER_RESIDENT_DAY` 0.0004, `ILLNESS_PER_RESIDENT_DAY` 0.0007, `ACCIDENT_PER_WORKER_DAY` 0.0001 (at work). Risk:
  a fire by age, level, a works, outside fire cover (×1.6), bad air, a brown-out (×2); a break-in at a citizen's home by
  cheap land, a household out of work (×2), density, outside police cover (×1.8); illness by age (seniors ×3), air and
  ground at home, dirty water (×1.8), less with care nearby; accidents four times as often at works. A town of
  about 10,000 sees some 4 fires, 10 break-ins and 6 medical calls a day.
- **Dispatch and runs** (`fleet`): the free vehicle with the best estimate (an ambulance only with a bed free at its
  base) goes; a call nobody can take waits. A run is a real vehicle on a `TripPurpose::Service` trip from the station
  to the building's road point (`Vehicle::siren` on), then `Working` off the road at the kerb (`services::at_work`:
  `FIRE_WORK_S` 70, `POLICE_WORK_S` 45, `AMBULANCE_WORK_S` 35), then back with lights off. A leg the road cannot carry
  (no route, stuck, its road removed, no start in time) is finished off the map in its expected time (`Away`). Runs
  of a station that went drop; a call whose building went sends its vehicle home.
- **Priority** (`drive`): a vehicle with its lights on drives at `SIREN_SPEED_FACTOR` over the limit; a car ahead
  in its lane within `SIREN_YIELD_M` (60 m) moves to the lane beside where there is room; a signalled arm with it
  within the detection range gets the green (the running phase ends after `SIREN_MIN_GREEN_S`, 3 s, if it may; a
  green serving it is held).
- **Outcomes**: in time within `FIRE_REACH_S` 200 s, `CRIME_REACH_S` 240, `MEDICAL_REACH_S` 300 from the call. A fire
  not reached by then damages its building (`civic.damaged`: no levelling up, its residents unhappy, repaired after
  `REPAIR_DAYS` 2); a second burns it out (taken down, its people leave; a `Ruin` stands until something is built there,
  at most `RUIN_DAYS`). A break-in adds crime to its 64 m cell (`CRIME_WEIGHT` [0.5 caught, 1.0 got away], ×0.6 a day):
  `services::crime_at` takes land value down by up to `VALUE_CRIME` (0.12) through `land::Hooks::crime`. A patient
  reached in time goes to a bed (`TREAT_H` 8 h) and misses `SICK_TREATED_H` (14 h) of work; one not reached misses
  `SICK_UNTREATED_H` (40 h) and, if old, dies in the night with `UNTREATED_FRAIL` (8) times the old-age chance (at
  least `UNTREATED_DEATH_MIN`). The ill stay home (`services::is_sick`, `day::decide`). Everyday care: within a
  clinic's or hospital's area (`care_at`, `land::health_care`) residents' health is better and illness rarer.
- **Effects in one place** (`services::effects`): a damaged building does not level up; nothing grows to the third
  level outside a fire station's cover.
- **Grace**: a new town, and a town saved before these services, has `CIVIC_GRACE_DAYS` (3) of grace
  (`civic.grace_until`): fires do no damage, crime no harm, the untreated do not die.
- **Read**: `services::calls`, `at_work`, `run_of(world, vehicle) -> RunView`, `runs_of(world, station)`,
  `civic_view(world) -> CivicView` (today and yesterday's `CivicDay`, open calls, stations, vehicles, beds, the ill,
  cover shares of a sample), `beds`, `vehicles_of`, `vehicles_out`, `damaged`, `crime_at`, `care_at`, `is_sick`,
  `world.services.civic.{incidents, runs, stations, sick, damaged, ruins, crime, notices, version}` (`notices`: what
  the interface tells, not saved). `services::incidents::raise` raises a call by hand (tests and dev demos only).
- Saved in extension block 21 (`civic::CivicSave`).

### Refuse (`services::waste`)

- **Facilities** (`Group::Waste`; `Spec::tip` tonnes a day taken in, `Spec::holds` tonnes held):

  | Facility | Lot | Price / upkeep | What it does | Unlock |
  |---|---|---|---|---|
  | `WasteDepot` (refuse depot) | 3 × 3 | $7,000 / $900 | 4 refuse lorries | 600 |
  | `Landfill` | 5 × 5 | $9,000 / $500 | takes 400 t a day, holds 2,500 t; fouls the ground, a bad neighbour | 0 |
  | `RecyclingYard` | 3 × 3 | $10,000 / $700 | sorts up to 25 t a day off the burial (`RECYCLE_SHARE` 0.6 of each load) | 3,000 |
  | `Incinerator` | 4 × 4 | $28,000 / $1,600 | burns 60 t a day, up to 4 MW while it burns, smoke 0.5 | 6,000 |

  Every waste facility's upkeep, and what refuse taken out of town cost, is the refuse budget line (`civic[3]`).
- **Piles, never swept**: a building puts out `waste::rate` tonnes a day (`WASTE_T_PER_RESIDENT_DAY` 0.0012 per
  resident, per job place 0.002 shops, 0.0008 offices, 0.003 works, 0.0005 the city's staff; `WASTE_PER_LEVEL` 10 %
  more a level). Its pile is that rate times the days since its street (the road segment of its front) was last
  emptied (`waste.seg_last`), since it was built or since the service began (`waste.epoch`), at most
  `WASTE_PILE_CAP_DAYS` (6): `waste::pile`, `days_waiting`. No pass over the buildings per tick.
- **Rounds**: every `WASTE_CHECK_TICKS` (200) a depot with a free lorry looks at the streets its lorries reach within
  `WASTE_ROUND_S` (240 s; its reach is worked out as the stations' are) and, when refuse waits there (at least
  `WASTE_STOP_MIN_T` a street), sends a lorry (`VehicleClass::RefuseLorry`, real `TripPurpose::Service` legs) to up
  to `WASTE_STOPS` (8) of the fullest, nearest next. At each stop the crew empties every street whose middle is within
  `WASTE_STOP_AREA_M` (110 m) (`WASTE_STOP_S` 4 s, 0.3 s a building, at most 45 s); a lorry carries `LORRY_T` (10 t).
  Full or done, it drives to the nearest incinerator with room in its day, else the nearest landfill not full, else
  out to the highway, where a neighbour takes it at `WASTE_EXPORT_PRICE` ($45 a tonne); it unloads
  (`WASTE_UNLOAD_S` 25 s; a recycling yard takes its share first) and drives home. A leg the road cannot carry is
  made off the map in a minute. Incinerators burn a 24th of their day each hour.
- **What uncollected refuse does** (from `WASTE_OVERDUE_DAYS`, 2 days): every hour, overdue tonnes are counted per
  64 m cell (`waste.grid`, saved); `waste::waste_at` takes land value down by up to `VALUE_WASTE` (0.08) through
  `land::Hooks::waste` and makes illness up to `WASTE_ILLNESS` (0.8) likelier; a home whose own refuse waits more than
  `WASTE_HOME_DAYS` loses `WASTE_COMFORT` (0.25) of its comfort. Nothing during the town's grace. A landfill fouls the
  ground (`GROUND_PER_LANDFILL`, more as it fills) and, like every waste facility, is a bad neighbour for land value
  (stations of fire, police and health are not).
- **The street index** (which buildings each street's bins are emptied from: `waste::ensure_streets`, derived, never
  saved) follows the change log: a road change finds every building's street again, a building change only the
  buildings round its area (`waste::street_index_is_fresh` checks it against a fresh look, tests). It is a pure
  function of the roads and buildings, so a loaded world finds what the running one has whenever it looks.
- **Read**: `waste::rounds`, `round_of_vehicle`, `waste_view` (made a day, today's and yesterday's `WasteDay`,
  overdue share, lorries, landfill held and room), `lorries`, `fill_share`, `pile`, `days_waiting`, `rate`,
  `waste_at`; `world.services.waste.{filled, bunker, taken, version}`.
- Saved in extension block 21 (`waste::WasteSave`). A save without it: its bins fill from its load.

### Schools and education (`services::education`)

- **Schools** (`Group::Education`, `Service::Education`; `Spec::places` at full funding, `Facility::school_level()`):

  | Facility | Lot | Price / upkeep | Places, ages, staff | Unlock |
  |---|---|---|---|---|
  | `PrimarySchool` | 3 × 3 | $12,000 / $1,100 | 360, six to ten, 22 staff | 0 |
  | `SecondarySchool` | 4 × 4 | $26,000 / $2,300 | 700, eleven to seventeen, 45 staff | 1,500 |
  | `College` | 5 × 4 | $48,000 / $3,800 | 900, eighteen to twenty-one, 70 staff | 6,000 |

  Places scale with funding (`education::places`); a lower funding takes no pupil out, it only stops new ones. Their
  upkeep is the schools budget line (`civic[4]`).
- **Calendar.** One in-game day is a year of a life (`SCHOOL_AGES` [[6, 10], [11, 17], [18, 21]]). A pupil finishes a
  school after attending `SCHOOL_DAYS` ([3, 4, 3]) school days there and leaves with that level when too old for it
  (`Citizen::education`: `Education::{None, Primary, Secondary, Higher}`, `name()`, `index()`). A college takes only
  those who finished secondary school.
- **Catchment.** A school is a station of the cover model (`cover`): its reach is the road time from its drive, worked
  out when it is placed and again where a road edit touched it. Its catchment is the homes within
  `SCHOOL_CATCHMENT_S` ([120, 220, 600] s: primary, secondary, college) by road, the measured slowdown included.
- **Places** (at night, with the household's review, `life::night` → `education::review`): a child of school age
  without a place gets one at the school of the right level with room nearest home by road among those whose
  catchment takes the home; one without is counted (`SchoolDay::without_place`, primary and secondary). A pupil past
  the school's ages leaves it, with the level if finished (`SchoolDay::finished`). A citizen who leaves town or dies
  gives the place up.
- **The school day.** Monday to Friday (`education::school_day(day)`; day 1 is a Monday, as the calendar shows).
  Lessons begin at `SCHOOL_START_H` (8:00) plus up to `SCHOOL_START_SPREAD_H` (0.5 h) by habit; a pupil leaves home
  their expected trip before that and `COMMUTE_LEAD_H` more (`day::expected_school_ticks`: the last trip to school,
  kept in `Citizen::commute_ticks` for pupils without a job, × `COMMUTE_TIME_MARGIN`; before the first, the estimate
  on foot where they would walk it, else by road or off screen; at most `SCHOOL_TRIP_MAX_H`, 4.5 h, since a school
  minutes away on foot is hours of the game's clock away, as a commute is). Pupils walk alone (`day::mode`, the walking
  rule up to `WALK_MAX_H`), else go off the map (`NoCar`: a lift or a school bus, for public transport to take over),
  young adults by car if they have one. A pupil who has not set off by `SCHOOL_LATE_H` (9:30) stays home that day; the
  ill stay home. At school they count as at work (`Activity::Working`) until `SCHOOL_END_H` (14:00, college an hour
  later), then go home alone. A day counts as attended on arrival (`Pupil::attended`, `SchoolDay::attended`).
- **Jobs ask for education** (`Education::for_tier`: basic work none, skilled work secondary school, professional work
  a college; `life::jobs`): a job seeker takes only vacancies they are educated for, so an uneducated town cannot fill
  its skilled and professional jobs (commuters from outside do). The college-educated leave basic work to others
  while they have been out of work under `PICKY_DAYS` (2) and the town's unemployment is under
  `PICKY_UNEMPLOYMENT` (4 %). A building levels up to work that asks for more only while at least a quarter of its
  workers have that education (`effects::can_upgrade`).
- **Newcomers** bring an education by their seed (no random draw): adults by `NEWCOMER_EDUCATION` ([0.04, 0.16, 0.45,
  0.35]: none, primary, secondary, college), the young as far as their age took them; children born in town have
  none until they finish a school.
- **Land value**: within a primary or a secondary school's catchment the land gains (`land::Hooks::schools`, 0.5 for
  each, weighted `VALUE_SCHOOLS`). It is read from a grid of 64 m cells (`cover::schools_at`, derived, never saved),
  worked out again when a school or its reach changes, and only round a road edit's area otherwise.
- **The scripted player** places schools where homes lie outside every catchment of a level or its schools are full
  (`scenarios::keep_schools`, hourly from `keep_services`): a primary school from 400 residents, a secondary from
  2,000, a college from 7,000, at most `1 + residents / [3,500, 8,000, 30,000]` of each.
- **Read**: `education::places(world, b)`, `taken`, `catchment_s(facility)`, `in_catchment(world, level, home)`,
  `reach(world, level, home) -> SchoolReach::{NoSchool, Beyond, Full, Free(school)}` (a pass over the town's schools:
  the education map and the panels), `school_of(world, citizen)`, `at_school(world, citizen, b)`, `level_for_age`,
  `school_day`, `school_view(world) -> SchoolView { today, yesterday, taken, places, schools (per level), adults (by
  education), of_age, pupils (primary and secondary), students (college), open_for_want }` (a pass over the citizens:
  a few times a second at most); `world.services.schools.{pupils, today, yesterday}` (`Pupil { school, level, attended,
  last_day }`, `SchoolDay { attended, finished, without_place }`).
- Saved in extension block 24 (`education::SchoolsSave`). A save without it: no pupils (children get places the next
  night), and its people get the education newcomers bring (`education::educate_older_save`).

## Zoning (`zoning`)

### Lattices, blocks and cells

- `world.zoning: Zoning { lattices: Vec<Option<Lattice>>, blocks: Vec<Block> }`. A `Lattice` is a grid of 8 m cells
  with an origin and a unit direction `u` of its `+i` axis (`+j` along `v = (-u.y, u.x)`). `LatticeId::WORLD` (0) is
  the map grid: its cell `(i, j)` is `Cell (i, j)`, so a right-angle grid city on the cell lattice is exactly
  lattice 0. `CellRef { lattice, i, j }` names a cell (`CellRef::world(Cell)`).
- Each side of each segment owns blocks: `Block { segment, side: Side::{Left, Right}, lattice, min, max, front:
  Facing, priority }` (`cells()`, `in_front_row(c)`, `depth_of(c)`, `Zoning::blocks_of(segment)`). Blocks are
  `BLOCK_DEPTH` (6) rows deep (48 m), so streets up to about 100 m apart can be zoned all the way in. Side is seen
  travelling `a -> b`.
- Straight roads have straight lattices, shared with a lattice they line up with at both ends (parallel or
  perpendicular within `LATTICE_ANGLE_TOL_DEG` 0.2°, offset a whole number of cells within `LATTICE_OFFSET_TOL`).
- Curved roads get a strip per side (`Lattice::strip: Option<Strip>`, `Lattice::is_strip()`): column boundary `i0 +
  k` is the half-line from `frames[k].0` (on the kerb, 4 m from the centre line) along the unit normal `frames[k].1`;
  cell `(i, j)` is the quadrilateral between boundaries `i` and `i + 1`, `j..j+1` cell sizes out. Neighbouring cells
  share edges exactly: rows follow the kerb, narrower inside a bend, wider outside. Columns are about 8 m along the
  first row; a curve continuing a straight road starts where the straight road's block ends. Rows stop where a cell
  would be narrower than 4.5 m or wider than 12.5 m (a 24 m radius street keeps one row inside, a 70 m ring three or
  four). A split curve keeps its strips.
- Use each lattice's own geometry, never `u` / `origin`, on a strip: `world_at`, `local`, `cell_of`, `cell_center`,
  `cell_corners`, `axes_at(x) -> (u, v)`, `dir_at(x, facing)` work for both kinds (`dir(f)` on a strip answers for
  its first column).
- `ZoneCell { zone, building, covered, blocked: Option<Blocked::{Road, Contested, Building}>, fronts }`: `usable()`
  (covered and not blocked: draw these as zoneable land), `free()`, `fronts_on(facing)` (a road right in front on that
  lattice side; corner cells of a shared lattice front two roads).
- Overlaps: cells under a road's reserve are `Blocked::Road` and lose their zone; cells beyond a road's end are not
  zoneable. Where cells of two lattices overlap, the cell fewer rows from its own road keeps the land, then the older
  road (lower `serial`); the other is `Contested`. Cells overlapping another lattice's building are
  `Blocked::Building`. Land changing hands keeps its zone (a newly usable cell takes the zone of the other lattice's
  cell under its middle). A cell whose blocks go keeps its zone and building, uncovered, so zoning survives road
  edits.

### Block grids, greens and cut land

- A face of the road graph whose sides are all straight roads in two directions within 30° (square, rectangle,
  trapezoid, a block a few degrees off true, an L) gets one grid fitted between its kerbs: columns run kerb to kerb,
  each stretch between two kerbs of one direction divided into whole cells (stretched or squeezed by under half a
  cell, cells 4-13 m a side), rows likewise; facing and meeting streets share rows, corner cells front both roads.
  Faces on the cell lattice (every corner on a cell centre, sides along the map's axes, kerbs half a cell from their
  centre lines: roads of the old reserve) keep the shared straight lattices; a block on whole cells anywhere else gets
  its grid too (each road's own straight lattice starts from its own nodes, and a hand-drawn or turned block would get
  two or three lattices on top of each other, #136; a face an older build kept so is kept as laid,
  `faces::kept_by_old_rule`); faces wider than 720 m keep per-road lattices. The grids' strips travel
  in extension block 4 with the other lattices, which lattices are face grids and how their bands join in block 18
  (older saves find them from the blocks, `blocks::derive_faces`). A face's plan is a pure function of the face: it is
  read from the face's key (its smallest half-edge), wherever the walk round it began (`faces::plan`); a face none of
  whose roads changed keeps its blocks when they are on the plan from any of its streets (an older build's,
  `FacePlans::as_laid`). A road edit lays out again the faces round the roads it changed, the sides of those faces
  that are not as planned, and every road on a grid that one of these leaves (it went, or its face plans it
  elsewhere: a face that can no longer be walked, a side with no plan, comes off its grid) (`close_over_faces`); the
  grids by strip, the roads with blocks by lattice and by where their blocks lie (`blocks::BlockIx`) and the
  lattices by where their cells lie (`spatial::lattices`, extended as lattices and cells come) are kept from edit to
  edit, so an edit looks only at the land round it.
- Every other face (a triangle, a wedge where several streets meet at odd angles, a block with a curved side; #21) is
  built along all its sides (`faces::perimeter`): each side (pieces joined without a corner of 8° or more) gets one
  strip of rows parallel to its kerb, the kerb divided into whole cells; at a corner the columns of the two sides
  fan out to the corner's mitre (leaning at most 45°, over a stretch where the inner edge keeps at least 40 % of the
  kerb's length, so columns never cross), so the corner lots are turned to the mitre. Rows reach in up to the block
  depth and stop where a cell would come nearer another side's kerb than its own, would be narrower than 3.5 m or
  wider than 13 m, or would leave the block: the sides' rows meet along the lines where they are equally deep, and
  what no row reaches is the block's courtyard (a leftover, drawn green); an acute corner's tip is left to the
  mitre. Loops with no corner (a small ring) and faces with a dead end into them keep per-road strips. These strips
  are block grids too (`is_block_grid`), without band links. A face with a road of the old reserve on it is laid out
  as older builds laid it out (a grid or per-road lattices).
- A block's rows never reach across another road (#136): a cell whose way straight to its own road crosses another
  road's centre line is that road's land (`Blocked::Contested`), so the rows of a road beside a block stop at the
  block's road and never lie on top of the block's own grid (`blocks::across_a_road`).
- The grid is stored as strips, one per band of rows between two kerbs along the face's first direction (one band for
  four sides, two for an L): `Zoning::is_block_grid(lattice)`, `Zoning::cell_across(cell, facing)` (the neighbour,
  across two bands the next band's cell; `BandLink { prev, next, rows }`), `Strip::spanning`. A road edit that
  closes, opens or reshapes a face redoes the blocks of every road around it; zones move onto the new cells.
- Leftover land (`faces`): `leftover_faces(world) -> Vec<(face key, signature)>` (bounded faces up to 40,000 m²; the
  signature changes with the face's roads, blocks and lattices), `leftover(world, key, signature) ->
  Option<Leftover>`, `leftovers(world)`. `Leftover { face, signature, origin, step, size, inside, area_m2 }`,
  `contains(p)`: land inside a face no block reaches, sampled every `LEFTOVER_STEP_M` (2 m), at least 96 m². Nothing
  can be built there; gfx draws it as a green.
- Cut land: `zoning::cell_shape(world, cell) -> Option<Vec<[f32; 2]>>` / `cell_shapes(world)` /
  `LandShapes::new(world).shape(..)`: the land a usable cell holds where it differs from its quadrilateral. Where rows
  of two roads meet at an angle, cells are cut along the line where the rows are equally deep, and a cell takes the
  land of cells behind it that the other road took, up to that line. A convex polygon (empty: nothing left). Draw
  zones, lot markers, the hovered cell and the zone tool's preview with it. Land of different lattices overlaps only
  by rounding (`tests/blockgrid.rs`: at most 1 in 50 cut cells over 4 m², none 32 m²). Growth uses whole cells.

### Commands and queries

- `Command::ZoneArea { quad, zone }` (eligible cells whose centre is in a convex quad), `ZoneCells { cells, zone }`
  (frontage and paint tools), `SetZone { min, max, zone }` (world-cell rectangle shorthand); `zone: None` unzones.
  Eligible: zoning needs a usable cell without a building; unzoning any zoned cell without a building.
  `Preview::zone_cells` lists them.
- Queries, cheap for one target a frame: `zoning::cell_at(world, pos)` (or `world.zoning.cell_at(pos)`),
  `world.zoning.cell(c)`, `cell_center(c)`, `cell_corners(c)`, `cells()` (draw zones from the usable zoned cells, keyed
  on `versions.grid`), `zoning::building_at(world, pos)`, `zoning::in_quad(quad, p)`, `zoning::cells_in_quad(world,
  quad)` (strip cells too, however large the quad).
- `zoning::fill_area(world, pos, limit)`: the connected area for a fill tool; links cells of different lattices whose
  outlines come within a metre; from bare land (the middle of a ring) it starts at the nearest land within 48 m that
  no road separates from the click.
- `zoning::road_walk(world, (segment, m), (segment, m), max_m) -> Option<Vec<RoadPiece { segment, forward, from_m,
  to_m }>>` (shortest walk along the roads), `frontage_walk(world, &walk, side, depth)` (cells along it on one side,
  side seen along travel), `stretch_walk(world, segment)` (between junctions, dead ends or corners sharper than 45°),
  `frontage(world, segment, side, depth)`.
- Outlines: `Zoning::block_outline(&block)`, `rect_outline(lattice, min, max)` (a strip's outline has every column
  boundary), `lot_quad(&footprint)` (front-left, front-right, back-right, back-left; on a strip it narrows or
  widens), `block_corners` (four corners only).
- World cells: `World::grid_view() -> GridView` (build once a frame): `get(Cell) -> Option<CellData { zone, occupant:
  Occupant }>`, `is_road(Cell)`. `Zone::{Residential, Commercial, Industrial, Mixed, Houses}` (`citysim_sim::Zone`): the palette of a
  European town, five zones: houses (low density), town housing (`Residential`, dense), the town centre (`Mixed`:
  shops, cafés or offices on the ground floor, flats above), shops and offices, industry. `Zone::APART` is housing,
  shops and industry (the scripted `GridPlayer` zones those; its outermost housing row is houses, a dense core with
  houses round it). In the save's body `Mixed` and `Houses` are written as `Residential`; the extension blocks keep
  them.

## Buildings and growth (`growth`)

- `Building { zone, footprint, level, uses, facing, seed, created_tick }`. `zone` is the zone it grew on (the land
  rule); what it holds is `uses: Uses`, from the street up (the ground floor first), at most `MAX_USES` (3), each use
  once: `UseSlot { kind: Use, capacity, occupied }` with `Use::{Homes, Shops, Offices, Industry}` (homes: residents;
  shops: jobs, customers for shopping, nights out and lunch, goods on the shelves; offices: jobs; industry: jobs, the
  goods shops sell, exports). Rules ask what a building has, never what kind it is: `has_homes()`, `has_jobs()`,
  `has_customers()`, `makes_goods()`, `residents()`, `home_capacity()`, `room_for(n)`, `uses.jobs()`,
  `uses.workers()`, `uses.jobs_in(Business)` / `workers_in` (`Use::business()`: the commercial or industrial tax line),
  `uses.vacancy()`, `uses.empty()`. A job names the use it works for (`Job::work`). Today every zone grows buildings of
  one use (`growth::uses_for`: residential homes, commercial shops, industrial industry). `facing` is relative to the
  building's lattice; draw with `rotation()` (radians, the direction the front faces) / `front_dir()`. `center()`,
  `size()` = (width along the front, depth), `corners()` (front-left, front-right, back-right, back-left), `cells()`.
- `Footprint { lattice, min, max, center, rotation, size: [width, depth] }`: `cells()`, `contains(CellRef)`, `area()`,
  `built_area()`, `yard_depth()`, `corners()`, `rect()` (lattice rectangle), `Footprint::new(..)`,
  `Footprint::world(CellRect, Facing)` (a lattice-0 footprint). Draw the building on the front `BUILT_DEPTH` (2) rows of
  the lot (inside `lot_quad` on a strip); the rows behind are its yard. Capacity counts the built area only.
- Lots (`lots`, the one module that reads and writes which cells a building holds): `lots::plan` (the lot for a new
  building on a front-row cell, `Lot { facing, cells, footprint }`), `take`, `release`, `widen` (on upgrade),
  `has_frontage`, `front_cells`, `place_cells`, `placed` (moved clear of every road's reserve), `connected`, `reseat`
  (onto the lots of zoning made again), `convert_legacy_lots`. Growth decides when and what; the zoning code makes the
  cells and never moves a building. A building always fronts a road connected to the highway (its front cells are front-row cells of that road's
  block). A lot is one or two cells wide and as deep as the free zoned rows behind it allow, up to the block depth,
  never into rows nearer another road. Corner cells pick a facing (preferring a deep lot, then a random rotation).
  Commercial and industrial lots try a 2 × 2 start (`BIG_FOOTPRINT_PERCENT` 35 / 60 %), houses a lot two cells wide
  (50 %: a detached house in its garden).
- Squares (`Zone::Square`): painted with the zone tools on block land; nothing grows on them; drawn paved with trees
  and benches. A building facing a square or standing on a pedestrian street (`inspect::faces_a_plaza`, `day::on_a_plaza`:
  square land across the road in front or beside the lot, or a pedestrian street as its access) counts as
  `PLAZA_SHOP_M` (120 m) nearer when a shop is chosen and restores `PLAZA_VENUE_FACTOR` (1.5) times as well when a
  venue is chosen. People walk across squares (`walk::squares`, below); `walk::people_on_squares(world) ->
  Vec<OnSquare { citizen, building, cell, sitting, seed }>` is who is out on one now (a view: between 10:30 and 16:30
  the visitors of buildings whose front is within 40 m of a square, 70 % of them in the middle of the day, half that at
  either end; their staff at lunch 11:45-13:45, 40 %; residents at home a little under a third as often as visitors;
  the same people for the whole visit; two in three seated; on the 20 cells nearest the building). The rules count
  them inside the building; the interface seats them on the square's benches and café chairs.
- Density is the player's choice: two housing zones. `Zone::Houses` (houses, low density) grows detached houses, or
  semi-detached ones beside a detached or semi-detached house, each with its garden; they stay houses however full the
  district gets and level up by becoming better houses (more room, a wider lot), not taller ones. `Zone::Residential`
  (town housing, dense) grows terraces at levels 1 and 2 and rows of flats of a perimeter block at level 3 (a corner
  building on a corner lot), joined, at the front of one-cell lots. Both follow the one housing demand (residential):
  each housing growth event goes to town housing or houses in proportion to the growth candidates each has
  (`growth::housing_pick`). The single housing zone of older saves is town housing (its homes keep their capacity).
- Forms (`Building::form: Form::{Detached, Semi, Terrace, Row, Corner}`, `growth::form_for`): chosen within the
  zone's density from the lot and the neighbours, as above; town centre and shops stand in rows (a corner building on
  a corner lot, its front cell fronting two roads); industry is free-standing. Housing capacity follows the form
  (`HOMES_PER_CELL` per built cell by level, rounded to whole residents, `growth::homes_on`: detached and
  semi-detached [0.75, 1.0, 1.25], terraces [1.0, 1.25, 2.0], rows [1.0, 1.25, 4.5], corners [1.0, 1.25, 3.0]; see
  "Densities" below). Joined forms (`Form::joined`) keep their one-cell frontage (never widened) and are drawn at the
  front of the lot, joined to their neighbours, the garden or courtyard behind. `Form::default_for(zone, level)` is
  the form of a building from an older save.
- Town centre (`Zone::Mixed`, `growth::uses_for`): a building of a shop floor (`MIXED_SHOPS_PER_CELL` [2, 2, 2] jobs
  per built cell by level), or for `MIXED_OFFICE_GROUND_PERCENT` (20 %, by its seed) offices instead, offices above
  it at level 3 (`MIXED_OFFICES_PER_CELL` [0, 0, 2]), flats on top (`MIXED_HOMES_PER_CELL` [1.0, 2.0, 3.5] residents:
  one floor at level 1, two at 2, three or four at 3).
  Every use counts where its kind counts: the flats as housing (rent, services, residential demand), the shop floor as
  commercial jobs, customers, a venue, goods and commercial tax. Its demand is `Demand::of(Mixed)` =
  `MIXED_DEMAND_WEIGHTS` [0.7, 0.3] of residential and commercial demand (houses and town housing both follow
  residential demand); it grows at 48 an hour at demand 1, up to
  level 3, a quarter of its lots trying 2 × 2. A town with no town centre zoned or built draws nothing for it.
- Growth: every `GROWTH_INTERVAL_TICKS` (half an interval off the hour) each zone accumulates `demand ×
  GROWTH_PER_HOUR` ([60, 22, 22] an in-game hour at demand 1: as many residents and jobs an hour as when buildings held
  two to three times as many); each event builds on a free zoned cell with road access (of `GROWTH_CHOICES` (2) drawn
  at random, the second when its land is clearly (`GROWTH_CLEARLY_BETTER` 0.1) more desirable: `land::desirability`;
  the next if no lot fits; once a whole look through the candidates found no free cell, not again until a building
  lets cells go or an edit), or (`UPGRADE_SHARE` 0.2, or when no land is left) upgrades a full building (its uses
  together at least 90 % full, or a house with its household in it; an eighth of a day old; of the full ones, from
  one drawn at random the first, in order round, whose services and land allow the next level:
  `services::can_upgrade`, `land::level_allowed`) one level,
  each use growing to the new level's capacity and never shrinking; levels up to
  `MAX_LEVEL` [3, 3, 2]. Jobs per built cell `CAPACITY_PER_CELL`: shops and offices [2, 4, 8] (a shop floor of one or
  two storeys, offices of four), industry [3, 5, 5] by level (its residents row [2, 2, 5] is only the town-housing
  default of `uses_for`). Candidate lists change only with zoning or roads.
- Densities (#101): each housing form on the lot it grows on is as dense as its Western European counterpart, net
  (residents per hectare of lot), measured in the avenue city (`--example density`): rows of a perimeter block
  (level-3 town housing, 4-5 storeys, a lot three or four rows deep with its courtyard) about 530, corner buildings
  470 (300-600 in European towns); terraces 120-165 (80-150); houses 90-130 on the scripted grid's lots of three or four
  rows, 40-60 on a garden lot two cells wide and five or six deep (30-60); the town centre's flats over the shop about
  560. Per hectare of zoned housing land (empty and leftover cells included) the avenue city holds about 300 (1,088
  before), and a town of 10,000 stands on 38 ha of housing lots (11 ha before). A building keeps the capacity it was
  built with: the homes of an older save keep their residents.
- A house is one household's home (`Building::one_household`: everything on land zoned for houses, and terraced
  houses in town housing): newcomers and people moving take only an empty one (`day::pick_home`), and the household
  in it grows into its spare places (births). A house on land zoned for houses has room for at least
  `HOUSE_MIN_RESIDENTS` (2). Residential demand counts an occupied house as full. Flats, rows and the town centre's
  homes are shared out by the place. (With houses shared by the place, the free places of a full town were ones and
  twos, so most newcomers came as singles, 1.5 a household with three in four residents at work; with a household
  to each house, about 2.1 and two in three.)
- Abandonment: a building cut off from the highway for one full in-game day (`ABANDON_UNREACHABLE_GRACE_TICKS`;
  checked every in-game hour at half past, `BuildingMeta::unreachable_since`, saved) or empty at `ABANDON_EMPTY_DAYS`
  (2) consecutive daily counts (at 00:30) is removed; the zoning stays. Reconnecting in time resets the clock.
- Helpers: `lots::front_cells(&Footprint, Facing)`, `has_frontage(world, &Footprint, Facing)`, `place_cells(world,
  id)` (marks a hand-inserted building's cells; also re-exported from `growth`). `derived::rect_center(footprint)` is the footprint's centre.

## Land: pollution and land value (`fields`, `land`)

- **The grid** (`fields`): cells of `FIELD_M` (16 m) in pieces of `PIECE` x `PIECE` (512 m, the pieces of
  `docs/scale.md`). A piece is made the first time anything is put into it or next to it and never dropped, so land
  far from the town costs nothing. Layers per cell (`fields::Layer`, `u16`-quantised so a save continues exactly):
  `Air` (index points, about µg/m³ above country air), `Noise` (dB(A)), the day's `AirDay` / `NoiseDay` (following the
  live ones by `FIELD_DAY_SHARE` a cycle: what the rules read), `Ground`, `Value` and its slow mean `ValueSlow`, and
  how near (1 here .. 0 at `REACH_*`) parks and squares (`Green`), shops, cafés and bars (`Shops`), workplaces
  (`Work`), the town centre and pedestrian streets (`Centre`) and a works (`Works`).
- **A cycle**: every cell once every `FIELD_CYCLE_TICKS` (300: 15 real seconds), a slice a tick in a fixed order
  (piece by piece). What feeds a cycle was gathered during the one before (`Sources`, double-buffered): a slice of the
  buildings each tick (works: air `AIR_PER_WORKER` by level, ground, noise, by workers on shift; shops and bars:
  noise of their guests in the evening `NOISE_NIGHT_H`; jobs; the town centre; how much of each cell is built; power
  stations by how hard they run, `AIR_PER_PLANT` x `Spec::pollution`, the rule of `services::emitters`), the cars on
  the road every `FIELD_TRAFFIC_SAMPLE_TICKS` (`class_emission`: air more in queues, noise from `NOISE_CAR_DB` with
  the square of the speed), and once a cycle the squares and pedestrian streets. The small greens on left-over land
  are not counted (finding them walks the whole road network).
- **Each cell**: air is carried by the wind (semi-Lagrangian: what arrives was upwind one cycle ago; double-buffered),
  mixed a little with the neighbours (`AIR_SPREAD`), settling (`AIR_SETTLE_PER_CYCLE`; a plume fades over about
  500 m); noise is the loudest of what is made in the cell and what arrives from a neighbour less `NOISE_DB_PER_M`,
  less `NOISE_SCREEN_DB` times the built share of the cell (a row of buildings screens a courtyard); ground builds up
  and leaves slowly (`GROUND_DECAY_PER_CYCLE`, a half-life of about 20 in-game days); what is near is the best of the
  cell's own and a neighbour's less the distance; land value follows `land::value` of all of these by `VALUE_SHARE`
  (these two every other cycle, alternate cells).
- **Wind** (`fields::wind(world)`, `wind_at(seed, tick)`): blows towards `WIND_TOWARD_RAD` (east-south-east on the map),
  wandering by up to `WIND_SWING_RAD` over days (periods `WIND_PERIODS_DAYS`), `WIND_SPEED_MPS`; a function of the
  clock and the seed, nothing saved.
- **Land value** (`land::value`, 0..1): `VALUE_BASE` plus parks and squares, the river (`water_at`: beyond the west
  edge; fouled by untreated sewage let in upstream, `land::foul_at` over `services::Services::river` against
  `RIVER_FOUL_M3H`, its bank loses `VALUE_FOUL` instead), shops, work and the town centre within reach, plus the hooks
  (`land::Hooks`: power and water coverage, the fields' `Served` layer: buildings served with both within
  `REACH_SERVED_M`, half with one; schools: within a primary or secondary school's catchment, `cover::schools_at`;
  public transport in `Hooks::at`, nothing provides it yet; weighted
  `VALUE_SERVICES`, `VALUE_SCHOOLS`, `VALUE_TRANSIT`), less noise (`NOISE_QUIET_DB` .. `NOISE_LOUD_DB`), air
  (`AIR_CLEAN` .. `AIR_BAD`), ground (`GROUND_OK` .. `GROUND_BAD`) and a works next door (industry, and placed plants,
  treatment works, outfalls and pumps, running or not).
- **What it does**, all through `land`: growth's preference (`land::desirability(zone, parts, value)`, **the one
  place**: homes take the value itself, shops and offices the centre, shops and work near with pollution counting a
  third (`ENV_WEIGHT_BUSINESS`), the town centre both, industry cheap land away from the centre and pollution not at
  all) and how far a building may level up (`level_allowed`: `LEVEL_NEEDS` [0.2, 0.36] for levels 2 and 3; industry
  free); newcomers pick among homes by room, then desirability (`NEWCOMER_VALUE_WEIGHT`), a house they would leave
  places empty in counting `NEWCOMER_SPARE_ROOM_WEIGHT` (0.2) worse a place; rents (`rent_factor`,
  `RENT_LAND`), business tax (`tax_factor`, `TAX_LAND`) and the property tax on homes; happiness with the
  surroundings (`land::surroundings`) and health (`land::health`, plus `land::health_care`: **the hook** for health
  services, nothing yet) and so moving out; deaths of old age.
- **Read API**: `fields::Fields::{get, at, has, pieces, cells_per_side}`, `land::{parts_at, value_at,
  desirability_at, building_desirability, spot_of}`, `inspect::land(world, building) -> LandView { value, price_m2,
  band, noise_db, air, ground, reasons: [LandReason { text, good, weight }], declining, desirability, level_cap }`
  (reasons in words: "Noisy: the avenue", "Bad air: smoke from the works upwind", "Shops within a walk", "Faces a
  square"; `declining` when the value is `VALUE_DECLINE` under its slow mean, with the worst reason), and
  `inspect::land_summary(world)` (shares of residents in dirty air and in noise, homes' land, declining homes).
- Cost: about 9 µs a tick at 20,000 residents, 25 µs at 180,000 (the slice of cells is fixed per piece that exists,
  the buildings' sweep one slot in `FIELD_CYCLE_TICKS` per tick); the first step after a load or a zoning edit up to
  0.5 ms (squares found again).

## People

### Citizens and households

- Every resident is a `Citizen` in a `Household` (`world.citizens`, `world.households`): age on the compressed
  calendar, `stage: LifeStage::{Child, Teen, Adult, Senior}` (from 13, 18, 65), education, maybe a `Job { workplace,
  tier: JobTier::{Basic, Skilled, Professional}, wage, part_time, shift, since_day }`, `activity`, `location:
  Location::{In(building), Travelling(Journey)}`, leisure need, `happiness`, a journal of `LifeEvent`s
  (`JOURNAL_CAP` 12), last commute. Names and looks derive from `Citizen::seed`.
- `Journey { purpose, from, to, mode: TravelMode::{Driving, Passenger, NoCar, Walking, Transit}, driver, vehicle,
  departed_tick, arrive_tick, due_tick }`. People in a car stay in it from departure to arrival however long the
  drive takes (`arrive_tick: None`); off-screen trips have `arrive_tick: Some`. `due_tick` is the expected arrival for
  display.
- Households: members, money, rent, goods, no car, one or two by where they live (`CAR_SHARES` `[no car, two cars]`:
  town centre [0.4, 0.05], flats [0.35, 0.1], terraces [0.15, 0.2], houses [0.05, 0.45]; `households::car_district`),
  a ledger. Arrival mix by type
  `ARRIVAL_WEIGHTS` [single 30, couple 24, family 38, seniors 8] before the city's pull; newcomers arrive between
  06:00 and 21:00 (`MOVE_IN_DAY_H`), at `MOVE_IN_NIGHT_SHARE` (0.2) of the mean rate at night, while attractiveness is
  above `MOVE_IN_MIN_DEMAND`. A household moves only into a home with room for all of it (one that finds only a
  smaller one stays away; the next arrival is drawn afresh). They drive in from the highway (a car at the car share,
  else off screen).

### The day (`day`)

- Citizens think in `THINK_BUCKETS` (10) rotating buckets, when their activity is over or a trip ends. They wake at
  about 06:30 and go to bed at about 22:30 (±1 h personal).
- Three choices behind every trip, each in one place (`day/choose.rs`):
  - where to go, `day::destination(world, pool, samples, exclude, enough, cost)`: buildings drawn at random from the
    pool of the use asked for (`Pool::{Homes, Shops, Workshops}`) until `samples` acceptable ones were seen (at most
    `DESTINATION_DRAWS_PER_SAMPLE` (3) draws each); acceptable: exists, not excluded, reached from the highway, and
    the caller's cost accepts it; the lowest cost wins, a cost at or below `enough` ends the search. Shops
    (`pick_shop`: nearest with goods, `SHOP_SHORT_STOCK_M` for one short of what is wanted), venues (`pick_venue`:
    restoration over distance), lunch (`pick_lunch`), the workshop a delivery comes from (`pick_supplier`), exports,
    newcomers' homes and every move (`pick_home`: cheaper, roomier, free, nearer work) all use it;
  - how to travel, `day::mode(world, &Ask) -> Choice { mode, walk, free_s }`: on foot when the walking rule accepts the
    pavement route (below; a lunch break may be walked though the car is at work), else by car with the car they
    have or a free one at home, else `NoCar`. The trip is made with the choice the checks before it used (shopping
    before closing, a night out home in time, lunch near enough). Public transport plugs in between walking and the
    car (`transit::offer`, `transit::takes`: "Public transport" below), parking through the car's walk;
  - when an off-map trip arrives: the one rule under "How much traffic is drawn".
- Work: shift starts per workplace `INDUSTRY_START_H` 6.5-8.5, `OFFICE_START_H` 8.5-9.5 (offices, and shops at level 3),
  `SHOP_START_H` 8-9.5; shifts of `SHIFT_H` 8.5 h (part-time 4), personal spread ±1.8 h, daily wobble ±0.4 h, two days
  off a week. The late shop shift (`LATE_SHIFT_SHARE` 0.35) starts `LATE_SHIFT_OFFSET_H` (4 h) later with a narrow
  spread; `NIGHT_SHIFT_SHARE` (0.08) of industry works nights. Workers leave home their last commute's door-to-door
  time (`Citizen::commute_ticks`, × 1.1) plus a little before the shift. Pupils go to school on weekdays (Schools and
  education, above).
- Shopping between 08:00 and 19:30 (`SHOP_OPEN_H`, `SHOP_CLOSE_H`) when the household has under a day of goods; no
  setting off to arrive in the last quarter hour, a shop found shut sends the shopper home.
- Leisure: nights out when the need is high, between 10:00 and 19:00 setting off (`LEISURE_CLOSE_H`), venues close at
  21:00 (`LEISURE_LAST_H`); planned to be home by 22:00 (`LEISURE_HOME_BY_H`) in today's traffic; 1.25 h plus up to
  1 h. After a day's work people go out only when the need is urgent.
- Lunch: on `LUNCH_BREAK_SHARE` (0.3) of days a worker on shift over midday leaves work at a personal time in
  11:00-12:30 for the nearest of a few venues within `LUNCH_MAX_TRIP_H`, stays 0.5 h and goes back (the shift's end is
  unchanged). Someone at home with the day free goes out for lunch on `MIDDAY_OUT_SHARE` (0.25) of days, setting off
  in 10:00-13:00, to a venue nearby, for 0.75 h plus up to 0.5 h; children at home come along. Both are `Leisure`
  trips. Lunch gives way to slow roads: in full while the delay factor is at most `LUNCH_DELAY[0]` (2.0), not at all
  from `LUNCH_DELAY[1]` (3.0), linearly between.
- A trip within one building (down from the flat to the shop or the office below) is walked off the map in
  `DOWNSTAIRS_S` (40 s). `People::modes_today` / `modes_yesterday` count citizens' trips by `TravelMode` (drivers, not
  their passengers; a household moving in once).
- Without a free car an adult rides with a member going to a workplace nearby (`CARSHARE_WINDOW_H`,
  `CARSHARE_RADIUS_M`) or travels off screen (`NoCar`); children travel only as passengers or walk with an adult,
  but for the trips to and from school, which pupils make alone.
- Goods: shops order a truck (`TRUCK_LOAD` 50) when stock falls below half; deliveries come from a nearby factory with
  workers or (`GOODS_IMPORT_SHARE` 0.1, and always without industry) through the highway; industry exports
  (`EXPORT_TRIPS_PER_INDUSTRIAL_JOB_PER_DAY`). Goods traffic peaks between the rush hours.

### Life, happiness and leaving (`life`, `households`)

- The night: wages (`WAGE_BY_TIER` [92, 112, 132], part-time 36) and pensions (60) are paid, the residential tax is
  taken from wages, rent is paid (`RENT_PER_PLACE` [12, 14.4, 16.8] by level, rising with residential demand and with
  the land's value: `land::rent_factor`), goods are used up, everyone ages, stages change, people over 70 may die,
  couples may have a child if there is room, money and city services allow (poor health makes old age shorter:
  `DEATH_HEALTH_FACTOR`), grown-up children move out when a home is free, singles may pair up. The nightly review,
  payday first (`life::payday_of`), is spread over `NIGHT_CHUNKS` ticks after midnight (#29: the step at midnight only
  books the city's budget (growth, abandonment, the services' rounds and the parking sweep keep off it; tonight's
  households are gathered at the first tick after it), whose residential tax is the tax rate times the wages of
  everyone employed then plus the property tax on rents, `people::residential_tax`; each household's own tax, rounded
  on its wages, can differ by a few dollars).
- Happiness parts `[employment, commute, affordability, access, taxes, finances, housing, surroundings, health]`,
  weights `HAPPINESS_WEIGHTS` [0.22, 0.30, 0.16, 0.12, 0.08, 0.08, 0.04, 0.10, 0.06]: the total is the weighted mean of
  the first seven less what the last two take off (`HappinessPart::penalty_only`: weight times how far each falls
  short; clean air and quiet leave it as it was). Surroundings and health come from the land at home (`land::
  surroundings`, `land::health`; below). Commute happiness is the worse of its length
  (`COMMUTE_OK_S` 170 s .. `HOPELESS_COMMUTE_S` 360 s) and the worker's own last commute over its free-flow estimate
  plus `COMMUTE_RATIO_SLACK_S` (15 s): full up to `COMMUTE_RATIO_OK` (1.3), none at `COMMUTE_RATIO_BAD` (3.0)
  (`life::commute_ratio`). Below `UNHAPPY_BELOW` (0.65) a citizen counts as unhappy.
- Leaving: a household below `UNHAPPY_LEAVE_BELOW` (0.45) for 2 midnights, after `HOPELESS_COMMUTES_TO_LEAVE` (3)
  hopeless commutes in a row, or broke at `BROKE_LEAVE_DAYS` (2) midnights (first it looks for a home below 85 % of
  its rent) leaves, driving out. A household whose workers all have commute happiness below `COMMUTE_FED_UP_BELOW`
  (0.25) at midnight is fed up: with `COMMUTE_FED_UP_CHANCE` (0.2) a night it moves to a free home at most
  `COMMUTE_MOVE_NEARER` (0.7) times as far from the first worker's job, or else leaves (`People::commute_moves_*`:
  `CommuteMoves { moved_nearer, left }`).
- Job search every `JOB_MATCH_INTERVAL_TICKS`: seekers compare a few random reachable vacancies by wage and distance.

### What changed where (`changes`)

- Every change of the roads, the zoning cells or the buildings notes the boxes it touched, by kind
  (`changes::Kind::{Roads, Grid, Buildings}`), and for its kind the version counter it accounts for: road edits in
  `blocks::sync` (old and new centre lines, rings set or taken away), cells in `blocks::sync` / `refresh_boxes` /
  zoning commands / lots claimed, buildings where they are made, grown, restored or removed.
- `World::changes_since(&mut ChangeCursor) -> [Dirty; 3]`: per kind `Clean`, `Areas(boxes)` or `All` (a counter moved
  without a note, for example state written directly; a reader more than 16,384 notes behind; a fresh cursor). Not
  saved, never read by the rules (`derived`). `tests/changes.rs` checks that every building, road piece and cell
  that changes in a growing town with edits lies in a reported area.

### Read API (`inspect`)

- Cheap enough for one target a frame: `inspect::citizen(world, id) -> CitizenView { id, citizen, household,
  members, home, workplace, inside, trip, .. }` (`age_years`, `stage`, `activity`, `wage`, `money`, `happiness`),
  `plan(world, id) -> DayPlan { activity, inside, trip, until_tick, next: Option<NextStep> }`,
  `happiness_reasons(world, id)` (one per part; "Stuck in traffic every day" when a long commute is slow for its
  distance, "Long commute" when long because of the distance; jobless reasons from `demand::jobs_view`),
  `citizen_pos`, `building(world, id)`, `inside`, `residents`, `building_at`, `occupants(world, vehicle)`,
  `vehicle(world, id) -> VehicleView { purpose, reason, household, driver, owner, occupants, origin, destination,
  origin_building, destination_building, party, cargo, requested_tick, started_tick, on_road_s }`.
- `TripView { purpose, from, to, mode, vehicle, driver, departed_tick, eta_tick, expected_tick, reason }`.
  `TripReason` (`text()`): `ToWork`, `HomeFromWork`, `MovingIn`, `MovingOut`, `Groceries`, `ShoppingAfterWork`,
  `HomeFromShopping`, `LunchBreak`, `BackToWork`, `OutForLunch`, `HomeFromLunch`, `NightOut`, `HomeFromNightOut`,
  `Delivery`. A trip home counts as home first. The same reason is on `VehicleView::reason` and on a planned trip's
  `NextStep::reason` (the way home from lunch is `HomeFromLunch` though its `purpose` is `ToHome`). `plan` while
  working shows the shift's end (a lunch break is not planned ahead); at lunch the next step is work.
- Routes along the lanes: `inspect::vehicle_path(world, id)` (the way ahead of a car from its exact pose, through each
  junction's turn path, round rings, easing across lanes before turns, to where it stops), `planned_route(world, from,
  to) -> Option<PlannedRoute { start, forward, segments, end }>` (the route a car would take now; allocates: call on
  change), `planned_path(world, &route)`, `path_length(pts)`. Sim metres.
- City figures: `world.people.stats` (`CityPeople`, refreshed every `PEOPLE_STATS_INTERVAL_TICKS` and at midnight),
  `activity_shares`, `trips_today`, `household_mix`, `employment_by_tier`; `People::history` (`PeopleDay` per day),
  `events_today` / `_yesterday` (`LifeCounts`), `trips_by_hour`, `trip_times_today` / `_yesterday` (`TripTimes`:
  journeys door to door by `BINS_H` [1, 2, 3, 4, 6, 8] h bins, commutes apart, the longest with its purpose, journeys
  over 4 h by purpose on / off screen, `share_over(h)`).

## Demand and jobs (`demand`)

- `world.demand: Demand { residential, commercial, industrial }`, each -1..=1, recomputed every
  `DEMAND_INTERVAL_TICKS` and eased (`DEMAND_SMOOTHING`). `demand::target(world)` gives the raw value and the
  attractiveness (residential demand ignoring empty housing, which gates moving in).
- Residential: a base `RES_BASE_DEMAND` (0.35), plus free jobs beyond the unemployed, plus happiness above neutral,
  minus housing vacancy above `RES_VACANCY_OK`, average commutes over `COMMUTE_OK_S`, the delay factor over
  `DELAY_OK_FACTOR` (2.5, by `DELAY_DEMAND_PER_UNIT` 0.5 a unit), taxes above the default, cut services and debt.
- `Demand::of(zone)`: the demand of any zone (the town centre's mixed, see "Buildings and growth"). Jobs and homes
  are counted by use, whatever the zone: the shop floors of the town centre meet commercial demand and its flats
  residential demand.
- Commercial: shop jobs wanted (`SHOP_JOBS_PER_WORKER` 0.44 per member of the workforce) against those that exist;
  industrial: `INDUSTRY_PER_SHOP` (1.5) times that. Unemployment pushes both (`UNEMPLOYMENT_JOB_BOOST` 4.5: a quarter to
  each kind, the other half by their shortfall, so a town short of industrial land shows industry near 1); unfilled
  jobs above `JOB_VACANCY_OK` pull down.
- Tax: above the default rate all demand falls steeply (`TAX_DEMAND_SLOPE` 4: about −0.8 at 30 %); below it rises only
  gently, at most `LOW_TAX_DEMAND_MAX` (0.06).
- `demand::jobs_view(world) -> JobsView { workforce, unemployed, vacancies, vacancies_reachable, free_cells,
  short_of, reason: JoblessReason }`, `rate()`; `JoblessReason::{None, Searching, NoJobsWithinReach, NoLandZoned,
  BuildingsComing}` with `text()`. O(buildings + zone cells): every few frames at most.
- `world.stats` (HUD): `population`, `households`, `workforce` (adults 18-64 but stay-at-home parents, plus teens
  with a part-time job), `employed`, `unemployed`, `unemployment` (unemployed / workforce), `vacant_jobs`, `jobs`,
  `avg_commute_s`, `avg_speed`, `congestion_share`, `buildings_by_kind` (residential, commercial, industrial), `buildings_mixed` (the town
  centre's), `road_cells` / `avenue_cells` (length /
  8 m). `employed + unemployed == workforce`.

## Money (`economy`)

- Start: `STARTING_MONEY` $45,000 (about 1,000 cells of street), `DEFAULT_TAX_RATE` 0.09 (`Command::SetTaxRate`, 0..=0.30). Construction is the
  big expense (roads by the metre, roundabouts by size); signals cost nothing to build.
- `Budget { residential_tax, commercial_tax, industrial_tax, road_upkeep, services }` with `income()`, `expenses()`
  (upkeep + services), `net()`. `economy.last_day` is yesterday's, `economy::budget_now(world)` today so far,
  `economy.history[i].budget` per finished day (`DaySummary`, also population, money, demand, peaks and `traffic`).
- Taxes: residential from wages, plus a property tax on homes (`PROPERTY_TAX_OF_RENT` 3 % of the day's rents at the
  default rate, `life::property_tax`); commercial and industrial per filled job ($68 / $56 a day of taxable value, times
  `land::tax_factor` of where the job is: 0.9 to 1.2 with the land's value) times the rate, paid on the share of scheduled shift time workers actually worked (`economy.attendance`: `Attendance {
  scheduled_ticks, worked_ticks, last_day_share }`, `share()`; late arrivals work less).
- Running costs (`economy::running_costs(world)`, yesterday's `economy.last_day_costs`; `RunningCosts { streets,
  avenues, highway, signals, signal_count, roundabouts, roundabout_count, services_base, services_city_size,
  services_density, lines }`, `road_upkeep()`, `services()`, `services_per_resident()`): road upkeep per metre,
  `SIGNAL_UPKEEP_PER_DAY` $80 per signalled junction, roundabout upkeep; the services still run for the city by the
  resident (police, fire, health, schools, waste): $3.6 per resident (`SERVICES_COST_PER_RESIDENT_PER_DAY`), plus up
  to $1.5 more per resident as the city grows (half of it at 12,000 residents), plus density by home level [0, 0.4,
  1.0], all scaled by the service level and by `1 - SERVICES_RUN_BY_PLAYER` (0.92: the part the services the player
  now runs stood for, see "Fire, police and health"); and the services the player runs, `lines: ServiceLines { upkeep: [power,
  water, sewage, parking], fuel, import: [power, water, sewage], export }` (`costs()`, `of(service)`;
  `economy::service_lines(world)`): the placed buildings' upkeep at their funding, the fuel burnt and what the highway
  connection brought in today. `Budget::services` is all of them; power sold at the highway is income
  (`Budget::services_income`, part of `income()`; `taxes()` is the three taxes). `DaySummary::lines` keeps each day's.
- Traffic losses: every commute's time beyond `TRAFFIC_FREE_FACTOR` (2.0) times its free-flow estimate is business
  output lost at `TRAFFIC_OUTPUT_PER_S` ($1.6 a vehicle second); the tax on it is not paid, up to
  `TRAFFIC_LOSS_MAX_SHARE` (70 %) of the day's business tax. The commercial and industrial tax lines are already net
  of it. `TrafficLoss { commutes, lost_s, business_tax }`, `per_commute_s()`; `economy.traffic_today`,
  `last_day_traffic`, `economy::traffic_loss_now(world)`, per booked day `DaySummary::traffic` (`None` for days booked
  before it was kept).
- Money flows through the day: every in-game hour but midnight the city receives a 24th of yesterday's net
  (`Economy::advanced_today`; nothing on the first day); midnight books the day's real budget less what was advanced.
- Debt (`economy.fiscal: FiscalStatus { state: FiscalState::{Healthy, Deficit, InDebt, Crisis}, reason:
  FiscalReason, days_in_debt, days_in_deficit, service_level, left_last_night }`, `reason.text()`): every midnight
  below zero cuts services by 0.25 (down to 0.3), every midnight in the black restores 0.5. Cut services lower demand;
  money below zero lowers it further. After 2 midnights in debt the city is in crisis: each night `(1 - service level)
  × 0.25` of households leave. Money may go negative; bulldozing is never refused for lack of money.
- Targets (`balance/money.rs`, checked by `tests/balance.rs`, `tests/money.rs` and the `headless` example, at 2.5x): a
  sensible layout stays solvent however it is built (a small deficit only on the first, empty day); money stays a
  constraint all game ($20-40k for the block-by-block player before 5,000 residents, tens of thousands at 10,000, the
  longest wait for money a few real minutes); traffic decides who comes out ahead (a road hierarchy earns back its cost;
  its net keeps rising past 18,000 residents; the same blocks on streets only lose seven times its business tax to
  traffic at 10,000 and net half as much a resident; one spine for everything stalls with traffic losses as large as
  its net); a network far bigger than its town (the
  `overbuilt` mesh) loses money every day; zero tax is no growth button. A new town's first building appears within
  30 real seconds of its first street and zoning, residents within 45 s.

## Undo (`undo`, `restore`)

- `EditRecord::new(before, after, people)`: what one action (the commands of one click) changed, from the world (or
  its `command_scratch`) before and after its commands, with nothing else in between; `people` is the world the
  commands go to, before them (households, residents and staff of what is taken down). It holds the road graph's
  changed slots (ids, curves, serials, the ids to come), the junctions' settings and rings, every changed zone cell,
  block and lattice, the buildings taken down (`BuildingRecord`s), lots changed, and what the action cost.
  Session only: nothing of it is saved. `buildings()`, `cost()`, `is_empty()`, `changes_roads()`.
- `Command::Undo(Box<EditRecord>)` takes it back. Refused with `CommandError::CannotUndo(UndoProblem::{RoadsChanged,
  Nothing})` when the roads are no longer as the action left them (take later actions back first) or the record is
  empty. `Preview::cost` is minus what the action cost; `Preview::buildings` the buildings that go with the undo.
- Buildings an action placed (`Command::Place`) go again under the ids they never had (`IdMap::take_back`): the id
  map, its free list and the ids to come are as before. An action that takes a building down and places another under
  its slot records both.
- **The rule: undo is exact.** If nothing but the action happened since, taking it back gives the world as it was:
  the same roads (ids, curves, serials, a split road one piece again, and the same ids handed out next, whatever the
  length of a piece), junction settings and rings, zoning cell for cell, buildings with their ids and lots, the same
  households and residents with their ids, homes, jobs (workplace, shift, wage, since), money, journals and places,
  and the same money to the dollar (the action's whole cost back; the undo costs nothing). Several actions taken back
  last first give the world before the first. `tests/undo.rs` searches this with random actions on grown towns
  (every zone and road kind). A roundabout the undo builds again (set back, gone with its node, or without room on the
  roads put back) works its land out anew, which need not end where the edits did: the cells around it that the
  action did not change are held before and put back after, as far as working the land out reaches
  (`blocks::REFRESH_REACH_M` beyond the ring).
- **What is deliberately not as it was:**
  - Cars and people on foot whose way a removed road cut finished their trip off screen; undo does not put them
    back on the road. A resident who was on the road when their home went comes back where their day puts them.
  - When time has passed since the action: the roads, junction settings and rings and the money still come back
    exactly (an Auto junction's control follows the traffic after a midnight). Buildings grown since on the land the
    action made or changed are taken down (residents leave, as the bulldozer's); a zoning action's cells built on
    since keep building and zone. Buildings come back under their ids unless another building took the id since
    (then a new id), households and residents likewise. Residents are placed where their day puts them at this hour
    (at work during a shift, asleep at night, otherwise at home) without any trip starting; former staff still
    without a job get it back and, if idle at home, go to work if on shift. A resident's old job that a worker hired
    since the action has taken comes back to the resident (the place was only free because of the action now taken
    back): that worker moves to the best other vacancy in the city (by wage and distance, as job matching weighs
    them) or, with none free, looks for work again. Nobody hired before the action loses a job to an undo. Former residents' own records (journal, job
    history, commute) come back as they were.
  - The job-search queue and the day's statistics of trips; the day's counts of households that left and jobs lost
    are taken back on the same day.
- `World::building_record(id) -> Option<BuildingRecord { building, cells, households, workers, guests, place }>`:
  a building, its lot cells with centres, households with members, staff (`WorkerRecord { citizen, seed, shift, was
  }`), visitors inside, and its stock. `Command::RestoreBuilding(Box<BuildingRecord>)` still puts one back on its own
  (a new building id; households and residents keep their ids where free; the demolition cost refunded), refused with
  `CommandError::CannotRestore(RestoreProblem::{LandChanged, BuiltOn, Rezoned, NoRoad})`; a lattice made anew is
  matched by cell centres (within 0.3 m). `preview` agrees with `apply`.
- The interface's undo sends one `Undo` per action. Undo records are dropped when the world is replaced (new game,
  load).
- Every road of a grown town can be removed and built again (`tests/restore.rs`, `--example rebuildprobe`).

## Saves (`save`)

- File: `b"CSIM"`, format version (u32 LE), the postcard body of the `World`, then an extension block (postcard,
  starting with its own version). Fields added without changing the body's layout are `#[serde(skip)]` in the World's
  types and travel in the block; each block version wraps the one before. Saves without a block load with defaults;
  older builds read newer saves of the same format (trailing bytes are ignored).
- **The load rule.** For every world W the game can reach, `World::load(&W.save())` is W (`==`), and stepped side by
  side for two days the two stay one world (equal, and equal save bytes). A load re-derives only what is a pure
  function of what the file holds; anything a running world builds up step by step travels in the file. A save of an
  older build is fitted to today's rules on load (below) and from then on is such a W. Held by `tests/load_rule.rs`:
  random edits of every kind on grown towns with time between them, each world on the way reloaded and the last
  stepped beside its reload (4 seeds in the ordinary suite, 96 weekly); towns of every scripted layout (weekly); every
  fixture once loaded. What a load re-derives, and why each holds:
  - junction states for these roads (`traffic::upgrade_junction_geometry`, then `sync_junctions` for every format):
    pure functions of the roads and the saved setting, control and signal; a roundabout's geometry is made again from
    its own arms, and a saved ring is kept unless its own arms refuse it (`roundabout::fit_saved`: the room it leaves
    its neighbours, roads near it and the sweep between its arms are not asked again; a running town keeps a ring
    while its own roads stay, even when an edit next door would refuse it now);
  - the junctions' arc and clearing tables, remembered inputs and the driving tables (built at load as they would be
    on first use), the road tables and every index in `world.cache`, the lattices' spatial index: pure functions;
  - which lattices are block grids and how their bands join: saved (block 18); a running town keeps the grid of a block
    whose roads have gone while buildings stand on it, which no load can find from the blocks;
  - the walking network (from the roads and rings), the crossings' timers by key, the walkers' routes where the roads
    changed since they found their way (block 10): the walkers themselves are saved;
  - parking spaces, their occupancy and the kerb index (`parking`, on first use): from the saved cars and trips;
  - the statistics the body does not hold (`stats`: workforce, vacant jobs, building counts), as `stats::update`
    makes them;
  - only for older saves: zoning laid out again (format 6; format 7 from before block grids), vehicle classes (before
    block 14), job uses (before 8), building forms (before 11), people (formats 3 and 4), a ring's geometry, faces'
    grids found from the blocks (before 18; a face an older build laid out from another of its streets is kept as
    laid, `FacePlans::as_laid`).
- Format 7 is written (`FORMAT_VERSION`), with extension block 24 (`EXTENSION_VERSION`): 23 is 22 plus the map's
  size in cells (the builds before schools wrote it for larger maps only, block 22 for the standard one), 24 is 23
  plus schools; a save without 23 or 24 is of the standard map. The load reads the size first (`save::map_of`), before
  anything is checked against the map. Blocks:
  1. `Economy::last_day`, every history day's budget, `BuildingMeta::unreachable_since`;
  2. the junctions' minor-road counters;
  3. today's and yesterday's traffic losses, journey times, commute moves;
  4. the strips of curved roads and block grids (`Lattice::strip`);
  5. per-day traffic losses, `Economy::advanced_today`;
  6. walkers, crossing timers by `CrossingKey`, the day's walking counts, `routes_for`;
  7. roundabouts `(node, size)` and yesterday's roundabout upkeep; rings are restored before the walking network is
     made for them. In the body a roundabout's control is written as `Priority`;
  8. the uses of buildings the body does not describe (several uses, or one other than their zone's) and the use of
     each job at a workplace of more than one (`Job::work`). In the body a building is written with the use of its
     zone (its homes on residential land), or else its ground floor's, as its capacity and occupancy, so an older
     build reads it as a building of that use; without block 8 a job is for its workplace's first workplace use;
  9. the town centre: its cells and buildings (written as residential in the body), its pending growth
     (`GrowthState::acc_mixed`), and the day's trips by mode;
  10. `Walking::redo`, where the roads changed since the walkers found their way (a block 1-9 save gets `Some([])`
     when its walkers were routed for its roads, else `None`).
  11. building forms that differ from what zone and level imply, and the houses zone (cells, buildings, pending
      growth; written as town housing in the body);
  12. narrow and pedestrian streets (by segment) and the cells of squares;
  13. parking: every household car (`(household, number)`, where it stands, who holds it, its looks seed), the car
      trips drawn on the map under way (`CarTrip`), the counts (`ParkingStats`). A save without it gets its cars on
      the first step: parked near home (or on the road where a member is driving one).
  14. every vehicle's class `(id, VehicleClass)`, and the cars the people at zebras look at next
      (`Derived::walk_lanes`, `walk_boxed`: where they were when the last tick began). Saves with an older block
      give each vehicle the class its trip would choose (`save::restore_classes`).
  16. (15 is not written by this build.) City services (`services::ServicesSave`): placed buildings (facility index,
      funding; the body writes them as empty residential buildings, so an older build abandons them after two days),
      each building's supply record, water in towers, providers' output, the networks at the last sharing-out, the
      day's bill and the river; and the services' budget lines of yesterday and every booked day. Checked before it is
      put in (`save::check::services`, `Damage::Services`).
  17. Block 16 plus the fields (`fields::Fields`: every piece's layers, the air being made, the sources of this cycle
      and the next), every citizen's surroundings and health (bytes of 1/250, in citizen slot order) and the city
      statistics' happiness parts beyond the body's seven (the body's arrays keep seven: `save::seven`). Checked before
      it is put in (`Fields::damage`, `Damage::Fields`). A save without it starts the fields afresh.
  18. Block 17 plus the block grids: `Zoning::face_lattices` and `Zoning::band_links` (checked by `save::check::grids`:
      bent lattices of the file, links between them, a sane count of rows). A save without it finds them from the
      blocks (`blocks::derive_faces`).
  19. Block 18 plus the roads that keep the reserve of saves from before road widths
      (`RoadSegment::legacy_reserve`, segment ids; checked: each a road of the save, once). A save without it is such a
      save: every road keeps `Reserve::LEGACY`, so it loads with the lots and zones it had.
  20. Block 19 plus public transport (`transit::Transit`: stops, lines with their plans and figures, the tram
      track by road piece, the line vehicles, riders and the queues at stops, the notices), every ride's journey as it is (the body writes a ride
      as a trip without a car arriving when due, and a line's bus as a delivery van's trip to its next stop, so an
      older build reads a city without lines; a tram's class is block 14's, read by no older build), and the
      transit budget lines of yesterday and every booked day (with the track's upkeep).
      Checked before it is put in (`save::check::transit`, `Damage::Transit`). A save without it is a city without
      lines.
  21. Block 20 plus fire, police and health (`services::civic::CivicSave`: calls, runs, the stations' records,
      patients, damaged buildings, ruins, crime, the draws owed, the grace, today's and yesterday's calls) and the
      later services' budget lines (`ServiceLines::civic`) of yesterday and every booked day; checked by
      `save::check::civic`. A run's trips and departures get their purpose and their vehicles their class and lights
      back from it. A save without it: no stations, a grace period from the load.
  22. Block 21 plus refuse (`services::waste::WasteSave`: when each street was emptied, the service's start, rounds
      under way, landfills' and bunkers' tonnes, today's intake per tip, the grid of overdue refuse, today's and
      yesterday's figures); checked by `save::check::waste`. A save without it: its bins fill from its load.
  23. Block 22 plus the map's size in cells (`World::map`).
  24. Block 23 plus schools (`services::education::SchoolsSave`: every pupil's school, level, days attended and last
      day; today's and yesterday's figures; a list of citizens' education, empty as this build writes it, for a body
      written as an older build would). Citizens' education is in the body. Checked by `save::check::schools`
      (`Damage::Services`: more pupils than citizens, a pupil of no level or from a future day, an education out of
      range). A save without it: no pupils, its people get the education newcomers bring.
- What loads: format 7 with any block 1-14 or 16-24 (a block older than 6 leaves walks timed off screen); before block
  18 the block grids are found again (`blocks::derive_faces`; a face whose blocks are on the plan from any of its
  streets is as laid; a format-7 save from before block grids gets its faces' blocks remade: zones move onto the new
  cells, buildings onto the new lots). Format 6 loads with the same body; its zoning is remade (`blocks::renew_all`:
  zones move onto the new cells). Where zoning is remade, `lots::reseat` lifts every building no block covers any
  more off the land and puts each, in id order, on the new lot under its front, else the nearest free front-row lot
  within about a cell along its road (as wide, as deep as fits, at least the built rows); one that fits nowhere stays
  where it stood. `World::load_with_report(bytes) -> (World, save::LoadReport)` says what a load did to an older save
  (`roads_rezoned`, `buildings_moved`, `buildings_kept`, `buildings_merged`, `buildings_removed`, `people_generated`,
  `classes_given`, `walks_timed`; `summary()` is the sentence the game's toast shows, `None` for a save of this
  build). Every fixture loads with no building kept off a lot, every building and its zoned land kept (within 2.5 %
  where the zoning is remade, exactly elsewhere) and no building cut off from the highway in two days
  (`tests/saves.rs::every_fixture_loads_whole_and_plays_two_days`). Formats 4 and 3 decode through frozen types (`save::v4`, `save::v3`, grid-era types
  in `save::frozen`) and get plausible citizens, money, goods and cars on load (`households::adopt`); their clocks
  keep the time of day on the longer day; format-3 second-row buildings merge into the lot in front where possible,
  the rest stay until rebuilt. Format 5 is refused (`LoadError::UnsupportedVersion(5)`), as is anything below 3.
- `World::load` refuses a damaged save instead of loading it to crash later: `LoadError::Corrupt(Corruption { part:
  SavePart::{Body, Extension(v)}, kind: Damage::{Unreadable, Roads, Zoning, Buildings, People, Traffic, Walkers,
  Roundabouts, Economy}, detail })` (`detail` is for logs). Checked before anything is built from them
  (`save/check.rs`): every reference between objects, the sizes and ranges loops and tables are made from (blocks,
  lots, lattice cells, junction tables, signal phases, routes), numbers that must be finite and positions near the
  map; the strips, rings, walkers and walkers' re-route areas (block 10) of the extension block before they are put
  in (a strip needs two frames). Once
  made, the world must hold together as the simulation keeps it: lots and cells point at each other and
  `check_sim_invariants` holds, so a world put together by writing fields (tests, tools) must keep them to load. A
  walk the file holds no walker for (a block older than 6) is timed off screen. `tests/damaged_saves.rs` damages
  valid saves of every format and block (flipped bits, truncation, absurd lengths and counts, spliced chunks), loads
  them and plays those that load: never a panic, an endless loop or a huge allocation. Fixtures in `crates/sim/tests/data/`, each written
  by the build of its time (`common::FIXTURES`): `v3_town` (format 3), `grid_town_v4` (the last build of format 4),
  `curves_v6` (format 6), `hand_blocks_v7` (format 7, block 4, from before block grids), `hand_town_v7_b9`, `_b13`,
  `_b17` (one hand-drawn town of square blocks drawn street by street, a curve and three zones, with blocks 9, 13 and
  17). (Format 4 as the first builds of it wrote it, before its layout settled the same day, does not load, on `main`
  neither.)
- Derived state is rebuilt on load (junction geometry, walking network, ring geometry, block grids, indices), and the
  state otherwise built on first use is built then too: the junctions' remembered inputs (so the first edit after a
  load rebuilds only the junctions it touches), the driving tables, each junction movement's arc table and clearing
  table. Load time is linear in the city (`--example scale`).

## Scenarios, tests and tools

- The scripted cities' utility player (`scenarios::keep_services(w, reserve)`, every in-game hour; `GridPlayer::act`
  calls it first unless `no_services`): a power station more when the evening peak with every home full, plus 15 %,
  passes 80 % of what the gas and coal stations and the import make (gas, coal from 4,000 residents with three times
  the reserve in hand), placed by `place_near_highway` (the free road land nearest the highway's end: the stub's own
  land by the river first). Water: a pumping station upstream (`place_toward(w, f, -1.0)`: north) when what the town
  draws passes 70 % of what its pumps and the import give (or ahead, when the breakfast peak its homes promise passes
  80 % and twice the reserve is in hand); sewage works downstream (south) once the town has 1,500
  residents and four times the reserve beyond their price, an outfall downstream before that or meanwhile; a well
  in town when no river land is left for a pump. While today's peak of power or water (with the residents there are now) passes 85 % of what it has
  (`power_wanted`) and the money is what is missing (`saving_for_services`), the player saves and builds no block;
  a service needed today is bought keeping $5,300 back rather than the usual reserve. `prebuilt` ends with `supply_for_layout`: gas
  stations for the zoned land grown to about level 3, pumping stations upstream and an outfall downstream for the
  same town, so a town that is only stepped is never short.
- Scripted cities, built only through commands (`scenarios`): `GridPlayer` (`new(zones)`, `hierarchy()`,
  `single_artery()`, `dense_map()`, `act`, `build_ahead`; town blocks of 10 x 8 cells in the five rows on each side of
  the trunk, blocks of houses 10 x 12 beyond, 22 columns, `row_depth`, `hierarchy_row`; handed out nearest the gateway
  first; up to two blocks a zone an hour while fewer than 40 front-row cells of it are free; keeps $5,000 beyond the
  price of its next block; every block hangs off the `x = 20` spine; `dense_map` keeps the yardstick's 10 x 5 blocks,
  all town housing), `Layout`, `two_districts(w, grid)` (grid = false: every commuter through the junction at (20, 128)),
  `short_of_industry` / `add_industry_land`, `add_connections`, `upgrade_to_hierarchy`, `add_gateway_bypass`,
  `add_roundabouts`, `overbuilt`, `organic` (the free-form town), `town_centre(w, mixed)` (a compact grid town zoned as a town centre or
  apart, the pair that measures living above the shop), `european` (a German-style town on curves,
  returning refused roads like `organic`: an old core in a ring avenue on its wall's line (`OLD_TOWN`), all town
  centre, a curved main street, a market where five streets meet with a square beside it, a pedestrian street to it;
  19th-century blocks of town housing outside the ring to the north and east, houses on curving narrow streets to
  the south and beyond an outer avenue; the road from the highway straight to the west gate, avenues branching
  north and south at the town's edge, workshops between them and in the east), `rings` (roundabouts of every size), helpers `road`,
  `avenue`, `zone`, `curve_road`, `zone_quad`, `first_hit`. Static layouts cost more than a new game's money: build them
  inside `scenarios::prebuilt(w, f)`.
- Junction bench (`capacity`): `Bench::crossing(main, cross, setting)`, `.turning(left, right)`, `.tee()`,
  `.loads(..)`, `.walkers(per_min)`, `.roundabout(size)`; `capacity::build`, `run(&bench, seed, warmup_s, measure_s)
  -> BenchResult` (cars per minute by arm, lane and turn, `mean_wait_s`), `run_traced`. Real trips on an empty map.
- Tests: `cargo nextest run -p citysim_sim` (tiers in `.config/nextest.toml`); the pinned checksum in
  `tests/determinism.rs`.
- Examples (`cargo run -p citysim_sim --release --example NAME`): `transit_trace` (a grown avenue city with the
  transit player's lines: every bus's state, then each line's figures), `transit_points SAVE` (each line's stops and
  road midpoints near a point; `LAYOUT=1` tries the player's layout, `OFFERS=1` samples rides on offer against the
  car and the carless way; `AS_BLOCK19=path` writes the same world without its lines), `transit_share SAVE` (every
  worker's commute weighed as the travel choice weighs it, `transit::ride_choice`: rides on offer, how long, the car
  and the carless way as they feel, and the share that would ride with the door-to-door cap at other values),
  `headless` (balance runs of the scripted cities,
  `--seeds n`, hourly and daily CSVs; plot with `plot_headless.py`, `plot_sweep.py`), `bench` (step time over a day
  in a big city), `planbench` (cost of checking a large road plan), `simint` (`build` a city to a population and save
  it; `day` replays a day: where trip time goes, worst junctions; `node`, `cross`, `flow` junction benches,
  `controls`, `bypass`), `topdown` (renders without Bevy: `signal`, `lots`,
  `zonebed out.png [days]`, `video`, `day`, `watch`, `organic`, `rings`, `save`, `rush`, ...), `clearprobe SAVE`
  (roads through grown buildings), `rebuildprobe`, `jbench` (junction capacity, `rings`), `people` (population data,
  `plot_people.py`), `ringjam` (the jam town's junction as each ring size).

## Where the game meets it

Game-side pointers that used to sit with the sim facts in `CLAUDE.md`.

- The game owns one `World` in `shared::SimWorld` and keys meshes on `SimWorld::key(world.versions.{roads, grid,
  buildings})`. Trips shown in travel time: `ui/people/words.rs` `travel`, `ui/bar.rs` `commute_text` (100 s of
  driving reads "1 min 40 s"); waits and times of day on the clock (`span`, `tick_clock`); trips named by reason: `ui/people/words.rs` `reason_word`; the delay factor is shown as "trip delay".
- Roads through buildings: ui sends every road as `Command::Clearing`, marks what goes in
  `WorldHighlight::doomed_buildings`, the cursor card lists it (`ui/readout.rs` `loss_lines`; over 10 buildings or 100
  people a red warning line) and a toast names it; gfx tints doomed buildings with a blended red copy and outlines their
  lots in red (`gfx/guides.rs`). Undo is one `Command::Undo` per action (`plan::UndoRecord`). `clearprobe SAVE`
  (`CLEARPROBE_LINE=x1,y1,x2,y2` lists what one line takes); `scripts/cplay.py` draws, builds and undoes such roads with
  real input (`view`, `draw`, `curve`, `upgrade`, `build`, `undo`, `shot`; `CPLAY_FRAME=0.9` on a software renderer).
- Zoning: gfx draws cut land in `gfx/zones.rs` and `gfx/lots.rs`, greens in `gfx/greens.rs`, yards in `gfx/yards.rs`
  (a home's fenced garden 1.5 times the house's depth, at most 16 m; car parks and storage at most three rows; the
  rest of a deep lot is open common green, so a block reads as gardens round a shared middle). ui's paint brush takes
  every cell the pointer's path crosses and every cell within half a cell's diagonal of it (`ui/tools/pending.rs`), so
  a stroke is unbroken at any frame rate. `scripts/zplay.py` plays the `topdown zonebed` layout in the game (`launch
  EXE load`, `zone`, `modes`, `hood`, `shots`); `scripts/bplay.py` is a test bed of hand-drawn blocks (`launch EXE
  [load]`, `roads`, `zone`, `grow`, `shots`, `owner`, `paint`, `guide`, `video`).
- Roundabouts: gfx draws rings in `gfx/ring_geom.rs` (island planting by seed, lamps) and the tool's ghost in
  `gfx/cursor.rs` (`ToolPreview::roundabout`); ui's junction drawer has a "Ring" row (`ToolOptions::ring_brush`,
  `UiAction::RingBrush`), undo through the same `plan::UndoRecord`, and a click made while a plan is still going out in parts
  waits for its last part (`ToolState::junction_wait`, the simulation held). Demo `CITYSIM_DEMO=rings`; UI shots
  `ring-fits|ring-refused|ring-buildings|ring-existing`; `CITYSIM_FRAME_STEP=fps` (every frame advances 1/fps of game
  time) and `scripts/rplay.py` record real play smoothly on a slow renderer; control command `find-ring-car X Y`.
- People on foot: gfx draws them in `gfx/people.rs` (figures from `gfx/person_gen.rs`: 8 builds x 8 walk poses plus
  standing, colours per person by `MeshTag` and the palette lists in the day buffer, `city.wesl` kinds 10-13), sampled
  every fixed update and drawn at the cars' drawn moment; ui hovers and follows them (`FollowOn::Walker`,
  `DrawnPoses::walkers`). gfx publishes front doors from its models (`buildings::BuildingDoors`); the sim lets people in
  and out at the same doors (`walk::doors`, from the door table the game's test keeps in step with the models).

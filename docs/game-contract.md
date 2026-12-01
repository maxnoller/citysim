# The game's contract: `crates/game/src/shared/`

`gfx/` (drawing, camera) and `ui/` (interface, tools, input, saves) never import each other. They talk only through
the resources, messages and types in `crates/game/src/shared/`, all re-exported from `crate::shared`. `dev/` tooling
may use them too. Change the contract only deliberately: a new field here is a promise both halves keep.

**Who writes and who reads each item** is a table at the top of `shared/mod.rs`. Keep it current when you add an
item.

The submodules are grouped by concern:

| module | holds |
|---|---|
| `sim` | the simulation driver |
| `hover` | the pointer |
| `tools` | tool feedback |
| `selection` | what is picked, the selected trip's route, where things are drawn |
| `camera` | the world camera and requests to it |
| `display` | overlay, quality, display settings, performance probe |
| `coords` | coordinates |

## Frame order

| schedule | what runs |
|---|---|
| `First` | `fixed_rate` sets the fixed timestep from the clock |
| `FixedUpdate` (`SimStep`) | `World::step()`; gfx samples cars and people right after it |
| `Update` | `GameSet::{Input, Hover, Tools, Sim, Render}`, chained |

The `Update` sets in order:
- **`Input`:** ui reads devices and sets `PointerOverUi`; dev scripts inject input.
- **`Hover`:** shared computes `HoveredCell` / `HoveredPoint`.
- **`Tools`:** ui's tools emit `SimCommand`s; gfx's camera control.
- **`Sim`:** shared applies the commands.
- **`Render`:** gfx re-meshes what changed and places what moves; ui updates the HUD.

ui's leader line is placed in `PostUpdate`, before the UI layout.

## The simulation driver (`sim`)

**`SimWorld { world, generation }`:**
- `key(version)` = `(generation, version)` is the cache key for one of `world.versions.{roads, grid, buildings}`.
- `replace(world)` swaps in a new world (load, new game) and bumps `generation`. The old world is freed on a thread.

**`SimClock { paused, speed, hold }`:**
- `speed` indexes `SPEEDS = [1, 3, 6, 12]`. A day is 16 minutes at 1x and 80 s at 12x.
- `hold`: ui is sending a plan in parts over a few frames, and no steps run until all of it is applied. It is not
  shown as a pause.
- The fixed rate is `TICKS_PER_SECOND` times `fixed_per_tick()`. A fast speed's steps are split over up to
  `MAX_FIXED_HZ` (120) updates a second, so no frame carries all 12. Each update runs `steps_per_tick()` steps.

**Commands and their results:**
- `SimCommand(Command)` is a message, applied in `GameSet::Sim`.
- The last result is in `LastCommand`.
- `CommandTime(ms)` is the real time `apply_commands` took this frame. ui sends plans in parts by it, and the
  benchmark records it.

**`SceneReady(bool)`:** gfx sets it once the render pipelines are built. ui shows a loading card until then, and
autoshot counts its delay from it.

## The pointer (`hover`)

| item | meaning |
|---|---|
| `HoveredCell`, `HoveredPoint { pos, zone_cell }` | shared computes them from the `WorldCamera` ray against the ground: the map cell, the point in sim metres and the usable zone cell under it |
| `PointerOverUi` | ui: the pointer is over the interface, so no world input |
| `CameraInputBlocked` | ui: a menu is open or the keyboard is in a plate (the city window, a drawer or the side panel, F6), so gfx's camera ignores the keys |
| `ScriptPointer(Option<Vec2>)` | dev scripts without a window (the benchmark) put the pointer here, in viewport pixels; shared's hover and ui's tools read it through `ScriptPointer::position` when there is no primary window |

## Tool feedback (`tools`)

ui writes all of these with `set_if_neq`, only when they change. gfx draws them. Positions are in sim metres.
Nothing here is game state: it is what the interface is showing right now.

- **`ActiveTool`:** `Inspect`, `Road`, `Zone(Option<Zone>)` (`None` removes zoning), `Bulldoze` or
  `Place(Facility)` (a building of the services catalogue).
- **`RoadChoice`:** the road kind being drawn.
- **`ToolModes { road, zone, bulldoze }`:** `RoadMode::{Straight, Curve, Continuous, Grid, Upgrade, Junction}`,
  `ZoneMode::{Paint, Frontage, Fill, Marquee}`, `BulldozeMode::{Road, Area}`.
- **`ToolPreview { kind, area, zone_cells, error, cost, roundabout, placing }`:** `placing: Option<PlaceGhost {
  facility, footprint, ok }>` is the placing tool's building under the pointer (gfx draws its lot and its model,
  washed green or red; what stands in its way is `WorldHighlight::doomed_buildings`). What a click would do (`roundabout`: the
  junction tool's ring at a node, drawn as a ghost).
- **`SnapFeedback`:**
  - `point`: the snapped point;
  - `target`: the strongest rule, a `SnapTarget`;
  - `matched`: every rule that agreed;
  - `guides`: `Guide`s to draw;
  - `suspended`: snapping is held off with Alt.
- **`CurveToolView`:** the free-form road being drawn:
  - `pieces`: each with a `PieceChange`;
  - refused curves and `error_at`;
  - control points, handles, the tightest bend and the planned nodes;
  - `stale`: the plan shown is the last one checked while a newer one has been in the works for 0.15 s, so gfx dims
    it.

  It is written only when it changes.

- `ActiveTool::Line`, `ActiveTool::Track` and `LineToolView { active, legs, stops, points, live, error_at, ok,
  colour, track }` (ui writes it while the line or the track tool is on, `track` for the latter; gfx's `transit.rs`
  draws it).
- `OverlayMode::Transit` (the buses map) and `LINE_COLOURS` / `line_colour(c)`: the lines' colours, the same in the
  map and the interface's chips.

## Selection (`selection`)

**`WorldHighlight { hovered, selected, doomed_buildings, doomed_roads, shortened_lots }`** is written by ui's tools and panel.
- `WorldTarget` is one of `Building`, `Road(RoadStretch)` (a stretch between junctions), `Junction { node, pos }`,
  `Vehicle`, `Walker(CitizenId)` (a person on foot).
- `doomed_buildings` are what the bulldozer or a road being drawn would take down. gfx tints them red and outlines
  their lots.
- `shortened_lots` are buildings a road being drawn leaves standing, only the back of their lot taken (`(id, corners
  of the lot kept)`, from `Preview::shortened`). gfx washes the part that goes in amber and outlines the lot kept.

**`RouteView`:** the selected car's or person's trip. ui writes it only when it changes meaningfully (a new route,
or the car 2.5 m further on), and gfx draws it.
- `state`:
  - `Driving`: a car on the map;
  - `Planned`: a trip not yet started;
  - `Unseen`: under way off the map, on foot, in a lift, or a car beyond those drawn;
  - `Walking`: a person on foot on the map, drawn as a narrower line.
- `points`: sim metres along the lanes (lane offsets, left-turn pockets and junction turn paths included), from the
  car (or the trip's start) to where it stops. They are traced by `citysim_sim::inspect::{vehicle_path, planned_path}`.
- `origin`, `destination`: `RouteEnd { pos, building }`. gfx rings both, glows the destination building and floats a
  pin over it.
- `traveller`: a person under way off the map, placed along the way by the share of the trip's time gone. `points`
  then start there. gfx moves the marker on along `points` at `traveller_pace` metres per sim tick from
  `traveller_tick`, on the cars' drawn clock, so it stays smooth however rarely ui republishes. The camera follows
  that marker.
- `vehicle`: the `Driving` car. `walker`: the person walking.

**`DrawnPoses { vehicles, traveller, walkers }`:** gfx writes it every frame in `GameSet::Render`.
- It holds the cars and people of `WorldHighlight::{selected, hovered}`, `CameraFollow::on` and
  `RouteView::{vehicle, walker}`.
- Each is given as drawn: a car's body centre (not the sim's front point), heading and the half length of its own
  model, a person's figure where it stands.
- Every mark on a car hangs on it: gfx's ring and diamond, and ui's leader line (placed with the camera's `Transform`
  of the same frame, on whole pixels with hysteresis).
- It is empty without gfx; ui then falls back to `drive::vehicle_pose`.

- `WorldTarget::Stop(StopId)` (gfx rings it) and `WorldTarget::Line(LineId)` (gfx draws the line's way over the map).

## The camera (`camera`)

| item | meaning |
|---|---|
| `WorldCamera` | marker on gfx's 3D camera |
| `CameraPose { focus, yaw, pitch, distance }` | a camera position |
| `CameraOverride(Option<CameraPose>)` | written by dev tooling; while `Some`, gfx shows exactly that pose (it beats following) |
| `CameraFollow { focus, on }` | written by ui each frame while following |
| `CameraGoTo { focus, distance }` | a message: move or zoom once |

`CameraFollow::on` is one of `FollowOn::{Point, Vehicle(id), Traveller, Walker(citizen)}`.
- gfx keeps the focus on the thing as drawn this frame: the car's body, the off-map traveller's marker, a person's
  figure.
- `focus`, the sim's point, is only a fallback.
- The camera glides onto a new target (critically damped, from its own speed; for example when starting to follow,
  or when a car hands over to its owner) and is then locked to it. This is `camera::follow_drawn`, after
  `vehicles::DrawnSet::Traveller`.

## Display (`display`)

- **`OverlayMode`:** none, zones, traffic, parking (kerb runs by the share of spaces taken, lot spaces; ui's maps
  page shows the legend, gfx's `overlay` draws it) or `Service(Service)`: a networked city service (roads by their
  network's state, buildings served or going without, providers), fire, police or health (`Service::is_emergency`:
  roads by their response band, crime on the police map, care on the health map) or refuse (`Service::Waste`: how
  long refuse has waited at each building, the depots and tips, how full the landfills are) or education
  (`Service::Education`: each home's school band, the schools and how full they are, the roads within a primary
  school's catchment), or a field map `Air`,
  `Noise`, `LandValue` (`OverlayMode::field()`: the sim's layer it shows; gfx's `fields` paints it, ui's maps page
  shows its legend).
  - **`CoverBand`**, `cover_band(service, secs)`, `COVER_NEAR`: the fire, police and health maps' bands of a road's
    response (`services::segment_response`): in time within `services::cover_s`, late up to `COVER_NEAR` times that,
    too late, not reached; `CoverBand::srgb` its colour. `CRIME_SRGB` and `CARE_SRGB` colour crime and care. gfx
    paints the maps with them; ui's legend and a building's safety lines read the same bands, so they agree.
  - **`WasteBand`**, `waste_band(days)`: the waste map's bands of how long a building's refuse has waited
    (`services::waste::days_waiting`): fresh under a day, waiting up to `balance::WASTE_OVERDUE_DAYS`, overdue beyond;
    `WasteBand::srgb` its colour (the cover bands' green, amber and red). gfx paints the map with them; ui's legend, a
    building's refuse line and its card read the same bands.
  - **`SchoolBand`**, `school_band(world, home)`: the education map's bands of a home, the worse of its primary and
    secondary reach (`services::education::reach`): a free place within reach (`Place`), within a catchment but the
    schools there full (`Full`), outside every catchment of a level the town has schools of (`Beyond`), no school of
    the level in town (`NoSchool`); `SchoolBand::srgb` its colour (the cover bands' green, amber, red and grey). gfx
    paints the homes with them; ui's legend and a home's card read the same bands.
  - **`FieldScale`**, `field_scale(mode)`, `field_color(scale, v)`: a field map's colour scale (values, sRGB colours,
    legend names and words), the one both halves read, so the map and its legend agree.
  - The traffic bands are below `CONGESTION_BUSY` (0.5) free, below `CONGESTION_JAM` busy, and jammed from it on.
  - `CONGESTION_JAM` is `citysim_sim::balance::JAMMED_CONGESTION` (0.8), the same threshold the statistics use.
- **`GraphicsQuality`:** low, medium or high.
- **`DisplaySettings { edge_scroll, lot_markers }`:**
  - edge panning is off by default;
  - empty zoned lots are marked only when the player picks "Always" (saved as `lot_markers_always`); otherwise they
    show only in the zone overlay, which is on while zoning.
- **`SettingsFile { dir }`:** written by dev at start-up, read by ui's settings: the folder of `settings.cfg`, `None`
  for a windowless or scripted run (which then starts from the defaults and never writes the player's file).
- **`PerfProbe { detail, render }`:** ui writes `detail`, the performance panel's size (`PerfDetail::{Off, Small,
  Full}`).
  - gfx fills `render` four times a second only while it is `Full`: GPU ms per top-level pass, render-thread CPU ms,
    draw calls, main-pass triangles, mesh and car entities and how many are on screen, GPU memory, and the card,
    backend and driver.
  - When the panel is closed, gfx measures nothing: Bevy's render-diagnostics recorder is taken out of the render
    world while the graph runs.

## Coordinates (`coords`)

Sim `(x, y)` in metres is Bevy `(x, 0, y)`. The functions are `sim_to_world(p, height)`, `world_to_sim(v)`,
`cell_center(cell, height)` and `world_to_cell(v)`. Zoning cells are not map cells: use `world.zoning.cell_corners`,
and for their land where two roads' rows meet, `zoning::cell_shape` / `LandShapes`.

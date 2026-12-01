# Interface (`crates/game/src/ui/`)

ui is the 2D interface: the HUD, the tools and every input that produces a sim `Command`, pause and speed, overlay
and quality switches, settings, save and load. It talks to the rest of the game only through `crate::shared` and
never imports from `crate::gfx`. Assets live in `crates/game/assets/ui/` (fonts with their licence files, shaders).
The shared resources ui writes and reads are described in [`game-contract.md`](game-contract.md); dev flags (UI
captures, the tour, the follow demo, `CITYSIM_PERF`, `CITYSIM_UI_SCALE`) are in [`dev-tools.md`](dev-tools.md). Dev
tooling lives in `ui/dev/` (`shots`, `follow_demo`).

## Organisation

`UiPlugin` (`ui/mod.rs`) adds a plugin per part, `UiState` and the fonts (`theme::UiFonts`). Without gfx it spawns a
plain 2D camera so the interface still shows. `scale_ui` (in `PreUpdate`) sets `UiScale` and `UiState::compact`.

Plain modules (no layout, no Bevy state; all but `planner` have unit tests):
- `fsnap` (snapping), `shapes` (the road being drawn), `plan` (operations, checking, undo records), `planner` (the
  worker thread that checks plans), `readout` (the cursor card's words, as data), `format` (numbers and money).
- `fiscal` (a small plugin: the city's fiscal health in words for the top bar and the budget page; state changes
  become toasts).
- `civic` (a small plugin: fire, police and health. `CivicFigures` keeps `services::civic_view`, which samples the
  buildings, refreshed twice a second only while the safety page, a fire / police / health map or their drawer
  shows; the sim's notices become toasts; the words for stations, vehicles, calls and response times).
- `waste` (a small plugin: refuse. `WasteFigures` keeps `services::waste::waste_view`, which samples the buildings,
  refreshed twice a second only while the refuse page, the waste map or the waste drawer shows; the notices as
  toasts; the words for tonnes, waits, rounds and tips).
- `education` (a small plugin: schools. `EducationFigures` keeps `services::education::school_view` (a pass over
  the citizens) refreshed twice a second, and `Lack` (why the children without a place have none: one
  `education::reach` per home and level) every 2 s, only while the education page, the education map or the
  education drawer shows; the notice of children without a place as a toast; the words for levels, ages,
  catchments, progress and the map's bands).
- `people/` (people as data: `names.rs` names and portraits from seeds, `words.rs` life stages, activities, trip
  reasons, moods, clock times and durations, `build.rs` the sheets of a person, a place, a vehicle and the city,
  `civic.rs` those of a station, a service vehicle on a call and the town's safety and health, and the safety and
  sickness lines of a building and a person, `waste.rs` those of a depot, a landfill, a recycling yard, an
  incinerator, a refuse lorry on its round and the town's refuse, and a building's refuse line, `education.rs` those
  of a school and the town's education, a person's schooling, a home's children without a place and the words of a
  pupil's day).

Systems and layout:
- `tools/`: the tool state machine (below).
- `controls`: global keys and the handler of every `UiAction`; `CameraInputBlocked` (menu open or keyboard focus in
  a plate). `pointer`: `PointerOverUi` from Bevy's UI picking.
- `bar`, `top`, `tray/`, `city/`, `panel/`, `context/`, `route`, `menu`, `settings`, `toasts`, `tooltip`, `loading`,
  `perf/`, `budget`, `chart`: the parts of the HUD (below).
- `theme`, `plate`, `widgets`: the look.
- `save_load`: the save slot.

## UiState

`UiState` holds what only ui cares about:
- `tray: Option<InfoTray>`: the open info drawer (only `Maps`; a tool's drawer replaces it). `maps_by_key`: the maps
  drawer came up for an overlay key (T / O), so turning the map off puts it away again.
- `window: Option<CityPage>`: the city window and its page (`Stats`, `People`, `Safety`, `Waste`, `Education`,
  `Budget`).
- `menu_open`, `paused_before_menu`, `settings_open`, `keys_open`, `hint_visible` (the first-run plate).
- `last_zone`: the zone the Zones slot selects. `before_demolish`: the tool to go back to when the bulldozer goes off.
- `ui_scale`: index into `settings::UI_SCALES` (85 / 100 / 115 / 130 %). `compact`: the bar's compact form.
- `following`: the camera follows whoever the side panel shows.
- `tray_focus` and `focus: Option<tray::FocusArea>`: the keyboard works the city window, the drawer or the side
  panel (F6).
- `perf`: the performance panel's form on screen. `perf_choice`: the player's choice, kept in the settings. The full
  panel shows as its small strip while the city window is open and fewer than 880 px remain beside it
  (`city::place::perf_room`).

## Tools

`tools/mod.rs` is the state machine. In `GameSet::Tools` it runs, chained, `tool_keys`, `track_pointer`, `use_tool`,
`publish` and `hold_sim`. It reads the mouse, keys and the ground point under the cursor, and writes `ActiveTool`,
`ToolModes`, `RoadChoice`, the previews gfx draws and `SimCommand`s. The parts:
- `options.rs`: `ToolOptions`, set in the drawer and kept between uses. They hold the snapping rules, the grid block
  (`BLOCK_CELLS` 4-10 cells between centre lines), the parallel distance (`PARALLEL_M` 24-72 m), the frontage depth
  (1, 2, 4 rows or full), `junction_brush` and `ring_brush`.
- `input.rs`: tool and mode keys, the pointer on the ground, what it snaps to.
- `pending.rs`: `Pending`, what the tool would do now (road, upgrade, zone area or bulldozer target), from the draft
  and the snapped point.
- `pick.rs`: picking junctions, cars, people on foot, buildings and road stretches under the pointer.
- `send.rs`: checking the pending plan, sending a checked plan's commands, undo.
- `junction.rs`: control settings and roundabouts.
- `publish.rs`: publishing `CurveToolView`, `ToolPreview`, `SnapFeedback` and `WorldHighlight`, written with
  `set_if_neq`.

What the tools do:
- **Road** (straight, curve, continuous, grid). Click points, or press and drag (the release is the next point).
  - Pieces chain into one road. Enter or a double-click (0.4 s) builds it all as one action.
  - A grid builds on its third point. A first straight piece dragged out builds at once.
  - Backspace drops the last point. Esc or right-click steps back: the piece in progress, then the whole road.
  - Alt holds snapping off. `[` / `]` change the grid's block size.
  - R switches street / avenue while drawing.
- **Upgrade**: click a road for the stretch between junctions, or drag along it for a part. It becomes the chosen
  kind.
- The road cards: narrow street, street, avenue, car-free; in the wide drawer also the highway (built on from its
  stub) and the ramp (#115; `RoadChoice::Highway`, `RoadChoice::Ramp`).
- **Junctions** (J, a mode of the Roads tab: there is no Junctions tab, #135): a click switches a junction's control
  (the drawer's "Control" row), or builds a roundabout with its "Ring" size (`ToolOptions::ring_brush`,
  `UiAction::RingBrush`: mini, small, compact, medium, large, grand), also where two roads join (a bend, a straight
  joint, the highway's end: `pick::node_near` with `joints`); a two-road joint's control cannot change, and says why.
  - Ring previews are checked on the frame (`World::preview`), cached until the node, size or world changes.
  - A click made while a plan is still going out in parts waits for its last part (`ToolState::junction_wait`, the
    simulation held).
- **Zone**:
  - paint: drag over cells of any lattice;
  - frontage: click a road side for the stretch between junctions, or drag along roads through bends and junctions,
    keeping to that side;
  - fill: click land enclosed by roads (at most 6,000 cells);
  - marquee: a rectangle turned to the cell it starts on, taking the cells of every lattice inside.
  - De-zoning is the same with no zone. Z cycles residential, commercial, industrial, de-zone.
- **Line** (X, or the Services drawer's Public transport page; `ActiveTool::Line`, `tools/line.rs`): click stops
  along the streets and avenues (an existing stop near the click is used), Shift-click a point the line passes
  without stopping; click a point again to take it out, drag one to move it, click on the way between two points
  to put one in there. The line as it would run (`SetLine`) is checked on the planner thread like a road; gfx draws
  it from `LineToolView` (its legs along the roads, the stops, new ones white, where it is refused in red) and the
  cursor card says the stops, length, a round's time, the buses it gets and the price, or why not
  (`context::line_problem_text`). Enter or a double-click builds it (one undo step), Backspace drops the last point,
  Esc the whole line. The drawer's switches: there and back or a loop, bays at new stops or stops in the lane, buses
  or trams for a new line (`ToolOptions::line_tram`; a tram line's stops go on track). The line panel's "Change
  route" opens the tool on a line's points (`ToolState::edit_line`). Panel actions on lines and stops go out as
  checked plans too (`ToolState::send_line`), each one undo step.
- **Track** (Y, or the Public transport page's Track card; `ActiveTool::Track`, the same drawing in `tools/line.rs`):
  click places on the roads; the track follows the roads between them (`TransitCommand::LayTrack`), checked on the
  planner thread; gfx draws the way (blue, red where refused) over the track there is (green strips, steel street
  track; `LineToolView::track`), the cursor card says how much road and the price. The drawer's Track switch: a
  reserved strip (on avenues; in the street elsewhere), in the street, or lift (`ToolOptions::track_kind`). Enter
  or a double-click lays it, one undo step.
- **Place** (V, the Services slot; `ActiveTool::Place(Facility)`): the building of the catalogue picked in the
  Services drawer follows the pointer, laid out on the road side nearest it (`citysim_sim::services::snap`); R (or
  the drawer's Turn button, `UiAction::Rotate`) turns it to the next road side or corner (`ToolOptions::place_turn`).
  The ghost is green where it may stand, red where not, with the reason on the cursor card (`readout::place`:
  price, upkeep, what it provides and needs, fuel) and what stands in the way marked. A click places it
  (`Command::Place`, one undo step).
- **Bulldoze**: road mode (a stretch or a building; drag along a road for a part) or area (marquee).
  - B switches it on from any tool and off back to the tool before (`UiState::before_demolish`).
- Tab cycles the tool's modes. Any tool or mode change drops the action in progress.

### Snapping and shapes

- `fsnap::snap` gathers candidates near the cursor. The strongest within reach wins (ties: the nearest). Strongest
  first:
  1. ends and junctions of roads (`Node`; within at least `fsnap::NODE_MIN_REACH_M`, 5 m, however close the camera);
  2. a guide line meeting a road, or two guide lines meeting;
  3. onto a road to form a T (`Road`);
  4. parallel to a nearby road at the set distance (`Parallel`);
  5. the extension of a dead end (`Extension`);
  6. from the previous point: straight on and square to the start road (`Perpendicular`), along a nearby zoning
     lattice's axes (`Grid`), and every 15° (`Angle`);
  7. a cell centre of a nearby lattice, so lots line up across the street (`Grid`).
- Lengths along a line are rounded to whole 8 m cells (`Length`), except a curve's end, which stays where it is
  clicked (`tools::input::snap_options`). Each rule can be switched off in `SnapOptions`.
- The cursor card's angle to the road a piece leaves is that of the piece the checked plan builds
  (`readout::leaving_angle`), and none when it runs straight on.
- `shapes`:
  - `Shape`: straight, curve, continuous or grid;
  - `Draft`: the chain of straight, curve and continuous pieces drawn so far;
  - `GridFrame`: a street grid. Its streets across are built in pieces of `GRID_PIECE_BLOCKS` (4) blocks, one command
    each;
  - `Stretch`: the road between two junctions, which the upgrade, bulldozer and frontage tools work along;
  - `tightest`: the tightest bend.

### Plans, the planner thread and sending in parts

- A plan (`plan.rs`) is a list of `Op`s checked in order on a scratch copy of the world (`plan::scratch` =
  `World::command_scratch`, on which previews equal previews on the world).
  - `Cmd(Command)`.
  - `Remove(curve)` and `Kind(curve, kind)` name a part of a road by its centre line. They are resolved to the segment
    there when their turn comes, because an earlier operation may have split or merged segments. Resolving on the
    copy and on the real world gives the same commands.
- New roads are `Command::Clearing(BuildCurve)` (`plan::road_op`): they take down the grown buildings in their way.
- **A plan is sent only when every operation passes**, so a road is never built in part. `plan::evaluate` is the
  reference. `plan::Prefixes` gives the same result, carrying on from the worlds after the operations a plan shares
  with the one before (the live end of a chain changes, the rest does not).
- `planner.rs` checks plans on a worker thread:
  - A frame waits at most `planner::WAIT` (1 ms), then shows the last plan checked (`ToolPlan::stale`).
  - The road tool dims a plan stale for 0.15 s (`CurveToolView::stale`).
  - Requests that arrive while one is being checked replace each other: only the newest is checked next.
  - Old worlds are freed off the main thread (`planner::drop_later`).
- A click, Enter, release or Ctrl+Z becomes a `Job`, sent once its plan is checked. Input waits meanwhile.
- `send.rs` queues a checked plan's commands in an outbox. About `SEND_BUDGET_MS` (3 ms) of real applying time goes
  out a frame, at least one command:
  - each command is estimated by its check time, scaled by the ratio of real applying time (`CommandTime`) to the
    estimates, learnt as it sends (twice to start with).
  - `hold_sim` sets `SimClock::hold` from the click until the plan is checked and every part applied. The plan is
    checked on exactly the world its commands meet, and nothing changes between its parts.
- A plan sent in parts is still one undo step.

### Undo

- `ToolState::undo` keeps 16 `plan::UndoRecord { label, edit: EditRecord }`s.
  - They are session-only: none are saved, and they are dropped when the world is replaced (a new
    `SimWorld::generation`).
- `UndoRecord::new(label, before, after, real)` when a plan is sent: `before` and `after` are the planner's scratch
  worlds around the plan, `real` the world the commands go to (the people of what it takes down). The junction tool
  makes its record the same way on a scratch copy. An action that changed nothing leaves no record.
- Ctrl+Z checks and sends one `Command::Undo` (`plan::undo_ops`): the simulation takes the action back exactly
  (roads with their ids, junction settings and rings, land, buildings and their people, the money to the dollar; see
  `docs/simulation.md`, "Undo"). The toast says what was refunded and which buildings came back, and warns when
  buildings grown since on the action's land went with it.
- **Losses**: a road through buildings marks them in `WorldHighlight::doomed_buildings`, and lots it only shortens in
  `WorldHighlight::shortened_lots` (the card's "Shortens" line). The cursor card says what
  goes (`readout::loss_lines`). A large loss gets a red warning line: over 10 buildings or 100 people
  (`readout::large_loss`). A toast names what went, with "Ctrl+Z puts it back".

## Selection, route and following

- A building's card and panel read its uses (`Building::uses`): the title names them from the street up ("Shops &
  flats"), one bar per use (homes: residents; shop floor, offices, workshop: jobs filled), then who is in, rent,
  wages and shelves where they apply (`ui/people/words.rs` `use_word`, `uses_title`).
- Inspect clicks pin what they hit (`WorldHighlight::selected`). The **side panel** (`panel/`, `PanelArea`) shows a
  person, a home, a workplace, a car, a road stretch or a junction, with back and links between views (`PeopleView`).
  - Its content is a `people::Sheet` with a headline, a portrait or symbol, the trip bar (with lateness), mood
    reason, rows, meters and action links. `panel/` only draws it:
    - `sheet.rs` gives its shape;
    - `spawn.rs` builds the nodes;
    - `draw.rs` redraws when the sheet changes;
    - `input.rs` handles links, actions and following.
  - Sections made with `Section::folding` can be folded; the choice is remembered in `panel::Folds`.
  - One-line texts are cut with "…" by measured width (`widgets::Ellipsis`, also on the performance panel's rows).
- **Following**: F (or the panel's action) toggles following; a pan key stops it. While following, ui writes
  `CameraFollow` each frame.
- **Leader line** (`panel/leader.rs`): from the panel to the selected thing, on its drawn pose (`DrawnPoses`; without
  gfx it falls back to `drive::vehicle_pose`).
  - It is placed in `PostUpdate` before the UI layout, with the camera's `Transform` of the same frame.
  - It sits on whole pixels and holds still while the point moves less than 0.75 px, so it does not flicker.
- **Route** (`route.rs`) writes `RouteView` while a car or person is selected, only when it changes meaningfully: a
  new route, or the car 2.5 m further on (a moving trip is re-traced every 0.15 s).
  - The tracers along the lanes live in the simulation: `citysim_sim::inspect::{vehicle_path, planned_path,
    path_length}`, re-exported by `ui/route.rs`. `person_trip` and `walker_trip` are ui's.
  - A person's planned or off-map trip is traced once per change of roads, trip, place or next step
    (`route::TripCache`, shared by the panel and `RouteView`). An off-map trip is placed by the share of its time
    gone.
  - "Going to" jumps the camera there (`UiAction::JumpToDestination`). `CITYSIM_ROUTE_STATS=1` logs searches per
    second.
- **Words**: names, portraits and building names are made up from seeds (`people/names.rs`; the sim knows only
  numbers).
  - Every trip is named by its reason (`people::reason_word`). Vehicles are named by their trip, as gfx draws them.
  - Trips show travel time, the real time they take on screen (`people::travel`, `bar::commute_text`: 100 s of
    driving reads "1 min 40 s"); times of day and waits at home show on the compressed clock (`people::tick_clock`,
    `people::span`). Why: `docs/simulation.md`, "Map, coordinates and time".
- **Placed buildings**: the card and the side panel (`people::facility_sheet`) show what it gives against what it
  could, its needs (and that it stands idle without them), upkeep, fuel, the funding bar with "Fund less / Fund more"
  (steps of 10 %, `UiAction::Funding` sends `Command::SetFunding`) and its service in the town. Any other building's
  card and panel say what it goes without (no power, no water, sewage backing up, unsafe water).
- **Service notices**: a service running short, or back for everyone, is a toast (`fiscal::service_toasts`, checked
  at every sharing-out). The maps page has Power, Water and Sewage maps (O cycles them after parking) with their
  legend and figures (supply, demand, buildings going without, bought in or stored). The budget page's running costs
  have Power, Water & sewage, Car parks, Fire stations, Police stations, Clinics & hospitals, Refuse and Schools lines
  (`ServiceLines::of`), and "Other services, per resident"; power sold is an income line.
- **Fire, police and health** (`civic.rs`, `people/civic.rs`):
  - A station's panel (`station_overview`, `station_record`, `station_runs`, `station_town`): its vehicles out of
    all, beds taken (clinics and hospitals), staff, how many junctions it reaches within the cover time, the people
    it cares for; calls answered today and since it opened, the share in time, the mean response, a warning when
    traffic slows its runs; its vehicles out, each a link; funding; the service in the town (calls today, the share
    of those reached that were in time, open calls, the grace).
  - A fire engine, police car or ambulance on a call (`services::run_of`; `service_vehicle_sheet`): what it is, its
    station, where it goes and why, a trip bar of the time since the call against the estimate (late in amber),
    whether it can still be in time, a patient aboard (a link); Station and Patient actions.
  - Any other building's panel has a foldable "Safety" section, titled with the fire engines' response ("about 55 s"
    or "no fire station reaches it"): each service's response coloured by the map's band (`shared::cover_band`),
    crime nearby, doctors within reach, damage by fire. A person's panel says "Ill at home" (until when) or "In
    hospital" at a link, and when nobody reached them in time.
  - Notices (`world.services.civic.notices`) become toasts (`civic::notice_toasts`): every fire's alarm, put out in
    time, damage and burn-out, and calls no station can reach; patients not reached in time gathered over 20 s. A
    toast about a building that still stands carries "Show" (`UiAction::ShowPlace`: the camera goes there and its
    panel opens). A new world's notices are not news, unless from its last second.
  - The city window's "Safety & health" page: cover per service, vehicles out, beds, ill at home, damage and ruins
    as tiles; the grace ("Neighbouring towns answer the calls your stations can't reach for 2.3 more days") or
    today's calls in a line; then a column per service (`people::safety_sheet`): stations, out on calls, cover,
    beds, calls today and yesterday, in time, mean response, open, unanswered, damage, thieves caught, patients.
  - The maps page's "Safety" item opens the fire map (or keeps the one of the three shown); a Fire / Police / Health
    switch, the bands of the response by road (`shared::CoverBand`: in time within `services::cover_s`, late up to
    `shared::COVER_NEAR` times that, too late, not reached), crime on the police map, care on the health map, and the
    grace or how it is worked out. O cycles Fire, Police and Health after Sewage.
  - The services drawer has "Fire & police" and "Health" groups: a card's tooltip adds its vehicles, beds, care
    radius, staff and cover time; the group's figures are its cover, calls open, beds and the ill at home; the grace
    shows under the cards while it lasts.
- **Refuse** (`waste.rs`, `people/waste.rs`):
  - A depot's panel: its lorries out of all (a bar), how many junctions its rounds reach within
    `balance::WASTE_ROUND_S`, what a lorry carries, staff; its lorries out on rounds, each a link with where it is
    and its load; funding; the town's refuse today (collected, rounds, where it went, out of town and its cost).
  - A landfill's: filled of what it holds (a bar), taken in today of its day's room, "full in about N days" at
    yesterday's pace (yesterday's burial shared among the landfills by what each took in today; red once 90 % full).
    A recycling yard's: sorted today of its day's room. An incinerator's: its power (the power bar), its bunker, taken
    in today. Their cursor cards say the same in short; the placing card says what a tip takes, holds, sorts or
    burns, and the drawer's tooltips the lorries, tonnes a day, what it holds, staff (the unlock is in the price line).
  - A refuse lorry's panel (`refuse_lorry_sheet`, `services::waste::round_of_vehicle`): where it is on its round
    ("to stop 3 of 8", "emptying bins at stop 3 of 8", "full, to the landfill", "taking it out of town: no tip has
    room", "back to the depot"), stops done and its load of `balance::LORRY_T` as bars, its depot and tip (links and
    actions), time out, what is still to go.
  - Any other building's panel has a "Refuse" line: how long it has been out and the pile, in warning tone once
    overdue (the waste map's band, `shared::waste_band`); its cursor card says "Refuse waits 3 days" only then. A
    building's land section adds "Refuse piling up nearby" from `services::waste::waste_at` while the land's own
    reasons leave it out.
  - Notices (`waste::notice_toasts`, checked once a second): a landfill passing 90 % (with the days left) and one
    filling up (with where the lorries go now), each with "Show"; refuse taken out of town for want of a tip, at most
    once a day. A new world's state is not news.
  - The city window's "Refuse" page: what the town puts out, overdue, collected today, lorries out, the landfill's
    fill and what went out of town today as tiles; a line under them (no depot, why refuse goes out of town, or
    today's buried, burnt and sorted); then collection, where it went (today and yesterday, the cost out of town) and
    the tips, each landfill a link (`people::waste_sheet`).
  - The maps page's "Refuse" item: the waste map's legend (fresh, waiting, overdue by `shared::WasteBand`; depots
    and tips) with a line on refuse taken out of town today, and its figures (overdue, put out, lorries out, the
    landfills' fill). O cycles to it after Health. The services drawer's "Waste" group shows overdue, lorries out and
    the landfills' fill (or what went out of town).
  - The budget page's running costs have a "Refuse: depots, tips" line (`ServiceLines::of(Waste)`: their upkeep and
    the cost of refuse taken out of town).
- **Education** (`education.rs`, `people/education.rs`):
  - A school's panel: its places taken of those at its funding (and at full funding when they differ, a bar), what
    it teaches (level, ages, the school days to finish), its catchment ("homes within 2 min by road",
    `education::catchment_s`), staff; a foldable "Pupils" section (`FoldKey::Pupils`): at school now of all, how
    many came today, then up to eight pupils, each a link with their age, where they are (at school, on the way to
    school, home from school, at home) and their home; funding; schooling in the town (schools of its level and
    their places, children without a place today, at school today, finished the level yesterday). Its cursor card:
    places taken (the bar), pupils at school now, ages and catchment, upkeep.
  - A person's panel: the headline "At primary school" for a pupil; the Life section's "Education" (what they
    finished, "none yet" for the young), for a pupil the school (a link, "there now" / "on the way" / "weekdays")
    and a progress bar (attended of `balance::SCHOOL_DAYS`); for a child of school age without a place, why
    (`education::reach`: no school of the level in town, none near, the schools near full, or a place free
    near that they get at night). A pupil at school reads "At school until 14:00", on the way "Walking to school",
    and the household lists, the trip bar, the route's "Why" and the walker's card say the same
    (`people::trip_word`). A job's wage line says what a skilled or professional job needs ("skilled, needs
    secondary school", `people::tier_needs`).
  - A home's panel has a "School" line only while children there have no primary or secondary place ("2 children,
    no place: no primary school near").
  - The city window's "Education" page: pupils, places taken, without a place today, at school today, finished
    yesterday and the skilled and professional jobs open as tiles; a line under them with what needs the player
    (no school yet, "142 children have no school place: build a primary school near the Holm home" from what most of
    them share, the jobs that need more schooling) or today; then the schools and their places by level, attendance
    and who finished, the children and young people (of school age, with a place, without one today and why, the
    home most of them live near as a link, college students), and the adults by what they finished (bars) with the
    open skilled jobs (`people::education_sheet`). There is no history, so no charts.
  - The maps page's "Education" item: the education map's legend (`shared::SchoolBand`, a home's worse of primary
    and secondary: a place, full, too far, no school; the schools), a line on the children without a place today,
    and its figures (without a place, pupils, places taken, schools). Under the map a home's cursor card leads with
    its band. O cycles to it after Refuse. The services drawer's "Education" group shows places taken, the skilled
    jobs open and the children without a place; its cards' tooltips the places, ages, catchment and staff, the
    placing card the ages and catchment.
  - Notices (`education::notice_toasts`, checked every 2 s): children without a school place
    (`SchoolDay::without_place`), told once the night has given out the places, at most once a day, when there are
    more than last told or three days after; the toast says why most of them have none and shows the home with the
    most of them. A new world's state is not news.
  - The budget page's running costs have a "Schools" line (`ServiceLines::of(Education)`).
- **Air, noise and land value**: the maps page has Air, Noise and Land value maps (keys H, N, L; O cycles them after
  parking) with their legends from `shared::field_scale` (the air map's also says where the wind comes from) and
  figures (`citysim_sim::inspect::land_summary`: residents in dirty air, in noise, homes' land per m², declining
  homes). A building's panel has a foldable "Land" section (`people/build.rs` `land_section`, from
  `citysim_sim::inspect::land`): its land value per m² and band, a declining district's reason, what raises and lowers
  it in words ("Noisy: the avenue", "Bad air: smoke from the works upwind", "Shops within a walk"), its noise and air,
  and "Its land keeps it at level N" when the land caps it. A citizen's happiness lists "Air & noise" and "Health".
- **Parking in the panels** (`citysim_sim::parking::stage`): a driver's trip bar and "Now" say "Walking to their car",
  "Driving", "Looking for parking" or "Walking from their car" (`people/build.rs` `car_stage_word`); a person on foot
  to or from their car is placed where they walk and their car where it stands. A street's card has a "Kerb
  parking" row (`parking::segment_use`: spaces taken of all), a building's card one for its lot (`lot_use`), both
  coloured by the parking map's bands. The maps page has the parking map's legend (`tray::parts::parking_bands`).

### Public transport in the panel

- Inspect picks a stop on its pole (before cars) and near it (before buildings). A stop's sheet (`people::stop_sheet`):
  the lines calling, people waiting, the next buses by line, a bay on or off. A line's (`line_sheet`, from a stop's or
  a bus's link): fleet, stops, length, headway and round; buses, fare, vehicles and colour each a step
  (`Target::LineSet`, `UiAction::LineSet`); the day's riders, fares, running cost, net, the fullest load and where,
  lateness, people left behind and who gave up; its stops as links; "Change route" and "Remove line". A bus's sheet
  (`bus_sheet`): its line, load, next stop, how late, who is aboard. A person on a ride shows its rides and the
  change (`ride_section`). The selected line is drawn over the map (`WorldTarget::Line`), a stop ringed.
- The budget page has "Bus fares" and "Buses and depots" lines; toasts say when a road edit cuts, reroutes or mends
  a line, a stop goes with its road, or a line has no depot.

## The look

- **`ui/theme.rs` is the only place for colours, sizes, fonts and icons.**
  - Gunmetal plates, one purple accent, green for gains, amber only for warnings, red for losses and danger.
  - The accent is `ACCENT_SET` (base, fill gradient top and bottom, ink on accent, text): swap those five values to
    change the purple. gfx keeps a copy of the base in `gfx/guides.rs` and `gfx/route.rs`.
  - `tone_color` (a `readout::Tone`) and `mood_color` live here too.
- **Fonts**: Barlow Semi Condensed (text, four weights) and Barlow Condensed (figures, three weights), static faces
  chosen by weight in `UiFonts`; Lucide for icons.
  - Neither Barlow face has arrow glyphs: no `→ ↑ ↓` in texts, use `›`.
- **Plates** (`plate.rs`, `assets/ui/shaders/plate.wesl`): `PlateMaterial`, a `UiMaterial` that draws convex plates
  with chamfered corners and slanted sides, a fill gradient, an edge line and optional hatching, crisp at any scale.
  - The node's border widths are the edge line and its border radii the corner cuts. Slants are insets as fractions
    of the height.
  - Bevy 0.20 passes border widths in physical pixels ordered left, top, right, bottom, despite its doc comment.
  - Static plates share materials through `PlateCache`. Animated ones (`PlateAnim`) own theirs, rewritten only when
    their colours change.
- **Widgets** (`widgets.rs`): docked plates, `caps` labels, `figure`s, icons, key caps, slanted rules, and buttons
  that emit `UiAction`s.
  - `ButtonKind::{Slot, Segment, Toggle, Item, Action, Primary, Ghost, Row, Danger, Speed, Stepper, Demolish, Sys}`,
    with animated hover, press and active looks and `Disabled` / `Focused` markers.
  - `Justified` sets text alignment (text bundles already carry a `TextLayout`).
  - `chart.rs` draws column charts from plain nodes. A chart is spawned once with a fixed number of slots and filled
    when its data changes, so nothing jitters.

### Layout

- `bar.rs`, the bottom bar, flush with the edge:
  - left: money with its daily change, residents, jobless, the demand meters;
  - centre: the tool slots, then the bulldozer as a small switch (`ButtonKind::Demolish`, red when on, never the
    accent) with its two modes and undo on a small plate above it;
  - right: day strip, clock, speed switch.
  - Figure columns only ever widen (proportional digits).
- `top.rs`:
  - the city plate (name, size, the next milestone);
  - the `Alert` ribbon from the top centre (refused commands, debt, rush hour, pause);
  - system buttons top right.
- `toasts.rs` slides short messages in at the left edge under the city plate (one about a building, `Toast::show`,
  has a "Show" button and stays 6 s). `tooltip.rs` is one shared tooltip: name and key, a description, figures
  (`Tooltip::detail`), a price.
- `tray/`, the drawer standing on the bar: pages for roads (its junction mode a page of its own, titled Roads, with
  the same Shape row: `shape_row`), zones, services and maps (`pages.rs`; the bulldozer has none). The maps page lays its thirteen maps out as small items in a grid of seven a row
  (`parts::map_item`), so the legend and the figures fit beside them. The services page has a group switch (power,
  water and sewage, parking, public transport, fire and police, health, waste, education;
  `ToolOptions::service_group`), a card per building of
  the group with its price (short: "$28k"; a lock and the residents it waits for until the town is big enough,
  "6k res.", `TrayLock`), the Turn button, and the group's supply, demand and buildings going without (parking: car
  parks and kerbs taken, cars out of sight). The roads page offers narrow streets, streets, avenues and pedestrian
  streets (key R cycles them while drawing). The zones page offers houses, town housing, town centre, shops and
  offices, industry, squares and de-zone (key Z cycles them in that order); the zones map's legend counts the
  buildings of each. The demand meters are R, C, I and T (town centre).
  - `parts.rs` holds its building blocks; `update.rs` keeps it current.
  - `tray::TrayExtent` is its height: the side panel and the cursor readout stay above it.
- `city/`, the city window: statistics, people, safety and health, refuse, education and budget pages in one plate
  between the top edge and the bar,
  centred, left of the side panel when that is open.
  - `layout.rs` builds it, `place.rs` positions it (`WindowArea`), `tiles.rs` holds the live figures and why people
    are jobless, `charts.rs` the history charts from `economy.history` and `people.history`. `budget.rs` fills the
    budget page.
  - The game runs on behind it; picking a build tool closes it.
  - Tab / Shift+Tab change the page. P, U and the statistics button open it on their page; again closes it.
  - A new page is a `CityPage` and a `page(...)` body.
- `panel/`: the right-edge selection panel (above).
- `context/`, the cursor readout: a tag beside the cursor with what the next click does, its cost and the snap (red
  with the sim's reason when refused); with Inspect, the hovered thing with live numbers.
  - `cards.rs` holds the card builders the panel and the junction drawer use too (`inspect_card`, `junction_card`);
    a card's rows carry a `readout::Tone` (their colour) and a `readout::Role` (length, tightest bend, price): the
    tag puts the length and the bend into its title and the price beside it by role, never by a row's words or
    colour.
    `words.rs` the words; `tag.rs` places it.
  - It never overlaps the city window or a drawer: it flips to the other side of the cursor, else hides.
- `menu.rs`: the pause menu (resume, save, load, new game, settings, keys, quit; `MenuFocus`, arrows and Enter) and
  the first-run plate at the left edge that ticks off the first three steps. `settings.rs`: the settings and key
  reference plates, and the new-game card: the map's size (2, 4, 6, 8 or 12 km a side, `MapSize::CHOICES`; the
  standard 2 km first and chosen by default; `UiState::new_map`), a line saying what the choice is, "Start the new
  city" (`UiAction::StartNewGame`: `save_load` replaces the world with `World::new_on(seed + 1, map)`, paused, as at
  the start) and back. Larger maps are offered as they are: a city of hundreds of thousands runs slowly for now.
- `loading.rs`: a card over the first seconds until `SceneReady`, then a fade.
- `perf/`, the performance panel (F3: off, small, full):
  - `measure.rs` times frames, the game update and sim steps, and samples the process with `sysinfo` on a worker
    thread once a second;
  - `graph.rs` is a `UiMaterial` (`assets/ui/shaders/perf_graph.wesl`).
  - Texts change four times a second, graphs ten. Closed, none of its systems runs.

## Keys

| key | does |
|---|---|
| I, R, Z, J | Inspect; road (again: street / avenue); zone (cycles R / C / I / de-zone); the road tool's junction mode |
| V, R | Services: place the last building of the catalogue (again: off); while placing, R turns it |
| X | the line tool (again: off) |
| B | bulldozer on, and off back to the tool before |
| Esc | step back the action; else close menu, window, drawer, panel; else Inspect; else the menu |
| right-click | step back the action; else Inspect |
| Space, 1-4 | pause; speed 1x / 3x / 6x / 12x |
| O, T, K | cycle maps (zones, traffic, parking, air, noise, land value, power, water, sewage, fire, police, health, refuse, education, buses, off); traffic map on / off in every state; parking map on / off |
| H, N, L | air map, noise map, land value map on / off |
| G, F3 | graphics quality (also in the menu); performance panel size (everywhere) |
| F5, F9 | save, load |
| F6, Shift+F6 | keyboard into the city window, drawer and side panel (arrows, Enter, Esc; pages scroll to it) |
| Tab | the tool's next mode; with the city window open, its next page (Shift: back) |
| Alt, Enter, Backspace, [ ] | snapping off while held; build the road; drop the last point; grid block size |
| Ctrl+Z | undo |
| P, U, F | people page; budget page; follow on / off |
| arrows, Enter | move and press in menus |

The camera keys (WASD / arrows, Q / E, wheel, middle drag) are gfx's ([`graphics.md`](graphics.md)). They are
ignored while the menu is open or the keyboard is in a plate.

## Size and compact layout

- The interface is designed at 1920x1080 (`UiScale` 1.0, `theme::DESIGN_SIZE`). `ui_scale_for` grows the scale a
  little slower than the window on bigger screens and shrinks it slower on smaller ones.
- The player's size (`UI_SCALES`) multiplies the scale, but it is held back so `theme::MIN_LAYOUT` (1380x700 logical)
  always fits.
- Below a logical width of 1880 (`theme::COMPACT_W`; nine tool slots since the Services slot) the bar compacts: no day strip, no stat icons, narrower slots.
  The drawer compacts with it (`tray::compact_tray`): less padding, narrower items, closer figures, no locked
  Highway item, the roads page keeps only its cost and the zones page no figure (the tooltip at the cursor says
  them). The zones page's only figure is its cell count (zoning is free, the subtitle says so; the area is the cells
  times 64 m²), so six zones and de-zone fit. Road cards say "Narrow" and "Car-free" (the tooltips name the narrow
  and pedestrian streets in full). The widest pages at the narrowest layouts are capture
  states (`tight-roads`, `tight-zones` just above the threshold; `min-roads`, `min-zones` at `MIN_LAYOUT`).
  Where even that is too narrow, the tool slots move into the room between the vitals and the clock.

## Settings and saves

- `settings.cfg` is in the platform config directory: `$XDG_CONFIG_HOME/citysim` (default `~/.config/citysim`) on
  Linux, `~/Library/Application Support/CitySim` on macOS, `%APPDATA%\CitySim` on Windows.
  - It holds `quality`, `interface_size`, `edge_scroll`, `lot_markers_always` and `performance_panel`.
  - Unknown or bad values keep the default.
  - Where it is read and written is decided once, at start-up, by dev (`shared::SettingsFile`): windowless and
    scripted development runs have no settings file unless `CITYSIM_CONFIG_DIR` names one.
  - Display choices gfx honours go to `shared::DisplaySettings`:
    - edge panning, off by default;
    - lot markers, which gfx draws on empty zoned lots only when the player picks "Always". Otherwise empty lots show
      only in the zone overlay, which is on while zoning.
- **One save slot**: `city.citysave` in `$XDG_DATA_HOME/citysim` (default `~/.local/share/citysim`) on Linux,
  `~/Library/Application Support/CitySim` on macOS, `%APPDATA%\CitySim` on Windows.
  - F5 / the menu saves, F9 / the menu loads, and a toast reports the result.
  - Writing, reading and decoding run on a background task (a big city took a 15-25 ms frame otherwise). The file is
    written to a `.tmp` first.
  - A load asked for while a save is still being written waits for it. A load replaces the world
    (`SimWorld::replace`).

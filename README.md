<img src="assets/icon.svg" width="64" height="64" alt="">

# CitySim

[![CI](https://github.com/maxnoller/citysim/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/maxnoller/citysim/actions/workflows/ci.yml)

A small, original 3D city-builder written in Rust with [Bevy](https://bevy.org) 0.20. Start on an empty map with a
highway stub, draw straight and curved roads, zone homes, shops and industry along them, and watch a town grow. Every
resident is a person with a home, a household, a job, a daily routine and a mood; every car on the road is
somebody going somewhere. A bad road layout shows up as real traffic jams that make people late, cost businesses
working hours and empty out the city's purse.

![A town at dusk: a curved avenue being drawn with its cursor card, and the side panel of a resident driving home through the evening rush](docs/screenshot.png)

![The same town at night](docs/night.png)

## Features

- **Free-form roads**: straight roads, curves (start, corner, end), continuous chains of curves, and whole street
  grids at any angle. Snapping to road ends and junctions, onto a road for a T, straight on and at right angles from
  the road you start on, 15° steps, whole 8 m lengths, the zoning lattice next door, a parallel road at a set
  distance, extensions and the points where two guides meet; each rule can be switched off (Alt holds them all off).
  A card at the cursor shows length, bend, price and upkeep, and a refusal is drawn in red where it happens, with the
  reason. Streets and avenues (two lanes each way); the upgrade tool turns a stretch into the other kind. Undo.
- **Zoning** in blocks up to six rows deep along each side of each road: straight roads on grids that follow their
  angle, curved roads on rows of lots bent along the kerb, so the inside and outside of every bend are continuous
  building land. Paint, along a road (drag to follow it through bends and junctions; 1, 2, 4 rows or the full block),
  fill the land enclosed by roads, or a rectangle; the land that can be zoned shows while zoning. A block drawn street
  by street (square, oblong, trapezoid or L) gets one grid of lots between its kerbs; where the rows of two roads meet
  at an angle the land is cut cleanly along the line between them; enclosed land no lot can reach becomes a small
  park. Buildings grow by demand on lots one or two wide, always facing their road, with gardens, car parks or storage
  yards behind on deep lots, and level up from houses, small shops and sheds to apartment blocks, offices and works.
- **Traffic** in real time: cars drive on the right in lanes, choose lanes before turns and wait at junctions with
  real rules — actuated traffic lights with protected left turns, priority junctions where side streets give way,
  all-way stops, and roundabouts in four sizes where entering cars give way to the ring. Junctions pick their control
  by road type and traffic; the junction tool shows each approach's light and queue and lets you choose or build a
  roundabout. The traffic map shows how full each direction is, how fast cars move, how many are standing and how
  much longer trips take than on empty roads.
- **People**: click a home, a workplace or a car to see who lives, works or rides there; click a person for what
  they are doing now and next, their trip (and how late they are), household, work, money, happiness and its reasons,
  and a journal. A selected car or person has their route drawn on the map: the lanes still ahead to where they are
  going, the destination marked, and for someone at home the trip they will make next. Follow anyone with the camera.
  Short trips are walked: people walk the pavements and cross at zebras and with the lights.
  The city window's People page shows the whole city: the age pyramid, households, work, what everyone is doing right
  now, trips by hour, happiness and its reasons, day by day.
- **Land value and pollution**: works, traffic, bars at night and power stations make smoke and noise; the air drifts
  with a slowly turning prevailing wind, rows of buildings keep the noise out of courtyards, and the ground under
  works stays spoilt long after they have gone. Land is worth more near squares, shops, work, the town centre and the
  river, less in noise and dirt: homes grow and level up on the good land first, rents and taxes follow it, and
  people living in bad air are unhappier and less healthy. Air, noise and land value maps (H, N, L), smoke that
  follows the wind and haze over polluted districts; a building's panel says what its land is worth and why.
- **Money**: taxes per zone (businesses pay on the hours their staff actually work, so jams cost money), road upkeep
  by kind, traffic lights, and city services that cost more per resident as the city grows and densifies. Money comes
  in every hour (a share of yesterday's result) and midnight books the day and settles the rest. The budget
  page shows yesterday, today so far, where the running costs go, income and costs day by day and the tax rate. Debt
  cuts city services; demand falls and people leave until the budget is fixed, and the page says what would fix it.
- **Day and night** on a 16-minute day: the sun and moon cross the sky, street lamps, windows, headlights and brake
  lights come on at dusk; rush hours fill the roads, workers take lunch breaks and people with the day free go out for
  lunch (fewer when the roads are slow), and the evening winds down by ten.
- **A game HUD docked to the screen edges**: money, residents, jobless and demand on the left of the bottom bar, the
  tools and the bulldozer's switch in the middle, the clock and five-step speed switch on the right; a drawer that
  rises from the bar for the active tool and the maps; a city window for statistics, people and the budget with
  charts of the city's history (the game keeps running behind it); a selection panel on the right edge with foldable
  sections; the city plate and alerts along the top; a performance panel (F3) with frame times, CPU against GPU time,
  the simulation's pace, memory and scene counts. Settings (graphics quality, interface size, edge scrolling, lot
  markers, the performance panel) are remembered. Designed at 1920x1080, compact down to 1280x720, sharp at 2560x1440.
- Pause and four speeds (1x, 3x, 6x, 12x: a day in 16 minutes down to 80 seconds), one save slot.

- **City services**: place power stations, wind turbines, solar fields, pumping stations, wells, water towers,
  sewage works and car parks beside a road from the Services drawer; every road carries power, water and sewage to
  the buildings on it, nearest first, so a shortage hits the far end of town first. A placed building has its own
  budget (funding 50-150 %), and maps show who is served and who goes without.

Out of scope for this version: terrain height, transit and audio.

## Build and run

Needs a recent stable Rust toolchain (edition 2024). On Linux, Bevy needs the usual system packages
(`libasound2-dev libudev-dev libxkbcommon-x11-0` or your distribution's equivalents) and a Vulkan- or GL-capable driver
(software rendering works, slowly).

```sh
cargo run -p citysim --release      # play (the first build takes about 10 minutes)
cargo test --workspace              # simulation and game tests
```

Working on the game: `scripts/dev-setup.sh --build` prepares a checkout for fast builds (linker, shared compiled
dependencies), `cargo nextest run -p citysim_sim -P quick` runs the quick simulation tests, `scripts/ci-local.sh` runs
what CI runs; see `CLAUDE.md` for every loop.

The save slot is `~/.local/share/citysim/city.citysave` on Linux (`~/Library/Application Support/CitySim` on macOS,
`%APPDATA%\CitySim` on Windows); `CITYSIM_SAVE_DIR` overrides it. Saves from the first versions still load. Settings are
kept in `~/.config/citysim/settings.cfg` (the same folders on macOS and Windows; `CITYSIM_CONFIG_DIR` overrides it).

![Drawing a curved avenue with snapping, the cursor card and the road drawer](docs/road-tool.png)

![A resident's side panel: the trip home, happiness, what comes next, work and household](docs/people.png)

![The traffic map: how full each direction is, with moving speed, standing cars and trip delay](docs/traffic-overlay.png)

## Controls

| Input | Action |
|---|---|
| Left click / drag | Use the current tool. Roads: click points (or drag a straight piece); Enter or a double-click builds the whole road. Zones: click, drag or paint, by the mode chosen in the drawer or with Tab. Bulldozer: click a road (the stretch between junctions) or a building, drag along a road for a part, or drag an area (its mode switch above it in the bar, or Tab) |
| Right click, Esc | Step back (the piece in progress, then the whole road); again: back to Inspect. Esc first also closes the menu, the city window, the drawer or the side panel, and with nothing left to close opens the pause menu |
| I | Inspect: point at buildings, roads and cars; click one to show it in the side panel |
| R | Roads (again: street / avenue) · J junctions: lights, priority or a roundabout |
| Z | Zones (again: homes / shops / industry / de-zone) |
| B | Bulldozer on / off (off: back to the tool you had) |
| V | Services: place a power station, waterworks or car park (R turns it to another road side) |
| Tab | Next mode of the tool (roads: straight, curve, chain, grid, upgrade, junctions; zones: paint, along a road, fill, rectangle; bulldozer: road or building, area); in the city window: next page (Shift+Tab: back) |
| Alt · Backspace · [ ] | Hold to place without snapping · remove the last point · grid block size |
| Ctrl+Z | Undo the last road, zoning, junction change or demolition, exactly: roads as they were, demolished buildings with their households and staff, and everything it cost refunded |
| P · U · O · T | City window: people · budget (the chart button top right: statistics) · maps (cycles zones and traffic) · traffic map on / off (in every state, drawer open or not) |
| F | Follow the person or car in the side panel (a pan key or Esc lets go) |
| F6 | Move the keyboard into the city window, the open drawer or the side panel, and on to the next (Shift+F6 back): arrow keys choose (long pages scroll along), Enter presses, Esc leaves |
| Space · 1 2 3 4 | Pause · speed 1x / 3x / 6x / 12x |
| WASD or arrows · Q / E | Pan · rotate (Shift pans faster); edge scrolling can be switched on in Settings |
| Mouse wheel · middle drag | Zoom · rotate and tilt |
| G | Graphics quality (Low / Medium / High) |
| F3 | Performance panel: small (frames per second, frame time), full (CPU against GPU, simulation, memory, scene, setup), off; also in Settings |
| F5 · F9 | Save · load |

## Project layout

- `crates/sim` — the simulation: all state and rules, pure Rust (no Bevy), deterministic, driven by `Command`s and a
  fixed-step `World::step()`.
- `crates/game` — the Bevy front-end: `gfx/` (3D drawing and camera), `ui/` (interface, tools, input, save/load),
  `shared/` (the only contract between the two), `dev/` (development scenarios, screenshots, scripted play).
- `scripts/play.py` — scripted play-through driving the real game with OS input (development).

See `CLAUDE.md` for developer notes (it points to the reference in `docs/`: architecture, simulation, the game's
contract, graphics, interface, dev tools and flags, performance), and `THIRD_PARTY_NOTICES.md` for bundled font licences.

## Development shortcuts

```sh
CITYSIM_DEMO=organic cargo run -p citysim --release # a ~3,900-resident town of curves, a ring and cul-de-sacs
CITYSIM_DEMO=city cargo run -p citysim --release    # start in a ~5,000-resident town (also: town, jam, shapes, rings)
CITYSIM_DEMO=hierarchy cargo run -p citysim --release   # ~10,000 residents, avenues and streets (about 50 s to build)
CITYSIM_DEMO=town CITYSIM_AUTOSHOT=/tmp/t.png cargo run -p citysim --release   # screenshot and exit
CITYSIM_DEMO=town CITYSIM_STILLS=/tmp/s CITYSIM_STILLS_LIST="a=wide;b=street" cargo run -p citysim   # no window
cargo run -p citysim_sim --release --example headless   # balance runs of scripted cities, no window
```

CI (`.github/workflows/ci.yml`) checks formatting, clippy and the simulation tests (including the pinned determinism
checksum), and builds and tests the game crate in all three feature sets.

Performance (GTX 1080, 1920x1080, windowless benchmark `CITYSIM_BENCH`, a ~10,000-resident city with about 850 cars on
the road): about 110 fps on High (99th-percentile frame 11 ms) and 220 fps on Low at 1x, and still above 100 fps on
High at 12x.

## Licence

The source is published to be read. No licence is granted for now: all rights reserved. The project is developed by
its owner; outside pull requests are not accepted. The bundled fonts keep their own licences
(`THIRD_PARTY_NOTICES.md`).

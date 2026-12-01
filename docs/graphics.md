# Graphics (`crates/game/src/gfx/`)

gfx draws everything in 3D and owns the camera. It reads the simulation (`SimWorld`) and the resources of
`crate::shared`, and never imports from `crate::ui`. Assets live in `crates/game/assets/gfx/`. The shared resources
are described in [`game-contract.md`](game-contract.md), the dev flags (bench, recorder, model sheet, tool demos,
poses) in [`dev-tools.md`](dev-tools.md). Dev tooling that drives gfx internals lives in `gfx/dev/` (`bench`,
`bench_script`, `record`, `model_sheet`, `stats`).

## Organisation

`GfxPlugin` (`gfx/mod.rs`) adds one plugin per thing drawn. Drawing runs in `GameSet::Render`; camera control runs
in `GameSet::Tools`, and the pose samples of what moves in `FixedUpdate` after `SimStep`.

- `water`: the river west of the map, its banks, the motorway bridge and quays; below each outfall letting untreated
  sewage in (`world.services.river`) a brown plume on the water, downstream (south), longer and darker the more goes
  in.
- `scene`: sky dome, countryside ground into the fog, map boundary, sun and fill light, the per-camera look (tone
  mapping, fog, shadows, AO, anti-aliasing) by `GraphicsQuality`, `WorldMaterials`, the quality switch.
- `daynight`: sun, moon, sky, fog, ambient and stars from the sim's time of day; the city material's night inputs.
- `city_material`: `CityMaterial` and `SkyMaterial`.
- `camera`: the orbit camera, following (the way round a followed body at 6x and 12x: `follow_way`),
  `CameraOverride`, `CameraGoTo`.
- `roads`, `road_geom/`, `ring_geom`, `signals`: roads, junctions, rings, markings, furniture, lamp light pools,
  traffic lights and road signs.
- `land/`: where the drawn roads are, and land fitted clear of them.
- `zones`, `lots`, `yards`, `greens`, `trees`: zone overlay, lot markers, yards, small parks, trees.
- `buildings`, `building_gen`, `building_res`, `building_com`, `building_town`, `building_facade`, `building_house`,
  `building_slab`, `building_work`, `building_ind`, `building_svc`, `lot_props`, `props`, `smoke`: buildings, sites,
  their models (`building_svc`: the buildings the player places, keyed by `ModelKey::facility`, drawn over their
  whole lot, no yard, no construction site), small props, chimney smoke. `glyphs` (a 5 x 7 lettering face drawn as
  runs of quads) and `names` (invented shop, office, works and haulier names) give signs and plates real words.
- `vehicles`, `vehicle_gen` (cars, the panel van, number plates), `lorry_gen` (removal vans, rigid and articulated
  lorries), `people`, `person_gen`, `motion`: cars, vans, lorries and people on foot.
- `parked`: the household cars standing on parking spaces.
- `cursor`, `guides`, `road_tool`: tool feedback, highlights, selection marks.
- `route`: the selected trip's line, its ends, the off-map traveller's marker.
- `overlay`: the traffic map and the parking map. `loading`: `SceneReady`. `perf`: what only the renderer can measure.
- `mesh_util`, `palette`, `noise`, `budget`: mesh building, the one colour palette, hashing and value noise for
  visual variation (never used for rules), per-frame budgets.

`gfx::heights` holds the heights of flat overlays (zones 0.045 m, ghost 0.24 m, highlight 0.27 m) so they do not
z-fight. Tests live in files of their own:
- `reload_tests.rs`: a replaced world;
- `follow_tests.rs`: following a car or a person on a scripted clock with uneven frame times, 1x, 12x and a pause:
  the ring and diamond stay on the drawn body, the body holds still on screen at 1x and stays in its box at 12x
  while the view changes speed far more gently than it, and a long glide starts without a jolt;
- `highlight_tests.rs`: a highlighted building that is rebuilt keeps its glow and its route glow on the new entity
  in the same frame (`draw_highlight` and `draw_route` run after `buildings::BuildingsSync`);
- `lod_tests.rs`: near and middle building models cross-fade in a shared band.
- `edge_tests.rs`: houses stay inside their lots (every seed, level, lot size, level of detail); the edge of town's
  middle and distant models keep within 10 % of their triangles before the restyle (a printed table).

## Following the simulation

- **What changed** comes from the simulation itself: every change of the roads, the zoning cells or the buildings
  notes the boxes it touched (`citysim_sim::changes`; `World::changes_since(&mut ChangeCursor)` gives, per kind,
  nothing, the areas, or `Dirty::All` when it cannot say). `gfx/follow.rs` reads it once a frame, after `GameSet::Sim`
  and before `GameSet::Render`, into `follow::WorldChanges` (with `new_world` when `SimWorld::generation` changed).
  It is the one place that knows what an edit touched and that a new world arrived.
- A cache that follows it keeps a `follow::DirtyChunks`: `mark(changes, kinds, chunk size, reach)` marks the chunks
  a change can show in (the reach is how far from a change its drawing can change), and the cache redoes those and
  nothing else. Following it: buildings (64 m, which buildings to check, refit, spawn; their doors and driveway
  mouths), yards (256 m; redrawn when their yards' hash changed or a road change reached the chunk, since they are
  fitted to the road edges beside them), trees (their land hashes only for the marked chunks; greens by the areas
  of greens made or gone), roads (chunk hashes from the layout: each segment's curve, cuts, kind and whole
  cross-section, kerb bays, turn pockets, zebras, dropped kerbs and driveways; each node's arms with their kinds),
  squares (128 m), and the land fits (`FitCache` drops only the cells of
  the road-edge buckets that changed).
- **One budget for what edits change**: `follow::RebuildBudget`, `follow::REBUILD_MS` (3 ms) a frame shared by those
  caches, which run in one order (`follow::Rebuild`: buildings, roads, yards, trees, squares, land fits), each seeing what the
  ones before spent. The frame's first piece of work always runs (so everything finishes), the rest while the budget
  lasts. A new world, or a scene still loading, has no limit. Quality switches keep their own budget
  (`scene::QUALITY_REMESH_MS`).
- Correctness: `reload_tests::caches_that_follow_edits_end_where_a_fresh_start_does` applies edits a few frames
  apart and compares every drawn chunk and building (place and models) with a fresh start on the same world. Its town
  has every zone (so every form) and a square; its edits include a road through the gardens of houses, rezoning,
  a square laid out, a pedestrian street and a street made narrow.
  `a_street_made_narrow_between_avenues_is_redrawn_with_its_kerb_bays` makes a street narrow whose cuts the avenues
  at its ends hold in place (#108: its chunk kept a street's drawing and bays until something else redrew it).
- The other caches are still keyed on `SimWorld::key(world.versions.{roads, grid, buildings})`, the pair `(generation,
  version)`. `generation` changes when the world is replaced (new game, load), so a cache notices a reload even when
  the counters match. Modules with per-world state (the draw clock, people, trees) also compare `generation` and
  start over.
- Roads are drawn from `world.roads` (the graph) only, never from the grid.
- Keys: roads, signals, greens, the traffic overlay, the road tool and the road-edge index on `versions.roads`;
  zones, lots and trees on grid and roads; buildings on buildings and roads; yards on all three; highlights on
  buildings, roads and the highlight itself; the route's destination glow on buildings.
- A chunk is re-meshed only when the hash of what it draws changes. Chunks: roads 128 m; zones, lots, yards and
  trees 256 m; countryside trees 512 m. The road-edge index works in 64 m buckets.
- The traffic overlay refreshes four times a second. Signal furniture is checked four times a second (control can
  change without a road edit); lit lenses follow the sim's aspects every frame (one `junction_view` per node and
  tick).

## Models generated in code

- `mesh_util::MeshBuilder` makes flat-shaded, vertex-coloured triangle meshes (every triangle has its own vertices
  and face normal). A vertex is 32 bytes: position and `uv` (the glow tag and its coordinate) as floats, the normal in
  8 bits a component (`ATTRIBUTE_NORMAL_PACKED`) and the colour as half floats (`ATTRIBUTE_COLOR_HALF`; a mesh with
  a value beyond `HALF_COLOUR_MAX` in its colours, such as a square's setts with world metres in the alpha, keeps full
  floats; the lamps' additive light pools too, `build_exact`: half floats dimmed their bright middles), under Bevy's
  own attribute ids so the mesh pipeline takes them. That is the whole look: one shared white material, colour in the vertices, so thousands of
  objects batch. Colours come from `palette` (sRGB hex, stored linear through `palette::lin`). A builder can bake
  ground AO (`with_ground_ao`) and records smoke `emitters`, `driveways` meeting the lot's front and front `doors`.
- **Road kinds**: `road_geom::style` gives each kind its widths; a narrow street has no centre line, a pedestrian
  street is paved (`Style::paved`: granite setts (`Glow::Setts`) with a darker gutter band along each kerb, no
  markings, no asphalt patches; a junction of pedestrian streets only is paved too, `surface::setts_fan`). Squares are
  drawn by `squares.rs` in 128 m chunks that follow the zoning and road changes (48 m reach): setts in world
  coordinates, trees in grates, benches with bins, lanterns, cycle stands, bollards every 2 m along the cell edges
  that front a road (just clear of the drawn pavement, `land::RoadEdges::clearance`; none where it is wide, as along
  an avenue), and in the middle of a square (the whole square, found side by side in its lattice) a market cross
  from six cells, a fountain from 24; cafés' tables, chairs and parasols on about two in five of the cells away
  from the roads (along the square's buildings). Squares are drawn at every quality.
- **Buildings** (`building_gen`, whose `generate` picks the generator by kind, form and level; `building_res`: town
  terraces; `building_com`: shops and the wrappers of the town fabric; the town fabric in `building_town`, from the
  parts in `building_facade`; the edge of town in `building_house`, `building_slab`, `building_work`,
  `building_ind`, below; the player's buildings in `building_svc`). One model per `ModelKey { kind, form, cells,
  level, variant, facility, ends }` (32 variants, plus flags in the variant's high
  bits: `OFFICE_GROUND`, `CORNER_LEFT`, `OPEN_FRONT`, set by `buildings::model_key` from the building's uses, the
  corner's side street and a pedestrian street or square in front; the flags change what is drawn, never the
  random draws, so the doors stay where `walk/door_table.rs` has them) and level of detail, cached and shared: a city
  of thousands of buildings uses a few hundred meshes. Local frame: the lot centred on the origin, `x` across, the
  front (facing the road) towards `+z`.
- **The town fabric** (`building_town::build`, by `Kind`): town terraces (`Zone::Residential`, `Form::Terrace`: two
  storeys at level 1, three above; houses of their own pastel render on a stone plinth behind small front gardens,
  one 45-50 degree tiled roof over the row with dormers or roof lights and chimneys on the party walls, back
  gardens), rows and corners of perimeter blocks of flats (`Residential` `Row`/`Corner`: four storeys, three at level
  1, on a rusticated plinth), the town centre's houses (`Zone::Mixed`: a shop, café or office below, two, three or
  four storeys by level) and shop rows (`Zone::Commercial` levels 1-2: one storey under a flat roof, or two under a
  tiled roof). Storeys come from the level only and every kind keeps one ground floor, storey and plinth height, so a
  street's eaves and plinths line up; what varies by seed is the front and the roof: the render (`TOWN_RENDERS`;
  a few in brick), the stone trim (`TOWN_TRIMS`, `PLINTHS`), the window axes' spacing, the heads of the windows by
  floor (pediments, hoods, keystones), a projecting centre bay with a gabled wall dormer (Zwerchhaus) or an oriel,
  balconies (a stone slab, brackets, an iron railing) on some street axes and more on the courtyard, the roof (a
  mansard with dormers all round, a 35-40 degree roof with dormers or roof lights, a gable to the street on narrow town
  houses, a ridge 4-5 m over the eaves), chimneys. A corner building turns the corner with a turret (a six- or
  eight-sided oriel under a spire or a bell cap) or a cut corner (the corner shop's entrance in it), fronts and shop
  windows on the side street and a roof hipped towards it (a flat top over the deep part). Party walls are blank where
  a neighbour stands against them; an end of a row that no joined neighbour as high stands against
  (`ModelKey::ends`, `END_LEFT` / `END_RIGHT`: `buildings::model_key` probes just beyond each side of the lot for a
  neighbour facing the same way and compares `building_gen::joined_eave`) gets plainer windows a little further
  apart, the plinth and cornice round the corner, attic windows in a pitched roof's gable or the mansard hipped round
  it; like the variant's flags it never changes the draws or the doors (`door_tests::surroundings_never_move_the_doors`).
  `building_facade`: walls built round their openings near the camera (`wall`: windows, doors and shop fronts are holes
  with reveal faces, the glass set back 0.2 m, frames, glazing bars, curtains on some), flat with the glass on them in
  the middle and distant models; roofs as rings stepping in by a profile (`RoofShape`, `ring_roof`; gable walls where a
  side does not slope; chamfered corners), `dormer`, `roof_light`, `turret`, `balcony`, `stack`. Shops: a painted
  front with pilasters, a stall riser, the display (goods by trade near: loaves, cakes, crates of fruit, buckets of
  flowers, dressed figures, books, frames, a pharmacy's shelves, shoes, a butcher's counter) in front of the glass, a
  recessed door; a fascia with the name (`names::shop_name`, letters 0.36 m high in the built-in face, near; a lit bar
  further out), an awning (plain or striped, muted `AWNINGS`), a hanging sign on a wrought-iron bracket with the
  trade's symbol (a lit green cross for a pharmacy); cafés set tables and chairs out
  (`lot_props::cafe_seating`): two rows under square parasols where the café fronts a pedestrian street or a square
  (`OPEN_FRONT`), one row of bistro tables against the wall elsewhere. An office ground floor
  (`building_gen::OFFICE_GROUND`) has the name and no awning, goods or sign.
  `building_facade::tests::town_triangle_budgets` prints the triangles per form and level (with the flags and with
  both ends free) and keeps the middle and distant models within 10 % of the old ones.
- **The edge of town**:
  - `building_house`: the houses zone's detached houses (`detached`) and semi-detached pairs (`semi`; a row of four
    on a wide level-1 lot), mostly white render, some pale pastel (`palette::EDGE_WHITES`, `EDGE_PASTELS`), a few in
    brick, under red or brown tiles (`EDGE_ROOFS`) at 40-52°, with roof windows in the slope, a garage or carport
    beside the house, a low rendered wall, hedge or bar fence along the street, a paved path to the door, a terrace,
    shed and trees behind on a deep lot. They differ by level (the seed includes the level): a one-and-a-half-storey
    house (a knee wall, rooms in the roof lit by roof windows and the gables), two storeys with a garage (a carport
    on a shallow lot), a larger house with shed dormers or a cross gable and a carport. Ridges stay under 10.2 m.
    Everything stays inside the lot: trees are placed and sized by the reach of their crowns (`tree_in`; crowns at
    fixed spots near the edge reached 1.4 m past a one-cell lot, issue #89); `edge_tests` checks every seed, level,
    lot size and level of detail.
  - `building_slab`: the post-war slab block in green space (town housing standing free at level 3+; the sim does
    not grow it yet): 4-8 storeys of panels (`SLAB_PANELS`), one section per lot nearly the lot's width (sections side
    by side read as one slab), the stairwell to the street with its glass half a floor out of step, loggias behind,
    blank gable ends, an accent (`SLAB_ACCENTS`) on the stairwell, gables or roof band of some; lawn, a tree, a bin
    shelter, a lay-by with parking spaces.
  - `building_work`: offices (level 3+; ribbon windows over spandrel bands, each pane lit on its own, a glass ground
    floor, a canopy and the firm's name (`names::office_name`) in letters over the entrance and on the parapet, a
    set-back top floor on some; a third are older rendered blocks with punched windows, a stone portal and cornice,
    a flat or low hipped roof) and the discount market (big level-1 lots: a low box, a glazed front under a deep
    canopy, its invented name (`market_name`) in letters on the fascia and a pylon, a car park). `letters` draws a
    name with `glyphs` near, a bar mid, nothing far.
  - `building_ind`: workshops (render or brick under tiles, an office end and roller doors), gabled brick halls
    (gable to the street between piers, two side by side on a wide lot), sawtooth sheds with glazed north lights,
    warehouses in profiled metal with dock doors and an office annex, modest process plants; the works' name
    (`names::works_name`) over the door on a sign board or painted on the gable.
- **Vehicles** (`vehicle_gen`, `lorry_gen`): the types of a Western European street. Cars lofted from a side profile
  (`vehicle_gen::car_model`, `SHAPES`): the compact hatchback, the saloon, the five-door liftback, the compact
  crossover, the estate, the people carrier, and the panel van (high roof, short sloping bonnet, sliding side door;
  `panel_van` / `delivery_van` add a firm's band and name). `lorry_gen`: the removal van (a van's cab with a box over
  it, a removal firm's livery), the rigid lorry (a cab-over cab; box with a tail lift on some, curtain-side, or
  dropside with pallets) and the articulated lorry (a cab-over tractor with a sleeper roof and wind deflector; a
  curtain-side, box, tanker, flatbed with coils, timber or pallets, or container semi-trailer). Paints in a European
  street's shares (`palette::CAR_BODIES`, `vehicle_gen::paint`: silver, grey, white, black, dark blue the bulk, bright
  ones rare); liveries plain and muted. Number plates of the invented country front and back
  (`vehicle_gen::plate_text`: `LH-K 482`; white, a teal band with a white diamond at the left), their characters in
  the built-in lettering (`glyphs`) on the near model only, a plain plate in the middle one, none far; vans and
  lorries carry an invented firm's name (`names::haulier_name`, `removal_name`, `shop_name`, `works_name`) near the
  camera. The models draw no random numbers: what varies comes from their arguments (plate and firm seeds), so every
  level of detail is the same vehicle. Near only the plates' and names' characters differ, so `vehicles` shares the
  middle and distant meshes of a body and paint (`VModel::shared`). `vehicle_gen::tests::triangle_budgets` prints the
  triangles per type and level and keeps the middle and distant models within 10 % of the old ones. Local frame:
  along `+x`, centred, wheels on `y = 0`.
- **People** (`person_gen`): tapered boxes in 8 builds (`BUILDS`) × 10 poses (8 walk phases, `WALK_POSES`, then
  standing, `STAND`, and sitting, `SIT`). A walker swaps its entity's mesh to the pose of its phase: no skeleton, a few shared meshes, instanced.
  Colours are per person through `MeshTag` (below). Children and the old are the same models, scaled and slowed.
  Local frame: facing `+x`, feet on `y = 0`, about 1.75 m tall.
- Small things: `props` (trees, bushes, crates); `lot_props` (driveways with a parked car, sheds, patios, washing
  lines, beds, benches, pallets, bins), dropped from the far level.

### Levels of detail and random draws

- Buildings: `building_gen::Lod::{Near, Mid, Far}`. `Near` adds fine trim (sills, glazing bars, door panels,
  gutters, roof clutter, yard props); `Mid` keeps what reads from the play height (roof forms, dormers, chimneys,
  porches, bays, balconies, awnings); `Far` is a simple body with flat glass.
- **Every level draws the same random numbers, so they are the same building.** Geometry for some levels goes
  through `MeshBuilder::fine_only(f)` (near only) or `detail_only(f)` (not far): `f` always runs and its geometry is
  rolled back where it does not belong. Never skip a draw for one level. The draw order is the look: changing it
  changes every building.
- A building is two child entities, three near the camera. The detail part (`BuildingDetail`) shows the mid model;
  `buildings::swap_near` puts the near model in as a sibling (`BuildingNear`) once the building comes within
  `NEAR_AHEAD` (40 m) of the fade and takes it out `NEAR_DROP` (80 m) beyond it, generating it the first time a
  building of that key comes close (at most 12 a frame). The two cross-fade through their `VisibilityRange`s across
  `near_fade(quality)` = 138-162 / 98-122 m on High / Medium (none on Low), as the far model does with the mid one
  at `LOD_DISTANCE` (430-470 m). `lod_tests.rs` checks the pairs and their bands.
- LOD uses `VisibilityRange`, whose cross-fade dither is measured from the entity origin: a mesh's origin must be
  near its geometry.
- **Merged far meshes** (`merged.rs`; the first half of `docs/scale.md`'s drawing plan). Bevy's main thread walks
  every entity with a mesh each frame (visibility, visibility ranges, extraction, batching), so the many small things
  are entities only near the camera. Buildings (`buildings::BAND`) and parked cars (`parked::BAND`) are kept in 64 m
  chunks; a chunk whose nearest point is within the band (buildings: `LOD_DISTANCE.end` + 50 m in, + 200 m out;
  parked cars: the middle / distant fade's end + 40 m in, + 200 m out) is drawn as entities, each with shared meshes
  (they batch) and its own cross-fades as before; beyond, where every one of them shows its distant model anyway,
  the chunk is one entity holding those distant models merged (`MergedBuildings`, "Buildings merged"; `MergedParked`,
  "Parked cars merged"). A chunk switches in one frame and looks the same either way. What an entity carried per
  instance is baked into the merged vertices: the windows' lit share hashed from the model's origin
  (`merged::window_hash`, in the window vertices' alpha) and a building without power (its glow tags plus
  `merged::DARK_KIND`). Building sites stay entities wherever they are; a building growing in or shrinking out far
  away is not animated. Merged building meshes are redone from the change log's chunks (and power changes) in the
  shared rebuild budget, from the distant models' geometry kept on the CPU (`BuildingModels`); parked cars' chunks
  within `parked::MERGE_MS` a frame, and only within `parked::MAKE_M` of the camera (beyond the cut-off nothing is
  drawn; a far chunk is redone when the camera comes near). Coming into the band, at most 60 buildings and 400 parked cars become entities a frame,
  nearest first. Without a camera (tests) every chunk is drawn as entities.
- **What casts a shadow, at which distance.** Every cascade of the sun's shadow draws its casters again, so small
  things do not cast:
  - buildings (near, middle and distant models, merged chunks), road chunks (surfaces, kerbs, lamps, street trees,
    bus shelters), junction furniture (signal poles, signs), yards (both levels: hedges, walls, sheds, trees), trees,
    moving cars and people cast at every distance they are drawn;
  - parked cars cast only as middle models (to 220-250 m); their distant models and merged chunks do not;
  - small street furniture (benches, bins, bollards, cycle stands, columns, parking signs) does not cast (it is drawn
    only within about 150-370 m anyway);
  - haze, spoilt ground, field maps, zones, lamp light pools, signal lenses, smoke and highlights never cast.
  Dormers and other small parts of a building cast with it: they are in its model's mesh.
- **Near models are let go when unused** (`buildings::evict_models`, every 2 s): the near meshes of models no
  building within the near reach plus 60 m has had for `KEEP_S` (60 s, and at least 3,600 frames: a slow frame rate
  does not let them go sooner), keeping at most `NEAR_KEPT` (120) of those not near now, the most recently used (they
  are made again, `NEAR_PER_FRAME` a frame). Before, every near model ever made stayed on the GPU (238 MB at 20,000
  residents). The middle and distant meshes of every model stay (about 55 MB there): letting them go made a camera
  panning to and fro upload them again and again. Their geometry is kept on the CPU too, for the merged meshes.
- Vehicles: near model up to 90 / 60 / 0 m by quality (8 m hysteresis), far beyond 340 m (back at 310 m).
  People: detailed up to 130 m (back at 120 m), simple beyond, nobody beyond 420 m. Yards: near (everything) and far
  (ground, hedges, walls and kerbs, trees), switching 380-420 m from the 256 m chunk's centre (560-610 m before). Trees: two levels, switching at 600-650 m.
- Small street furniture (benches, bins, bollards, cycle stands, advertising columns, parking signs, manholes,
  gratings) is a road chunk's second mesh ("Road furniture"), local to the chunk centre and faded out at 240-280 m
  from it (`roads::SMALL_RANGE`): within about 150 m of the camera all of it is drawn, beyond about 370 m none.
  Street trees, lamps, signals, signs at junctions and bus shelters stay in the chunk's mesh at every distance. The
  painted markings (every triangle tagged `Glow::Paint`: lane lines, zebras, arrows, bay marks; `MeshBuilder::
  take_tagged`) are its third mesh ("Road markings"), faded out 650-750 m from the chunk's centre (`roads::
  MARKS_RANGE`: all of them within about 560 m of the camera, none beyond about 840 m, where they are under a pixel
  wide); neither casts a shadow.
- Building, site and vehicle meshes are GPU-only (`MeshBuilder::build_gpu` + `mesh_util::add_gpu`): Bevy drops the
  CPU copy once uploaded and keeps the bounds. Read their triangles and bytes with `mesh_util::mesh_triangles` and
  `mesh_bytes` (noted by `add_gpu`).

## Materials and shaders

- **`CityMaterial`** (`city_material.rs`, `assets/gfx/shaders/city.wesl`): `StandardMaterial` plus night glow chosen
  by the vertex `uv.x` tag, drifting cloud shadows, ground detail (grass, wildflowers near the camera, farmland
  beyond the map) and surface patterns.
- `scene::WorldMaterials` holds `lit` (everything vertex-coloured), `ground` (the same, fully rough), `sky` and `day`.
- **Time-of-day inputs** live in one storage buffer, `WorldMaterials::day` (`DayParams`: night, lit-window share,
  cloud strength, wind and cloud size, then the people's colour lists at `PERSON_COLOURS_AT`). `daynight` rewrites
  the buffer's contents, which costs nothing, and never touches the material.
- `SkyMaterial` (`sky.wesl`): a gradient from the horizon haze (the fog colour) to the zenith, a glow, disc and
  corona towards the sun, the moon and stars, and clouds on a layer 1.2 km up drawn from the same drifting field as
  the cloud shadows (`SkyParams::clouds`: the wind and size of `DayParams`), lit by the time of day; all uniforms
  from `daynight`. The fog starts a few hundred metres out (`tune_fog_and_shadows`), so the far side of a town
  reads further away.
- `RouteMaterial` (`route.rs`, `route.wesl`): unlit, vertex-coloured, trimmed per entity (see Route).
- Small `StandardMaterial`s serve marks only a handful of meshes use: guides, rings, zones, the lamp light pools
  (whose brightness `daynight` sets).

| `Glow` tag (`uv.x`) | meaning |
|---|---|
| 0 | none |
| 1 `Window` | lit in the evening, a varying share per building (`uv.y`: a random value per window) |
| 2 `Lamp`, 3 `Headlight` | on from dusk to dawn |
| 4 `TailLight` | dim at night, bright when braking |
| 5 `Sign`, 7 `Shop` | shop signs and windows; shop fronts and lobbies lit after dark |
| 6 `Always` | glows in its own colour (signal lenses) |
| 8 `Ground` | grass detail, wildflowers, farmland |
| 9 `Body` | a far building's body: a faint warm glow at night by the share of lit windows |
| 10-13 `PersonSkin`, `PersonHair`, `PersonTop`, `PersonBottom` | colour slots, never glow |
| 20-24 `Roof`, `Siding`, `Brick`, `Cladding`, `Membrane` | surface patterns, fading with distance |
| 25 `Asphalt`, 26 `AsphaltOpen` | road surface: `uv.y` metres along, alpha the lane coordinate from the kerb (lane `k` spans `k..k+1`, below 0 a hard shoulder, below `surface::BOX_LANE` a junction box): tone, wheel tracks, an oil line, patches, cracks, a concrete gutter (not on open roads), rumble strips on shoulders, darker stained boxes |
| 27 `Paving` | pavement: `uv.y` metres along, alpha metres from the kerb edge (negative `-(d + 1)` on a dropped kerb: tactile paving in its first 0.8 m): a band of setts, 0.5 m slabs |
| 28 `Kerb` | granite kerb stones (`uv.y` metres along), joints every metre |
| 29 `Water` | river: `uv.y` metres from the shore; moving waves (the normal), glossy, sky in it, shallows and foam |
| 30 `Paint` | road markings, worn in places near the camera |
| 31 `Soil` | bare ground by `uv.y` (`SOIL_EARTH`, `SOIL_GRAVEL`, `SOIL_WORN`: a path worn into grass, alpha -1..1 across) |
| 32 `Cycle` | red cycle track: `uv.y` metres along travel, alpha 0..1 across; an edge line and bicycle symbols |
| 33 `Setts` | granite setts: `uv.y` metres along, alpha metres across (squares: world `x`, `z`): small setts in segmental arcs, darker bands every 6 m, a band of larger dark setts where alpha is negative (a pedestrian street's gutter) |

Surfaces with coordinates (25-33) carry the second coordinate in the vertex colour's alpha
(`MeshBuilder::tri_surf`, `quad_surf_up`); the shader resets the alpha, so every city surface stays opaque. A mesh
drawn with a blending material must call `MeshBuilder::opaque` first (the road tool's ghost does). `Ground` (8) takes
a mode in `uv.y` too: `GROUND_OPEN` (meadow tufts, dry patches, wildflowers near the camera, farmland beyond the
map), `GROUND_MOWN` (lawns: mowing stripes), `GROUND_VERGE` (alpha 0 at the road .. 1: longer grass, a dirt line).

- Surfaces are tagged with `MeshBuilder::surface(kind, f)`; the far model keeps its `Body` tag, so only the detailed
  models carry patterns. Metal walls and roofs of industry are `Cladding`, brick works `Brick`.
- `MeshTag` (per instance, so no material changes): bit 0 of a vehicle's is the brake lights (`TAG_BRAKE`); a
  person's holds colour indices (`person_gen::person_tag`) into the day buffer's lists; a route line's holds the
  cut as `f32` bits.

## Roads and junctions

- `road_geom/` is pure (no ECS) and unit-tested. It works from the graph alone: each segment is a curve
  (`RoadSegment::curve`), each junction the surface the sim publishes (`junction::junction_shape`: each arm's cut
  line and the kerbs between them).
  - `layout.rs`: each segment's `Frame` between its arm cuts, each node's kind and arms, hashed per chunk.
  - `segment_mesh.rs`: carriageway, kerbs, pavements and lane markings along a frame.
  - `junction_mesh.rs`: junction boxes with rounded kerb corners (quadratic fillets) and pavements, a zebra square
    to each arm just inside its cut, round caps on dead ends, straight-through nodes; the highway entry continues
    off the map.
  - `furniture.rs`: medians, turn arrows and pocket marks, gully gratings and manholes, lamps and their light
    pools, sign gantries (blue boards), guardrails; along pavements benches, bins, cycle stands, advertising columns,
    bollards, avenue trees in square cast-iron grates; a pedestrian street's benches, bins, cycle stands and small
    trees; a parking sign at the start of each run of kerb bays; bus stops (`bus_stop`: about one street or avenue
    of 50 m or more in four, by the segment's seed: a glass `shelter` with a bench and a lit poster, and the green
    and yellow "H" sign, kept for public transport to come).
  - Lamps by road kind (`lamp_style`): 8.5 m masts with arms over the road on avenues (double-armed on the median,
    else on the pavement), 5.6 m arm lamps on streets (`lamp_mast`, `lamp_arm`), 3.3 m post-top lanterns
    (`lantern`) on narrow and pedestrian streets (and on squares).
  - What the quality (`furniture`) thins: Low keeps only markings, manholes, gratings, lamps, signs and bus stops;
    Medium adds about half the benches, bins, cycle stands, advertising columns and bollards; High all of them and
    the trees (avenue trees in grates every 14 m, a pedestrian street's small trees). All of it is part of the road
    chunk's two meshes (the small things in the second, drawn near the camera only, below): no sign or lamp is a
    draw call of its own.
  - `signs.rs`: continental signs as flat vertex-coloured polygons on a grey pole (`on_pole`, a `Plate` per sign,
    lettering from `glyphs`): give way, priority road, the 30 zone, the pedestrian zone, parking, the bus stop. The
    sim has no stop signs and no one-way streets, so neither is drawn.
- `surface.rs`: the road surfaces the shader details (see the tag table): `asphalt` (the carriageway in two halves
  with lane coordinates, a highway's hard shoulders), `box_fan` (junction boxes, caps, wedges, ring carriageways),
  `pavement_along` / `pavement_poly` / `pavement` (granite kerb, slabs, the outer face; kerbs dropped over
  `SegLayout::drops` and at junction zebras, with ramps of `RAMP`), `cycle_track`, `verges` (grass beyond the road
  on open land, under every lot and yard) and `paint` (wraps markings).
- **A new road kind** gets this look through the same path: give it a `Style` in `road_geom::style` (half width,
  footway `walk`, `median`, `lanes`, `cycle` track width, `highway` for an open road without kerbs). `mesh_segment`
  then draws its asphalt with lane coordinates from `lane_w` (so wheel tracks sit in its lanes), its pavements and
  cycle tracks, verges and the dropped kerbs at its zebras; junctions, caps and rings take their corners from the
  same style. Markings are chosen by style in `mesh_segment` (a broken centre line for a street, lane lines and
  arrows with a median, motorway lines and a barrier for `highway`): a kind that needs others adds a branch there
  and draws them inside `surface::paint`. Kerb bays, parking marks or other surfaces along a road are ribbons over
  the segment's `Frame` (`surface::ribbon` with a tag and coordinates); a new pattern is a new tag in
  `mesh_util::Glow` and a branch in `city.wesl`.
- `road_geom::Frame` samples a centre line from the curve's flattening: two points when straight, more where it
  bends. Everything along a road is a ribbon over the frame at an offset right of travel (`a -> b`).
  Cross-sections: `road_geom::style(kind)`; lane offsets are the sim's (`RoadKind::lane_offset_m`).
- **Kerb bays** (`citysim_sim::parking::kerb_bays`, in `SegLayout::bays` per side): where a side has runs of bays
  the kerb and pavement step out round them by `parking::bay_out` (build-outs at the ends, a ramp of `KERB_RAMP_M`,
  `segment_mesh::bay_steps`), and `bay_surface` lays the bay's asphalt a shade lighter with a broken white edge line
  and a short mark between spaces (inside `surface::paint`). Lamps stand at the stepped kerb (`furniture`), and
  `land/edges.rs` widens the drawn road edge along the bays so lots and yards keep clear. The walking network's
  pavement follows the same `bay_out`, so people walk round the bays as drawn.
- `roads` keeps street furniture clear of driveways (`buildings::DrivewayMouths`).
- `ring_geom` draws a roundabout inside its junction mesh: the circulating carriageway with kerb fillets onto the
  outer kerb, a pavement round the outside, an island with a mountable apron (a low painted dome on a mini) and a
  planting or feature picked by a seed from the ring's position (the same after a save and load), lane line
  (dashed on two lanes, solid between a grand ring's three: lanes by exit, no changing), circulation arrows, a zebra
  per arm, splitter islands on street arms, lamps; a grand ring's slip lanes as their own strips with edge lines
  along the sim's slip paths (`RingDraw::slips`), the pavement outside them. Its give-way lines and signs are drawn by
  `signals`.
- `signals`: static furniture (poles, mast arms over avenues, signs, shark teeth) is one mesh per junction, rebuilt
  when its control, its arms' kinds or its geometry changes; each signal head has one lens entity that swaps mesh and
  material handle when the aspect changes. Signal heads stand on the near side (European practice), never on spans
  over the far side: a pole on the right of each approach just inside its stop line, between the line and the zebra,
  with the head about 2.9 m up; on an avenue a mast arm from the same pole carries a second head over the left-turn
  lanes (it shows the left-turn aspect), elsewhere a repeater on a short pole stands across the junction on the right
  of the way straight on (none where no arm leads straight on). At a priority junction the yielding arms get the
  give-way line, shark teeth and sign, the major arms the priority road's diamond, both signs just behind the line; a
  junction of equal streets (no major road: the sim lets them in first come, first served) is left unsigned, as on a
  European residential street. Every arm of a roundabout gives way. Where a junction has an arm outside the zone,
  the way into a narrow street gets the 30 zone sign and the way into a pedestrian street the pedestrian zone sign and
  a bollard either side of the way the delivery vans use (`zone_entries`). `signals::tests` checks where the heads
  stand.
- `overlay`, parking map (`OverlayMode::Parking`): the same veil, each run of kerb bays as a strip beside the
  kerb coloured by the share of its spaces taken (`parking::segment_use`, the bands of the ui legend), and each lot
  space as a small patch, taken or free. Redrawn when `world.parking.version` or the roads change.
- `overlay`, service maps (`OverlayMode::Service`): the veil, roads in the service's colour where their network has
  enough, amber where some go without, grey where nothing reaches; buildings that need it green or red; providers
  in the service's colour. Redrawn at every sharing-out (`world.services.version`).
- `cursor`: the placing tool's ghost (`ToolPreview::placing`): the lot filled and outlined (its front edge stronger),
  the model washed in the tool's colour, the trouble spot ringed.
- `parked`: a garage's cars stand on its decks (`parking::spot_height`).
- Brown-outs (`buildings::brownout`): the models of a building that goes without power carry `MeshTag` bit 1
  (`TAG_DARK`); `city.wesl` keeps its windows, shop fronts, signs, lamps and far body dark. Refreshed at every
  sharing-out and every 20 frames (near models come and go). The power stations' stacks smoke.
- `overlay` (traffic map): a light veil and a strip per direction of every segment, coloured by `congestion_in`:
  green below `CONGESTION_BUSY`, amber up to `CONGESTION_JAM`, red from it (the bands of the ui legend). Strips stop
  at junction edges.

## Land beside the roads

- `land/` (in `LandUpdate`, before what reads the land: buildings, zones, lots, yards, trees):
  - `edges.rs`: `RoadEdges`, the drawn road edges (centre-line polylines with their drawn half width for the roads
    of older saves, junction pavement outlines) in 64 m buckets, rebuilt once per roads version, with the buckets that changed
    (`unchanged_in`).
  - `fit.rs`: a lot or cell quad shrunk in its own frame until it is clear of the drawn roads (`fit`, `Lot`,
    `Inset`).
  - `cells.rs`: zone cells as drawn, fitted and cut where two roads' rows meet (`zoning::cell_shape`,
    `LandShapes`), cached in `FitCache` and grouped by chunk (`cells_by_chunk`) for the zone overlay and lot markers.
- `zones`: only in `OverlayMode::Zones` or while a zoning tool is active: a 40 % fill and a bright outline round each
  zoned area (on the edges where the neighbour's zone differs), with the tool faint outlines on land that can be
  zoned. Hiding it hides the chunk entities. Its cells (`land::cells_by_chunk_where`) are kept per 256 m chunk and
  follow the change log (grid and road changes, 64 m reach), gathered `zones::HIDDEN_MS` (0.5 ms) a frame while hidden
  and `ZONE_MS` (3 ms) while shown, 16 chunks a pass; what changed is meshed while shown, nearest the camera first.
  Its first showing in a big city gathered and meshed every chunk in one 40-70 ms frame.
- `lots`: pegs and string, a faint painted border and small "lot" signs on zoned but empty land, while
  `DisplaySettings::lot_markers` is on and the zone overlay is not.
- `yards` (lawns mown, works yards gravel in the shader): a lot's land behind its building (which stands on the front two rows). Homes get a fenced or hedged
  garden one and a half times the house's depth, at most 16 m (flats share one); shops and offices a car park;
  industry a fenced storage yard (both at most three rows). Behind the rows and corners of perimeter blocks
  (`Form::Row`, `Corner`) a courtyard: setts along the back of the houses, a path over the lawn, bins behind a timber
  screen, bicycles at a stand (`lot_props::bike`), a tree and a bench, a shed and a washing line on some. Car park stalls are marked where the sim's lot spaces
  are (`parking::lot_spots`: the model's own spaces, then up to `WORK_YARD_ROWS` rows in a shop's yard, a works' first
  row); models publish their driveway and bay spaces (`MeshModel::spots`, written into `walk/door_table.rs` with the
  doors) and draw no cars of their own: the parked cars are the sim's. The rest of a deep lot is open common green in one shade,
  so neighbours' greens join into the block's middle. Varied by seed and level; shared lot lines are drawn once. A
  256 m chunk of yards that takes longer than the frame's rebuild budget is drawn over frames, yard by yard (its old
  meshes shown until it is done): in a dense town one chunk took 14-21 ms after a district was bulldozed.
- `greens`: land roads enclose but no lot can use (`faces::leftovers`) as a little park (mown lawns, a gravel path
  loop, a path worn across the grass between the edge points furthest apart), recomputed per face when its
  signature changes. Wild trees keep out (`trees` reads `Greens`).
- `water`: the river beyond the west edge of the map (the sim has no water; nothing can be built there): a strip
  of ground from `strip_west()` (a line of the ground grid, whose cells there are left out) to the map edge with the
  meandering river (`centre_x`), sloping banks, reeds and willows, meshed once; a bridge where the highway leaves
  the map and quays (brick wall, granite coping, a paved walk with bollards and lamps) beside roads within
  `QUAY_REACH` of the west edge, re-meshed when the roads change. Trees keep off it (`near_river`).
- `trees`: woods from a noise field, kept off zoned, built and road land; cheaper trees in the countryside out to
  the fog, clear of the highway corridor. Density follows the quality.

## Buildings

- One entity per `world.buildings` entry. New buildings grow in with an ease-out, removed ones shrink out. A building
  under construction shows a site; a big level-up (to the top levels, or any on a 2x2 lot) shows one again, with a
  crane when tall.
- Lots are fitted clear of the drawn roads (`land::fit`) only beside roads of older saves, which keep a reserve a row
  of cells wide (`RoadSegment::legacy_reserve`); every other road keeps the land it is drawn on, so its lots need no
  fitting. After a road edit only buildings near the changed buckets are refitted.
- `buildings::BuildingDoors { version, doors }`: each finished building's front doors in sim metres, from the models
  (every level of detail records the same). The sim lets people in and out at the same doors (`walk::doors`, from
  `walk/door_table.rs`; after moving a door in a generator run `cargo test -p citysim --bin citysim write_door_table
  -- --ignored`, which `door_tests` checks).
- `smoke`: a fixed pool of puffs shared by the stacks nearest the camera, so its cost never grows; none on Low. A
  stack smokes only while its works has workers on shift, thicker the busier it is, and the puffs drift with the
  simulation's wind (`citysim_sim::fields::wind`, the wind that carries the air pollution).
- `fields`: the simulation's fields drawn, each as a textured layer with a pixel per 16 m field cell (linear
  filtering): the air, noise and land value maps (one quad over the map, `OverlayMode::field()`, coloured by
  `shared::field_scale`; land value fades out where no work is within reach), haze (one layer at 31 m, as thick as the three at 21-44 m it replaced together; its opacity follows the live air: it drifts with the wind; off on Low and
  while a map is shown) and spoilt ground (a dull brown wash where the ground pollution is). Haze and spoilt ground
  are blended over everything under them, so their meshes are quads over only the 256 m tiles (`fields::TILE` cells)
  where a texture pass found something to show, and their neighbours; hidden where the air and ground are clean.
  Textures are rewritten `ROWS_PER_FRAME` rows a frame, a whole texture every second (the maps, haze) or four (the
  ground): a fixed cost per frame whatever the city; a pass that finds other tiles re-meshes a few quads. The veil of
  `overlay` lies under the field maps too.

## What moves

- Cars (`vehicles`) and people on foot (`people`) are **sampled after every fixed update that moved the sim** (fast
  speeds split a tick's steps over several updates; each is sampled) and drawn between the last two samples at one
  continuous moment, `vehicles::DrawClock`. It runs one fixed update behind the newest sample (plus the fixed
  clock's overstep) at the pace of real time, so bodies move evenly whatever the frame times. After a stall it
  catches up a little faster. Paused, it glides to the newest sample and stops (no jump); resumed, it runs on.
  It starts over with a new world. `gfx/motion.rs` holds what both use (`lerp_angle`).
- **Placement.** Bodies are where the sim's rules keep them: `drive::body_pose(world, id, v)` gives the centre and
  direction of the chord between the vehicle's front and rear on its way (on a lane at `progress`, offset to `lane`
  plus what is left of a lane change, the nose turned the way it is moving over; in a box along the movement, the
  rear on the approach lane until it is in; round a ring on its path; out of a box, the rear on the movement it left
  until it is out). gfx draws the model there and adds nothing of
  its own. A vehicle that moved over 30 m in a tick teleported and is not interpolated.
- **The model follows the sim's class** (`vehicles::model_for` on `Vehicle::class`): a compact is a hatchback; a car
  a saloon, a liftback or (a few) a compact crossover; an estate an estate or a people carrier (`car_for(class, seed)`:
  the household car's own looks seed, so a car is the same all day, driving and parked, plates and all); a `Van` a
  panel van in a firm's livery (small deliveries) or, for a household moving, mostly a removal van and some a hired
  panel van; a `Lorry` a rigid lorry; a `LongLorry` an articulated lorry, and a `Bus` (not used yet) the same at its
  own length. Every model is built at its class's body size (`balance::VEHICLE_BODY_M`: `vehicle_gen::car_size`,
  `lorry_gen::TRUCK_LEN`, `LORRY_LEN`, `BUS_LEN`, `MOVING_VAN_SIZE`), so what is drawn
  is what the rules space. ui's vehicle sheet names them the same way. Brake lights come on when the sim says the car
  brakes or stands.
- **Parked cars** (`parked`): every car `parking::parked` lists (at the kerb or on a lot), as the model it drives as
  (`car_for` of the car's own seed and the class it gives, `traffic::private_car`: the size the sim gives it; every
  household car class fits a kerb bay and a lot row), lights dark, two entities sharing the models' meshes (the middle model near the
  camera, the distant one beyond 220-250 m, cross-faded by `VisibilityRange`, none beyond about 650 m). Only cars
  whose place changed are touched, when `world.parking.version` moves. A car pulling into a kerb space stops for
  `KERB_PARK_DWELL_S` and then becomes a parked car in the same place.
- **People**: one entity per person on foot (each walker in `world.walking.walkers` is a leader and the children with
  them). The walk cycle follows the metres walked (no sliding feet); people waiting at a kerb stand where the sim
  puts them (in rows behind it, so they step off from there without a hop); drawn, a figure moves at most `STEP_M`
  (0.13 m, a little over the fastest pace) and turns at most `TURN_PER_SAMPLE` (0.4 rad) a tick (`drawn_next`): where
  the sim's point jumps (sideways at the joins of a corner's short legs, a queue at a kerb shuffled four ticks' worth at
  a time) the figure glides and catches up; children walk
  beside the adult. People out on a square (`walk::people_on_squares`, looked at every 10 ticks, `people::square_people`)
  sit on the bench seats and café chairs the square is drawn with (`squares::seats`: their own cell's, else the
  nearest free one within 30 m) or stand in twos and threes on their cell. At a door they step in and out, hidden close to it, on the lot's ground along the door path.
- **Order in `GameSet::Render`.** `vehicles::DrawnSet::{Vehicles, People, Traveller}` run chained: cars placed and
  `DrawnPoses::vehicles` published, then people and `DrawnPoses::walkers`, then the route's off-map traveller
  (`DrawnPoses::traveller`). What needs this frame's drawn poses runs after `DrawnSet::Traveller`: the selection
  ring and diamond (`guides`), the camera's follow (`camera::follow_drawn`) and the route's cut (`route::trim_route`).
- `DrawnPoses` carries only what is highlighted, followed or routed; for a car the body centre and `half_length` of
  its own model.
- **Following**: `camera::follow_drawn` puts the focus on the drawn body, marker or figure (`CameraFollow::focus` is
  the fallback). It glides onto a new target through two critically damped springs in series (an offset pulled
  towards a goal that springs to zero), starting at the camera's own speed with no acceleration, slower the further
  the target (`glide_rate`), then locks to it up to 3x, so the followed thing holds still on screen. At 6x and 12x
  (`SMOOTH_FROM_SPEED`) the focus follows a smoothed path instead, never more than `smooth_box` (a quarter of the
  camera distance) from the body. First the way is rounded (`follow_way.rs`): the mean of the target's way over
  `look_half` (1.2 boxes) either side of the body, behind where it was drawn, ahead the way the sim gives
  (`inspect::vehicle_path`, `Walker::ahead`, read every `WAY_EVERY_S`; the small seam between two readings dies
  away). On a straight run that is the body itself; a turn is spread over twice the window and the bend, starting
  before the body turns. Then a spring that also takes on that point's velocity (`SMOOTH_W`) spreads stops over
  about 0.3 s. The velocity it takes on is the way's pace (`Way::pace`: `(P(h) - P(-h)) / 2h` for the point `P(s)`
  `s` metres along the way and the same window, read from the way's shape this frame, with its own seam at a new
  reading) times the body's speed, the median of the last three frames' (`median3`): a drawn figure can hop a metre
  in a frame (back from the kerb as it stops to wait, up to it as it crosses; its sideways place turned on a
  corner's short legs), and that one frame's speed would kick the view; a change of speed that lasts comes through a
  frame late. Where the window is short (a new follow, the end of the way: under `PACE_FROM_M`) it eases to the
  median of the rounded point's own velocity (`median_vel`). Taking on that median everywhere, as before, the spring
  was a frame late all through a turn and the rounded point's velocity from frame to frame is rough (the window
  easing, the nearest point of the sim's way stepping from leg to leg as the drawn body cuts a corner): at 12x it
  fell behind and swung out of corners, and a car turning soon after its last turn or a start pulled it to the edge
  of the box, where the clamp kinked the view (#59, after the towns grew differently: 38.8 m/s and 1723 m/s² below).
  `follow_tests.rs` checks both, cars' and people's turns at 12x at the normal zoom in six towns side by side
  (`TURN_TOWNS`: 3, 7, 11, 17, 23, 29; 70 m): round a car's turns the view's velocity changes by up to 12.0 m/s a
  frame and its acceleration by up to 118 m/s² a frame (12.2 and 257 in ten more towns), against 38.8 and 1723 taking
  on the median of the rounded point's velocity and 17 and 767 with the spring alone; round a person's 2.3 m/s and
  100 m/s² (2.6 and 103 before; 4.1 and 358 when the spring took on each frame's velocity), and that a glide over
  300 m starts gently. After the glide in, the clamp never acted in those sixteen towns (closest: 17.46 m from a car
  in its 17.5 m box).

### Public transport (`transit.rs`, `bus_gen.rs`, `track.rs`, `tram_gen.rs`)

- `bus_gen::bus_model(artic, number, lod)`: a low-floor 12 m bus and an 18 m articulated one (sections, bellows) in
  the town's invented livery (ivory, a green skirt, a yellow line), doors on the kerb side, the line number lit on
  the front display and beside the front door (near model only; `VModel::Bus { artic, number }`, the middle and far
  meshes shared by number 0). The depot (`building_svc::bus_depot`): a brick hall with four doors on the yard, the
  office by the gate, buses standing in the yard.
- `transit.rs`: the stops' mesh (made again on `Transit::version` or `versions.roads`): on each kerb a line calls
  at, the round "H" sign and a timetable case at the kerb (`signs::bus_stop`) and a glass shelter at the back of the
  pavement (not on narrow streets), the yellow zigzag in the parking lane where a bay is used. People waiting: up to
  14 a side at the stops within `SHOW_M` of the camera, each drawn as themselves (`people::looks` of the citizen in
  the queue) standing in a loose group by the shelter, from a reused pool of 240 figures. Ribbons: the buses map
  (every line's way in its colour beside its lanes, the stops as discs by how many wait), the selected line, and the
  line tool's view, one unlit mesh made again at most once a second or on change (the track tool's view adds the
  track there is). Road furniture no longer draws stops of its own.
- `tram_gen::tram_model(number, lod)`: a 30 m low-floor tram of five sections (cabs at both ends, bellows between,
  bogies under the cabs and the middle), the pantograph up to the wire, doors on both sides, the line number on
  the display (`VModel::Tram { number }`). One rigid mesh at the body's pose (`drive::body_pose`): on tight curves
  it cuts the inside. The tram depot (`building_svc::tram_depot`): a brick shed with a saw-tooth roof, tracks across
  the yard, two trams on them.
- `track.rs`: the track's mesh (made again with the stops'): two grooved steel rails at standard gauge along the
  lane trams use (`drive::tram_lane`), between the stop lines; on a reserved strip, grass over both inner lanes
  between low kerbs; masts every 32 m (in an avenue's middle with an arm over both tracks, at both kerbs of a
  street with an arm out) and the contact wire at `TRAM_WIRE_HEIGHT_M` over each track; through a junction, rails
  and wire on a curve to the tracked piece straight on (or the only other one). A tram stop on a strip is an island
  platform in the middle (a raised slab with tactile edges and back-to-back shelters; waiting people stand on it:
  `transit::kerb_of`); in the street the tram stops at the kerb stop.

## Camera

An orbit round a focus on the ground. WASD / arrows pan (faster zoomed out), Q / E rotate, the wheel zooms towards
the point under the cursor, middle drag rotates and tilts. Input moves a target pose; the shown pose eases towards it.
The tilt follows the zoom (low close up, more top-down far out). The focus is clamped to the map. With
`DisplaySettings::edge_scroll` the view pans while the cursor rests at a window edge. All input is ignored while
`CameraInputBlocked`; `CameraOverride` shows an exact pose and beats following.

## Tool feedback

gfx only draws what ui publishes.

- `cursor`: the hovered-cell frame (gliding to the cursor, tinted by the tool) and a faint cell grid around it, for
  the road and zone tools only (Inspect highlights what it points at; the bulldozer marks what it would remove in
  red). The frame and the zone tool's preview cells are the cells' land (`zoning::cell_shape`), turned to the
  lattice under the cursor. The ghost: the zone or bulldoze area with its cells, or the
  roundabout the junction tool would build (`ToolPreview::roundabout`); a road's ghost is `road_tool`'s.
- `guides`: the snap marker (a glyph per `SnapTarget`, softly pulsing) and dashed guide lines. Hovered and selected
  buildings glow (a tinted copy of their own model) with a ground ring; a road stretch gets a bright band; a junction
  a ring coloured by its control. Doomed buildings get a blended red copy (blended, not added, so light roofs read
  red too) and a red lot outline; doomed roads red bands. A lot only shortened by a road being drawn: the part that
  goes washed and edged in amber, the lot kept outlined, the house untinted.
- A hovered or selected car or person gets white and accent ground rings that move with the drawn body or figure
  (`guides::walker_drawn` finds a figure); the selected one also a floating diamond that grows with camera distance.
  Both are unlit, so they read at night. gfx's accent is the ui purple, copied as a constant in `guides.rs` and
  `route.rs`: change those too when `ui/theme.rs` changes `ACCENT_SET`.
- `road_tool` draws `shared::CurveToolView`: the plan at its true width in 128 m squares, each re-meshed only when
  its pieces change (positions to the centimetre); refused stretches in red with the spot the sim names; control
  points and handles; the tightest bend as an arc (red when too tight); planned junctions. A stale plan swaps to
  dimmed copies of the tool's own materials.
- `trees`: while a road is being drawn, trees its ghost would clear are left out of the chunks under it (re-meshed at
  most every 0.2 s).

## Route

- `route` draws `RouteView` as a ribbon along the lanes still ahead: the accent with a dark edge, white chevrons every
  few car lengths, fading in from the car; dashed and paler when the trip has not started or is off the map; a ring
  at the start and, at the destination, a ring, a glowing building and a floating pin. All unlit.
- The mesh is rebuilt only when `RouteView` changes. Between rebuilds `route.wesl` trims it at the car as drawn this
  frame: the line entity's `MeshTag` holds the cut (metres along the trip, `f32` bits), set every frame; a vertex's
  `uv.x` is its distance along the trip minus the lead it keeps from the cut; `uv.y` the length it fades in over
  (0: never trimmed, for rings, pins and planned trips).
- Distances are in one frame of reference per selection (a rebuilt line carries on the old one's), so the cut, the
  fade and the chevrons stay put on the ground. The line also runs a few metres back behind its first point.
- A person under way off the map gets a car's line from where they should be by now, and the selection marker
  there, moved along the line at `traveller_pace` from `traveller_tick` on the `DrawClock`: it glides however rarely
  ui republishes.

## Scene, quality and loading

- `daynight` moves the sun (warm at dawn and dusk), lights the night with a cool moon, drives sky, fog, ambient and
  stars, and feeds the night inputs (lamps, headlights, share of lit windows).
- A quality switch applies at once: `PREWARM_AFTER_S` (1.5 s) after the scene is shown, a hidden warm-up camera
  renders each level not in use into a small image, one level at a time, so their pipelines compile in the
  background while the player looks round (loading waits only for the level in use); a switch before that renders
  on a warm-up camera first, then moves the main camera. The log names each phase: `scene ready after … s (…
  pipelines)`, then `graphics quality … prepared after … frames, … s` per level. What depends on quality besides the camera (tree density, road furniture, shadow
  cascades, cloud shadows) follows `scene::QualityApplied`, not the requested `GraphicsQuality`, so it all changes
  together, then re-meshes a few chunks a frame.
- The view's part of every mesh pipeline key (MSAA, prepasses, SSAO, fog, tonemapping...) comes from the camera's
  components, so `scene::insert_quality` leaves the switched world camera with exactly the components a new warm-up
  camera at that level has: SSAO's depth and normal prepasses (its required components) go when it goes. Left on,
  the first High to Low and Low to Medium switches compiled 3 and 6 mesh pipelines (opaque, alpha-blend, prepass)
  after they applied. The test `scene::tests` checks the components after every switch of the benchmark's
  `quality` script; the script names any pipeline compiled after a switch applied (`late_pipelines`).
- `loading` sets `SceneReady` once every pipeline queued so far is built; until then only the clear colour shows.
- `perf` measures only while the performance panel is full (or the benchmark runs), four times a second: GPU ms per
  top-level pass, render-thread CPU ms, draw calls, main-pass triangles, entities on screen, GPU memory, card,
  backend and driver. Otherwise nothing runs, and Bevy's render-diagnostics recorder is taken out of the render world
  while the graph runs.

## Performance rules

- **Never change a material asset that many meshes use.** Bevy re-extracts and re-specialises every mesh using it
  (30-60 ms frames). Per-instance state goes in `MeshTag` (brake lights, people's colours, the route's cut), time of
  day in the `DayParams` buffer. Swapping an entity's material handle (signal lenses) or editing a material few meshes
  use (lamp pools) is fine.
- **No frame rebuilds the whole city.** Large work is spread over frames by `gfx/budget.rs` `FrameBudget`:
  - re-meshing road and tree chunks after an edit or quality switch: `scene::QUALITY_REMESH_MS` (2 ms) a frame shared
    by roads, trees and the trees outside the map (`budget::SharedRemesh`), at least one
    chunk (trees: a row) a frame;
  - filling `FitCache` in the background: `land::WARM_MS` (1.5 ms, `warm_fits`), so the zone overlay's first
    showing does not fit a whole city in one frame;
  - a new world is meshed all at once (`FrameBudget::unlimited`).
- A loaded world's buildings spawn `FILL_PER_FRAME` (160) a frame, nearest the camera first, without grow animations
  or sites (all at once took 30-60 ms). Near models: at most 12 a frame. A road edit refits only nearby buildings.

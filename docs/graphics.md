# Graphics (`crates/game/src/gfx/`)

gfx draws everything in 3D and owns the camera. It reads the simulation (`SimWorld`) and the resources of
`crate::shared`, and never imports from `crate::ui`. Assets live in `crates/game/assets/gfx/`. The shared resources
are described in [`game-contract.md`](game-contract.md), the dev flags (bench, recorder, model sheet, tool demos,
poses) in [`dev-tools.md`](dev-tools.md). Dev tooling that drives gfx internals lives in `gfx/dev/` (`bench`,
`bench_script`, `record`, `model_sheet`, `stats`, `civic_showcase`). The model sheet shows the stations at their
three levels of detail, ruins and a flame at `model_sheet::CIVIC` (no named view: `CITYSIM_GFX_POSE=1450,870,0.25,0.38,60`
for the fire stations, `1560,868,0.3,0.4,55` police and clinics, `1620,860,0.35,0.55,75` the hospital), and the
refuse service's buildings at `model_sheet::WASTE` with a landfill's mound at three fills and bins and piles at every
stage before them (`1560,1060,0.3,0.5,120`), and the schools at `model_sheet::SCHOOLS`, their three levels of detail one
behind the other and three more seeds near south of them (`1520,1240,0.3,0.45,110`; the primary school close up
`1460,1220,0.35,0.35,48`).
`CITYSIM_GFX_CIVIC=1` (or `=x,z`) puts the services in a demo town for stills: a ruin and a damaged building, the
stations, a fire being fought, a fire the engines drive to, a break-in, an illness, logged as `civic showcase:` lines
for `CITYSIM_GFX_POSE`; `CITYSIM_GFX_CIVIC_MAP=fire|police|health|waste` holds that map on, `CITYSIM_GFX_CIVIC_DARK=1`
holds the lamps west of the spot dark (the brown-out grid, to see it at night). `CITYSIM_GFX_WASTE=1` (or `=x,z`) does
the same for refuse: the town's refuse left five days (bags at the fronts), a depot, a recycling yard, an incinerator
with refuse in its bunker (smoking: not on Low) and a half-full landfill near the spot, run until a lorry stands
emptying bins (held there a few minutes), logged as `waste showcase:` lines (the lorry, a street of piles far from the
depots). Give the stills `CITYSIM_SHOT_DELAY=25` or so: the bins' sweep is spread over frames and the debug build
renders slowly. `CITYSIM_GFX_SCHOOL=1` (or `=x,z`) does it for the schools: a primary school, a secondary school and a
college near the spot (the town's bins emptied first, so no piles stand in the pictures), the town run through a night
to the next school day and kept, paused, at the minute between 7:20 and 7:50 with the most children walking near the
primary school, logged as `school showcase:` lines (each school's lot, front, places taken and a pose looking at it;
the children on foot to the primary school, nearest first); `CITYSIM_GFX_CIVIC_MAP=education` holds the education map
on.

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
  `building_slab`, `building_work`, `building_ind`, `building_svc`, `building_civic`, `building_waste`,
  `building_school`, `lot_props`,
  `props`, `smoke`: buildings, sites, their models (`building_svc`: the buildings the player places, keyed by
  `ModelKey::facility`, drawn over their whole lot, no yard, no construction site; `building_civic`: its fire, police
  and health stations; `building_waste`: the refuse service's depot, landfill, recycling yard and incinerator;
  `building_school`: the primary school, the secondary school and the college),
  small props, chimney smoke and the smoke of fires. `glyphs` (a 5 x 7 lettering face drawn as
  runs of quads) and `names` (invented shop, office, works, haulier and school names) give signs and plates real
  words.
- `vehicles`, `vehicle_gen` (cars, the panel van, number plates), `lorry_gen` (removal vans, rigid and articulated
  lorries), `service_gen` (the fire engine, the police car, the ambulance, the refuse lorry), `people`, `person_gen`,
  `motion`: cars, vans, lorries, the services' vehicles and people on foot.
- `emergency`: what fire, police and health leave on the map: their vehicles at work at the kerb, fires (flames, and
  the smoke `smoke` sends up), the ruins of burnt-out buildings (below).
- `refuse`: what the refuse service leaves on the map: lorries standing at their stops and tips, a landfill's mound,
  bins at every front and the piles of bags beside them (below).
- `parked`: the household cars standing on parking spaces.
- `cursor`, `guides`, `road_tool`: tool feedback, highlights, selection marks.
- `route`: the selected trip's line, its ends, the off-map traveller's marker.
- `overlay`: the traffic map, the parking map and the services' maps. `loading`: `SceneReady`. `perf`: what only the renderer can measure.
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
- in their modules: `building_civic::tests` (every station on its lot, its door near the sim's, each level of detail
  lighter), `building_waste::tests` (the same for the refuse buildings, the incinerator's chimney smoking; the
  landfill's mound inside its cell, rising with the fill), `building_school::tests` (every school on its lot at every
  level of detail and in 12 seeds, one door near the sim's on its front half, each level lighter),
  `service_gen::tests` (each service vehicle at its class's
  size, its lights at every level), `emergency::tests` (ruins on their lot), `refuse::tests` (piles start after the
  overdue days and grow to the cap; bins and bags stand on the pavement before their lot).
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
  squares (128 m), the refuse bins (128 m; they re-mesh in a sweep of their own, `refuse`), and the land fits
  (`FitCache` drops only the cells of
  the road-edge buckets that changed). The road layout itself is kept piece by piece (`road_geom::LiveLayout`: each
  segment and node laid out again only when its own inputs changed, `SharedLayout::change_since` tells readers
  which); road edges, junction furniture, quays and driveway mouths follow it. Zones and lot markers redo the chunks
  the zoning and road changes reached (`cells_by_chunk_in`, through `zoning::cells_in_box`). Greens keep their faces
  by segment (`FaceBook`) and walk again the faces round the roads a frame touched, 16 roads at a time for at most
  `greens::WALK_MS` (1.5 ms) a frame; the roads a frame's zoning changes reach are found in one query over all its
  boxes (`LiveLayout::segs_in_any`). Buildings take the frame's chunks nearest the camera first, working out each
  chunk's fits as they go and stopping when the frame's share is spent (at most 12 chunks and 16 models not made yet a
  frame).
- The change log merges a note into one of the last few of its kind when both fit in 128 m, so an edit that clears a
  district (hundreds of lots) stays a few dozen boxes and readers do not fall more than the log's length behind.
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
- The other caches (signals, the overlays, water, the road tool, the route, highlights) are still keyed on
  `SimWorld::key(world.versions.{roads, grid, buildings})`, the pair `(generation, version)`; each is cheap after an
  edit (under 3 ms at 77,000 residents). `generation` changes when the world is replaced (new game, load), so a cache notices a reload even when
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
  and face normal). That is the whole look: one shared white material, colour in the vertices, so thousands of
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
  `building_ind`, below; the player's buildings in `building_svc`, its stations in `building_civic`). One model per `ModelKey { kind, form, cells,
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
- **Stations** (`building_civic`, from `building_svc::model`; rendered blocks under flat roofs like the town's other
  public buildings, lit windows at night, `Facility::spec().access` the drive, `door` the door the model records):
  - fire station (`FireStation`): the appliance hall to the road centred on the drive, two red sectional doors (a
    glazed row lit at night) between piers, the crew's door in the pier nearest the sim's door, a concrete apron with
    yellow keep-clear hatching before each bay, a white fascia with a red line and an invented emblem (a flame on a
    disc), a two-storey office and crew wing on the wider side, a hose tower over the back of the hall (louvres,
    slit windows, a siren on its cap), a fence round the yard behind; the hall in brick or render by seed. The main
    fire station (`FireHq`): four bays, a three-storey wing with a radio mast, a taller tower, a training yard with
    a drill tower of open floors and a ladder.
  - police station: three storeys in sand, grey-green or stone render over a stone ground storey and a dark plinth,
    the entrance under a canopy with a lit blue sign panel (an invented six-pointed star and a line, no words), a
    blue blade sign at the corner, a radio mast; the patrol cars' yard at the drive behind a wall and a steel sliding
    gate, carports at its back.
  - clinic: a two-storey practice in pastel render under a hipped tiled roof or a flat one, a canopy and a ramp at
    the door, the green cross lit on a panel by the door and on a blade sign, a lawn, a hedge, a lay-by at the drive.
  - hospital: a five-storey front block of ribbon windows with stair cores in an accent colour, two four-storey wings
    behind round a garden court, the glazed entrance hall under a canopy on columns with a white H on blue, the
    emergency annex at the drive (a white door, a lit red band, a canopy over the ambulance bay, hatching), a helipad
    on the roof (a deck on posts, the circle and H, lamps round its edge), a drop-off and trees before it.
- **The refuse service** (`building_waste`, from `building_svc::model`; municipal works in profiled metal and render,
  the service's green with the lorries' orange as accents, an invented emblem: a white leaf with an orange vein on a
  green disc in a white ring, no words; a palisade round each lot, open at the drive):
  - refuse depot (`WasteDepot`): the lorries' hall across the back of the lot (sectional doors between piers, keep-clear
    hatching before each on the asphalt yard, a green fascia with an orange line, a band of high windows, roof lights),
    a one-storey office on the door's side reaching forward of the hall (glass entrance under a canopy, the emblem), a
    green sign with the emblem at the gate, a fuel point and a row of new bins (not far);
  - landfill (`Landfill`): the cell inside an earth bund (grassed outside, the black liner inside), a gravel haul road
    from the gate with a ramp over the bund, a weighbridge, the gatehouse cabin beside it with a barrier, a lined
    leachate pond and a gas flare. The tipped refuse is drawn by `refuse` (below): a terraced mound
    (`building_waste::landfill_mound`, three terraces of 3 m stepping in), the finished terraces capped and grassed,
    the one being filled bare earth, a working face of fresh refuse with litter on top and the compactor (steel wheels
    with feet, a blade, an amber lamp) at work there, or on the liner while the cell is empty; gas wells on the
    capped terraces;
  - recycling yard (`RecyclingYard`): open roll-off containers by material along the back (paper blue, packaging
    yellow, scrap grey, wood brown, garden waste green, their loads heaped inside) below a raised walkway with a green
    railing, steps and signs; the office cabin at the door, bottle banks (white, green, brown glass) by the street,
    orange skips of rubble, a shelter of old appliances, a board with the materials' colours at the gate, hedges along
    the street;
  - waste incinerator (`Incinerator`): the tipping hall at the drive (two doors, hatching), the 24 m bunker behind it
    (a band of glass under its roof, the emblem large on its front), the 30 m boiler house (tall slit windows lit at
    night), the flue gas treatment and two silos, a 46 m chimney (`building_waste::CHIMNEY_H`, a steel band and
    platform, red lamps) with a smoke emitter, the duct into it, three storeys of offices at the door (ribbon windows,
    a glass entrance under a canopy on columns, a lit green sign panel), a lawn.
- **Schools** (`building_school`, from `building_svc::model`; a made-up country German in its bones, names from
  `names::school_name`: "GRUNDSCHULE AM TOR", "BRANDT-GYMNASIUM", "HOCHSCHULE LINDNER"; every lot used to its edges,
  roofs kept a metre in so their eaves stay on the lot; only the main entrance is recorded as a door):
  - primary school (`PrimarySchool`, 24 x 24 m): a school house of about 1900 across the front, 16 m by 9.5, in ochre,
    cream or sand render or red brick (`OLD_RENDERS`, `OLD_BRICKS`), on a 1.1 m stone plinth with cellar windows, two
    storeys of 3.9 m: tall six-pane windows in a regular grid in stone surrounds (keystones below, hoods above; real
    openings near, `building_facade::window`), string courses, quoins, a cornice; the centre bay standing forward at
    the door with steps, pilasters, the name cut in a stone panel over the door, three windows above, its own steep
    gable with a round window and the year (1884-1911) in it; a steep red tiled hipped roof with two chimneys and a
    ridge turret (a slate-hung lantern with a clock on each side, an open belfry with its bell, a green copper cap,
    a gilt finial). The street side: a low wall with iron railings, stone gate piers at the path and at the passage on
    the drive's side, the name on a blue enamel board at the gate, bicycles along the house in the passage, a plane
    tree in the side garden. Behind, the asphalt schoolyard inside a green mesh fence: a plane tree (mottled trunk,
    wide crown) with a ring of setts and benches, hopscotch (numbers near) and painted rings, a climbing frame with
    a slide, and the gym hall (Turnhalle) of the same brick or render in a back corner, tall windows with round
    lights over them, a gabled roof, a door under a small canopy;
  - secondary school (`SecondarySchool`, 32 x 32 m): a block of the 1960s-70s across the front (three or four
    storeys, render, ribbon windows over spandrel panels in the decade's orange, brown, olive or blue, a glazed
    entrance under a deep canopy on posts, the name on the parapet, a stair tower with a slit of glass), the forecourt
    on the drive's side with a bicycle shelter and a tree, hedges along the street, the board at the gate; behind,
    worked out with the drive on the left and mirrored: a small pitch of artificial turf (lines, centre circle, goal
    areas, two goals) and a two-lane sprint track beside it, the gym hall (render, a band of high windows, a coloured
    band under its flat roof), the old school house of 1900 (the primary school's, two storeys, its ridge turret)
    in the far corner, a plane tree with benches between the gym and the block, a mesh fence round it all;
  - college (`College`, 40 x 32 m): a campus. The main hall to the street, either neoclassical (sandstone render,
    a rusticated ground floor, pedimented windows, a portico of six columns on steps with the name cut in its
    entablature and a pediment over it, a low hipped roof) or of the 1960s (white render, ribbon windows, a glazed
    entrance hall of three storeys lit at night under a thin roof slab with the name on its edge); two three-storey
    wings back from its ends (hipped roofs on the classic one, flat on the other); the quad between them, a mown
    lawn with paths from its corners to a round bed, benches and four trees; the library closing it at the back (a
    brick block of two tall storeys, slit windows between piers); a forecourt with a paved approach, lawns and trees,
    a car park with marked bays at the drive, hedges, the name on a low stone slab at the gate, bicycles at a wing.
- **Vehicles** (`vehicle_gen`, `lorry_gen`, `service_gen`): the types of a Western European street. Cars lofted from a side profile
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
- **The services' vehicles** (`service_gen`, at their class's size, `VehicleClass::dims`; invented liveries, no
  emblems or words): the fire engine (red, a crew cab over the engine (`lorry_gen::cab_over`), lockers with
  aluminium roller shutters, white reflective bands, red and white blocks at the back, a ladder and a locker on the
  roof), the police patrol car (the estate at the patrol car's length, `vehicle_gen::POLICE_ESTATE`, white with a
  blue band, a pale blue line, a star on the doors near), the ambulance (a van's cab and a box body, white, a yellow
  band of red-orange blocks, a red line under the roof, rear doors with windows) and the refuse lorry (municipal
  orange, a compactor body and tailgate with the bin lift; real vehicles of `VehicleClass::RefuseLorry` on their rounds,
drawn on the road like any vehicle, standing at stops and tips by `refuse`). Blue lights
  (`Glow::Beacon`; the refuse lorry's amber, `Glow::AmberBeacon`): a light bar on the roof at every level of detail,
  lamps at the back corners, flashers in the grille near. They are coloured glass until the vehicle's `MeshTag` has
  `TAG_SIREN` (`Vehicle::siren`: on its way to a call; always for a vehicle at work), then flash two by two
  (`city.wesl`, `uv.y` the lamp's phase), by day as by night.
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
- Vehicles: near model up to 90 / 60 / 0 m by quality (8 m hysteresis), far beyond 340 m (back at 310 m).
  People: detailed up to 130 m (back at 120 m), simple beyond, nobody beyond 420 m. Yards: near (everything) and far
  (ground, boundaries, trees). Trees: two levels, switching at 600-650 m.
- Building, site and vehicle meshes are GPU-only (`MeshBuilder::build_gpu` + `mesh_util::add_gpu`): Bevy drops the
  CPU copy once uploaded and keeps the bounds. Read their triangles with `mesh_util::mesh_triangles`;
  `gpu_mesh_stats` totals them.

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
- Small `StandardMaterial`s serve marks only a handful of meshes use: guides, rings, zones, the smoke (light for
  stacks, dark for fires).
- `WorldMaterials::pools`: the street lamps' light pools, a `CityMaterial` of their own (additive, unlit, no fog):
  their vertices carry `Glow::Pool`, so the shader lights them by the night and leaves them dark in a brown-out.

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
| 14 `Beacon`, 16 `AmberBeacon` | a service vehicle's blue (amber) lights: coloured glass; flashing two by two while its `MeshTag` has `TAG_SIREN` (`uv.y` the lamp's phase) |
| 15 `Flame` | flames of a fire: always lit in their own colour, flickering in bands rising through them |
| 17 `Pool` | a street lamp's light pool (`WorldMaterials::pools`, additive): warm by the night, none in a brown-out |
| 33 `Setts` | granite setts: `uv.y` metres along, alpha metres across (squares: world `x`, `z`): small setts in segmental arcs, darker bands every 6 m, a band of larger dark setts where alpha is negative (a pedestrian street's gutter) |

Surfaces with coordinates (25-33) carry the second coordinate in the vertex colour's alpha
(`MeshBuilder::tri_surf`, `quad_surf_up`); the shader resets the alpha, so every city surface stays opaque. A mesh
drawn with a blending material must call `MeshBuilder::opaque` first (the road tool's ghost does). `Ground` (8) takes
a mode in `uv.y` too: `GROUND_OPEN` (meadow tufts, dry patches, wildflowers near the camera, farmland beyond the
map), `GROUND_MOWN` (lawns: mowing stripes), `GROUND_VERGE` (alpha 0 at the road .. 1: longer grass, a dirt line).

- Surfaces are tagged with `MeshBuilder::surface(kind, f)`; the far model keeps its `Body` tag, so only the detailed
  models carry patterns. Metal walls and roofs of industry are `Cladding`, brick works `Brick`.
- `MeshTag` (per instance, so no material changes): bit 0 of a vehicle's is the brake lights (`TAG_BRAKE`), bit 2 the
  blue lights (`TAG_SIREN`); a building's bit 1 is a brown-out (`TAG_DARK`), bit 20 fire damage (`TAG_SCORCHED`:
  soot over walls and roof, heavier higher up and in streaks, windows black and never lit); a person's holds colour
  indices (`person_gen::person_tag`) into the day buffer's lists; a route line's holds the cut as `f32` bits.
- The day buffer ends with the brown-out grid (`city_material::BrownoutGrid`, at `BROWNOUT_AT`: a value per 32 m
  cell of the map, four to a vec4), which `daynight` writes with the rest.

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
    chunk's one mesh: no sign or lamp is a draw call of its own.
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
- `overlay`, refuse map (`OverlayMode::Service(Service::Waste)`): the veil, roads in the service's colour where a
  depot's lorries reach them on a round (`services::segment_response` within `cover_s(Waste)`, the round's time),
  grey where none does; every building that puts refuse out a patch in the band of how long its refuse has waited
  (`waste::days_waiting`, `shared::waste_band`: green under a day, amber up to `WASTE_OVERDUE_DAYS`, red beyond, the
  ui legend's colours); depots and tips in the service's colour with a white edge, a landfill filled from the back by
  `waste::fill_share` in a darker shade. Redrawn on a road or building change, when `waste.version` moves (at most
  once a second) and every 4 s anyway (piles grow with time).
- `overlay`, education map (`OverlayMode::Service(Service::Education)`): the veil, every home a patch in its band
  of `shared::school_band` (the worse of its primary and secondary reach, `education::reach`: green with a free place
  within reach, amber within a catchment whose schools are full, red outside every catchment, grey with no school of
  the level in town; the ui legend's colours), roads within a school's reach (`services::segment_response` within
  `cover_s(Education)`, a primary school's catchment) in a light tint of the service's colour and grey beyond, every
  school's lot in the service's colour with a white edge (amber once full), and 24 m over it (`GAUGE_Y`, above the
  tallest school) a gauge: a ring on a dark rim that fills clockwise from the school's front by its places taken
  (`education::taken` / `places`: a deep violet, amber once full, the rest white), so it reads from far off and
  over the school's own walls and yards, which hide most of its lot. The bands come from a sweep over
  the homes (`overlay::SchoolSweep`, `EDU_SWEEP_MS` = 0.5 ms a frame while the map is shown, a pass at most once a
  second): a band asks every school for its reach, and on the European demo (1,538 homes) a pass costs 0.5-2 ms in
  all, on `organic` (907 homes) 0.3-0.5 ms, so a city of 18,000 would take several milliseconds in one frame. The
  map is redrawn when a pass changed a band, at a road or building change, and when a school's places taken change
  (at most once a second); a redraw (roads, homes, schools) takes 1-5 ms in the debug build on those towns, as the
  other services' maps do.
- `overlay`, fire, police and health maps (`OverlayMode::Service` of an emergency service): the veil, roads in pieces
  of about 12 m coloured by the best station's estimated response (`services::segment_response` at the two ends,
  blended along), in the bands of `shared::cover_band` the ui legend names: green within `services::cover_s`, amber
  up to `shared::COVER_NEAR` times it, red beyond, grey where no station reaches; the service's stations filled in
  its colour with a white edge. The police map adds crime (`services::crime_at`) as translucent red, the health map
  care (`services::care_at`, over the built-up land) as a soft green: a blended entity of 32 m quads whose corners
  carry the value as alpha, above the veil. Redrawn on a road or building change, when the calls change
  (`civic.version`, at most once a second) and every 4 s anyway.
- `cursor`: the placing tool's ghost (`ToolPreview::placing`): the lot filled and outlined (its front edge stronger),
  the model washed in the tool's colour, the trouble spot ringed.
- `parked`: a garage's cars stand on its decks (`parking::spot_height`).
- Brown-outs (`buildings::building_tags`): the models of a building that goes without power carry `MeshTag` bit 1
  (`TAG_DARK`); `city.wesl` keeps its windows, shop fronts, signs, lamps and far body dark. Refreshed at every
  sharing-out and every 20 frames (near models come and go). The same system tags fire-damaged and burning
  buildings `TAG_SCORCHED`. Street lamps, their light pools and lit signs go dark where at least half the buildings
  within a 32 m cell of them go without power (`buildings::brownout_grid` into `city_material::BrownoutGrid`,
  worked out at a sharing-out, at most every 2 s, walking the buildings only while some go short). The power
  stations' stacks smoke.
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
  zoned. Hiding it hides the chunk entities.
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
  so neighbours' greens join into the block's middle. Varied by seed and level; shared lot lines are drawn once.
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
  simulation's wind (`citysim_sim::fields::wind`, the wind that carries the air pollution); a waste incinerator's
  chimney smokes while there is refuse in its bunker (`waste.bunker`), day and night. Fires send up a column
  of dark smoke (a pool of its own, 8 fires of 20 puffs, at every quality), about 30 m, leaning downwind, thinner
  while the engines are at work.
- `emergency` (after `BuildingsSync`):
  - vehicles at work (`services::at_work`: off the road, not in `world.vehicles`) stand at the kerb where the sim
    puts them, their models from `vehicles::VehicleModels` (levels of detail as moving vehicles), lights flashing;
    the list is read again when `civic.version` moves;
  - fires: every open `IncidentKind::Fire` call whose building stands, looked up every 0.3 s into `Fires` (the
    roof's middle from the building's model bounds, the lot, the front, how hard it burns: less once the engines
    work); a fixed pool of flame entities (12 fires of 8) on the fires nearest the camera, along the roof and out of
    two front windows, flickering in size (`Glow::Flame` flickers their glow);
  - ruins (`civic.ruins`, gone from `world.buildings`): one mesh for all, redrawn when `civic.version` moves: on the
    lot's built part scorched ground, walls broken off at uneven heights with gaps, blackened at the breaks, rubble
    heaps, fallen beams, a chimney standing.
- `refuse` (after `BuildingsSync`):
  - refuse lorries standing off the road between legs (`waste::rounds` with `at`): collecting, at the kerb in the
    middle of the stop's street (as the fire engines stand, `lane_offset_m(0) + 1.2`), facing along it; unloading, on
    the tip's forecourt (backed up to an incinerator's tipping hall, on a landfill's weighbridge; none while it unloads
    out of town). The moving lorry's models and levels of detail (`VehicleModels`), amber beacons turning
    (`TAG_SIREN`). Read again when `waste.version` moves and four times a second (a lorry leaving a stop does not
    always move the version);
  - a landfill's mound: one mesh per landfill (`building_waste::landfill_mound`), a child of its building's entity
    with the model's transform, rebuilt when its fill moves a step of 2.5 %; the landfills are found again when the
    buildings change, their fills looked at when `waste.version` moves (at most once a second) and every 5 s;
  - bins and piles: at every grown building's front, on the footway just beyond the lot's edge (beyond a cycle track
    if the street before it has one: the zoning block the building's front cells are in gives the street), near one
    end of the front: two or three 240 l wheelie bins for a house, one to four 1100 l containers for flats, shops and
    works, anthracite bodies under lids in the German colours (residual anthracite, paper blue, organic brown,
    packaging yellow). Once refuse has waited more than `WASTE_OVERDUE_DAYS` bags pile up beside them in four stages
    to `WASTE_PILE_CAP_DAYS` (black, grey and yellow sacks, cardboard from the second, bags on the bins at the last).
    One mesh per 128 m chunk, drawn to about 300 m (`VisibilityRange`), no shadows. The buildings of the chunks the
    change log marks (`follow::DirtyChunks`, buildings and roads) are found again; a sweep looks at every chunk's piles
    when `waste.version` moves (at most every 2 s) and every 15 s, and re-meshes only a chunk whose stages changed,
    within 0.6 ms a frame (nearest the camera first after a new world; all at once while the scene loads).
- `fields`: the simulation's fields drawn, each as one textured quad over the map with a pixel per 16 m field cell
  (linear filtering): the air, noise and land value maps (`OverlayMode::field()`, coloured by `shared::field_scale`;
  land value fades out where no work is within reach), haze (three thin layers at 21-44 m whose opacity follows the
  live air: it drifts with the wind; off on Low and while a map is shown) and spoilt ground (a dull brown wash where
  the ground pollution is). Textures are rewritten `ROWS_PER_FRAME` rows a frame, a whole texture every second (the
  maps, haze) or four (the ground): a fixed cost per frame whatever the city, nothing re-meshed. The veil of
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
The tilt follows the zoom (low close up, more top-down far out). The focus is clamped to the map, and the farthest zoom
grows with the map's size (`camera::max_distance`); a world of another size (a new game, a load) moves the camera to
its highway. With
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

- The map's size is the world's (`World::map`): `scene::map_m` is the edge being drawn, set by
  `scene::follow_map_size` when a world of another size arrives (the ground, its boundary and the river are made
  again); the field maps' textures and quads (`fields::follow_map`), the countryside trees (keyed on the map) and the
  overlays follow it.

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
- The refuse bins' sweep (`refuse::SWEEP_MS`, 0.6 ms a frame) reads `waste::days_waiting` per building a chunk at a
  time and re-meshes only the chunks whose piles changed.
- The education map's sweep (`overlay::EDU_SWEEP_MS`, 0.5 ms a frame) bands the homes (`shared::school_band`) a slice
  at a time while the map is shown.
- A loaded world's buildings spawn `FILL_PER_FRAME` (160) a frame, nearest the camera first, without grow animations
  or sites (all at once took 30-60 ms). Near models: at most 12 a frame. A road edit refits only nearby buildings.

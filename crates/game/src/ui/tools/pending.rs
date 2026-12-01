//! What the active tool would do now (`Pending`): the road, zone area or bulldozer target under the pointer, from
//! the draft and the snapped point.

use super::*;

/// The lattice rectangle from `p0` to `p1` (whole cells of lattice `l`,
/// both corner cells included), as a quad in sim metres.
pub fn lattice_quad(world: &World, l: LatticeId, p0: [f32; 2], p1: [f32; 2]) -> [[f32; 2]; 4] {
    let lat = match world.zoning.lattice(l) {
        // A strip bends: the rectangle follows the cell the drag started on.
        Some(st) if st.is_strip() => {
            let (i, j) = st.cell_of(p0);
            let (u, _) = st.axes_at(i as f32 + 0.5);
            citysim_sim::Lattice::new(st.world_at(i as f32, j as f32), u)
        }
        Some(x) => x.clone(),
        None => citysim_sim::Lattice::world(),
    };
    let (a, b) = (lat.cell_of(p0), lat.cell_of(p1));
    let (i0, i1) = (a.0.min(b.0), a.0.max(b.0) + 1);
    let (j0, j1) = (a.1.min(b.1), a.1.max(b.1) + 1);
    [
        lat.world_at(i0 as f32, j0 as f32),
        lat.world_at(i1 as f32, j0 as f32),
        lat.world_at(i1 as f32, j1 as f32),
        lat.world_at(i0 as f32, j1 as f32),
    ]
}

/// A walk along the roads as one polyline (for the tool's preview).
pub(super) fn walk_polyline(world: &World, walk: &[zoning::RoadPiece]) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = Vec::new();
    for p in walk {
        let Some(seg) = world.roads.segments.get(p.segment) else {
            continue;
        };
        let (a, b) = (p.from_m.min(p.to_m), p.from_m.max(p.to_m));
        if b - a < 0.05 {
            continue;
        }
        let mut pts = seg.curve.sub(a, b).flatten(0.2);
        if !p.forward {
            pts.reverse();
        }
        if out.last().zip(pts.first()).is_some_and(|(x, y)| dist(*x, *y) < 0.01) {
            pts.remove(0);
        }
        out.extend(pts);
    }
    out
}

/// A quad shrunk towards its centre by `m` metres along each diagonal.
pub(super) fn shrink(q: [[f32; 2]; 4], m: f32) -> [[f32; 2]; 4] {
    let c = [
        (q[0][0] + q[1][0] + q[2][0] + q[3][0]) * 0.25,
        (q[0][1] + q[1][1] + q[2][1] + q[3][1]) * 0.25,
    ];
    q.map(|p| {
        let d = dist(p, c).max(1e-3);
        let k = (m / d).min(0.9);
        [p[0] + (c[0] - p[0]) * k, p[1] + (c[1] - p[1]) * k]
    })
}

/// The stretch of road under `p` (within `reach`), and the position of
/// `p` along it.
pub(super) fn stretch_at(world: &World, p: [f32; 2], reach: f32) -> Option<(Stretch, f32)> {
    let (s, _, _) = world.roads.nearest_segment(p, reach)?;
    let st = Stretch::of(world, s);
    let at = st.locate(world, p)?;
    Some((st, at))
}

/// The part of a stretch a click or drag means: the whole stretch for a
/// click, from the press to the cursor for a drag along it.
pub(super) fn stretch_part(world: &World, state: &ToolState, cursor: [f32; 2]) -> Option<(Stretch, f32, f32)> {
    let reach = state.radius.max(6.0);
    match state.press {
        Some(p) if p.moved => {
            let (st, s0) = stretch_at(world, p.at, reach)?;
            let s1 = st.locate(world, cursor)?;
            if (s1 - s0).abs() < balance::MIN_SEGMENT_M {
                let len = st.length();
                return Some((st, 0.0, len));
            }
            Some((st, s0, s1))
        }
        Some(p) => {
            let (st, _) = stretch_at(world, p.at, reach)?;
            let len = st.length();
            Some((st, 0.0, len))
        }
        None => {
            let (st, _) = stretch_at(world, cursor, reach)?;
            let len = st.length();
            Some((st, 0.0, len))
        }
    }
}

/// Paint brush along the pointer's path from `a` to `b`: every cell the
/// path crosses and every cell whose centre is within half a cell's
/// diagonal of it, so a stroke is one band of cells sharing their sides
/// (never a chain of cells touching at the corners, even drawn at 45
/// degrees across the grid), however far the pointer moved since the last
/// frame.
pub(super) fn brush_cells(world: &World, a: [f32; 2], b: [f32; 2]) -> Vec<CellRef> {
    const R: f32 = citysim_sim::CELL_SIZE * 0.5 * std::f32::consts::SQRT_2 + 0.15;
    // Candidates: centres within reach of the path.
    let reach = R + 0.5;
    let d = sub(b, a);
    let len = dist(a, b);
    let u = if len > 1e-3 { mul(d, 1.0 / len) } else { [1.0, 0.0] };
    let n = [-u[1], u[0]];
    let at = |s: f32, t: f32| add(add(a, mul(u, s)), mul(n, t));
    let q = [
        at(-reach, -reach),
        at(len + reach, -reach),
        at(len + reach, reach),
        at(-reach, reach),
    ];
    let mut out: Vec<CellRef> = zoning::cells_in_quad(world, &q)
        .into_iter()
        .filter(|&c| {
            let Some(ctr) = world.zoning.cell_center(c) else {
                return false;
            };
            let t = dot(sub(ctr, a), u).clamp(0.0, len);
            if dist(ctr, add(a, mul(u, t))) <= R {
                return true;
            }
            // The path crosses the cell (or ends in it).
            let Some(k) = world.zoning.cell_corners(c) else {
                return false;
            };
            zoning::in_quad(&k, a)
                || zoning::in_quad(&k, b)
                || (0..4).any(|e| citysim_sim::curve::segments_meet(a, b, k[e], k[(e + 1) % 4]).is_some())
        })
        .collect();
    out.extend(world.zoning.cell_at(b));
    out
}

pub(super) fn no_zone(zone: Option<Zone>, hint: &'static str) -> Pending {
    Pending::Zone {
        ops: Vec::new(),
        zone,
        area: None,
        stretch: Vec::new(),
        hint: Some(hint),
    }
}

pub(super) fn no_bulldoze(hint: &'static str) -> Pending {
    Pending::Bulldoze {
        ops: Vec::new(),
        area: None,
        stretch: Vec::new(),
        building: None,
        hint: Some(hint),
    }
}

/// What the tool would do now, from the tool state and the world.
pub fn pending(
    tool: ActiveTool,
    modes: ToolModes,
    kind: RoadChoice,
    opts: &ToolOptions,
    state: &ToolState,
    world: &World,
) -> Pending {
    let cursor = state.cursor.filter(|_| state.on_map || state.busy());
    match tool {
        ActiveTool::Inspect => Pending::None,
        ActiveTool::Line => line_pending(state, opts, world, false, false),
        ActiveTool::Track => line_pending(state, opts, world, false, true),
        ActiveTool::Place(facility) => {
            let Some(c) = cursor else { return Pending::None };
            match citysim_sim::services::snap(world, facility, c, opts.place_turn) {
                Some((cell, facing)) => Pending::Place {
                    ops: vec![Op::Cmd(Command::Place { facility, cell, facing })],
                    facility,
                    ghost: citysim_sim::services::layout(world, facility, cell, facing),
                    blocking: citysim_sim::services::in_the_way(world, facility, cell, facing),
                    hint: None,
                },
                None => Pending::Place {
                    ops: Vec::new(),
                    facility,
                    ghost: None,
                    blocking: Vec::new(),
                    hint: Some("Point at land beside a road"),
                },
            }
        }
        ActiveTool::Road => match modes.road {
            RoadMode::Straight | RoadMode::Curve | RoadMode::Continuous | RoadMode::Grid => {
                if state.draft.is_empty() {
                    return Pending::None;
                }
                let live = state.live.as_ref().map(|s| s.point).filter(|_| cursor.is_some());
                let k = road_kind(kind);
                let (curves, grid) = draft_roads(&state.draft, live, world);
                let ops = curves.iter().map(|&curve| plan::road_op(curve, k)).collect();
                Pending::Road {
                    ops,
                    curves,
                    kind: k,
                    grid,
                }
            }
            RoadMode::Upgrade => {
                let k = road_kind(kind);
                let Some(c) = cursor else { return Pending::None };
                let Some((st, s0, s1)) = stretch_part(world, state, c) else {
                    return Pending::Upgrade {
                        ops: Vec::new(),
                        kind: k,
                        stretch: Vec::new(),
                        hint: Some("Point at a road to change its type"),
                    };
                };
                let mut ops = Vec::new();
                let mut highway = false;
                for (s, a, b) in st.ranges(s0, s1) {
                    let seg = &world.roads.segments[s];
                    if seg.kind == RoadKind::Highway {
                        highway = true;
                    } else if seg.kind != k {
                        ops.push(Op::Kind(seg.curve.sub(a, b), k));
                    }
                }
                let hint = ops.is_empty().then_some(if highway {
                    "The highway can't be changed"
                } else if k == RoadKind::Avenue {
                    "Already an avenue"
                } else {
                    "Already a street"
                });
                Pending::Upgrade {
                    ops,
                    kind: k,
                    stretch: st.polyline(world),
                    hint,
                }
            }
            RoadMode::Junction => Pending::None,
        },
        ActiveTool::Zone(zone) => {
            let Some(c) = cursor else { return Pending::None };
            let cells_op = |cells: Vec<CellRef>| Op::Cmd(Command::ZoneCells { cells, zone });
            match modes.zone {
                ZoneMode::Paint => {
                    let cells = if state.press.is_some() {
                        state.stroke.clone()
                    } else {
                        world.zoning.cell_at(c).into_iter().collect()
                    };
                    if cells.is_empty() {
                        return no_zone(zone, "No zoning land here: zone beside a road");
                    }
                    Pending::Zone {
                        ops: vec![cells_op(cells)],
                        zone,
                        area: None,
                        stretch: Vec::new(),
                        hint: None,
                    }
                }
                ZoneMode::Frontage => {
                    let depth = opts.zone_depth.clamp(1, balance::BLOCK_DEPTH);
                    let anchor = state.press.map_or(c, |p| p.at);
                    // Pointing anywhere on the land beside a road picks it.
                    let reach = 4.0 + depth.min(4) as f32 * citysim_sim::CELL_SIZE + 2.0;
                    let Some((s, d, _)) = world.roads.nearest_segment(anchor, reach) else {
                        return no_zone(zone, "Point at the land beside a road");
                    };
                    let seg = &world.roads.segments[s];
                    let pose = seg.pose(d, 0.0);
                    let r = right_of(pose.dir);
                    let rel = [anchor[0] - pose.pos[0], anchor[1] - pose.pos[1]];
                    let side = if rel[0] * r[0] + rel[1] * r[1] >= 0.0 {
                        zoning::Side::Right
                    } else {
                        zoning::Side::Left
                    };
                    // A click: the road between its junctions. A drag: along
                    // the roads from the press to the pointer, through bends,
                    // pieces and junctions, keeping to the same side.
                    let dragged = state
                        .press
                        .filter(|p| p.moved && dist(p.at, c) >= citysim_sim::CELL_SIZE)
                        .and_then(|_| world.roads.nearest_segment(c, reach.max(24.0)))
                        .and_then(|(s1, d1, _)| zoning::road_walk(world, (s, d), (s1, d1), 4000.0));
                    let walk = dragged.unwrap_or_else(|| zoning::stretch_walk(world, s));
                    let side = match walk.iter().find(|p| p.segment == s) {
                        Some(p) if !p.forward => match side {
                            zoning::Side::Left => zoning::Side::Right,
                            zoning::Side::Right => zoning::Side::Left,
                        },
                        _ => side,
                    };
                    let cells = zoning::frontage_walk(world, &walk, side, depth);
                    let stretch = walk_polyline(world, &walk);
                    if cells.is_empty() {
                        return Pending::Zone {
                            ops: Vec::new(),
                            zone,
                            area: None,
                            stretch,
                            hint: Some(if zone.is_some() {
                                "No free land along this side of the road"
                            } else {
                                "Nothing zoned along this side of the road"
                            }),
                        };
                    }
                    Pending::Zone {
                        ops: vec![cells_op(cells)],
                        zone,
                        area: None,
                        stretch,
                        hint: None,
                    }
                }
                ZoneMode::Fill => {
                    let cells = state.fill.cells(world, state.generation, c);
                    if cells.is_empty() {
                        return no_zone(zone, "No zoning land here: point between roads");
                    }
                    Pending::Zone {
                        ops: vec![cells_op(cells)],
                        zone,
                        area: None,
                        stretch: Vec::new(),
                        hint: None,
                    }
                }
                ZoneMode::Marquee => {
                    let usable = |p: [f32; 2]| {
                        world
                            .zoning
                            .cell_at(p)
                            .filter(|&r| world.zoning.cell(r).is_some_and(|x| x.usable()))
                    };
                    let (l, p0) = match state.press {
                        Some(p) => (p.lattice, p.at),
                        None => match usable(c) {
                            Some(r) => (r.lattice, c),
                            // Not over zoning land: nothing to outline yet.
                            None => return no_zone(zone, "Drag over the land beside the roads"),
                        },
                    };
                    let quad = lattice_quad(world, l, p0, c);
                    Pending::Zone {
                        ops: vec![Op::Cmd(Command::ZoneArea {
                            quad: shrink(quad, 0.5),
                            zone,
                        })],
                        zone,
                        area: Some(quad),
                        stretch: Vec::new(),
                        hint: None,
                    }
                }
            }
        }
        ActiveTool::Bulldoze => {
            let Some(c) = cursor else { return Pending::None };
            match modes.bulldoze {
                BulldozeMode::Road => {
                    let reach = state.radius.max(6.0);
                    let on_road = world.roads.nearest_segment(c, reach * 0.8).is_some()
                        || state
                            .press
                            .is_some_and(|p| world.roads.nearest_segment(p.at, reach).is_some());
                    if !on_road && let Some(b) = zoning::building_at(world, c) {
                        let quad = shrink(world.buildings[b].corners(), 0.5);
                        return Pending::Bulldoze {
                            ops: vec![Op::Cmd(Command::BulldozeArea { quad })],
                            area: None,
                            stretch: Vec::new(),
                            building: Some(b),
                            hint: None,
                        };
                    }
                    let Some((st, s0, s1)) = stretch_part(world, state, c) else {
                        return no_bulldoze("Point at a road or a building to remove it");
                    };
                    let mut ops = Vec::new();
                    for (s, a, b) in st.ranges(s0, s1) {
                        let seg = &world.roads.segments[s];
                        if seg.kind != RoadKind::Highway {
                            ops.push(Op::Remove(seg.curve.sub(a, b)));
                        }
                    }
                    let hint = ops.is_empty().then_some("The highway can't be removed");
                    Pending::Bulldoze {
                        ops,
                        area: None,
                        stretch: st.polyline(world),
                        building: None,
                        hint,
                    }
                }
                BulldozeMode::Area => {
                    let Some(p) = state.press else {
                        return no_bulldoze("Drag over roads and buildings to remove them");
                    };
                    let quad = lattice_quad(world, p.lattice, p.at, c);
                    Pending::Bulldoze {
                        ops: vec![Op::Cmd(Command::BulldozeArea {
                            quad: shrink(quad, 0.3),
                        })],
                        area: Some(quad),
                        stretch: Vec::new(),
                        building: None,
                        hint: None,
                    }
                }
            }
        }
    }
}

/// What the road tools do with a placed point.
pub(super) fn place_point(state: &mut ToolState, sim: &SimWorld, p: Snapped) -> Placed {
    let w = &sim.world;
    let first = state.draft.is_empty();
    let placed = state.draft.place(p.point);
    if first && placed == Placed::Point && state.draft.shape == Shape::Continuous {
        // A continuous road started at a dead end carries on out of it.
        state.draft.start_dir = p.on.and_then(|on| match on {
            OnNet::Node(_) => fsnap::direction_at(w, on, None),
            OnNet::Road { .. } => None,
        });
    }
    if placed == Placed::Grid {
        finish(state, sim, false);
    }
    placed
}

/// The roads a draft would build (and its grid), the grid moved onto an
/// existing node it nearly touches.
pub(super) fn draft_roads(draft: &Draft, live: Option<[f32; 2]>, world: &World) -> (Vec<Curve>, Option<GridFrame>) {
    if draft.shape != Shape::Grid {
        return (draft.curves(live), None);
    }
    let grid = draft.grid(live).map(|g| align_grid(world, g));
    let mut curves = draft.pieces.clone();
    curves.extend(grid.iter().flat_map(|g| g.streets()));
    (curves, grid)
}

/// A grid whose crossings or ends come within a few centimetres of an
/// existing junction or road end (a corner snapped onto a road a hair off
/// the cell centre) is moved onto it, so every street meets that node
/// exactly; a near miss would be a crossing too close to a road's end.
pub fn align_grid(world: &World, g: GridFrame) -> GridFrame {
    const REACH: f32 = 1.0;
    let mut best: Option<(f32, [f32; 2])> = None;
    for i in 0..=g.nu {
        for j in 0..=g.nv {
            let p = [
                g.a[0] + g.u[0] * i as f32 * g.block_m + g.v[0] * j as f32 * g.block_m,
                g.a[1] + g.u[1] * i as f32 * g.block_m + g.v[1] * j as f32 * g.block_m,
            ];
            for (_, n) in world.roads.nodes.iter() {
                let d = dist(n.pos, p);
                if d < REACH && best.is_none_or(|b| d < b.0) {
                    best = Some((d, [n.pos[0] - p[0], n.pos[1] - p[1]]));
                }
            }
        }
    }
    match best {
        Some((d, shift)) if d > 1e-4 => GridFrame {
            a: [g.a[0] + shift[0], g.a[1] + shift[1]],
            ..g
        },
        _ => g,
    }
}

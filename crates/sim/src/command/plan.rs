//! Validating a command without changing anything: the plan of what it would do, its cost and preview (the same
//! plan `apply` then executes, so a preview is Ok exactly when `apply` is).

use super::*;

/// A validated command, ready to execute.
pub(crate) enum Plan {
    Road {
        plan: RoadPlan,
        /// World cells for `Preview::cells`.
        cells: Vec<Cell>,
    },
    Kind {
        part: Part,
        kind: RoadKind,
        cost: i64,
        up_m: f32,
        down_m: f32,
        old: RoadKind,
        curve: Curve,
        /// Buildings in the wider reserve, taken down first, and what
        /// that costs (part of `cost`).
        clears: Vec<BuildingId>,
        clear_cost: i64,
    },
    Remove {
        parts: Vec<Part>,
        removed: Vec<Curve>,
        buildings: Vec<BuildingId>,
        cells: Vec<Cell>,
        cost: i64,
    },
    Zone {
        cells: Vec<CellRef>,
        zone: Option<Zone>,
    },
    Tax(f32),
    Junction {
        cell: Cell,
        change: JunctionChange,
    },
    Restore {
        rec: Box<crate::restore::BuildingRecord>,
        footprint: crate::Footprint,
    },
    Roundabout {
        change: RoundaboutChange,
        buildings: Vec<BuildingId>,
        zone_cells: Vec<CellRef>,
        cost: i64,
    },
    Refund {
        tick: u64,
        amount: i64,
    },
    Undo {
        rec: Box<crate::undo::EditRecord>,
        plan: crate::undo::UndoPlan,
    },
    Place(crate::services::Plot),
    Funding {
        building: BuildingId,
        percent: u8,
    },
    Transit(crate::transit::TransitPlan),
}

pub(super) fn cells_m(m: f32) -> u32 {
    (m / crate::CELL_SIZE).round() as u32
}

impl Plan {
    pub(crate) fn preview(&self, world: &World) -> Preview {
        match self {
            Plan::Road { plan, cells } => Preview {
                cost: plan.cost,
                cells: cells.clone(),
                new_pieces: cells_m(plan.new_m),
                upgraded: cells_m(plan.upgraded_m),
                downgraded: cells_m(plan.downgraded_m),
                pieces: plan.preview_pieces(),
                nodes: plan.preview_nodes(),
                length_m: plan.new_m,
                buildings: plan.clears.clone(),
                demolition_cost: plan.clear_cost,
                road_cost: plan.cost - plan.clear_cost,
                shortened: plan.shortens.clone(),
                ..Preview::default()
            },
            Plan::Kind {
                cost,
                up_m,
                down_m,
                kind,
                old,
                curve,
                clears,
                clear_cost,
                ..
            } => Preview {
                cost: *cost,
                buildings: clears.clone(),
                demolition_cost: *clear_cost,
                road_cost: cost - clear_cost,
                upgraded: cells_m(*up_m),
                downgraded: cells_m(*down_m),
                pieces: if old == kind {
                    Vec::new()
                } else {
                    vec![PlannedPiece {
                        curve: *curve,
                        kind: *kind,
                        change: if kind.cost_per_cell() >= old.cost_per_cell() {
                            PieceChange::Upgrade
                        } else {
                            PieceChange::Downgrade
                        },
                    }]
                },
                ..Preview::default()
            },
            Plan::Remove {
                removed,
                buildings,
                cells,
                cost,
                ..
            } => Preview {
                cost: *cost,
                cells: cells.clone(),
                removed: removed.clone(),
                buildings: buildings.clone(),
                ..Preview::default()
            },
            Plan::Zone { cells, .. } => {
                let mut world_cells: Vec<Cell> = cells
                    .iter()
                    .filter_map(|&c| world.zoning.cell_center(c))
                    .map(Cell::from_pos)
                    .collect();
                world_cells.sort_by_key(|c| (c.y, c.x));
                world_cells.dedup();
                Preview {
                    cost: 0,
                    cells: world_cells,
                    zone_cells: cells.clone(),
                    ..Preview::default()
                }
            }
            Plan::Tax(_) => Preview::default(),
            Plan::Junction { cell, change } => Preview {
                cells: vec![*cell],
                junction: Some(*change),
                ..Preview::default()
            },
            Plan::Roundabout {
                change,
                buildings,
                zone_cells,
                cost,
            } => Preview {
                cost: *cost,
                roundabout: Some(*change),
                road_cost: change.after.map_or(0, |s| s.cost()),
                demolition_cost: build::demolition_price(world, buildings),
                buildings: buildings.clone(),
                zone_cells: zone_cells.clone(),
                ..Preview::default()
            },
            Plan::Restore { rec, footprint } => {
                let mut cells: Vec<Cell> = footprint
                    .cells()
                    .filter_map(|c| world.zoning.cell_center(c))
                    .map(Cell::from_pos)
                    .collect();
                cells.sort();
                cells.dedup();
                Preview {
                    cost: -crate::restore::refund(rec),
                    cells,
                    ..Preview::default()
                }
            }
            Plan::Refund { amount, .. } => Preview {
                cost: -amount,
                ..Preview::default()
            },
            Plan::Undo { rec, plan } => Preview {
                cost: -rec.cost(),
                buildings: plan.doomed.clone(),
                ..Preview::default()
            },
            Plan::Place(p) => {
                let mut cells: Vec<Cell> = p
                    .cells
                    .iter()
                    .filter_map(|&c| world.zoning.cell_center(c))
                    .map(Cell::from_pos)
                    .collect();
                cells.sort();
                cells.dedup();
                Preview {
                    cost: p.facility.spec().price,
                    cells,
                    zone_cells: p.cells.clone(),
                    placed: Some(p.footprint),
                    ..Preview::default()
                }
            }
            Plan::Funding { .. } => Preview::default(),
            Plan::Transit(t) => Preview {
                cost: t.cost(),
                line: crate::transit::line_preview(world, t),
                ..Preview::default()
            },
        }
    }
}

pub(crate) fn afford(world: &World, cost: i64) -> Result<(), CommandError> {
    if cost > 0 && cost > world.economy.money {
        Err(CommandError::InsufficientFunds {
            cost,
            money: world.economy.money,
        })
    } else {
        Ok(())
    }
}

pub(super) fn quad_of_rect(r: CellRect) -> [[f32; 2]; 4] {
    let (x0, y0) = (r.min.x as f32 * crate::CELL_SIZE, r.min.y as f32 * crate::CELL_SIZE);
    let (x1, y1) = (
        (r.max.x + 1) as f32 * crate::CELL_SIZE,
        (r.max.y + 1) as f32 * crate::CELL_SIZE,
    );
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// Do two convex quads overlap by more than touching (`a` is shrunk by a
/// few centimetres first)?
pub(super) fn quads_overlap(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> bool {
    let c = [
        (a[0][0] + a[1][0] + a[2][0] + a[3][0]) * 0.25,
        (a[0][1] + a[1][1] + a[2][1] + a[3][1]) * 0.25,
    ];
    let a: [[f32; 2]; 4] = a.map(|p| {
        let d = geom::sub(c, p);
        let l = geom::dot(d, d).sqrt().max(1e-6);
        [p[0] + d[0] / l * 0.05, p[1] + d[1] / l * 0.05]
    });
    // Separating axis test over both quads' edge normals.
    for poly in [&a, b] {
        for k in 0..4 {
            let e = geom::sub(poly[(k + 1) % 4], poly[k]);
            let n = [-e[1], e[0]];
            let proj = |q: &[[f32; 2]; 4]| {
                q.iter()
                    .map(|p| geom::dot(*p, n))
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)))
            };
            let (alo, ahi) = proj(&a);
            let (blo, bhi) = proj(b);
            if ahi < blo || bhi < alo {
                return false;
            }
        }
    }
    true
}

pub(crate) fn plan(world: &World, cmd: &Command) -> Result<Plan, CommandError> {
    match cmd {
        &Command::BuildRoad { from, to, kind } => plan_cell_road(world, from, to, kind, false),
        &Command::BuildCurve { curve, kind } => plan_curve(world, curve, kind, false),
        &Command::SetRoadKind {
            segment,
            from_m,
            to_m,
            kind,
        } => plan_kind(world, segment, from_m, to_m, kind, false),
        &Command::RemoveRoad { segment, from_m, to_m } => {
            let p = build::part(&world.roads, segment, from_m, to_m).ok_or(CommandError::NoSuchRoad)?;
            let seg = &world.roads.segments[segment];
            if world.roads.is_stub(segment) {
                return Err(CommandError::InvalidRoadKind(RoadKind::Highway));
            }
            let curve = seg.curve.sub(p.lo, p.hi);
            Ok(Plan::Remove {
                cost: (cells_m(p.hi - p.lo).max(1) as i64) * balance::BULLDOZE_COST_PER_CELL,
                parts: vec![p],
                removed: vec![curve],
                buildings: Vec::new(),
                cells: Vec::new(),
            })
        }
        Command::RemoveRoads { parts } => {
            let mut ps = Vec::with_capacity(parts.len());
            let mut removed = Vec::with_capacity(parts.len());
            let mut cost = 0;
            for (k, &(segment, from_m, to_m)) in parts.iter().enumerate() {
                if parts[..k].iter().any(|p| p.0 == segment) {
                    return Err(CommandError::NoSuchRoad);
                }
                let p = build::part(&world.roads, segment, from_m, to_m).ok_or(CommandError::NoSuchRoad)?;
                let seg = &world.roads.segments[segment];
                if world.roads.is_stub(segment) {
                    return Err(CommandError::InvalidRoadKind(RoadKind::Highway));
                }
                removed.push(seg.curve.sub(p.lo, p.hi));
                cost += (cells_m(p.hi - p.lo).max(1) as i64) * balance::BULLDOZE_COST_PER_CELL;
                ps.push(p);
            }
            if ps.is_empty() {
                return Err(CommandError::NoSuchRoad);
            }
            Ok(Plan::Remove {
                cost,
                parts: ps,
                removed,
                buildings: Vec::new(),
                cells: Vec::new(),
            })
        }
        Command::BulldozeArea { quad } => {
            on_map(world, quad)?;
            plan_area(world, quad, None)
        }
        &Command::Bulldoze { min, max } => {
            let rect = CellRect::from_corners(min, max)
                .clamp_to(world.map)
                .ok_or(CommandError::OutOfBounds)?;
            plan_area(world, &quad_of_rect(rect), Some(rect))
        }
        &Command::SetZone { min, max, zone } => {
            let rect = CellRect::from_corners(min, max)
                .clamp_to(world.map)
                .ok_or(CommandError::OutOfBounds)?;
            Ok(zone_list(
                world,
                crate::zoning::cells_in_quad(world, &quad_of_rect(rect)),
                zone,
            ))
        }
        Command::ZoneArea { quad, zone } => {
            on_map(world, quad)?;
            Ok(zone_list(world, crate::zoning::cells_in_quad(world, quad), *zone))
        }
        Command::ZoneCells { cells, zone } => Ok(zone_list(world, cells.clone(), *zone)),
        &Command::SetTaxRate(r) => {
            if r.is_finite() && (0.0..=balance::MAX_TAX_RATE).contains(&r) {
                Ok(Plan::Tax(r))
            } else {
                Err(CommandError::InvalidTaxRate(r))
            }
        }
        &Command::SetJunctionControl { cell, control } => {
            if !cell.in_map(world.map) {
                return Err(CommandError::OutOfBounds);
            }
            let node = crate::junction::junction_at(world, cell).ok_or(CommandError::NotAJunction(cell))?;
            plan_junction(world, node, cell, control)
        }
        &Command::SetNodeControl { node, control } => {
            let n = world.roads.nodes.get(node).ok_or(CommandError::NotANode)?;
            if n.segments.len() < 3 {
                return Err(CommandError::NotANode);
            }
            plan_junction(world, node, Cell::from_pos(n.pos), control)
        }
        &Command::SetRoundabout { node, size } => plan_roundabout(world, node, size),
        Command::RestoreBuilding(rec) => {
            let footprint = crate::restore::plan(world, rec).map_err(CommandError::CannotRestore)?;
            Ok(Plan::Restore {
                rec: rec.clone(),
                footprint,
            })
        }
        Command::Clearing(inner) => match **inner {
            Command::BuildRoad { from, to, kind } => plan_cell_road(world, from, to, kind, true),
            Command::BuildCurve { curve, kind } => plan_curve(world, curve, kind, true),
            Command::SetRoadKind {
                segment,
                from_m,
                to_m,
                kind,
            } => plan_kind(world, segment, from_m, to_m, kind, true),
            _ => Err(CommandError::NotARoadCommand),
        },
        Command::Undo(rec) => {
            let plan = crate::undo::plan(world, rec).map_err(CommandError::CannotUndo)?;
            Ok(Plan::Undo { rec: rec.clone(), plan })
        }
        &Command::Refund { tick, amount } => {
            if !world.economy.receipts.holds(tick, amount) {
                return Err(CommandError::NoSuchReceipt);
            }
            Ok(Plan::Refund { tick, amount })
        }
        &Command::Place { facility, cell, facing } => {
            crate::services::plan_place(world, facility, cell, facing).map(Plan::Place)
        }
        &Command::SetFunding { building, percent } => {
            if world.buildings.get(building).is_none_or(|b| b.placed.is_none()) {
                return Err(CommandError::CannotPlace(crate::services::PlaceProblem::NotPlaced));
            }
            if !(crate::services::FUNDING_MIN..=crate::services::FUNDING_MAX).contains(&percent) {
                return Err(CommandError::CannotPlace(crate::services::PlaceProblem::BadFunding));
            }
            Ok(Plan::Funding { building, percent })
        }
        Command::Transit(t) => {
            let p = crate::transit::plan(world, t).map_err(CommandError::Transit)?;
            afford(world, p.cost())?;
            Ok(Plan::Transit(p))
        }
    }
}

/// An area a tool drew: finite, and no further off the map than a map's
/// width (refused with `OffMap` at the first point that is not).
pub(super) fn on_map(world: &World, quad: &[[f32; 2]; 4]) -> Result<(), CommandError> {
    let m = world.map.size_m();
    let ok = |x: f32| x.is_finite() && (-m..=2.0 * m).contains(&x);
    match quad.iter().find(|p| !ok(p[0]) || !ok(p[1])) {
        Some(p) => Err(CommandError::OffMap {
            at: if p[0].is_finite() && p[1].is_finite() {
                *p
            } else {
                [0.0, 0.0]
            },
        }),
        None => Ok(()),
    }
}

/// A road along a curve (`clear`: through the buildings that give way).
pub(super) fn plan_curve(world: &World, curve: Curve, kind: RoadKind, clear: bool) -> Result<Plan, CommandError> {
    let plan = build::plan_road(world, curve, kind, clear)?;
    afford(world, plan.cost)?;
    let mut cells: Vec<Cell> = Vec::new();
    for p in curve.flatten(0.1).windows(2) {
        let n = (geom::dist(p[0], p[1]) / 2.0).ceil().max(1.0) as usize;
        for k in 0..=n {
            let q = [
                p[0][0] + (p[1][0] - p[0][0]) * k as f32 / n as f32,
                p[0][1] + (p[1][1] - p[0][1]) * k as f32 / n as f32,
            ];
            let c = Cell::from_pos(q);
            if c.in_map(world.map) && cells.last() != Some(&c) && !cells.contains(&c) {
                cells.push(c);
            }
        }
    }
    Ok(Plan::Road { plan, cells })
}

/// A change of kind along part of a segment (`clear`: through the
/// buildings that give way, should the new kind need a wider reserve).
pub(super) fn plan_kind(
    world: &World,
    segment: SegmentId,
    from_m: f32,
    to_m: f32,
    kind: RoadKind,
    clear: bool,
) -> Result<Plan, CommandError> {
    if !RoadKind::BUILDABLE.contains(&kind) {
        return Err(CommandError::InvalidRoadKind(kind));
    }
    let p = build::part(&world.roads, segment, from_m, to_m).ok_or(CommandError::NoSuchRoad)?;
    let seg = &world.roads.segments[segment];
    if seg.kind == RoadKind::Highway {
        return Err(CommandError::InvalidRoadKind(RoadKind::Highway));
    }
    let curve = seg.curve.sub(p.lo, p.hi);
    let mut clears = Vec::new();
    let wanted = world.roads.new_reserve(kind);
    if wanted.wider_than(seg.reserve()) {
        build::clear_way(world, &curve, wanted, clear, &mut clears)?;
    }
    let clear_cost = build::demolition_cost(world, &clears);
    let l = p.hi - p.lo;
    let diff = kind.cost_per_cell() - seg.kind.cost_per_cell();
    let cost = if diff > 0 { build::price(l, diff) } else { 0 } + clear_cost;
    afford(world, cost)?;
    Ok(Plan::Kind {
        part: p,
        kind,
        cost,
        up_m: if diff > 0 { l } else { 0.0 },
        down_m: if diff < 0 { l } else { 0.0 },
        old: seg.kind,
        curve,
        clears,
        clear_cost,
    })
}

/// The cell shorthand: a straight road between two cell centres.
pub(super) fn plan_cell_road(
    world: &World,
    from: Cell,
    to: Cell,
    kind: RoadKind,
    clear: bool,
) -> Result<Plan, CommandError> {
    if !RoadKind::BUILDABLE.contains(&kind) {
        return Err(CommandError::InvalidRoadKind(kind));
    }
    if !from.in_map(world.map) || !to.in_map(world.map) {
        return Err(CommandError::OutOfBounds);
    }
    if from == to {
        return Err(CommandError::ZeroLength);
    }
    let cells = from.straight_line_to(to).ok_or(CommandError::NotStraight)?;
    let plan = match build::plan_road(world, Curve::straight(from.center(), to.center()), kind, clear) {
        Ok(p) => p,
        Err(CommandError::BuildingInTheWay { at, building }) => {
            // The first cell of the line the building stands on.
            let corners = world.buildings[building].corners();
            let c = cells
                .iter()
                .copied()
                .find(|c| crate::zoning::in_quad(&corners, c.center()))
                .unwrap_or(Cell::from_pos(at));
            return Err(CommandError::BlockedByBuilding(c));
        }
        Err(e) => return Err(e),
    };
    afford(world, plan.cost)?;
    Ok(Plan::Road { plan, cells })
}

/// Remove the road parts inside a quad (each widened by `extend` metres)
/// and the buildings overlapping it. `rect`: the cell shorthand, whose
/// cost counts the cells cleared.
pub(super) fn plan_area(world: &World, quad: &[[f32; 2]; 4], rect: Option<CellRect>) -> Result<Plan, CommandError> {
    let lo = quad
        .iter()
        .fold([f32::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = quad
        .iter()
        .fold([f32::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let mut parts = Vec::new();
    let mut removed = Vec::new();
    for (s, seg) in world.roads.segments.iter() {
        if world.roads.is_stub(s) {
            continue;
        }
        let (a, b) = seg.curve.bounds();
        if a[0] > hi[0] || b[0] < lo[0] || a[1] > hi[1] || b[1] < lo[1] {
            continue;
        }
        parts.extend(build::parts_in_quad(&world.roads, s, quad, rect.is_some()));
    }
    let parts = build::merge_parts(&world.roads, parts);
    for p in &parts {
        removed.push(world.roads.segments[p.segment].curve.sub(p.lo, p.hi));
    }
    let mut buildings = Vec::new();
    let mut bcells: Vec<Cell> = Vec::new();
    let mut building_cells = 0u32;
    // Buildings whose corners' box touches the quad's, in id order.
    let mut slots = Vec::new();
    crate::spatial::buildings_near(world, lo, hi, &mut slots);
    for id in slots.into_iter().filter_map(|k| world.buildings.key_at(k as usize)) {
        let b = &world.buildings[id];
        // Its lot as drawn (on a strip, the lot's own quadrilateral: a
        // squeezed grid's lots are narrower than whole cells).
        let lot = world.zoning.lot_quad(&b.footprint).unwrap_or_else(|| b.corners());
        if quads_overlap(&lot, quad) {
            buildings.push(id);
            building_cells += b.footprint.area();
            if b.footprint.lattice == crate::zoning::LatticeId::WORLD {
                bcells.extend(b.footprint.rect().cells());
            } else {
                bcells.push(Cell::from_pos(b.center()));
            }
        }
    }
    // Never refused for money: a player in debt must be able to demolish
    // roads to cut their upkeep. The small cost may push money negative.
    let (cells, cost) = match rect {
        Some(r) => {
            let mut cells: std::collections::BTreeSet<Cell> = bcells.into_iter().collect();
            // Cells of the rectangle whose centre a removed part passes.
            for cv in &removed {
                let l = cv.length();
                let n = (l / 0.5).ceil().max(1.0) as usize;
                let mut last: Option<Cell> = None;
                for k in 0..=n {
                    let c = Cell::from_pos(cv.pose_at(l * k as f32 / n as f32, 0.0).pos);
                    if last == Some(c) {
                        continue;
                    }
                    last = Some(c);
                    if r.contains(c) && cv.nearest(c.center()).1 < 0.02 {
                        cells.insert(c);
                    }
                }
            }
            let cells: Vec<Cell> = cells.into_iter().collect();
            let cost = cells.len() as i64 * balance::BULLDOZE_COST_PER_CELL;
            (cells, cost)
        }
        None => {
            let m: f32 = removed.iter().map(|c| c.length()).sum();
            let mut cells = bcells;
            cells.sort();
            cells.dedup();
            (
                cells,
                (cells_m(m) + building_cells) as i64 * balance::BULLDOZE_COST_PER_CELL,
            )
        }
    };
    Ok(Plan::Remove {
        parts,
        removed,
        buildings,
        cells,
        cost,
    })
}

/// A roundabout of `size` at `node` (or none).
pub(super) fn plan_roundabout(
    world: &World,
    node: NodeId,
    size: Option<crate::roundabout::RoundaboutSize>,
) -> Result<Plan, CommandError> {
    use crate::roundabout::RingProblem;
    let deg = world
        .roads
        .nodes
        .get(node)
        .ok_or(CommandError::NotANode)?
        .segments
        .len();
    let before = world.traffic.junction_states.get(node).and_then(|j| j.ring);
    if before == size {
        return Err(CommandError::Roundabout(if size.is_none() {
            RingProblem::NotARoundabout
        } else {
            RingProblem::AlreadyThatSize
        }));
    }
    let change = RoundaboutChange {
        node,
        before,
        after: size,
    };
    let Some(size) = size else {
        return Ok(Plan::Roundabout {
            change,
            buildings: Vec::new(),
            zone_cells: Vec::new(),
            cost: 0,
        });
    };
    if deg < 2 {
        return Err(CommandError::Roundabout(RingProblem::TooFewArms));
    }
    crate::roundabout::fit(&world.roads, &world.traffic.junction_states, node, size)
        .map_err(CommandError::Roundabout)?;
    let (zone_cells, buildings) = crate::roundabout::land_taken(world, node, size);
    // The rule roads use: buildings that give way to roads are taken down,
    // any other refuses the ring.
    if let Some(&building) = buildings.iter().find(|&&b| !world.buildings[b].gives_way_to_roads()) {
        return Err(CommandError::BuildingInTheWay {
            at: world.buildings[building].center(),
            building,
        });
    }
    let cost = size.cost() + build::demolition_price(world, &buildings);
    afford(world, cost)?;
    Ok(Plan::Roundabout {
        change,
        buildings,
        zone_cells,
        cost,
    })
}

pub(super) fn plan_junction(
    world: &World,
    node: NodeId,
    cell: Cell,
    setting: JunctionSetting,
) -> Result<Plan, CommandError> {
    let fresh;
    let state = match world.traffic.junction_states.get(node) {
        Some(j) if j.arms.len() == world.roads.nodes[node].segments.len() => j,
        old => {
            fresh = crate::junction::build_state(&world.roads, &world.traffic.junction_states, node, old);
            &fresh
        }
    };
    Ok(Plan::Junction {
        cell,
        change: JunctionChange {
            node,
            setting_before: state.setting,
            setting_after: setting,
            control_before: state.control,
            control_after: crate::junction::control_under(state, setting),
        },
    })
}

/// The eligible cells of a list: zoning needs a usable cell without a
/// building, unzoning any cell with a zone and without a building.
pub(super) fn zone_list(world: &World, cells: Vec<CellRef>, zone: Option<Zone>) -> Plan {
    let mut cells: Vec<CellRef> = cells
        .into_iter()
        .filter(|&c| {
            world
                .zoning
                .cell(c)
                .is_some_and(|x| x.building.is_none() && x.zone != zone && (zone.is_none() || x.usable()))
        })
        .collect();
    cells.sort();
    cells.dedup();
    Plan::Zone { cells, zone }
}

/// Is a road's reserve (half a cell either side of any centre line) over
/// the centre of world cell `c`?
pub(crate) fn road_over(roads: &RoadNetwork, near: &[SegmentId], c: Cell) -> bool {
    let p = c.center();
    near.iter().any(|&s| {
        roads.segments.get(s).is_some_and(|seg| {
            let (a, b) = seg.curve.bounds();
            let res = seg.reserve();
            let r = res.max();
            p[0] >= a[0] - r && p[0] <= b[0] + r && p[1] >= a[1] - r && p[1] <= b[1] + r && {
                // Signed: the reserve may be wider on one side.
                let (d, dist, q) = seg.nearest(p);
                let side = geom::cross(seg.curve.pose_at(d, 0.0).dir, geom::sub(p, q)) > 0.0;
                dist < res.side(side) - 0.01
            }
        })
    })
}

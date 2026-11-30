//! Plans: what a tool would do, as a list of operations checked in order on
//! a scratch copy of the world, and undo records. A plan is sent only when
//! every operation is accepted, so a road is never built in part.
//!
//! Operations on parts of existing roads name the part by its centre line
//! ([`Op::Remove`], [`Op::Kind`]) and are resolved to the segment there when
//! their turn comes: an earlier operation of the same plan may have split
//! or merged segments. Resolving on the scratch copy and on the real world
//! gives the same commands (the scratch copy has the same road graph).

use citysim_sim::command::{NodeChange, PieceChange};
use citysim_sim::{
    BuildingId, BuildingRecord, CellRef, Command, CommandError, Curve, EditRecord, Preview, RoadKind, World,
};

use super::fsnap::dist;

/// The parts of `world` that commands read and change
/// ([`World::command_scratch`]): previews on it equal previews on `world`.
pub fn scratch(world: &World) -> World {
    world.command_scratch()
}

/// One step of a plan.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Cmd(Command),
    /// Remove the part of a road along this centre line.
    Remove(Curve),
    /// Change the part of a road along this centre line to a kind.
    Kind(Curve, RoadKind),
}

/// The tools' new road: a road along `curve` that takes down the grown
/// buildings in its way (`Command::Clearing`), as the bulldozer would.
pub fn road_op(curve: Curve, kind: RoadKind) -> Op {
    Op::Cmd(Command::Clearing(Box::new(Command::BuildCurve { curve, kind })))
}

/// The curve of a road-building operation (clearing its way or not).
pub fn road_curve(op: &Op) -> Option<Curve> {
    match op {
        Op::Cmd(Command::BuildCurve { curve, .. }) => Some(*curve),
        Op::Cmd(Command::Clearing(c)) => match &**c {
            Command::BuildCurve { curve, .. } => Some(*curve),
            _ => None,
        },
        _ => None,
    }
}

/// The segment carrying the centre line `c` and the range of it, metres
/// from its `a` node.
fn part_of(w: &World, c: &Curve) -> Option<(citysim_sim::SegmentId, f32, f32)> {
    let mid = c.point_at(c.length() * 0.5, 0.0);
    let (s, _, _) = w.roads.nearest_segment(mid, 0.6)?;
    let seg = &w.roads.segments[s];
    let (d0, e0, _) = seg.nearest(c.start());
    let (d1, e1, _) = seg.nearest(c.end());
    if e0 > 1.0 || e1 > 1.0 {
        return None;
    }
    let (a, b) = (d0.min(d1), d0.max(d1));
    let snap = |v: f32| {
        if v < 0.3 {
            0.0
        } else if v > seg.length - 0.3 {
            seg.length
        } else {
            v
        }
    };
    Some((s, snap(a), snap(b)))
}

/// Kind of the road under the middle of `c` in `w`.
pub fn kind_along(w: &World, c: &Curve) -> Option<RoadKind> {
    let mid = c.point_at(c.length() * 0.5, 0.0);
    let (s, _, _) = w.roads.nearest_segment(mid, 0.6)?;
    Some(w.roads.segments[s].kind)
}

/// The command an operation stands for in `w` now.
pub fn resolve(w: &World, op: &Op) -> Result<Command, CommandError> {
    match op {
        Op::Cmd(c) => Ok(c.clone()),
        Op::Remove(c) => {
            let (segment, from_m, to_m) = part_of(w, c).ok_or(CommandError::NoSuchRoad)?;
            Ok(Command::RemoveRoad { segment, from_m, to_m })
        }
        Op::Kind(c, kind) => {
            // Clearing its way: a kind that needs a wider reserve takes the
            // grown buildings in it down (none today: every kind keeps the
            // same reserve).
            let (segment, from_m, to_m) = part_of(w, c).ok_or(CommandError::NoSuchRoad)?;
            Ok(Command::Clearing(Box::new(Command::SetRoadKind {
                segment,
                from_m,
                to_m,
                kind: *kind,
            })))
        }
    }
}

/// One checked step.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The operation it came from (index into the plan).
    pub op: usize,
    /// The command it resolved to (`None` when it could not be resolved).
    pub cmd: Option<Command>,
    pub result: Result<Preview, CommandError>,
    /// Kinds of the roads a removal takes away (parallel to
    /// `Preview::removed`).
    pub removed_kinds: Vec<RoadKind>,
}

/// A plan checked step by step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Evaluated {
    pub steps: Vec<Step>,
    pub cost: i64,
    /// Metres of new road.
    pub length_m: f32,
}

impl Evaluated {
    pub fn first_error(&self) -> Option<&CommandError> {
        self.steps.iter().find_map(|s| s.result.as_ref().err())
    }

    #[cfg(test)]
    pub fn ok(&self) -> bool {
        self.first_error().is_none()
    }

    /// The commands to send (only meaningful when `ok`).
    #[cfg(test)]
    pub fn cmds(&self) -> Vec<Command> {
        self.steps.iter().filter_map(|s| s.cmd.clone()).collect()
    }

    fn previews(&self) -> impl Iterator<Item = &Preview> {
        self.steps.iter().filter_map(|s| s.result.as_ref().ok())
    }

    /// Road pieces as they will be.
    pub fn pieces(&self) -> Vec<(Curve, PieceChange)> {
        self.previews()
            .flat_map(|p| p.pieces.iter().map(|pc| (pc.curve, pc.change)))
            .collect()
    }

    /// Junctions made or used (one per place).
    pub fn nodes(&self) -> Vec<([f32; 2], NodeChange)> {
        let mut out: Vec<([f32; 2], NodeChange)> = Vec::new();
        for (p, c) in self.previews().flat_map(|p| p.nodes.iter().map(|n| (n.pos, n.change))) {
            // A later piece starting where an earlier one ended: one node.
            if let Some(o) = out.iter_mut().find(|o| dist(o.0, p) < 0.5) {
                if o.1 == NodeChange::End {
                    o.1 = c;
                }
            } else {
                out.push((p, c));
            }
        }
        out
    }

    /// Zoning cells that change.
    pub fn zone_cells(&self) -> Vec<CellRef> {
        let mut out: Vec<CellRef> = self.previews().flat_map(|p| p.zone_cells.iter().copied()).collect();
        out.sort();
        out.dedup();
        out
    }

    /// Roads removed, with their kinds.
    pub fn removed(&self) -> Vec<(Curve, RoadKind)> {
        self.steps
            .iter()
            .filter_map(|s| s.result.as_ref().ok().map(|p| (p, &s.removed_kinds)))
            .flat_map(|(p, k)| p.removed.iter().copied().zip(k.iter().copied()))
            .collect()
    }

    /// Buildings that stay on a shorter lot (only their yard is in a new
    /// road's way), with the lot each keeps.
    pub fn shortened(&self) -> Vec<(BuildingId, citysim_sim::Footprint)> {
        let mut out: Vec<(BuildingId, citysim_sim::Footprint)> =
            self.previews().flat_map(|p| p.shortened.iter().copied()).collect();
        out.sort_by_key(|x| x.0);
        out.dedup_by_key(|x| x.0);
        out
    }

    /// Roundabouts the plan leaves too little room: shrunk or gone.
    pub fn rings(&self) -> Vec<citysim_sim::command::RoundaboutChange> {
        self.previews().flat_map(|p| p.rings.iter().copied()).collect()
    }

    /// Buildings demolished (bulldozed, or in the way of a road).
    /// The buildings a click would take down: those of `buildings` when every step passes, else none (a plan is
    /// sent whole or not at all, so a refused piece anywhere means nothing goes). The marks on the map and the
    /// cursor card's losses show these.
    pub fn doomed(&self) -> Vec<BuildingId> {
        if self.first_error().is_some() {
            return Vec::new();
        }
        self.buildings()
    }

    /// The lots a click would shorten (a road through their yard only): those of `shortened` when every step
    /// passes, else none, as [`Self::doomed`].
    pub fn doomed_lots(&self) -> Vec<(BuildingId, citysim_sim::Footprint)> {
        if self.first_error().is_some() {
            return Vec::new();
        }
        self.shortened()
    }

    /// The buildings the steps that pass would take down, whether or not the whole plan passes.
    pub fn buildings(&self) -> Vec<BuildingId> {
        let mut out: Vec<BuildingId> = self.previews().flat_map(|p| p.buildings.iter().copied()).collect();
        out.sort();
        out.dedup();
        out
    }

    fn push_step(&mut self, op: usize, cmd: Command, res: Result<Preview, CommandError>, kinds: Vec<RoadKind>) {
        if let Ok(p) = &res {
            self.cost += p.cost;
            self.length_m += p.length_m;
        }
        self.steps.push(Step {
            op,
            cmd: Some(cmd),
            result: res,
            removed_kinds: kinds,
        });
    }
}

/// Kinds of the roads `cmd` would remove from `w`, in `Preview::removed`
/// order.
fn removed_kinds(w: &World, cmd: &Command) -> Vec<RoadKind> {
    match cmd {
        Command::RemoveRoad { .. }
        | Command::RemoveRoads { .. }
        | Command::BulldozeArea { .. }
        | Command::Bulldoze { .. } => w
            .preview(cmd)
            .map(|p| {
                p.removed
                    .iter()
                    .map(|c| kind_along(w, c).unwrap_or(RoadKind::Street))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Check operation `i` on `w` (applying what is accepted), adding its
/// steps to `steps`.
fn eval_op(w: &mut World, i: usize, op: &Op, steps: &mut Vec<Step>) {
    let mut push = |cmd: Command, res: Result<Preview, CommandError>, kinds: Vec<RoadKind>| {
        steps.push(Step {
            op: i,
            cmd: Some(cmd),
            result: res,
            removed_kinds: kinds,
        })
    };
    match resolve(w, op) {
        Ok(cmd) => {
            let kinds = removed_kinds(w, &cmd);
            let res = w.apply(cmd.clone());
            push(cmd, res, kinds);
        }
        Err(e) => steps.push(Step {
            op: i,
            cmd: None,
            result: Err(e),
            removed_kinds: Vec::new(),
        }),
    }
}

impl Evaluated {
    fn of(steps: Vec<Step>) -> Evaluated {
        let mut out = Evaluated::default();
        for st in steps {
            match st.cmd.clone() {
                Some(cmd) => out.push_step(st.op, cmd, st.result, st.removed_kinds),
                None => out.steps.push(st),
            }
        }
        out
    }
}

/// Check `ops` in order on a copy of `base`; steps that fail are left out
/// and the rest carry on (so the valid part can still be drawn). Returns
/// the checked plan and the world after it. The reference for
/// [`Prefixes::evaluate`].
#[cfg_attr(not(test), allow(dead_code))]
pub fn evaluate(base: &World, ops: &[Op]) -> (Evaluated, World) {
    let mut w = base.clone();
    let mut steps = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        eval_op(&mut w, i, op, &mut steps);
    }
    (Evaluated::of(steps), w)
}

/// Snapshots kept at most (one per operation of the last plan).
const MAX_SNAPSHOTS: usize = 96;

/// The last plan checked on a base world, with the world after each of
/// its operations: a plan that starts with the same operations on the
/// same base carries on from there (a chain of pieces where only the live
/// one changes is one command to check, not all of them). Gives exactly
/// what [`evaluate`] gives: the world after an operation depends only on
/// the base and the operations before it.
#[derive(Default)]
pub struct Prefixes {
    base: Option<u64>,
    ops: Vec<Op>,
    /// World after operation `i` (`after.len() <= ops.len()`).
    after: Vec<World>,
    /// Steps of operation `i`, and the time it took (ms).
    steps: Vec<(Vec<Step>, f32)>,
}

impl Prefixes {
    /// Check `ops` on `base` (identified by `base_id`: a new id for every
    /// new base world). Returns the plan, the world after it and each
    /// step's time to check (ms, parallel to the steps).
    pub fn evaluate(&mut self, base_id: u64, base: &World, ops: &[Op]) -> (Evaluated, World, Vec<f32>) {
        if self.base != Some(base_id) {
            *self = Prefixes {
                base: Some(base_id),
                ..Default::default()
            };
        }
        let keep = self
            .ops
            .iter()
            .zip(ops)
            .take_while(|(a, b)| a == b)
            .count()
            .min(self.after.len());
        self.ops.truncate(keep);
        self.after.truncate(keep);
        self.steps.truncate(keep);
        let mut w = match keep {
            0 => base.clone(),
            k => self.after[k - 1].clone(),
        };
        for (i, op) in ops.iter().enumerate().skip(keep) {
            let t = std::time::Instant::now();
            let mut steps = Vec::new();
            eval_op(&mut w, i, op, &mut steps);
            let ms = t.elapsed().as_secs_f32() * 1e3;
            self.ops.push(op.clone());
            self.steps.push((steps, ms));
            if self.after.len() + 1 == self.ops.len() && self.after.len() < MAX_SNAPSHOTS && i + 1 < ops.len() {
                self.after.push(w.clone());
            }
        }
        // The last world is not kept as a snapshot (the caller owns it):
        // the next plan usually differs in its last operation.
        let mut all = Vec::new();
        let mut times = Vec::new();
        for (steps, ms) in &self.steps {
            let n = steps.len().max(1) as f32;
            times.extend(std::iter::repeat_n(ms / n, steps.len()));
            all.extend(steps.iter().cloned());
        }
        (Evaluated::of(all), w, times)
    }
}

// ---------------------------------------------------------------- undo

/// How to take an action back: its name and what it changed (the
/// simulation takes it back exactly, `Command::Undo`).
#[derive(Debug, Clone, PartialEq)]
pub struct UndoRecord {
    pub label: String,
    pub edit: Box<EditRecord>,
}

impl UndoRecord {
    /// The record of an action checked on `before` (the real world's scratch
    /// copy) leaving `after`; `real`: the world its commands go to, before
    /// them (the people of what it takes down). `None` when it changed
    /// nothing.
    pub fn new(label: String, before: &World, after: &World, real: &World) -> Option<UndoRecord> {
        let edit = EditRecord::new(before, after, real);
        (!edit.is_empty()).then(|| UndoRecord {
            label,
            edit: Box::new(edit),
        })
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

/// Buildings standing in `before` and gone in `after` (bulldozed, or doomed
/// by new road land), as records taken from `real` (the world the commands
/// will be sent to; `before` may be its scratch copy, with the same ids).
pub fn demolished(real: &World, before: &World, after: &World) -> Vec<BuildingRecord> {
    before
        .buildings
        .keys()
        .filter(|id| !after.buildings.contains_key(*id))
        .filter_map(|id| real.building_record(id))
        .collect()
}

/// The plan that takes `rec` back.
pub fn undo_ops(rec: &UndoRecord) -> Vec<Op> {
    vec![Op::Cmd(Command::Undo(rec.edit.clone()))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::Zone;

    fn rich() -> World {
        let mut w = World::new(1);
        w.economy.money = 10_000_000;
        w
    }

    fn road(a: [f32; 2], b: [f32; 2]) -> Op {
        Op::Cmd(Command::BuildCurve {
            curve: Curve::straight(a, b),
            kind: RoadKind::Street,
        })
    }

    #[test]
    fn a_grid_a_hair_off_a_junction_still_builds() {
        // A grid whose corner was snapped onto the road 5 cm off the cell
        // centre: its last street started 5 cm from the junction where a
        // curve leaves, and ran 3.5 cm past the ends of its own rows, which
        // the sim refuses as crossings too close to a road's end. The tool
        // moves the grid onto the junction.
        let mut w = rich();
        let Op::Cmd(c) = road([92.0, 1028.0], [292.0, 1028.0]) else {
            unreachable!()
        };
        w.apply(c).unwrap();
        w.apply(Command::BuildCurve {
            curve: Curve::through_corner([292.0, 1028.0], [468.0, 1028.0], [532.0, 868.0]),
            kind: RoadKind::Street,
        })
        .unwrap();
        let g = crate::ui::shapes::GridFrame {
            a: [132.04666, 1028.0],
            u: [1.0, 0.0],
            v: [0.0, 1.0],
            nu: 4,
            nv: 4,
            block_m: 40.0,
        };
        let ops = |g: &crate::ui::shapes::GridFrame| -> Vec<Op> {
            g.streets()
                .into_iter()
                .map(|curve| {
                    Op::Cmd(Command::BuildCurve {
                        curve,
                        kind: RoadKind::Street,
                    })
                })
                .collect()
        };
        let (raw, _) = evaluate(&scratch(&w), &ops(&g));
        assert!(!raw.ok(), "the near miss itself is refused by the sim");
        let fixed = crate::ui::tools::align_grid(&w, g);
        assert!(dist(fixed.a, [132.0, 1028.0]) < 1e-3, "{:?}", fixed.a);
        let (e, _) = evaluate(&scratch(&w), &ops(&fixed));
        assert!(e.ok(), "{:?}", e.first_error());
    }

    #[test]
    fn a_chain_checks_each_piece_after_the_ones_before() {
        let w = rich();
        let ops = [
            road([92.0, 1028.0], [200.0, 1028.0]),
            road([200.0, 1028.0], [200.0, 940.0]),
            // Runs right beside the second piece: refused, the rest stays.
            road([203.0, 960.0], [203.0, 1000.0]),
        ];
        let (e, after) = evaluate(&scratch(&w), &ops);
        assert_eq!(e.steps.len(), 3);
        assert!(e.steps[0].result.is_ok() && e.steps[1].result.is_ok());
        assert!(e.steps[2].result.is_err());
        assert!(!e.ok());
        assert!((e.length_m - 196.0).abs() < 0.5, "{}", e.length_m);
        assert_eq!(after.roads.segments.len(), 3);
        // The second piece joins the first one's end: one node there.
        assert_eq!(e.nodes().iter().filter(|n| dist(n.0, [200.0, 1028.0]) < 0.5).count(), 1);
    }

    #[test]
    fn undo_takes_a_road_back_and_restores_a_kind() {
        let mut w = rich();
        let before = scratch(&w);
        let ops = [road([92.0, 1028.0], [300.0, 1028.0])];
        let (e, after) = evaluate(&before, &ops);
        for c in e.cmds() {
            w.apply(c).unwrap();
        }
        let rec = UndoRecord::new("road".into(), &before, &after, &before).unwrap();
        let (u, _) = evaluate(&scratch(&w), &undo_ops(&rec));
        assert!(u.ok(), "{:?}", u.first_error());
        for c in u.cmds() {
            w.apply(c).unwrap();
        }
        assert_eq!(w.roads.segments.len(), 1, "only the highway stub is left");
        // An avenue over part of a street, then undo.
        let mut w = rich();
        w.apply(Command::BuildCurve {
            curve: Curve::straight([92.0, 1028.0], [300.0, 1028.0]),
            kind: RoadKind::Street,
        })
        .unwrap();
        let before = scratch(&w);
        let part = Curve::straight([150.0, 1028.0], [250.0, 1028.0]);
        let (e, after) = evaluate(&before, &[Op::Kind(part, RoadKind::Avenue)]);
        assert!(e.ok(), "{:?}", e.first_error());
        assert!(e.cost > 0);
        for c in e.cmds() {
            w.apply(c).unwrap();
        }
        assert_eq!(kind_along(&w, &part), Some(RoadKind::Avenue));
        let rec = UndoRecord::new("avenue".into(), &before, &after, &before).unwrap();
        let (u, _) = evaluate(&scratch(&w), &undo_ops(&rec));
        assert!(u.ok(), "{:?}", u.first_error());
        for c in u.cmds() {
            w.apply(c).unwrap();
        }
        assert_eq!(kind_along(&w, &part), Some(RoadKind::Street));
    }

    #[test]
    fn undo_of_a_removal_rebuilds_the_road() {
        let mut w = rich();
        w.apply(Command::BuildCurve {
            curve: Curve::straight([92.0, 1028.0], [300.0, 1028.0]),
            kind: RoadKind::Avenue,
        })
        .unwrap();
        let before = scratch(&w);
        let part = Curve::straight([200.0, 1028.0], [300.0, 1028.0]);
        let (e, after) = evaluate(&before, &[Op::Remove(part)]);
        assert!(e.ok(), "{:?}", e.first_error());
        assert_eq!(e.removed().len(), 1);
        assert_eq!(e.removed()[0].1, RoadKind::Avenue);
        for c in e.cmds() {
            w.apply(c).unwrap();
        }
        let rec = UndoRecord::new("removal".into(), &before, &after, &before).unwrap();
        let (u, _) = evaluate(&scratch(&w), &undo_ops(&rec));
        assert!(u.ok(), "{:?}", u.first_error());
        for c in u.cmds() {
            w.apply(c).unwrap();
        }
        assert_eq!(kind_along(&w, &part), Some(RoadKind::Avenue));
    }

    #[test]
    fn undo_of_an_area_demolition_brings_road_and_buildings_back() {
        let mut w = World::new(5);
        citysim_sim::scenarios::prebuilt(&mut w, |w| citysim_sim::scenarios::two_districts(w, true));
        while w.time.tick < citysim_sim::balance::TICKS_PER_DAY as u64 {
            w.step();
        }
        let (home, b) = w
            .buildings
            .iter()
            .filter(|(id, b)| b.has_homes() && w.people.places.get(*id).is_some_and(|p| !p.households.is_empty()))
            .map(|(id, b)| (id, b.clone()))
            .next()
            .expect("a home");
        let (s, _, _) = w.roads.nearest_segment(b.center(), 40.0).unwrap();
        let p = w.roads.segments[s].nearest(b.center()).2;
        let c = b.center();
        let (lo, hi) = (
            [p[0].min(c[0]) - 6.0, p[1].min(c[1]) - 6.0],
            [p[0].max(c[0]) + 6.0, p[1].max(c[1]) + 6.0],
        );
        let quad = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
        let before = scratch(&w);
        let (e, after) = evaluate(&before, &[Op::Cmd(Command::BulldozeArea { quad })]);
        assert!(e.ok(), "{:?}", e.first_error());
        let lost = demolished(&w, &before, &after);
        assert!(lost.iter().any(|r| r.residents() > 0));
        let people = w.citizens.len();
        let rec = UndoRecord::new("demolition".into(), &before, &after, &w).unwrap();
        for c in e.cmds() {
            w.apply(c).unwrap();
        }
        assert!(!w.buildings.contains_key(home));
        assert!(w.citizens.len() < people);
        let (u, _) = evaluate(&scratch(&w), &undo_ops(&rec));
        assert!(u.ok(), "{:?}", u.first_error());
        for c in u.cmds() {
            w.apply(c).unwrap();
        }
        assert_eq!(w.citizens.len(), people, "everyone is back");
        for r in &lost {
            assert!(w.buildings.values().any(|b| b.seed == r.building.seed));
        }
        w.check_sim_invariants().unwrap();
    }

    #[test]
    fn zoning_undo_puts_the_old_zones_back() {
        let mut w = rich();
        w.apply(Command::BuildCurve {
            curve: Curve::straight([92.0, 1028.0], [300.0, 1028.0]),
            kind: RoadKind::Street,
        })
        .unwrap();
        let quad = [[150.0, 1010.0], [250.0, 1010.0], [250.0, 1024.0], [150.0, 1024.0]];
        let before = scratch(&w);
        let (e, after) = evaluate(
            &before,
            &[Op::Cmd(Command::ZoneArea {
                quad,
                zone: Some(Zone::Residential),
            })],
        );
        let cells = e.zone_cells();
        assert!(!cells.is_empty());
        for c in e.cmds() {
            w.apply(c).unwrap();
        }
        let rec = UndoRecord::new("zoning".into(), &before, &after, &before).unwrap();
        let (u, _) = evaluate(&scratch(&w), &undo_ops(&rec));
        for c in u.cmds() {
            w.apply(c).unwrap();
        }
        assert!(cells.iter().all(|&c| w.zoning.cell(c).unwrap().zone.is_none()));
    }

    /// A tiny deterministic generator for the random plans below.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    #[test]
    fn prefixes_check_plans_exactly_as_the_plain_evaluation() {
        // A town to draw on, then plans the way the tools change them: a
        // chain growing piece by piece, its live end moving, pieces taken
        // back, and plans that have nothing in common.
        let mut w = World::new(9);
        citysim_sim::scenarios::prebuilt(&mut w, |w| citysim_sim::scenarios::two_districts(w, true));
        for _ in 0..600 {
            w.step();
        }
        let base = scratch(&w);
        let mut rng = Lcg(42);
        let mut pre = Prefixes::default();
        let mut ops: Vec<Op> = Vec::new();
        let mut checked = 0;
        for round in 0..60 {
            let r = rng.next();
            if r < 0.15 && !ops.is_empty() {
                ops.truncate((rng.next() * ops.len() as f32) as usize);
            } else if r < 0.2 {
                ops.clear();
            } else if r < 0.5 {
                ops.pop();
            }
            // New pieces: straight or curved streets and avenues across
            // the town (many cross roads, some are refused).
            for _ in 0..1 + (rng.next() * 3.0) as usize {
                let p = |rng: &mut Lcg| [60.0 + rng.next() * 500.0, 860.0 + rng.next() * 340.0];
                let (a, c, b) = (p(&mut rng), p(&mut rng), p(&mut rng));
                let curve = if rng.next() < 0.6 {
                    Curve::straight(a, b)
                } else {
                    Curve::through_corner(a, c, b)
                };
                let kind = if rng.next() < 0.8 {
                    RoadKind::Street
                } else {
                    RoadKind::Avenue
                };
                ops.push(if rng.next() < 0.1 {
                    Op::Remove(Curve::straight(a, b))
                } else {
                    Op::Cmd(Command::BuildCurve { curve, kind })
                });
            }
            let (want, want_after) = evaluate(&base, &ops);
            let (got, got_after, times) = pre.evaluate(1, &base, &ops);
            assert_eq!(got, want, "round {round}");
            assert_eq!(times.len(), got.steps.len());
            assert!(got_after == want_after, "round {round}: the world after differs");
            assert_eq!(got_after.roads.segments.len(), want_after.roads.segments.len());
            checked += ops.len();
        }
        assert!(checked > 100);
        // A new base drops what was kept.
        let (got, _, _) = pre.evaluate(2, &scratch(&w), &ops);
        assert_eq!(got, evaluate(&base, &ops).0);
    }

    // ------------------------------------------- roads through buildings

    /// The two-district town grown for a day (homes, shops, works).
    fn grown() -> World {
        let mut w = World::new(5);
        citysim_sim::scenarios::prebuilt(&mut w, |w| citysim_sim::scenarios::two_districts(w, true));
        while w.time.tick < citysim_sim::balance::TICKS_PER_DAY as u64 {
            w.step();
        }
        w.economy.money = 1_000_000;
        w
    }

    fn unit(v: [f32; 2]) -> [f32; 2] {
        let l = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-6);
        [v[0] / l, v[1] / l]
    }

    /// For each home: the point on its road in front of it, the direction
    /// from there to the home, and the road's direction.
    fn fronts(w: &World) -> Vec<([f32; 2], [f32; 2], [f32; 2])> {
        w.buildings
            .values()
            .filter(|b| b.residents() > 0)
            .filter_map(|b| {
                let c = b.center();
                let (s, d, _) = w.roads.nearest_segment(c, 40.0)?;
                let seg = &w.roads.segments[s];
                let p = seg.nearest(c).2;
                Some((p, unit([c[0] - p[0], c[1] - p[1]]), seg.pose(d, 0.0).dir))
            })
            .collect()
    }

    /// What `commit` does: check the plan on a scratch copy, record the undo,
    /// send the commands. Returns the undo record and the checked plan.
    fn commit(w: &mut World, ops: &[Op]) -> (UndoRecord, Evaluated) {
        let before = scratch(w);
        let (e, after) = evaluate(&before, ops);
        assert!(e.ok(), "{:?}", e.first_error());
        let rec = UndoRecord::new("road".into(), &before, &after, w).unwrap();
        for c in e.cmds() {
            w.apply(c).unwrap();
        }
        (rec, e)
    }

    /// What Ctrl+Z does with the record.
    fn take_back(w: &mut World, rec: &UndoRecord) {
        let (u, _) = evaluate(&scratch(w), &undo_ops(rec));
        assert!(u.ok(), "{:?}", u.first_error());
        for c in u.cmds() {
            w.apply(c).unwrap();
        }
    }

    /// Build `ops` through grown buildings, check what went is what was
    /// marked and paid for, undo, check everything is back.
    fn through_and_back(w0: &World, ops: &[Op]) -> usize {
        let mut w = w0.clone();
        let (money, people, n) = (w.economy.money, w.citizens.len(), w.buildings.len());
        let (rec, e) = commit(&mut w, ops);
        let marked = e.buildings();
        assert!(!marked.is_empty(), "the road takes buildings");
        let gone: Vec<BuildingId> = w0.buildings.keys().filter(|b| !w.buildings.contains_key(*b)).collect();
        assert_eq!(gone, marked, "what goes is what was marked");
        assert_eq!(w.economy.money, money - e.cost, "road and demolitions paid");
        let demolition: i64 = e
            .steps
            .iter()
            .filter_map(|s| s.result.as_ref().ok())
            .map(|p| p.demolition_cost)
            .sum();
        assert!(demolition > 0 && e.cost > demolition);
        assert!(w.citizens.len() < people, "residents moved out");
        assert_eq!(rec.edit.buildings().count(), marked.len());
        assert_eq!(rec.edit.cost(), e.cost);
        take_back(&mut w, &rec);
        assert_eq!(w.buildings.len(), n, "every building is back");
        assert!(
            w0.buildings.keys().all(|b| w.buildings.contains_key(b)),
            "under their ids"
        );
        assert_eq!(w.citizens.len(), people, "everyone is back");
        let roads = |w: &World| -> Vec<_> { w.roads.segments.iter().map(|(k, s)| (k, s.curve, s.serial)).collect() };
        assert_eq!(roads(&w), roads(w0), "the road is gone, split roads whole again");
        // Road and demolitions refunded, and taking them back is free.
        assert_eq!(w.economy.money, money);
        w.check_sim_invariants().unwrap();
        marked.len()
    }

    #[test]
    fn a_street_through_homes_from_a_road_then_undo() {
        // A T on the road in front of a home, straight out through its lot
        // (splits the existing road).
        let w = grown();
        let mut done = 0;
        for (p, d, _) in fronts(&w) {
            let ops = [road_op(
                Curve::straight(p, [p[0] + d[0] * 30.0, p[1] + d[1] * 30.0]),
                RoadKind::Street,
            )];
            if evaluate(&scratch(&w), &ops).0.ok() {
                through_and_back(&w, &ops);
                done += 1;
                if done == 2 {
                    break;
                }
            }
        }
        assert_eq!(done, 2);
    }

    #[test]
    fn a_street_along_a_row_of_lots_and_a_curve_then_undo() {
        // A street parallel to a road through its first row of lots (two
        // T's at the cross streets would be refused for spacing: a free
        // piece in the middle of the block), and a curve through a block.
        let w = grown();
        let (mut row, mut curve) = (0, 0);
        for (p, d, t) in fronts(&w) {
            let q = [p[0] + d[0] * 12.0, p[1] + d[1] * 12.0];
            let a = [q[0] - t[0] * 14.0, q[1] - t[1] * 14.0];
            let b = [q[0] + t[0] * 14.0, q[1] + t[1] * 14.0];
            if row == 0 {
                let ops = [road_op(Curve::straight(a, b), RoadKind::Street)];
                if evaluate(&scratch(&w), &ops).0.ok() {
                    row = through_and_back(&w, &ops);
                }
            }
            if curve == 0 {
                let end = [p[0] + d[0] * 30.0 + t[0] * 24.0, p[1] + d[1] * 30.0 + t[1] * 24.0];
                let corner = [p[0] + d[0] * 30.0, p[1] + d[1] * 30.0];
                let ops = [road_op(Curve::through_corner(p, corner, end), RoadKind::Street)];
                if evaluate(&scratch(&w), &ops).0.ok() {
                    curve = through_and_back(&w, &ops);
                }
            }
            if row > 0 && curve > 0 {
                break;
            }
        }
        assert!(row > 0 && curve > 0, "row {row} curve {curve}");
    }

    #[test]
    fn a_grid_through_homes_then_undo() {
        let w = grown();
        for (p, d, t) in fronts(&w) {
            for block in [24.0, 32.0] {
                let g = crate::ui::shapes::GridFrame {
                    a: [p[0] - t[0] * block * 0.5, p[1] - t[1] * block * 0.5],
                    u: t,
                    v: d,
                    nu: 1,
                    nv: 1,
                    block_m: block,
                };
                let g = crate::ui::tools::align_grid(&w, g);
                let ops: Vec<Op> = g.streets().into_iter().map(|c| road_op(c, RoadKind::Street)).collect();
                let (e, _) = evaluate(&scratch(&w), &ops);
                if e.ok() && !e.buildings().is_empty() {
                    through_and_back(&w, &ops);
                    return;
                }
            }
        }
        panic!("no grid fits over the homes");
    }

    #[test]
    fn an_upgrade_is_refunded_by_undo() {
        let mut w = grown();
        let money = w.economy.money;
        // A street lined with grown buildings: an avenue is wider, so the
        // upgrade takes those in its reserve down (#35).
        let c = w
            .roads
            .segments
            .values()
            .filter(|s| s.kind == RoadKind::Street && s.length > 30.0)
            .find(|s| {
                let r = w.buildings_in_reserve(&s.curve, RoadKind::Avenue);
                !r.is_empty() && r.iter().all(|&b| w.buildings[b].gives_way_to_roads())
            })
            .map(|s| s.curve)
            .unwrap();
        let (rec, e) = commit(&mut w, &[Op::Kind(c, RoadKind::Avenue)]);
        assert!(
            e.cost > 0 && !e.buildings().is_empty(),
            "an avenue takes the land it needs"
        );
        assert_eq!(kind_along(&w, &c), Some(RoadKind::Avenue));
        take_back(&mut w, &rec);
        assert_eq!(kind_along(&w, &c), Some(RoadKind::Street));
        assert_eq!(w.economy.money, money, "the upgrade is refunded");
    }

    #[test]
    fn a_refused_or_cancelled_road_takes_nothing() {
        let w = grown();
        let (p, d, _) = fronts(&w)[0];
        let through = road_op(
            Curve::straight(p, [p[0] + d[0] * 30.0, p[1] + d[1] * 30.0]),
            RoadKind::Street,
        );
        // Checking a plan (the preview) changes nothing.
        let before = scratch(&w);
        let (e, _) = evaluate(&before, std::slice::from_ref(&through));
        assert!(!e.buildings().is_empty());
        assert_eq!(before.buildings.len(), w.buildings.len());
        // A second piece refused (runs back along the first): the plan is
        // refused as a whole and still shows the reason.
        let back = road_op(
            Curve::straight(
                [p[0] + d[0] * 30.0, p[1] + d[1] * 30.0],
                [p[0] + d[0] * 2.0, p[1] + d[1] * 2.0],
            ),
            RoadKind::Street,
        );
        let (e, _) = evaluate(&before, &[through.clone(), back]);
        assert!(!e.ok());
        assert!(e.first_error().is_some());
        // The first piece alone would take buildings, but nothing is built, so nothing is marked as going.
        assert!(!e.buildings().is_empty());
        assert!(e.doomed().is_empty(), "a refused plan marks no building");
        // Not enough money for road and demolitions.
        let mut poor = w.clone();
        poor.economy.money = 10;
        let (e, _) = evaluate(&scratch(&poor), &[through]);
        assert!(matches!(e.first_error(), Some(CommandError::InsufficientFunds { .. })));
        assert!(
            e.buildings().is_empty(),
            "nothing is marked for a road that can't be paid"
        );
    }
}

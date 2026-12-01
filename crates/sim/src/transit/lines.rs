//! Lines as the player draws and changes them: the commands, their checks, and working out a line's plan (the
//! direction each stop is served in, the route of every leg, the timetable).

use std::fmt;

use serde::{Deserialize, Serialize};

use super::*;
use crate::roads::RoadKind;

/// A stop of a line being drawn: one that exists, or a new one where the player clicked.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StopRef {
    At(StopId),
    New { pos: [f32; 2], bay: bool },
}

/// A point of a line being drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PointRef {
    Stop(StopRef),
    /// A point on a road the line passes (to send it one way rather than another).
    Via([f32; 2]),
}

/// The commands that draw and run lines (`Command::Transit`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TransitCommand {
    /// A new line (`line: None`) of `fleet`, or a line's stops and route anew (stops moved, added or removed,
    /// rerouted; it keeps its own fleet).
    SetLine {
        line: Option<LineId>,
        points: Vec<PointRef>,
        looped: bool,
        fleet: Fleet,
    },
    /// How a line runs: vehicles, fare (cents), fleet (buses of either size; a tram line stays one), colour.
    SetService {
        line: LineId,
        vehicles: u8,
        fare: u16,
        fleet: Fleet,
        colour: u8,
    },
    RemoveLine {
        line: LineId,
    },
    /// A bay at a stop (used where there is room), or none.
    SetBay {
        stop: StopId,
        bay: bool,
    },
    /// Tram track along the roads from point to point (the shortest way between each two; `track`): laid as
    /// `kind` (a reserved strip only on avenues, in the street elsewhere), or lifted (`None`).
    LayTrack {
        points: Vec<[f32; 2]>,
        kind: Option<TrackKind>,
    },
}

/// Why a stop cannot be where the player put it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopWhy {
    /// No road within reach.
    NoRoad,
    /// On the highway.
    Highway,
    /// On a pedestrian street (buses keep off them).
    Pedestrian,
    /// Off the track (a tram line's stops and points are on track).
    NoTrack,
    /// Too close to a junction.
    Junction,
}

/// Why a line cannot be drawn or run as asked.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum LineProblem {
    /// A line needs two stops at least.
    TooFewStops,
    TooManyStops,
    /// A point cannot be where it was put.
    BadStop {
        point: u16,
        at: [f32; 2],
        why: StopWhy,
    },
    /// No way between two points of the line: `pedestrian` when there would be one through a pedestrian street.
    NoWay {
        from: u16,
        to: u16,
        at: [f32; 2],
        pedestrian: bool,
    },
    /// No track joins two points of a tram line.
    NoTrack {
        from: u16,
        to: u16,
        at: [f32; 2],
    },
    NoSuchLine,
    NoSuchStop,
    /// Out of range: vehicles, fare or colour.
    BadService,
    /// A bus line cannot become a tram line, nor a tram line a bus line (draw the line anew).
    OtherFleet,
    /// The track is already as asked.
    NothingToChange,
}

impl LineProblem {
    pub fn at(&self) -> Option<[f32; 2]> {
        match *self {
            LineProblem::BadStop { at, .. } | LineProblem::NoWay { at, .. } | LineProblem::NoTrack { at, .. } => {
                Some(at)
            }
            _ => None,
        }
    }
}

impl fmt::Display for LineProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LineProblem::TooFewStops => write!(f, "a line needs two stops"),
            LineProblem::TooManyStops => write!(f, "too many stops"),
            LineProblem::BadStop { why, .. } => write!(
                f,
                "{}",
                match why {
                    StopWhy::NoRoad => "a stop goes on a road",
                    StopWhy::Highway => "no stops on the highway",
                    StopWhy::Pedestrian => "buses keep off pedestrian streets",
                    StopWhy::Junction => "too close to the junction",
                    StopWhy::NoTrack => "a tram line runs on track",
                }
            ),
            LineProblem::NoWay { pedestrian: true, .. } => write!(f, "the only way is a pedestrian street"),
            LineProblem::NoWay { .. } => write!(f, "no road joins these stops"),
            LineProblem::NoTrack { .. } => write!(f, "no track joins these stops"),
            LineProblem::NoSuchLine => write!(f, "no such line"),
            LineProblem::NoSuchStop => write!(f, "no such stop"),
            LineProblem::BadService => write!(f, "out of range"),
            LineProblem::OtherFleet => write!(f, "a tram line stays a tram line"),
            LineProblem::NothingToChange => write!(f, "the track is already so"),
        }
    }
}

/// A point of a line found on the roads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spot {
    pub segment: SegmentId,
    pub from_a: f32,
    pub pos: [f32; 2],
    /// The stop it is (an existing one, or the index of a new one in the plan), or a via point.
    pub stop: Option<SpotStop>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SpotStop {
    Old(StopId),
    New(usize),
}

/// A checked `SetLine`: what it makes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LineDraft {
    pub line: Option<LineId>,
    pub points: Vec<PointRef>,
    pub looped: bool,
    /// New stops: road, metres from `a`, position, bay.
    pub new_stops: Vec<(SegmentId, f32, [f32; 2], bool)>,
    /// The spots in drawn order.
    pub spots: Vec<Spot>,
    /// The plan, with calls naming new stops by `NEW_STOP_BASE + index` until they exist.
    pub calls: Vec<(SpotStop, bool)>,
    pub legs: Vec<Leg>,
    pub cut: Vec<u16>,
    pub cost: i64,
    /// Vehicles a new line starts with.
    pub vehicles: u8,
    /// What it runs (the line's own when it is changed).
    pub fleet: Fleet,
}

/// The shape of a stop's road at a point: where a stop may stand on it.
pub(crate) fn stop_room(world: &World, segment: SegmentId, from_a: f32, fleet: Fleet) -> Result<(), StopWhy> {
    let Some(seg) = world.roads.segments.get(segment) else {
        return Err(StopWhy::NoRoad);
    };
    match seg.kind {
        RoadKind::Highway => return Err(StopWhy::Highway),
        _ if fleet.is_tram() && !world.transit.tracks.contains_key(&segment) => return Err(StopWhy::NoTrack),
        k if !fleet.may_use(&world.transit.tracks, segment, k) => return Err(StopWhy::Pedestrian),
        _ => {}
    }
    let clear = |n| crate::junction::setback(world, n, segment) + balance::STOP_CLEAR_M;
    if from_a < clear(seg.a) || from_a > seg.length - clear(seg.b) {
        return Err(StopWhy::Junction);
    }
    Ok(())
}

/// The road nearest `pos` a line of `fleet` may use, within reach: `(segment, metres from a, point)`.
pub(crate) fn road_at(world: &World, pos: [f32; 2], fleet: Fleet) -> Option<(SegmentId, f32, [f32; 2])> {
    let (s, d, _) = world.roads.nearest_segment(pos, balance::STOP_SNAP_M)?;
    let seg = &world.roads.segments[s];
    if !fleet.is_tram() && !fleet.may_use(&world.transit.tracks, s, seg.kind) && seg.kind != RoadKind::Pedestrian {
        return None;
    }
    Some((s, d, seg.pose(d, 0.0).pos))
}

/// An existing stop on `segment` within `STOP_MERGE_M` of `from_a`.
fn stop_near(world: &World, segment: SegmentId, from_a: f32) -> Option<StopId> {
    world
        .transit
        .cache
        .stops_on(&world.transit, segment)
        .into_iter()
        .filter(|&s| {
            world
                .transit
                .stops
                .get(s)
                .is_some_and(|x| (x.from_a - from_a).abs() < balance::STOP_MERGE_M)
        })
        .min_by(|&a, &b| {
            let da = (world.transit.stops[a].from_a - from_a).abs();
            let db = (world.transit.stops[b].from_a - from_a).abs();
            da.total_cmp(&db).then(a.cmp(&b))
        })
}

/// Check a `SetLine`: find every point on the roads, the direction each is served in and the route of every leg
/// (see the module docs of `transit`). The fleet is the line's own, or `fleet` for a new line.
pub(crate) fn draft(
    world: &World,
    line: Option<LineId>,
    points: &[PointRef],
    looped: bool,
    fleet: Fleet,
) -> Result<LineDraft, LineProblem> {
    let fleet = match line {
        Some(l) => world.transit.lines.get(l).ok_or(LineProblem::NoSuchLine)?.fleet,
        None => fleet,
    };
    let stops = points.iter().filter(|p| matches!(p, PointRef::Stop(_))).count();
    if stops < 2 {
        return Err(LineProblem::TooFewStops);
    }
    if stops > balance::MAX_LINE_STOPS || points.len() > balance::MAX_LINE_STOPS * 2 {
        return Err(LineProblem::TooManyStops);
    }
    let mut new_stops: Vec<(SegmentId, f32, [f32; 2], bool)> = Vec::new();
    let mut spots: Vec<Spot> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let i = i as u16;
        match *p {
            PointRef::Stop(StopRef::At(s)) => {
                let st = world.transit.stops.get(s).ok_or(LineProblem::NoSuchStop)?;
                stop_room(world, st.segment, st.from_a, fleet).map_err(|why| LineProblem::BadStop {
                    point: i,
                    at: st.pos,
                    why,
                })?;
                spots.push(Spot {
                    segment: st.segment,
                    from_a: st.from_a,
                    pos: st.pos,
                    stop: Some(SpotStop::Old(s)),
                });
            }
            PointRef::Stop(StopRef::New { pos, bay }) => {
                let (s, d, at) = road_at(world, pos, fleet).ok_or(LineProblem::BadStop {
                    point: i,
                    at: pos,
                    why: StopWhy::NoRoad,
                })?;
                stop_room(world, s, d, fleet).map_err(|why| LineProblem::BadStop { point: i, at, why })?;
                // An old stop there, or one this line already makes.
                let stop = if let Some(old) = stop_near(world, s, d) {
                    SpotStop::Old(old)
                } else if let Some(k) = new_stops
                    .iter()
                    .position(|n| n.0 == s && (n.1 - d).abs() < balance::STOP_MERGE_M)
                {
                    SpotStop::New(k)
                } else {
                    if world.transit.stops.len() + new_stops.len() >= balance::MAX_STOPS {
                        return Err(LineProblem::TooManyStops);
                    }
                    new_stops.push((s, d, at, bay));
                    SpotStop::New(new_stops.len() - 1)
                };
                let (segment, from_a, pos) = match stop {
                    SpotStop::Old(o) => {
                        let st = &world.transit.stops[o];
                        (st.segment, st.from_a, st.pos)
                    }
                    SpotStop::New(k) => (new_stops[k].0, new_stops[k].1, new_stops[k].2),
                };
                spots.push(Spot {
                    segment,
                    from_a,
                    pos,
                    stop: Some(stop),
                });
            }
            PointRef::Via(pos) => {
                let (s, d, at) = road_at(world, pos, fleet).ok_or(LineProblem::BadStop {
                    point: i,
                    at: pos,
                    why: StopWhy::NoRoad,
                })?;
                if !fleet.may_use(&world.transit.tracks, s, world.roads.segments[s].kind) {
                    return Err(LineProblem::BadStop {
                        point: i,
                        at,
                        why: if fleet.is_tram() {
                            StopWhy::NoTrack
                        } else {
                            StopWhy::Pedestrian
                        },
                    });
                }
                spots.push(Spot {
                    segment: s,
                    from_a: d,
                    pos: at,
                    stop: None,
                });
            }
        }
    }
    // A stop twice in a row is once.
    spots.dedup_by(|b, a| a.stop.is_some() && a.stop == b.stop);
    if spots.iter().filter(|s| s.stop.is_some()).count() < 2 {
        return Err(LineProblem::TooFewStops);
    }
    // The round: a loop as drawn; there and back is the stops out, then back the same way.
    let mut round: Vec<(Spot, u16)> = spots.iter().enumerate().map(|(i, s)| (*s, i as u16)).collect();
    if !looped {
        let back: Vec<(Spot, u16)> = round[1..round.len() - 1].iter().rev().copied().collect();
        round.extend(back);
    }
    let (dirs, ways) = directions(world, &round, fleet);
    // Legs from stop to stop, through the via points.
    let n = round.len();
    let first = round
        .iter()
        .position(|r| r.0.stop.is_some())
        .expect("two stops at least");
    let mut calls: Vec<(SpotStop, bool)> = Vec::new();
    let mut legs: Vec<Leg> = Vec::new();
    let mut cut: Vec<u16> = Vec::new();
    let mut problem: Option<LineProblem> = None;
    let mut k = first;
    loop {
        let spot = round[k].0;
        calls.push((spot.stop.expect("a stop"), dirs[k]));
        let mut leg = Leg::default();
        let mut ok = true;
        let mut j = k;
        loop {
            let next = (j + 1) % n;
            match &ways[j] {
                Some(w) => {
                    leg.route.extend_from_slice(&w.route);
                    leg.length += w.length;
                    leg.run_s += w.secs * balance::SCHEDULE_DRIVE_FACTOR;
                }
                None => {
                    ok = false;
                    if problem.is_none() {
                        let (a, b) = (round[j].0.pos, round[next].0.pos);
                        let at = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
                        problem = Some(if fleet.is_tram() {
                            LineProblem::NoTrack {
                                from: round[j].1,
                                to: round[next].1,
                                at,
                            }
                        } else {
                            LineProblem::NoWay {
                                from: round[j].1,
                                to: round[next].1,
                                at,
                                pedestrian: pedestrian_way(world, &round[j].0, dirs[j], &round[next].0, dirs[next]),
                            }
                        });
                    }
                }
            }
            j = next;
            if round[j].0.stop.is_some() {
                break;
            }
        }
        if !ok {
            cut.push(legs.len() as u16);
        }
        legs.push(leg);
        k = j;
        if k == first {
            break;
        }
    }
    // Drawing a line asks for a whole one; a road edit later may cut a leg of a line already made.
    if let Some(p) = problem {
        return Err(p);
    }
    let mut cost = new_stops
        .iter()
        .map(|n| balance::STOP_PRICE + if n.3 { balance::BAY_PRICE } else { 0 })
        .sum::<i64>();
    let mut vehicles = 0;
    if line.is_none() {
        let (_, cycle) = timetable(&legs);
        vehicles = (cycle / balance::NEW_LINE_HEADWAY_S).ceil().clamp(1.0, 12.0) as u8;
        cost += balance::LINE_PRICE + vehicles as i64 * fleet.price();
    }
    Ok(LineDraft {
        line,
        points: points.to_vec(),
        looped,
        new_stops,
        spots,
        calls,
        legs,
        cut,
        cost,
        vehicles,
        fleet,
    })
}

/// Would there be a way between two spots through pedestrian streets?
fn pedestrian_way(world: &World, a: &Spot, da: bool, b: &Spot, db: bool) -> bool {
    let (Some(from), Some(to)) = (
        route::At::on(&world.roads, a.segment, a.from_a, da),
        route::At::on(&world.roads, b.segment, b.from_a, db),
    ) else {
        return false;
    };
    route::way_between(world, from, to, Fleet::Bus).is_none()
        && route::way_between_any(&world.roads, from, to).is_some()
}

/// The direction each point of a round is served in and the way to the next: the round of least time, every way
/// tried in both directions at both ends (a way not found counts as very long, and stays `None`).
fn directions(world: &World, round: &[(Spot, u16)], fleet: Fleet) -> (Vec<bool>, Vec<Option<Way>>) {
    const NONE_S: f32 = 1.0e7;
    let n = round.len();
    // ways[k][da][db]: from point k in direction da to point k + 1 in direction db.
    let at = |k: usize, d: usize| route::At::on(&world.roads, round[k].0.segment, round[k].0.from_a, d == 0);
    let mut ways: Vec<[[Option<Way>; 2]; 2]> = Vec::with_capacity(n);
    for k in 0..n {
        let next = (k + 1) % n;
        let mut w: [[Option<Way>; 2]; 2] = Default::default();
        for (da, row) in w.iter_mut().enumerate() {
            for (db, cell) in row.iter_mut().enumerate() {
                *cell = match (at(k, da), at(next, db)) {
                    (Some(f), Some(t)) => route::way_between(world, f, t, fleet),
                    _ => None,
                };
            }
        }
        ways.push(w);
    }
    let secs = |w: &Option<Way>| w.as_ref().map_or(NONE_S, |w| w.secs);
    // Round with point 0 in direction d0: least time, by points in order.
    let mut best: Option<(f32, Vec<usize>)> = None;
    for d0 in 0..2 {
        let mut cost = [f32::INFINITY; 2];
        cost[d0] = 0.0;
        let mut back: Vec<[usize; 2]> = vec![[0; 2]; n];
        for k in 1..n {
            let mut next = [f32::INFINITY; 2];
            for db in 0..2 {
                for da in 0..2 {
                    let c = cost[da] + secs(&ways[k - 1][da][db]);
                    if c < next[db] {
                        next[db] = c;
                        back[k][db] = da;
                    }
                }
            }
            cost = next;
        }
        for (dl, &c) in cost.iter().enumerate() {
            let total = c + secs(&ways[n - 1][dl][d0]);
            if best.as_ref().is_none_or(|b| total < b.0) {
                let mut dirs = vec![0usize; n];
                dirs[n - 1] = dl;
                for k in (1..n).rev() {
                    dirs[k - 1] = back[k][dirs[k]];
                }
                dirs[0] = d0;
                best = Some((total, dirs));
            }
        }
    }
    let dirs = best.map(|b| b.1).unwrap_or_else(|| vec![0; n]);
    let chosen: Vec<Option<Way>> = (0..n).map(|k| ways[k][dirs[k]][dirs[(k + 1) % n]].clone()).collect();
    (dirs.iter().map(|&d| d == 0).collect(), chosen)
}

/// Timetable seconds at each call from the first, and for the round.
pub(crate) fn timetable(legs: &[Leg]) -> (Vec<f32>, f32) {
    let mut at = Vec::with_capacity(legs.len());
    let mut t = 0.0;
    for l in legs {
        at.push(t);
        t += l.run_s + balance::SCHEDULE_STOP_S;
    }
    (at, t)
}

/// What a checked transit command does (`command::Plan::Transit`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TransitPlan {
    Line(Box<LineDraft>),
    Track(Box<track::TrackDraft>),
    Service {
        line: LineId,
        vehicles: u8,
        fare: u16,
        fleet: Fleet,
        colour: u8,
        cost: i64,
    },
    Remove(LineId),
    Bay {
        stop: StopId,
        bay: bool,
        cost: i64,
    },
}

impl TransitPlan {
    pub(crate) fn cost(&self) -> i64 {
        match self {
            TransitPlan::Line(d) => d.cost,
            TransitPlan::Service { cost, .. } | TransitPlan::Bay { cost, .. } => *cost,
            TransitPlan::Remove(_) => 0,
            TransitPlan::Track(d) => d.cost,
        }
    }
}

/// Check a transit command (the same check for `preview` and `apply`).
pub(crate) fn plan(world: &World, cmd: &TransitCommand) -> Result<TransitPlan, LineProblem> {
    match cmd {
        TransitCommand::SetLine {
            line,
            points,
            looped,
            fleet,
        } => draft(world, *line, points, *looped, *fleet).map(|d| TransitPlan::Line(Box::new(d))),
        TransitCommand::LayTrack { points, kind } => {
            track::draft_track(world, points, *kind).map(|d| TransitPlan::Track(Box::new(d)))
        }
        &TransitCommand::SetService {
            line,
            vehicles,
            fare,
            fleet,
            colour,
        } => {
            let l = world.transit.lines.get(line).ok_or(LineProblem::NoSuchLine)?;
            if vehicles > balance::MAX_LINE_VEHICLES || fare > balance::MAX_FARE_CENTS || colour >= LINE_COLOURS {
                return Err(LineProblem::BadService);
            }
            if fleet.is_tram() != l.fleet.is_tram() {
                return Err(LineProblem::OtherFleet);
            }
            let more = if fleet == l.fleet {
                vehicles.saturating_sub(l.vehicles)
            } else {
                vehicles
            };
            Ok(TransitPlan::Service {
                line,
                vehicles,
                fare,
                fleet,
                colour,
                cost: more as i64 * fleet.price(),
            })
        }
        &TransitCommand::RemoveLine { line } => {
            world.transit.lines.get(line).ok_or(LineProblem::NoSuchLine)?;
            Ok(TransitPlan::Remove(line))
        }
        &TransitCommand::SetBay { stop, bay } => {
            let s = world.transit.stops.get(stop).ok_or(LineProblem::NoSuchStop)?;
            let cost = if bay && !s.bay { balance::BAY_PRICE } else { 0 };
            Ok(TransitPlan::Bay { stop, bay, cost })
        }
    }
}

/// How many line colours the interface has (`Line::colour` is below it).
pub const LINE_COLOURS: u8 = 12;

/// Carry out a checked transit command.
pub(crate) fn execute(world: &mut World, plan: TransitPlan) {
    world.economy.money -= plan.cost();
    match plan {
        TransitPlan::Line(d) => set_line(world, *d),
        TransitPlan::Service {
            line,
            vehicles,
            fare,
            fleet,
            colour,
            ..
        } => {
            let Some(l) = world.transit.lines.get_mut(line) else {
                return;
            };
            let refleet = l.fleet != fleet;
            l.vehicles = vehicles;
            l.fare = fare;
            l.fleet = fleet;
            l.colour = colour;
            if refleet {
                // The old fleet goes back to the depot as the new one comes out.
                bus::retire_fleet(world, line);
            }
            stops_changed(world);
        }
        TransitPlan::Remove(line) => remove_line(world, line),
        TransitPlan::Bay { stop, bay, .. } => {
            if let Some(s) = world.transit.stops.get_mut(stop) {
                s.bay = bay;
            }
            stops_changed(world);
        }
        TransitPlan::Track(d) => track::lay_track(world, &d),
    }
}

fn set_line(world: &mut World, d: LineDraft) {
    let now = world.time.tick;
    // New stops first.
    let mut made: Vec<StopId> = Vec::with_capacity(d.new_stops.len());
    for &(segment, from_a, pos, bay) in &d.new_stops {
        let seed = stop_seed(pos);
        let id = world.transit.stops.insert(Stop {
            pos,
            segment,
            from_a,
            bay,
            seed,
            queue: Vec::new(),
        });
        made.push(id);
    }
    let id_of = |s: SpotStop| match s {
        SpotStop::Old(o) => o,
        SpotStop::New(k) => made[k],
    };
    let points: Vec<LinePoint> = d
        .spots
        .iter()
        .map(|s| match s.stop {
            Some(st) => LinePoint::Stop(id_of(st)),
            None => LinePoint::Via(s.pos),
        })
        .collect();
    let calls: Vec<Call> = d
        .calls
        .iter()
        .map(|&(s, forward)| Call {
            stop: id_of(s),
            forward,
        })
        .collect();
    let (at_s, cycle_s) = timetable(&d.legs);
    let plan = LinePlan {
        calls,
        legs: d.legs,
        cut: d.cut,
        at_s,
        cycle_s,
    };
    match d.line {
        Some(id) => {
            let Some(l) = world.transit.lines.get_mut(id) else {
                return;
            };
            let old = std::mem::replace(&mut l.plan, plan);
            l.points = points;
            l.looped = d.looped;
            replanned(world, id, &old);
        }
        None => {
            let number = free_number(world);
            world.transit.lines.insert(Line {
                number,
                colour: ((number as u32 - 1) % LINE_COLOURS as u32) as u8,
                points,
                looped: d.looped,
                vehicles: d.vehicles,
                fare: balance::DEFAULT_FARE_CENTS,
                fleet: d.fleet,
                plan,
                today: LineDay {
                    peak_call: u16::MAX,
                    ..LineDay::default()
                },
                yesterday: LineDay::default(),
                dispatched: now.saturating_sub(1 << 20),
            });
        }
    }
    drop_unused_stops(world);
    stops_changed(world);
}

/// The lowest number no line has.
fn free_number(world: &World) -> u16 {
    let mut n = 1;
    while world.transit.lines.values().any(|l| l.number == n) {
        n += 1;
    }
    n
}

/// A stop's seed from where it stands (no random draw: the planner's copy of the world makes the same stop).
fn stop_seed(pos: [f32; 2]) -> u32 {
    let mut x = (pos[0].to_bits() ^ pos[1].to_bits().rotate_left(13)).wrapping_mul(0x9E37_79B9);
    x ^= x >> 15;
    x.wrapping_mul(0x85EB_CA6B)
}

fn remove_line(world: &mut World, line: LineId) {
    ride::line_gone(world, line);
    bus::line_gone(world, line);
    world.transit.lines.remove(line);
    drop_unused_stops(world);
    stops_changed(world);
}

/// Stops no line calls at go (anyone still waiting there goes on without).
fn drop_unused_stops(world: &mut World) {
    let used: std::collections::BTreeSet<StopId> = world
        .transit
        .lines
        .values()
        .flat_map(|l| l.stops().collect::<Vec<_>>())
        .collect();
    let gone: Vec<StopId> = world.transit.stops.keys().filter(|s| !used.contains(s)).collect();
    for s in gone {
        ride::stop_gone(world, s);
        world.transit.stops.remove(s);
    }
}

/// After stops or lines changed: the tables follow (and the kerb at stops is cleared of parked cars at the next
/// step, `parking::ensure`).
pub(crate) fn stops_changed(world: &mut World) {
    world.transit.version += 1;
    world.transit.cache.clear();
}

/// A line's plan changed (`old` was the one before): its vehicles and riders find their calls in the new one.
pub(crate) fn replanned(world: &mut World, line: LineId, old: &LinePlan) {
    let Some(l) = world.transit.lines.get(line) else {
        return;
    };
    let new = l.plan.clone();
    // Call `i` of the old plan in the new one: the same stop served the same way, the first such after the last
    // one matched.
    let map: Vec<Option<u16>> = old
        .calls
        .iter()
        .map(|c| new.calls.iter().position(|n| n == c).map(|p| p as u16))
        .collect();
    bus::remap(world, line, &map);
    ride::remap(world, line, &map);
}

// ------------------------------------------------------------- road edits ----

/// The roads changed (`change`: what changed, `None` when not known): stops on changed roads are found on the
/// roads again, lines whose legs or stops were touched are planned again; what cannot be mended is cut, and the
/// player is told. Only the stops and lines on changed roads are looked at (`table::Cache` indexes them).
pub(crate) fn roads_changed(world: &mut World, change: Option<&crate::derived::RoadChange>) {
    track::follow_roads(world, change);
    if world.transit.lines.is_empty() && world.transit.stops.is_empty() {
        return;
    }
    let (stops, mut lines): (Vec<StopId>, std::collections::BTreeSet<LineId>) = match change {
        Some(ch) => {
            let t = &world.transit;
            let mut stops: Vec<StopId> = Vec::new();
            let mut lines = std::collections::BTreeSet::new();
            for &s in &ch.segments {
                stops.extend(t.cache.stops_on(t, s));
                lines.extend(t.cache.lines_on(t, s));
            }
            // Stops whose road went (a removed piece is in the change too, but its index entry may be stale).
            stops.sort();
            stops.dedup();
            (stops, lines)
        }
        None => (
            world.transit.stops.keys().collect(),
            world.transit.lines.keys().collect(),
        ),
    };
    // Lines that were cut try again on any edit.
    lines.extend(
        world
            .transit
            .lines
            .iter()
            .filter(|(_, l)| !l.plan.cut.is_empty())
            .map(|(id, _)| id),
    );
    let mut lost: Vec<StopId> = Vec::new();
    for s in stops {
        let Some(st) = world.transit.stops.get(s) else { continue };
        let pos = st.pos;
        // Still on its road where it was (a road changed elsewhere along it, a split leaving it on the half that
        // kept the id): it stays exactly as it is.
        let kept =
            world.roads.segments.get(st.segment).is_some_and(|seg| {
                st.from_a <= seg.length && crate::geom::dist(seg.pose(st.from_a, 0.0).pos, pos) < 0.05
            });
        if kept {
            for (l, line) in world.transit.lines.iter() {
                if line.stops().any(|x| x == s) {
                    lines.insert(l);
                }
            }
            continue;
        }
        let found = world
            .roads
            .nearest_segment(pos, balance::STOP_SNAP_M)
            .filter(|&(seg, _, _)| world.roads.segments[seg].kind != RoadKind::Highway);
        match found {
            Some((seg, d, _)) => {
                let st = &mut world.transit.stops[s];
                st.segment = seg;
                st.from_a = d;
            }
            None => lost.push(s),
        }
        for (l, line) in world.transit.lines.iter() {
            if line.stops().any(|x| x == s) {
                lines.insert(l);
            }
        }
    }
    for &s in &lost {
        let pos = world.transit.stops[s].pos;
        let ids: Vec<LineId> = world.transit.lines.keys().collect();
        for l in ids {
            let line = &mut world.transit.lines[l];
            if line.stops().any(|x| x == s) {
                line.points.retain(|p| *p != LinePoint::Stop(s));
                let (number, tick) = (line.number, world.time.tick);
                world.transit.notice(Notice {
                    line: l,
                    number,
                    at: pos,
                    what: NoticeKind::StopLost,
                    tick,
                });
            }
        }
    }
    replan_lines(world, lines);
    if !lost.is_empty() {
        drop_unused_stops(world);
    }
    stops_changed(world);
}

/// Plan these lines again where their plans no longer hold (on the roads and, for trams, on track): re-routed,
/// mended, or cut where there is no way; the player is told.
fn replan_lines(world: &mut World, lines: std::collections::BTreeSet<LineId>) {
    for l in lines {
        let Some(line) = world.transit.lines.get(l) else {
            continue;
        };
        // A plan that still runs is kept (as a car keeps its route: a new road is not looked at until the line is
        // changed); only a broken one is planned again.
        // (A stop lost from the line's points is still a call of the old plan:
        // that plan does not hold.)
        if line.plan.cut.is_empty()
            && plan_holds(world, line)
            && line.stops().all(|s| world.transit.stops.contains_key(s))
            && line.plan.calls.iter().all(|c| line.stops().any(|s| s == c.stop))
        {
            continue;
        }
        let (points, looped, was_cut, number) =
            (line.points.clone(), line.looped, !line.plan.cut.is_empty(), line.number);
        let old = line.plan.clone();
        let refs: Vec<PointRef> = points
            .iter()
            .map(|p| match *p {
                LinePoint::Stop(s) => PointRef::Stop(StopRef::At(s)),
                LinePoint::Via(v) => PointRef::Via(v),
            })
            .collect();
        let tick = world.time.tick;
        match replan_points(world, l, &refs, looped) {
            Ok(plan) => {
                let changed = plan.legs != old.legs || plan.calls != old.calls;
                world.transit.lines[l].plan = plan;
                if changed {
                    replanned(world, l, &old);
                }
                if was_cut || changed {
                    let at = world
                        .transit
                        .stops
                        .get(world.transit.lines[l].plan.calls[0].stop)
                        .map_or([0.0; 2], |s| s.pos);
                    world.transit.notice(Notice {
                        line: l,
                        number,
                        at,
                        what: if was_cut {
                            NoticeKind::Mended
                        } else {
                            NoticeKind::Rerouted
                        },
                        tick,
                    });
                }
            }
            Err(p) => {
                // Not runnable: every leg that uses a road that went is cut; it waits for the roads to be mended.
                let at = p.at().unwrap_or([0.0; 2]);
                let line = &mut world.transit.lines[l];
                let (roads, tracks) = (&world.roads, &world.transit.tracks);
                let tram = line.fleet.is_tram();
                let mut cut: Vec<u16> = line
                    .plan
                    .legs
                    .iter()
                    .enumerate()
                    .filter(|(_, leg)| {
                        leg.route
                            .iter()
                            .any(|s| !roads.segments.contains_key(*s) || tram && !tracks.contains_key(s))
                    })
                    .map(|(i, _)| i as u16)
                    .collect();
                if cut.is_empty() {
                    cut.push(0);
                }
                line.plan.cut = cut;
                if !was_cut {
                    world.transit.notice(Notice {
                        line: l,
                        number,
                        at,
                        what: NoticeKind::Cut,
                        tick,
                    });
                }
                bus::line_cut(world, l);
            }
        }
    }
}

/// Track was lifted from `pieces`: the tram lines over them are planned again (or cut).
pub(crate) fn replan_tram_lines(world: &mut World, pieces: &[SegmentId]) {
    let lines: std::collections::BTreeSet<LineId> = world
        .transit
        .lines
        .iter()
        .filter(|(_, l)| {
            l.fleet.is_tram()
                && (l
                    .plan
                    .legs
                    .iter()
                    .any(|leg| leg.route.iter().any(|s| pieces.contains(s)))
                    || l.stops()
                        .any(|st| world.transit.stops.get(st).is_some_and(|x| pieces.contains(&x.segment))))
        })
        .map(|(id, _)| id)
        .collect();
    replan_lines(world, lines);
    stops_changed(world);
}

/// A line's plan for these points now, keeping its stops (no new ones are made).
fn replan_points(world: &World, line: LineId, points: &[PointRef], looped: bool) -> Result<LinePlan, LineProblem> {
    let d = draft(world, Some(line), points, looped, Fleet::Bus)?;
    let calls = d
        .calls
        .iter()
        .map(|&(s, forward)| Call {
            stop: match s {
                SpotStop::Old(o) => o,
                SpotStop::New(_) => unreachable!("points name existing stops"),
            },
            forward,
        })
        .collect();
    let (at_s, cycle_s) = timetable(&d.legs);
    Ok(LinePlan {
        calls,
        legs: d.legs,
        cut: d.cut,
        at_s,
        cycle_s,
    })
}

/// What drawing a line would make (`Preview::line`): the way of every leg (points along the roads, on the side
/// of travel), the stops (position, new), the timetable's round, the vehicles a new line starts with.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LinePreview {
    pub legs: Vec<Vec<[f32; 2]>>,
    pub stops: Vec<([f32; 2], bool)>,
    pub cycle_s: f32,
    pub length_m: f32,
    pub vehicles: u8,
}

/// The preview of a checked transit command (drawing a line, laying track: the road pieces along the way).
pub(crate) fn line_preview(world: &World, p: &TransitPlan) -> Option<LinePreview> {
    if let TransitPlan::Track(d) = p {
        let mut legs = Vec::new();
        let mut length_m = 0.0;
        for &s in &d.way {
            let Some(seg) = world.roads.segments.get(s) else {
                continue;
            };
            let n = ((seg.length / 6.0).ceil() as usize).max(1);
            legs.push(
                (0..=n)
                    .map(|i| seg.pose(seg.length * i as f32 / n as f32, 0.0).pos)
                    .collect(),
            );
            length_m += seg.length;
        }
        return Some(LinePreview {
            legs,
            length_m,
            ..LinePreview::default()
        });
    }
    let TransitPlan::Line(d) = p else { return None };
    let at = |s: SpotStop| -> (SegmentId, f32, [f32; 2]) {
        match s {
            SpotStop::Old(o) => {
                let st = &world.transit.stops[o];
                (st.segment, st.from_a, st.pos)
            }
            SpotStop::New(k) => (d.new_stops[k].0, d.new_stops[k].1, d.new_stops[k].2),
        }
    };
    let n = d.calls.len();
    let mut legs = Vec::with_capacity(n);
    for (i, leg) in d.legs.iter().enumerate() {
        let (a, fa) = d.calls[i];
        let (b, _) = d.calls[(i + 1) % n];
        let (sa, da, _) = at(a);
        let (_, db, _) = at(b);
        legs.push(leg_points(world, (sa, da, fa), &leg.route, db, 3.5, 6.0));
    }
    let mut stops: Vec<([f32; 2], bool)> = Vec::new();
    for s in d.spots.iter().filter_map(|s| s.stop) {
        let e = (at(s).2, matches!(s, SpotStop::New(_)));
        if !stops.contains(&e) {
            stops.push(e);
        }
    }
    let (_, cycle_s) = timetable(&d.legs);
    let vehicles = match d.line {
        Some(l) => world.transit.lines.get(l).map_or(0, |l| l.vehicles),
        None => d.vehicles,
    };
    Some(LinePreview {
        legs,
        stops,
        cycle_s,
        length_m: d.legs.iter().map(|l| l.length).sum(),
        vehicles,
    })
}

/// Does a line's plan still run on the roads as they are: every call's stop where the plan has it, every leg's
/// roads there and joined end to end, from its call's road the right way round to the next call's?
pub(crate) fn plan_holds(world: &World, line: &Line) -> bool {
    let p = &line.plan;
    let n = p.calls.len();
    if n == 0 || p.legs.len() != n {
        return false;
    }
    let roads = &world.roads;
    // A tram line's stops and legs on track.
    if line.fleet.is_tram() {
        let on = |s: &SegmentId| world.transit.tracks.contains_key(s);
        if !p.legs.iter().all(|l| l.route.iter().all(on))
            || !p
                .calls
                .iter()
                .all(|c| world.transit.stops.get(c.stop).is_some_and(|s| on(&s.segment)))
        {
            return false;
        }
    }
    for (i, leg) in p.legs.iter().enumerate() {
        let (a, b) = (p.calls[i], p.calls[(i + 1) % n]);
        let (Some(sa), Some(sb)) = (world.transit.stops.get(a.stop), world.transit.stops.get(b.stop)) else {
            return false;
        };
        let Some(seg) = roads.segments.get(sa.segment) else {
            return false;
        };
        if leg.route.is_empty() {
            // Further along the same road, the same way.
            let ahead = if a.forward {
                sb.from_a >= sa.from_a
            } else {
                sb.from_a <= sa.from_a
            };
            if sa.segment != sb.segment || a.forward != b.forward || !ahead {
                return false;
            }
            continue;
        }
        let mut node = if a.forward { seg.b } else { seg.a };
        for (k, &r) in leg.route.iter().enumerate() {
            let Some(rs) = roads.segments.get(r) else {
                return false;
            };
            let fwd = if rs.a == node {
                true
            } else if rs.b == node {
                false
            } else {
                return false;
            };
            if k + 1 == leg.route.len() && (r != sb.segment || fwd != b.forward) {
                return false;
            }
            node = if fwd { rs.b } else { rs.a };
        }
    }
    true
}

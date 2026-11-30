//! The scripted cities' public transport player: a depot near the highway, then lines laid over the town as a
//! sensible player would (stops about every `STOP_SPACING_M` on the streets and avenues, lines across the town
//! through its centre, so they cross and people can change), vehicles added where they run full and taken off where
//! they run empty. Once it can afford it, the busiest of those lines becomes a tram line: track along it (a
//! reserved strip on avenues, in the street elsewhere), a tram depot near the highway with track to the line.
//! Every change goes through commands.

use crate::transit::{Fleet, LineId, PointRef, StopRef, TrackKind, TransitCommand};
use crate::{Command, Facility, RoadKind, World, balance, geom};

/// Stops about this far apart, metres.
pub const STOP_SPACING_M: f32 = 180.0;
/// A line stops about this often, metres.
pub const STOP_GAP_M: f32 = 230.0;
/// Bands of lines this wide, metres.
pub const BAND_M: f32 = 420.0;
/// A tram line stops about this often, metres.
pub const TRAM_STOP_GAP_M: f32 = 320.0;
/// The player lays a tram line once it has this much money (track, a depot, trams).
pub const TRAM_MONEY: i64 = 260_000;

/// Places for stops on the roads: the middle of every street and avenue long enough for one, then about one every
/// `spacing` metres of those (the first found in position order).
pub fn stop_places(w: &World, spacing: f32) -> Vec<[f32; 2]> {
    let mut cand: Vec<[f32; 2]> = Vec::new();
    for (id, s) in w.roads.segments.iter() {
        if !matches!(s.kind, RoadKind::Street | RoadKind::Avenue) || !w.cache_connected(id) {
            continue;
        }
        // The middle, then every 120 m either side of it while there is room.
        let mid = s.length * 0.5;
        for k in 0..8 {
            let off = (k / 2 + k % 2) as f32 * 120.0 * if k % 2 == 0 { 1.0 } else { -1.0 };
            let d = mid + off;
            if d < 0.0 || d > s.length {
                continue;
            }
            if crate::transit::stop_room(w, id, d, Fleet::Bus).is_ok() {
                cand.push(s.pose(d, 0.0).pos);
            }
        }
    }
    cand.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
    let mut out: Vec<[f32; 2]> = Vec::new();
    for p in cand {
        if out.iter().all(|q| geom::dist(*q, p) >= spacing) {
            out.push(p);
        }
    }
    out
}

/// Lines over `stops`: east-west in bands `band` metres wide (stops in each band west to east), then north-south
/// the same way; each run there and back. Bands with fewer than three stops make no line.
pub fn line_layouts(stops: &[[f32; 2]], band: f32) -> Vec<Vec<[f32; 2]>> {
    let mut out = Vec::new();
    for axis in [1usize, 0] {
        let mut bands: std::collections::BTreeMap<i32, Vec<[f32; 2]>> = std::collections::BTreeMap::new();
        for &p in stops {
            bands.entry((p[axis] / band).floor() as i32).or_default().push(p);
        }
        for (_, mut b) in bands {
            if b.len() < 3 {
                continue;
            }
            let other = 1 - axis;
            b.sort_by(|a, c| a[other].total_cmp(&c[other]));
            out.push(b);
        }
    }
    out
}

/// The town's centre for lines: where its shops and offices are (job places by use weighted), else the middle of
/// its buildings.
pub fn town_centre(w: &World) -> [f32; 2] {
    let (mut sx, mut sy, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for b in w.buildings.values() {
        let jobs = b.uses.workers_in(crate::Business::Commercial) as f64 + 0.2;
        let c = b.center();
        sx += c[0] as f64 * jobs;
        sy += c[1] as f64 * jobs;
        n += jobs;
    }
    if n == 0.0 {
        return [crate::MAP_SIZE_M * 0.5; 2];
    }
    [(sx / n) as f32, (sy / n) as f32]
}

/// Lines across the town through its centre: the stops in eight sectors round `centre`, each line from the far
/// end of one sector through the centre's stop to the far end of the opposite one (four lines, all meeting in the
/// middle, so a change there reaches anywhere). Sectors with fewer than two stops leave a shorter line.
pub fn radial_layouts(stops: &[[f32; 2]], centre: [f32; 2]) -> Vec<Vec<[f32; 2]>> {
    let Some(&hub) = stops
        .iter()
        .min_by(|a, b| geom::dist(**a, centre).total_cmp(&geom::dist(**b, centre)))
    else {
        return Vec::new();
    };
    let sector = |p: [f32; 2]| -> usize {
        let a = (p[1] - centre[1]).atan2(p[0] - centre[0]);
        let k = ((a / std::f32::consts::TAU * 8.0).round() as i32).rem_euclid(8);
        k as usize
    };
    let mut by: [Vec<[f32; 2]>; 8] = Default::default();
    for &p in stops {
        if p != hub {
            by[sector(p)].push(p);
        }
    }
    for v in by.iter_mut() {
        v.sort_by(|a, b| geom::dist(*a, centre).total_cmp(&geom::dist(*b, centre)));
    }
    let mut out = Vec::new();
    for k in 0..4 {
        let (a, b) = (&by[k], &by[k + 4]);
        if a.len() + b.len() < 2 {
            continue;
        }
        let mut line: Vec<[f32; 2]> = a.iter().rev().copied().collect();
        line.push(hub);
        line.extend(b.iter().copied());
        out.push(line);
    }
    out
}

/// Draw a line through `stops` (there and back), dropping stops it cannot reach until it can or fewer than three
/// are left. The line made, if any.
pub fn draw_line(w: &mut World, stops: &[[f32; 2]]) -> Option<LineId> {
    draw_line_as(w, None, stops)
}

/// [`draw_line`], or line `line`'s route anew through `stops` (it keeps its buses).
pub fn draw_line_as(w: &mut World, line: Option<LineId>, stops: &[[f32; 2]]) -> Option<LineId> {
    draw_fleet(w, line, stops, Fleet::Bus)
}

/// [`draw_line_as`] for a new line of `fleet`.
pub fn draw_fleet(w: &mut World, line: Option<LineId>, stops: &[[f32; 2]], fleet: Fleet) -> Option<LineId> {
    let mut pts: Vec<[f32; 2]> = stops.to_vec();
    for _ in 0..stops.len() {
        if pts.len() < 3 {
            return None;
        }
        let points: Vec<PointRef> = pts
            .iter()
            .map(|&pos| PointRef::Stop(StopRef::New { pos, bay: true }))
            .collect();
        let before: Vec<LineId> = w.transit.lines.keys().collect();
        let cmd = Command::Transit(TransitCommand::SetLine {
            line,
            points,
            looped: false,
            fleet,
        });
        match w.apply(cmd) {
            Ok(_) => return line.or_else(|| w.transit.lines.keys().find(|k| !before.contains(k))),
            Err(crate::CommandError::Transit(crate::transit::LineProblem::NoWay { to, .. })) => {
                pts.remove((to as usize).min(pts.len() - 1));
            }
            Err(crate::CommandError::Transit(crate::transit::LineProblem::NoTrack { to, .. })) => {
                pts.remove((to as usize).min(pts.len() - 1));
            }
            Err(crate::CommandError::Transit(crate::transit::LineProblem::BadStop { point, .. })) => {
                pts.remove((point as usize).min(pts.len() - 1));
            }
            Err(_) => return None,
        }
    }
    None
}

/// Stops in between where two stops of a line are far apart: candidate places (`pool`) near the straight way
/// between them, about `spacing` apart, in order along it (as a real line stops every few hundred metres).
pub fn densify(stops: &[[f32; 2]], pool: &[[f32; 2]], spacing: f32) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = Vec::new();
    for (k, &a) in stops.iter().enumerate() {
        out.push(a);
        let Some(&b) = stops.get(k + 1) else { break };
        let len = geom::dist(a, b);
        if len < spacing * 1.6 {
            continue;
        }
        let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let mut between: Vec<(f32, [f32; 2])> = pool
            .iter()
            .filter_map(|&p| {
                let v = [p[0] - a[0], p[1] - a[1]];
                let along = v[0] * d[0] + v[1] * d[1];
                let side = (v[0] * d[1] - v[1] * d[0]).abs();
                (along > spacing * 0.7 && along < len - spacing * 0.7 && side < spacing * 0.5).then_some((along, p))
            })
            .collect();
        between.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut last = 0.0;
        for (along, p) in between {
            if along - last >= spacing && len - along >= spacing * 0.7 {
                out.push(p);
                last = along;
            }
        }
    }
    out
}

/// A depot near the highway, if the town has none.
pub fn ensure_depot(w: &mut World) -> bool {
    if !crate::transit::depots(w, crate::transit::Fleet::Bus).is_empty() {
        return true;
    }
    matches!(super::place_near_highway(w, Facility::BusDepot), Ok(true))
}

/// Track along `stops` (a reserved strip on avenues), a tram depot near an end of it joined to the nearer end by
/// track in the street, and a tram line through the stops. The line, if all of it could be made.
pub fn make_tram_line(w: &mut World, stops: &[[f32; 2]]) -> Option<LineId> {
    if stops.len() < 3 {
        return None;
    }
    let lay = |w: &mut World, points: Vec<[f32; 2]>, kind: TrackKind| {
        let r = w.apply(Command::Transit(TransitCommand::LayTrack {
            points,
            kind: Some(kind),
        }));
        matches!(
            r,
            Ok(_)
                | Err(crate::CommandError::Transit(
                    crate::transit::LineProblem::NothingToChange
                ))
        )
    };
    if !lay(w, stops.to_vec(), TrackKind::Reserved) {
        return None;
    }
    // The depot near an end of the line (the town's edge), off the highway.
    if crate::transit::depots(w, Fleet::Tram).is_empty()
        && !matches!(
            super::utilities::place_near(w, Facility::TramDepot, stops[0], 400.0),
            Ok(true)
        )
        && !matches!(
            super::utilities::place_near(w, Facility::TramDepot, stops[stops.len() - 1], 400.0),
            Ok(true)
        )
    {
        return None;
    }
    let depot = crate::transit::depots(w, Fleet::Tram).into_iter().next()?;
    // Where the depot's drive meets its road.
    let drive = crate::services::drive_point(w.buildings.get(depot)?);
    let at = w.cache.access_near(&w.roads, drive)?;
    let gate = w.roads.segments.get(at.segment)?.pose(at.from_a, 0.0).pos;
    let end = *[stops[0], stops[stops.len() - 1]]
        .iter()
        .min_by(|a, b| geom::dist(**a, gate).total_cmp(&geom::dist(**b, gate)))?;
    if !lay(w, vec![gate, end], TrackKind::Street) {
        return None;
    }
    draw_fleet(w, None, stops, Fleet::Tram)
}

/// The tram's way across the town: along the straight run of avenues nearest the centre, carried on straight along
/// whatever road follows at each end (a kilometre at least), else straight across from one end of `layout` to the
/// other; its stops from `pool` on that way, about `gap` metres apart, in order.
pub fn tram_corridor(w: &World, layout: &[[f32; 2]], pool: &[[f32; 2]], centre: [f32; 2], gap: f32) -> Vec<[f32; 2]> {
    // The avenue run through the avenue piece nearest the centre, straight on at each end.
    let mut run: Vec<crate::SegmentId> = Vec::new();
    let start = w
        .roads
        .segments
        .iter()
        .filter(|(id, s)| s.kind == RoadKind::Avenue && w.cache_connected(*id))
        .min_by(|a, b| {
            let d = |s: &crate::RoadSegment| geom::dist(s.pose(s.length * 0.5, 0.0).pos, centre);
            d(a.1).total_cmp(&d(b.1)).then(a.0.cmp(&b.0))
        })
        .map(|(id, _)| id);
    if let Some(s0) = start {
        run.push(s0);
        let s = &w.roads.segments[s0];
        for end in [s.a, s.b] {
            let (mut at, mut came) = (end, s0);
            while let Some(node) = w.roads.nodes.get(at) {
                let next = node.segments.iter().copied().find(|&x| {
                    x != came
                        && !run.contains(&x)
                        && w.cache_connected(x)
                        && w.roads.segments.get(x).is_some_and(|q| {
                            let (da, db) = (w.roads.segments[came].dir_from(at), q.dir_from(at));
                            q.kind != RoadKind::Highway && da[0] * db[0] + da[1] * db[1] < -0.94
                        })
                });
                let Some(x) = next else { break };
                run.push(x);
                at = w.roads.segments[x].other(at);
                came = x;
            }
        }
    }
    let run_len: f32 = run.iter().map(|&s| w.roads.segments[s].length).sum();
    let (a, b, on): ([f32; 2], [f32; 2], Box<dyn Fn([f32; 2]) -> bool>) = if run_len >= 1000.0 {
        let ends: Vec<[f32; 2]> = run
            .iter()
            .flat_map(|&s| {
                let q = &w.roads.segments[s];
                [w.roads.nodes[q.a].pos, w.roads.nodes[q.b].pos]
            })
            .collect();
        // The two ends farthest apart.
        let mut best = (0.0, ends[0], ends[0]);
        for &p in &ends {
            for &q in &ends {
                if geom::dist(p, q) > best.0 {
                    best = (geom::dist(p, q), p, q);
                }
            }
        }
        let run2 = run.clone();
        (
            best.1,
            best.2,
            Box::new(move |p: [f32; 2]| {
                w.roads
                    .nearest_segment(p, 4.0)
                    .is_some_and(|(s, _, _)| run2.contains(&s))
            }),
        )
    } else {
        let (Some(&a), Some(&b)) = (layout.first(), layout.last()) else {
            return Vec::new();
        };
        (a, b, Box::new(|_: [f32; 2]| true))
    };
    let len = geom::dist(a, b).max(1.0);
    let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let mut cand: Vec<(f32, [f32; 2])> = pool
        .iter()
        .filter_map(|&p| {
            let v = [p[0] - a[0], p[1] - a[1]];
            let along = v[0] * d[0] + v[1] * d[1];
            let side = (v[0] * d[1] - v[1] * d[0]).abs();
            (along > -20.0 && along < len + 20.0 && side < 40.0 && on(p)).then_some((along, p))
        })
        .collect();
    cand.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<[f32; 2]> = Vec::new();
    let mut last = f32::NEG_INFINITY;
    for (along, p) in cand {
        if along - last >= gap {
            out.push(p);
            last = along;
        }
    }
    out
}

/// What the transit player does (`keep_transit`).
#[derive(Debug, Clone, Default)]
pub struct TransitPlayer {
    /// Residents when the lines were last laid out.
    laid_at: u32,
    /// Day the vehicles were last looked at.
    tuned_day: u32,
    /// Trams too: the first line across the centre becomes a tram line once there is money for it.
    pub trams: bool,
}

impl TransitPlayer {
    /// Once the town has `from` residents and money beyond `reserve`: a depot, then lines over the town, laid out
    /// again when it has grown by half since; once a day, a vehicle more on lines that ran full and one less on
    /// lines that ran nearly empty. Returns the lines opened.
    pub fn act(&mut self, w: &mut World, from: u32, reserve: i64) -> usize {
        let pop = w.stats.population;
        if pop < from {
            return 0;
        }
        let mut opened = 0;
        let grown = self.laid_at == 0 || pop as f32 > self.laid_at as f32 * 1.5;
        if grown && w.economy.money > reserve + 30_000 && ensure_depot(w) {
            opened = self.lay_out(w);
            self.laid_at = pop;
        }
        if w.time.day != self.tuned_day && w.time.hour() > 1.0 {
            self.tuned_day = w.time.day;
            tune(w, reserve);
        }
        opened
    }

    /// Lines over the whole town anew: the old ones go (people on them go on without), new ones come.
    fn lay_out(&mut self, w: &mut World) -> usize {
        w.cache.ensure_roads(&w.roads, w.versions.roads);
        // The lines there are run on new routes (keeping their buses); new ones are opened, ones left over go.
        // (A tram line stays as it is: its track is laid.)
        let mut old: Vec<LineId> = w
            .transit
            .lines
            .iter()
            .filter(|(_, l)| !l.fleet.is_tram())
            .map(|(id, _)| id)
            .collect();
        old.reverse();
        let mut tram = w.transit.lines.values().any(|l| l.fleet.is_tram()) || !self.trams;
        let stops = stop_places(w, STOP_SPACING_M);
        let pool = stop_places(w, 60.0);
        let mut n = 0;
        let centre = town_centre(w);
        let mut layouts = radial_layouts(&stops, centre);
        // The longest first: the tram's, once there is money for track along it.
        layouts.sort_by(|a, b| b.len().cmp(&a.len()));
        for layout in layouts {
            if !tram && w.economy.money > TRAM_MONEY {
                tram = true;
                let way = tram_corridor(w, &layout, &pool, centre, TRAM_STOP_GAP_M);
                if make_tram_line(w, &way).is_some() {
                    n += 1;
                    continue;
                }
            }
            let layout = densify(&layout, &pool, STOP_GAP_M);
            let line = old.pop();
            if draw_line_as(w, line, &layout).is_some() {
                n += 1;
            } else if let Some(l) = line {
                let _ = w.apply(Command::Transit(TransitCommand::RemoveLine { line: l }));
            }
        }
        for l in old {
            let _ = w.apply(Command::Transit(TransitCommand::RemoveLine { line: l }));
        }
        n
    }
}

/// A vehicle more on each line whose fullest vehicle yesterday was over 85 % full or left people behind, one less
/// on each line whose fullest was under a quarter full (at least two).
pub fn tune(w: &mut World, reserve: i64) {
    let ids: Vec<LineId> = w.transit.lines.keys().collect();
    for l in ids {
        let line = &w.transit.lines[l];
        let cap = line.fleet.capacity() as f32;
        let y = line.yesterday;
        let full = y.peak_load as f32 > cap * 0.85 || y.left_behind > 0;
        let empty = (y.peak_load as f32) < cap * 0.25 && y.riders > 0;
        let v = if full && w.economy.money > reserve + line.fleet.price() {
            (line.vehicles + 1).min(balance::MAX_LINE_VEHICLES)
        } else if empty {
            line.vehicles.saturating_sub(1).max(2)
        } else {
            continue;
        };
        if v == line.vehicles {
            continue;
        }
        let cmd = Command::Transit(TransitCommand::SetService {
            line: l,
            vehicles: v,
            fare: line.fare,
            fleet: line.fleet,
            colour: line.colour,
        });
        let _ = w.apply(cmd);
    }
}

impl World {
    /// Is segment `s` connected to the highway (the town's network)?
    pub(crate) fn cache_connected(&self, s: crate::SegmentId) -> bool {
        self.roads
            .segments
            .get(s)
            .is_some_and(|seg| self.cache.node_reached(seg.a))
    }
}

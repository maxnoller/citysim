//! The scripted cities' public transport player: a depot near the highway, then lines laid over the town as a
//! sensible player would (stops about every `STOP_SPACING_M` on the streets and avenues, lines across the town in
//! bands east-west and north-south, so they cross and people can change), vehicles added where they run full and
//! taken off where they run empty. Every change goes through commands.

use crate::transit::{Fleet, LineId, PointRef, StopRef, TransitCommand};
use crate::{Command, Facility, RoadKind, World, balance, geom};

/// Stops about this far apart, metres.
pub const STOP_SPACING_M: f32 = 300.0;
/// Bands of lines this wide, metres.
pub const BAND_M: f32 = 420.0;

/// Places for stops on the roads: the middle of every street and avenue long enough for one, then about one every
/// `spacing` metres of those (the first found in position order).
pub fn stop_places(w: &World, spacing: f32) -> Vec<[f32; 2]> {
    let mut cand: Vec<[f32; 2]> = w
        .roads
        .segments
        .iter()
        .filter(|(_, s)| matches!(s.kind, RoadKind::Street | RoadKind::Avenue))
        .filter_map(|(id, s)| {
            let d = s.length * 0.5;
            crate::transit::stop_room(w, id, d, Fleet::Bus).ok()?;
            w.cache_connected(id).then(|| s.pose(d, 0.0).pos)
        })
        .collect();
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

/// Draw a line through `stops` (there and back), dropping stops it cannot reach until it can or fewer than three
/// are left. The line made, if any.
pub fn draw_line(w: &mut World, stops: &[[f32; 2]]) -> Option<LineId> {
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
            line: None,
            points,
            looped: false,
        });
        match w.apply(cmd) {
            Ok(_) => return w.transit.lines.keys().find(|k| !before.contains(k)),
            Err(crate::CommandError::Transit(crate::transit::LineProblem::NoWay { to, .. })) => {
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

/// A depot near the highway, if the town has none.
pub fn ensure_depot(w: &mut World) -> bool {
    if !crate::transit::depots(w).is_empty() {
        return true;
    }
    matches!(super::place_near_highway(w, Facility::BusDepot), Ok(true))
}

/// What the transit player does (`keep_transit`).
#[derive(Debug, Clone, Default)]
pub struct TransitPlayer {
    /// Residents when the lines were last laid out.
    laid_at: u32,
    /// Day the vehicles were last looked at.
    tuned_day: u32,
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
        let old: Vec<LineId> = w.transit.lines.keys().collect();
        for l in old {
            let _ = w.apply(Command::Transit(TransitCommand::RemoveLine { line: l }));
        }
        let stops = stop_places(w, STOP_SPACING_M);
        let mut n = 0;
        for layout in line_layouts(&stops, BAND_M) {
            if draw_line(w, &layout).is_some() {
                n += 1;
            }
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

//! Tram track: laid along road pieces, either in the street (the tram shares a lane with cars: the kerb lane of a
//! street, the inner lane of an avenue) or on a reserved strip in an avenue's middle (its two inner lanes and the
//! median between them: cars keep to the outer lanes there, `drive::lanes`). Track is a property of the road piece,
//! kept beside the roads in `Transit::tracks` and followed through road edits by the change log
//! ([`follow_roads`]): a split piece's new half keeps the track, a piece that goes takes its track with it, a strip
//! on a piece that is no longer an avenue becomes track in the street.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;
use crate::roads::RoadKind;

/// How track lies along a road piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TrackKind {
    /// In the street: the tram shares its lane with cars.
    Street,
    /// On a reserved strip in an avenue's middle (on other roads it is laid in the street).
    Reserved,
}

impl TrackKind {
    pub const ALL: [TrackKind; 2] = [TrackKind::Street, TrackKind::Reserved];

    /// The track this kind becomes on a road of `road` (a strip needs an avenue).
    pub fn on(self, road: RoadKind) -> TrackKind {
        if self == TrackKind::Reserved && road == RoadKind::Avenue {
            TrackKind::Reserved
        } else {
            TrackKind::Street
        }
    }

    /// Dollars a metre to lay (`balance::TRACK_PRICE_PER_M`).
    pub fn price_per_m(self) -> f64 {
        balance::TRACK_PRICE_PER_M[self as usize]
    }

    /// Lower-case name for the interface.
    pub fn name(self) -> &'static str {
        match self {
            TrackKind::Street => "track in the street",
            TrackKind::Reserved => "reserved tram strip",
        }
    }
}

/// Track on a road piece: how it lies, and the piece's length when it was laid or last followed (a piece found
/// shorter after a road edit was split: its new half gets the track too).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub kind: TrackKind,
    pub length: f32,
}

/// Track by road piece.
pub type Tracks = BTreeMap<SegmentId, Track>;

/// The track on a piece, if any.
pub fn track_on(world: &World, s: SegmentId) -> Option<TrackKind> {
    world.transit.tracks.get(&s).map(|t| t.kind)
}

/// A checked `LayTrack`: the pieces whose track changes, what they get (`None`: lifted), and the price.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrackDraft {
    pub pieces: Vec<(SegmentId, Option<TrackKind>)>,
    /// The whole way along the roads, piece by piece (also the pieces left as they were), for the preview.
    pub way: Vec<SegmentId>,
    pub cost: i64,
}

/// The road piece under a point of a track drawing: piece and metres from its `a` end.
fn piece_at(world: &World, pos: [f32; 2]) -> Option<(SegmentId, f32)> {
    let (s, d, _) = world.roads.nearest_segment(pos, balance::STOP_SNAP_M)?;
    (world.roads.segments[s].kind != RoadKind::Highway).then_some((s, d))
}

/// The pieces along the roads from one point to the next: the shortest way in either direction of travel (track
/// runs both ways), never on the highway.
fn pieces_between(world: &World, a: (SegmentId, f32), b: (SegmentId, f32)) -> Option<Vec<SegmentId>> {
    if a.0 == b.0 {
        return Some(vec![a.0]);
    }
    let roads = &world.roads;
    let mut best: Option<route::Way> = None;
    for fa in [true, false] {
        for fb in [true, false] {
            let (Some(from), Some(to)) = (route::At::on(roads, a.0, a.1, fa), route::At::on(roads, b.0, b.1, fb))
            else {
                continue;
            };
            if let Some(w) = route::way_on(roads, from, to, &|_, k| k != RoadKind::Highway)
                && best.as_ref().is_none_or(|x| w.length < x.length)
            {
                best = Some(w);
            }
        }
    }
    let w = best?;
    let mut out = vec![a.0];
    out.extend(w.route);
    Some(out)
}

/// Check a `LayTrack` (see [`TransitCommand::LayTrack`]).
pub(crate) fn draft_track(
    world: &World,
    points: &[[f32; 2]],
    kind: Option<TrackKind>,
) -> Result<TrackDraft, LineProblem> {
    if points.len() < 2 {
        return Err(LineProblem::TooFewStops);
    }
    if points.len() > balance::MAX_LINE_STOPS * 2 {
        return Err(LineProblem::TooManyStops);
    }
    let mut at = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        at.push(piece_at(world, p).ok_or(LineProblem::BadStop {
            point: i as u16,
            at: p,
            why: StopWhy::NoRoad,
        })?);
    }
    let mut way: Vec<SegmentId> = Vec::new();
    for (i, w) in at.windows(2).enumerate() {
        let part = pieces_between(world, w[0], w[1]).ok_or(LineProblem::NoWay {
            from: i as u16,
            to: i as u16 + 1,
            at: points[i + 1],
            pedestrian: false,
        })?;
        for s in part {
            if !way.contains(&s) {
                way.push(s);
            }
        }
    }
    let mut pieces = Vec::new();
    let mut cost = 0.0f64;
    for &s in &way {
        let seg = &world.roads.segments[s];
        let now = track_on(world, s);
        let want = kind.map(|k| k.on(seg.kind));
        if now == want {
            continue;
        }
        if let Some(k) = want {
            cost += k.price_per_m() * seg.length as f64;
        }
        pieces.push((s, want));
    }
    if pieces.is_empty() {
        return Err(LineProblem::NothingToChange);
    }
    Ok(TrackDraft {
        pieces,
        way,
        cost: libm::round(cost) as i64,
    })
}

/// Lay or lift the track of a checked drawing; tram lines over lifted track are planned again (or cut).
pub(crate) fn lay_track(world: &mut World, d: &TrackDraft) {
    for &(s, k) in &d.pieces {
        match k {
            Some(kind) => {
                let length = world.roads.segments.get(s).map_or(0.0, |x| x.length);
                world.transit.tracks.insert(s, Track { kind, length });
            }
            None => {
                world.transit.tracks.remove(&s);
            }
        }
    }
    tracks_changed(world);
    let lifted: Vec<SegmentId> = d.pieces.iter().filter(|p| p.1.is_none()).map(|p| p.0).collect();
    if !lifted.is_empty() {
        lines::replan_tram_lines(world, &lifted);
    }
}

/// After track changed: the drivers' table of track by piece and the line tables follow (`Transit::version`).
pub(crate) fn tracks_changed(world: &mut World) {
    lines::stops_changed(world);
}

/// Seconds-free check of a direction change at a node: does `b` continue `a` straight on (within 30 degrees) at
/// node `n`?
fn straight_on(roads: &crate::RoadNetwork, a: SegmentId, b: SegmentId, n: crate::NodeId) -> bool {
    let (Some(sa), Some(sb)) = (roads.segments.get(a), roads.segments.get(b)) else {
        return false;
    };
    let (da, db) = (sa.dir_from(n), sb.dir_from(n));
    da[0] * db[0] + da[1] * db[1] < -0.866
}

/// The roads changed (`change`: what changed, `None` when not known): track on pieces that went is gone, a strip on
/// a piece that is no longer an avenue is track in the street, and the new half of a split piece gets its track
/// (the pieces that carry on straight from the shortened piece's new end, as far as it was shortened). Only the
/// pieces of the change are looked at.
pub(crate) fn follow_roads(world: &mut World, change: Option<&crate::derived::RoadChange>) {
    if world.transit.tracks.is_empty() {
        return;
    }
    let mut changed = false;
    let looked: Vec<SegmentId> = match change {
        Some(ch) => ch
            .segments
            .iter()
            .copied()
            .filter(|s| world.transit.tracks.contains_key(s))
            .collect(),
        None => world.transit.tracks.keys().copied().collect(),
    };
    for s in looked {
        let Some(seg) = world.roads.segments.get(s) else {
            world.transit.tracks.remove(&s);
            changed = true;
            continue;
        };
        let (kind, length, b, road) = (
            world.transit.tracks[&s].kind,
            world.transit.tracks[&s].length,
            seg.b,
            seg.kind,
        );
        let fit = kind.on(road);
        let short = length - seg.length;
        let new_len = seg.length;
        if let Some(ch) = change
            && short > 1.0
        {
            // A split keeps the id for the `a` half: walk on from its new `b` end over the new pieces (in the
            // change, without track yet), as far as it was shortened.
            {
                let mut at = b;
                let mut came = s;
                let mut left = short;
                while left > 1.0 {
                    let Some(node) = world.roads.nodes.get(at) else { break };
                    let next = node.segments.iter().copied().find(|&x| {
                        x != came
                            && ch.segments.contains(&x)
                            && !world.transit.tracks.contains_key(&x)
                            && straight_on(&world.roads, came, x, at)
                    });
                    let Some(x) = next else { break };
                    let q = &world.roads.segments[x];
                    let (qlen, other, qkind) = (q.length, q.other(at), q.kind);
                    world.transit.tracks.insert(
                        x,
                        Track {
                            kind: kind.on(qkind),
                            length: qlen,
                        },
                    );
                    changed = true;
                    left -= qlen;
                    came = x;
                    at = other;
                }
            }
        }
        let t = world.transit.tracks.get_mut(&s).expect("looked up above");
        if t.kind != fit || t.length != new_len {
            changed |= t.kind != fit;
            t.kind = fit;
            t.length = new_len;
        }
    }
    if changed {
        tracks_changed(world);
    }
}

/// The turn pockets of piece `s` (`lens`, as `junction::pocket_lengths`: `[at b, at a]`) where it is a reserved strip
/// with a tram stop: each ends short of the island platform (its half, the tram's, and 2 m), or there is none (too
/// short for `POCKET_MIN_M`). Elsewhere as they are.
pub fn island_pockets(world: &World, s: SegmentId, mut lens: [f32; 2]) -> [f32; 2] {
    if track_on(world, s) != Some(TrackKind::Reserved) || lens == [0.0; 2] {
        return lens;
    }
    let Some(seg) = world.roads.segments.get(s) else {
        return lens;
    };
    let half = balance::VEHICLE_BODY_M[8][0] * 0.5 + 2.0;
    let (sa, sb) = (
        crate::junction::setback(world, seg.a, s),
        crate::junction::setback(world, seg.b, s),
    );
    for (id, st) in world.transit.stops.iter() {
        if st.segment != s
            || !world
                .transit
                .lines
                .values()
                .any(|l| l.fleet.is_tram() && l.stops().any(|x| x == id))
        {
            continue;
        }
        lens[0] = lens[0].min(seg.length - sb - (st.from_a + half));
        lens[1] = lens[1].min(st.from_a - half - sa);
    }
    for l in &mut lens {
        if *l < balance::POCKET_MIN_M {
            *l = 0.0;
        }
    }
    lens
}

/// Track on a piece that is not there, or a strip off an avenue.
pub(crate) fn check_tracks(world: &World) -> Result<(), String> {
    for (&s, t) in &world.transit.tracks {
        let Some(seg) = world.roads.segments.get(s) else {
            return Err(format!("track on {s:?}, which is not a road"));
        };
        if t.kind.on(seg.kind) != t.kind {
            return Err(format!("a reserved strip on {s:?}, which is not an avenue"));
        }
    }
    Ok(())
}

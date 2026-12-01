//! Random actions on grown towns, shared by the searching tests (`undo.rs`,
//! `load_rule.rs`): roads of every kind drawn across each other and over
//! buildings and zoned land, splits, parts removed, areas bulldozed, kinds
//! changed, roundabouts set and removed, junction settings, buildings of
//! the catalogue placed, zoning of every kind.

use super::*;

pub struct ActionRng(pub u64);

impl ActionRng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
}

// --------------------------------------------------------------- towns ----

/// A grown town of straight streets and avenues, a curve, a roundabout,
/// zoned land of every kind and residents (`kind` picks one of two).
pub fn base(kind: usize) -> World {
    let mut w = World::new(31 + kind as u64);
    scenarios::prebuilt(&mut w, |w| {
        if kind == 0 {
            scenarios::two_districts(w, true);
        } else {
            road(w, (11, 128), (40, 128));
            build(w, (40, 128), (70, 128), RoadKind::Avenue).unwrap();
            road(w, (40, 110), (40, 146));
            road(w, (24, 128), (24, 146));
            road(w, (24, 146), (40, 146));
            build(w, (55, 128), (55, 146), RoadKind::Narrow).unwrap();
            build(w, (48, 112), (48, 128), RoadKind::Pedestrian).unwrap();
            let curve = Curve::through_corner(
                [70.5 * 8.0, 128.5 * 8.0],
                [90.5 * 8.0, 128.5 * 8.0],
                [90.5 * 8.0, 108.5 * 8.0],
            );
            w.apply(Command::BuildCurve {
                curve,
                kind: RoadKind::Street,
            })
            .unwrap();
            let node = w.roads.node_at(c(40, 128).center()).unwrap();
            w.apply(Command::SetRoundabout {
                node,
                size: Some(RoundaboutSize::Small),
            })
            .unwrap();
            zone(w, (12, 129), (39, 145), Zone::Residential);
            zone(w, (41, 120), (54, 127), Zone::Mixed);
            zone(w, (55, 120), (69, 127), Zone::Commercial);
            zone(w, (41, 129), (54, 145), Zone::Industrial);
            zone(w, (56, 129), (69, 140), Zone::Houses);
            zone(w, (49, 120), (52, 123), Zone::Square);
            let cells = zoning::cells_in_quad(w, &[[560.0, 900.0], [760.0, 900.0], [760.0, 1100.0], [560.0, 1100.0]]);
            w.apply(Command::ZoneCells {
                cells,
                zone: Some(Zone::Residential),
            })
            .unwrap();
        }
    });
    while w.time.tick < DAY + 10 * HOUR {
        w.step();
    }
    assert!(w.stats.population > 100, "{}", w.stats.population);
    w.economy.money = 5_000_000;
    // A depot and a line, so road edits meet stops and routes.
    assert!(scenarios::transit::ensure_depot(&mut w), "a depot");
    w.cache_roads();
    let stops = scenarios::transit::stop_places(&w, 60.0);
    let line = scenarios::transit::draw_line(&mut w, &stops[..stops.len().min(5)]);
    assert!(line.is_some(), "a line over {} places", stops.len());
    for _ in 0..HOUR {
        w.step();
    }
    w.economy.money = 5_000_000;
    w
}

// ------------------------------------------------------------- actions ----

pub fn bounds(w: &World) -> ([f32; 2], [f32; 2]) {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for n in w.roads.nodes.values() {
        lo = [lo[0].min(n.pos[0]), lo[1].min(n.pos[1])];
        hi = [hi[0].max(n.pos[0]), hi[1].max(n.pos[1])];
    }
    (lo, hi)
}

pub fn point(w: &World, r: &mut ActionRng) -> [f32; 2] {
    let (lo, hi) = bounds(w);
    match r.below(4) {
        0 => {
            let ns: Vec<[f32; 2]> = w.roads.nodes.values().map(|n| n.pos).collect();
            ns[r.below(ns.len())]
        }
        1 => {
            let ss: Vec<&RoadSegment> = w.roads.segments.values().collect();
            let s = ss[r.below(ss.len())];
            s.pose(s.length * r.f(), 0.0).pos
        }
        2 if !w.buildings.is_empty() => {
            let bs: Vec<&Building> = w.buildings.values().collect();
            bs[r.below(bs.len())].center()
        }
        _ => [lo[0] + (hi[0] - lo[0]) * r.f(), lo[1] + (hi[1] - lo[1]) * r.f()],
    }
}

pub fn quad_around(p: [f32; 2], r: &mut ActionRng) -> [[f32; 2]; 4] {
    let (a, b) = (8.0 + 50.0 * r.f(), 8.0 + 50.0 * r.f());
    [
        [p[0] - a, p[1] - b],
        [p[0] + a, p[1] - b],
        [p[0] + a, p[1] + b],
        [p[0] - a, p[1] + b],
    ]
}

pub fn segment(w: &World, r: &mut ActionRng) -> Option<SegmentId> {
    let ss: Vec<SegmentId> = w
        .roads
        .segments
        .iter()
        .filter(|&(k, _)| !w.roads.is_stub(k))
        .map(|(k, _)| k)
        .collect();
    (!ss.is_empty()).then(|| ss[r.below(ss.len())])
}

/// One random command for `w`.
pub fn command(w: &World, r: &mut ActionRng) -> Option<Command> {
    // A street along the back of a lot: through its yard only (the lot is
    // shortened) or its house.
    if r.chance(0.08) && !w.buildings.is_empty() {
        let bs: Vec<&Building> = w.buildings.values().collect();
        let [fl, fr, br, bl] = bs[r.below(bs.len())].corners();
        let t = 1.0 + 4.0 * r.f();
        let back = [(br[0] + bl[0]) * 0.5, (br[1] + bl[1]) * 0.5];
        let front = [(fl[0] + fr[0]) * 0.5, (fl[1] + fr[1]) * 0.5];
        let d = ((front[0] - back[0]).powi(2) + (front[1] - back[1]).powi(2))
            .sqrt()
            .max(1e-3);
        let p = [
            back[0] + (front[0] - back[0]) / d * t,
            back[1] + (front[1] - back[1]) / d * t,
        ];
        let a = [fr[0] - fl[0], fr[1] - fl[1]];
        let l = (a[0] * a[0] + a[1] * a[1]).sqrt().max(1e-3) / (15.0 + 20.0 * r.f());
        let curve = Curve::straight([p[0] - a[0] / l, p[1] - a[1] / l], [p[0] + a[0] / l, p[1] + a[1] / l]);
        return Some(Command::Clearing(Box::new(Command::BuildCurve {
            curve,
            kind: RoadKind::Street,
        })));
    }
    let roll = r.f();
    if roll < 0.34 {
        let a = point(w, r);
        let len = 30.0 + 220.0 * r.f();
        let ang = r.f() * std::f32::consts::TAU;
        let b = [a[0] + len * libm::cosf(ang), a[1] + len * libm::sinf(ang)];
        let curve = if r.chance(0.4) {
            let t = 0.3 + 0.4 * r.f();
            let off = (r.f() - 0.5) * len;
            let m = [
                a[0] + (b[0] - a[0]) * t - (b[1] - a[1]) / len * off,
                a[1] + (b[1] - a[1]) * t + (b[0] - a[0]) / len * off,
            ];
            Curve::through_corner(a, m, b)
        } else {
            Curve::straight(a, b)
        };
        // (Now and then a ramp or the highway built on, #115: refused
        // unless they meet the highway as they must.)
        let kind = match r.below(10) {
            0 | 1 => RoadKind::Avenue,
            2 => RoadKind::Narrow,
            3 => RoadKind::Pedestrian,
            8 => RoadKind::Ramp,
            9 => RoadKind::Highway,
            _ => RoadKind::Street,
        };
        return Some(Command::Clearing(Box::new(Command::BuildCurve { curve, kind })));
    }
    if roll < 0.46 {
        let s = segment(w, r)?;
        let l = w.roads.segments[s].length;
        let (x, y) = if r.chance(0.4) {
            (0.0, l)
        } else {
            (l * r.f(), l * r.f())
        };
        return Some(Command::RemoveRoad {
            segment: s,
            from_m: x.min(y),
            to_m: x.max(y),
        });
    }
    if roll < 0.56 {
        let p = point(w, r);
        return Some(Command::BulldozeArea {
            quad: quad_around(p, r),
        });
    }
    if roll < 0.63 {
        let s = segment(w, r)?;
        let seg = &w.roads.segments[s];
        // Another of the kinds the player builds.
        let others: Vec<RoadKind> = RoadKind::BUILDABLE.into_iter().filter(|&k| k != seg.kind).collect();
        let kind = others[r.below(others.len())];
        let (x, y) = if r.chance(0.5) {
            (0.0, seg.length)
        } else {
            (seg.length * r.f(), seg.length * r.f())
        };
        return Some(Command::Clearing(Box::new(Command::SetRoadKind {
            segment: s,
            from_m: x.min(y),
            to_m: x.max(y),
            kind,
        })));
    }
    let junctions: Vec<NodeId> = w
        .roads
        .nodes
        .iter()
        .filter(|(_, n)| n.segments.len() >= 3)
        .map(|(k, _)| k)
        .collect();
    // Rings also where two roads join (#135).
    let joints: Vec<NodeId> = w
        .roads
        .nodes
        .iter()
        .filter(|(_, n)| n.segments.len() >= 2)
        .map(|(k, _)| k)
        .collect();
    if roll < 0.73 && !joints.is_empty() {
        let n = joints[r.below(joints.len())];
        let has = junction::junction(w, n).and_then(|j| j.ring);
        let size = if has.is_some() && r.chance(0.6) {
            None
        } else {
            Some(RoundaboutSize::ALL[r.below(RoundaboutSize::ALL.len())])
        };
        return Some(Command::SetRoundabout { node: n, size });
    }
    if roll < 0.78 && !junctions.is_empty() {
        let n = junctions[r.below(junctions.len())];
        let control = [
            JunctionSetting::Auto,
            JunctionSetting::Signal,
            JunctionSetting::Priority,
        ][r.below(3)];
        return Some(Command::SetNodeControl { node: n, control });
    }
    if (0.86..0.93).contains(&roll) {
        return transit_command(w, r);
    }
    if roll < 0.86 {
        // A building of the catalogue placed where the tool would put it.
        let fs: Vec<services::Facility> = services::Facility::ALL
            .into_iter()
            .filter(|f| f.spec().unlock <= w.stats.population)
            .collect();
        let f = fs[r.below(fs.len())];
        let p = point(w, r);
        let (cell, facing) = services::snap(w, f, p, r.below(3) as u8)?;
        return Some(Command::Place {
            facility: f,
            cell,
            facing,
        });
    }
    let p = point(w, r);
    let zone = [
        None,
        Some(Zone::Residential),
        Some(Zone::Commercial),
        Some(Zone::Industrial),
        Some(Zone::Mixed),
        Some(Zone::Houses),
        Some(Zone::Square),
    ][r.below(7)];
    Some(Command::ZoneArea {
        quad: quad_around(p, r),
        zone,
    })
}

/// A line command: a new line over a few points, a line's route anew, its service, a bay, a line removed.
pub fn transit_command(w: &World, r: &mut ActionRng) -> Option<Command> {
    use citysim_sim::transit::{Fleet, PointRef, StopRef, TrackKind, TransitCommand as T};
    let lines: Vec<LineId> = w.transit.lines.keys().collect();
    let stops: Vec<StopId> = w.transit.stops.keys().collect();
    let pick_line = |r: &mut ActionRng| (!lines.is_empty()).then(|| lines[r.below(lines.len())]);
    let points = |r: &mut ActionRng| -> Vec<PointRef> {
        (0..2 + r.below(3))
            .map(|_| {
                if !stops.is_empty() && r.chance(0.3) {
                    PointRef::Stop(StopRef::At(stops[r.below(stops.len())]))
                } else if r.chance(0.15) {
                    PointRef::Via(point(w, r))
                } else {
                    let p = match segment(w, r) {
                        Some(s) => {
                            let seg = &w.roads.segments[s];
                            seg.pose(seg.length * (0.25 + 0.5 * r.f()), 0.0).pos
                        }
                        None => point(w, r),
                    };
                    PointRef::Stop(StopRef::New {
                        pos: p,
                        bay: r.chance(0.5),
                    })
                }
            })
            .collect()
    };
    let road_points = |r: &mut ActionRng| -> Vec<[f32; 2]> {
        (0..2 + r.below(2))
            .map(|_| match segment(w, r) {
                Some(s) => {
                    let seg = &w.roads.segments[s];
                    seg.pose(seg.length * r.f(), 0.0).pos
                }
                None => point(w, r),
            })
            .collect()
    };
    Some(Command::Transit(match r.below(8) {
        0 | 1 => T::SetLine {
            line: None,
            points: points(r),
            looped: r.chance(0.4),
            fleet: Fleet::Bus,
        },
        2 => T::SetLine {
            line: Some(pick_line(r)?),
            points: points(r),
            looped: r.chance(0.4),
            fleet: Fleet::Bus,
        },
        6 => T::LayTrack {
            points: road_points(r),
            kind: match r.below(3) {
                0 => None,
                1 => Some(TrackKind::Street),
                _ => Some(TrackKind::Reserved),
            },
        },
        7 => T::SetLine {
            line: None,
            points: points(r),
            looped: r.chance(0.4),
            fleet: Fleet::Tram,
        },
        3 => T::SetService {
            line: pick_line(r)?,
            vehicles: r.below(6) as u8,
            fare: (r.below(5) * 50) as u16,
            fleet: if r.chance(0.5) { Fleet::Bus } else { Fleet::Articulated },
            colour: r.below(12) as u8,
        },
        4 if !stops.is_empty() => T::SetBay {
            stop: stops[r.below(stops.len())],
            bay: r.chance(0.5),
        },
        _ => T::RemoveLine { line: pick_line(r)? },
    }))
}

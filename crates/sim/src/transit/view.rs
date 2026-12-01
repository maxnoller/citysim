//! Read functions for the interface and the renderers: names, a stop's waiting people and next vehicles, a line's
//! path along the roads, a vehicle's line and load, a rider's legs, and how well served a spot is (land value).

use super::*;

const NAME_FIRST: [&str; 24] = [
    "Linden",
    "Eichen",
    "Birken",
    "Ahorn",
    "Kastanien",
    "Rosen",
    "Mühlen",
    "Brunnen",
    "Schul",
    "Kirch",
    "Garten",
    "Wiesen",
    "Berg",
    "Bach",
    "Burg",
    "Markt",
    "Post",
    "Kloster",
    "Schloss",
    "Weiden",
    "Tannen",
    "Hafer",
    "Stern",
    "Sonnen",
];
const NAME_LAST: [&str; 12] = [
    "straße", "weg", "platz", "gasse", "ring", "allee", "tor", "brücke", "eck", "hof", "anger", "graben",
];

/// A stop's name from its seed: invented, in the country's manner.
pub(crate) fn name_of(_world: &World, s: &Stop) -> String {
    let a = NAME_FIRST[(s.seed % NAME_FIRST.len() as u32) as usize];
    let b = NAME_LAST[((s.seed >> 8) % NAME_LAST.len() as u32) as usize];
    format!("{a}{b}")
}

/// What the interface shows for a stop.
#[derive(Debug, Clone, PartialEq)]
pub struct StopView {
    pub id: StopId,
    pub name: String,
    pub pos: [f32; 2],
    /// The lines calling, by number.
    pub lines: Vec<(LineId, u16, u8)>,
    /// People waiting, by side (`[b -> a, a -> b]` of its road).
    pub waiting: [u32; 2],
    /// The next vehicles: line number, colour, seconds until due (by the timetable from where each is now).
    pub next: Vec<(u16, u8, f32)>,
    pub bay: bool,
    /// A bay is used there (the player asked for one and there is room for the line's vehicles).
    pub bay_used: bool,
}

/// A stop as the interface shows it.
pub fn stop_view(world: &World, s: StopId) -> Option<StopView> {
    let st = world.transit.stops.get(s)?;
    let mut lines: Vec<(LineId, u16, u8)> = world
        .transit
        .lines
        .iter()
        .filter(|(_, l)| l.stops().any(|x| x == s))
        .map(|(id, l)| (id, l.number, l.colour))
        .collect();
    lines.sort_by_key(|x| x.1);
    let mut waiting = [0u32; 2];
    for w in &st.queue {
        waiting[usize::from(w.forward)] += 1;
    }
    let now = world.time.tick;
    let mut next: Vec<(u16, u8, f32)> = Vec::new();
    for (v, b) in world.transit.buses.iter() {
        if b.state == BusState::ToDepot {
            continue;
        }
        let Some(l) = world.transit.lines.get(b.line) else {
            continue;
        };
        let Some(target) = l.plan.calls.iter().position(|c| c.stop == s) else {
            continue;
        };
        let _ = v;
        let to_call = b.due.saturating_sub(now) as f32 / crate::TICKS_PER_SECOND as f32;
        let eta = if b.call as usize == target && b.state != BusState::AtStop {
            to_call
        } else {
            to_call + l.plan.ride_s(b.call, target as u16)
        };
        next.push((l.number, l.colour, eta));
    }
    next.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));
    next.truncate(4);
    let bay_used = st.bay
        && world.transit.lines.values().any(|l| {
            l.plan
                .calls
                .iter()
                .any(|c| c.stop == s && bus::bay_room(world, s, c.forward, l.fleet))
        });
    Some(StopView {
        id: s,
        name: name_of(world, st),
        pos: st.pos,
        lines,
        waiting,
        next,
        bay: st.bay,
        bay_used,
    })
}

/// The sides of its road a stop is served on (`[b -> a, a -> b]`): where its poles stand.
pub fn stop_sides(world: &World, s: StopId) -> [bool; 2] {
    let mut sides = [false; 2];
    for l in world.transit.lines.values() {
        for c in &l.plan.calls {
            if c.stop == s {
                sides[usize::from(c.forward)] = true;
            }
        }
    }
    sides
}

/// What the interface shows for a line's vehicle.
#[derive(Debug, Clone, PartialEq)]
pub struct BusView {
    pub line: LineId,
    pub number: u16,
    pub colour: u8,
    pub fleet: Fleet,
    pub aboard: u16,
    pub capacity: u16,
    pub state: BusState,
    /// The stop it is heading for or standing at.
    pub next_stop: Option<StopId>,
    /// Seconds behind the timetable (0 when on time or early).
    pub late_s: f32,
    pub in_bay: bool,
}

/// A line's vehicle as the interface shows it (`None`: not a line's vehicle).
pub fn bus_view(world: &World, v: VehicleId) -> Option<BusView> {
    let b = world.transit.buses.get(v)?;
    let l = world.transit.lines.get(b.line);
    let now = world.time.tick;
    Some(BusView {
        line: b.line,
        number: l.map_or(0, |l| l.number),
        colour: l.map_or(0, |l| l.colour),
        fleet: l.map_or(Fleet::Bus, |l| l.fleet),
        aboard: b.aboard.len() as u16,
        capacity: l.map_or(0, |l| l.fleet.capacity()),
        state: b.state,
        next_stop: l.and_then(|l| l.plan.calls.get(b.call as usize)).map(|c| c.stop),
        late_s: if b.state == BusState::ToLine {
            0.0
        } else {
            now.saturating_sub(b.due) as f32 / crate::TICKS_PER_SECOND as f32
        },
        in_bay: b.in_bay,
    })
}

/// A line's vehicles on the road.
pub fn line_vehicles(world: &World, line: LineId) -> Vec<VehicleId> {
    world
        .transit
        .buses
        .iter()
        .filter(|(_, b)| b.line == line)
        .map(|(v, _)| v)
        .collect()
}

/// One ride of a trip as the interface shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RideLegView {
    pub line: LineId,
    pub number: u16,
    pub colour: u8,
    pub from: StopId,
    pub to: StopId,
}

/// A trip by public transport as the interface shows it: its rides, the one under way, what the rider is doing,
/// the vehicle they are on.
#[derive(Debug, Clone, PartialEq)]
pub struct RideView {
    pub legs: Vec<RideLegView>,
    pub leg: u8,
    pub stage: RideStage,
    /// Since when (tick) in this stage.
    pub since: u64,
}

pub fn ride_view(world: &World, c: CitizenId) -> Option<RideView> {
    let r = world.transit.riders.get(c)?;
    let legs = r
        .legs
        .iter()
        .filter_map(|l| {
            let line = world.transit.lines.get(l.line)?;
            Some(RideLegView {
                line: l.line,
                number: line.number,
                colour: line.colour,
                from: line.plan.calls.get(l.board as usize)?.stop,
                to: line.plan.calls.get(l.alight as usize)?.stop,
            })
        })
        .collect();
    Some(RideView {
        legs,
        leg: r.leg,
        stage: r.stage,
        since: r.since,
    })
}

/// Points along a line's way (every leg from stop to stop along its roads), `offset` metres right of travel, about
/// every `step` metres; one list per leg.
pub fn line_path(world: &World, line: LineId, offset: f32, step: f32) -> Vec<Vec<[f32; 2]>> {
    let Some(l) = world.transit.lines.get(line) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(l.plan.legs.len());
    let n = l.plan.calls.len();
    for (i, leg) in l.plan.legs.iter().enumerate() {
        let (a, b) = (l.plan.calls[i], l.plan.calls[(i + 1) % n]);
        let (Some(sa), Some(sb)) = (world.transit.stops.get(a.stop), world.transit.stops.get(b.stop)) else {
            continue;
        };
        out.push(leg_points(
            world,
            (sa.segment, sa.from_a, a.forward),
            &leg.route,
            sb.from_a,
            offset,
            step,
        ));
    }
    out
}

/// Points from `(segment, from_a, forward)` along `route` to `end_from_a` on the route's last segment.
pub fn leg_points(
    world: &World,
    start: (SegmentId, f32, bool),
    route: &[SegmentId],
    end_from_a: f32,
    offset: f32,
    step: f32,
) -> Vec<[f32; 2]> {
    let roads = &world.roads;
    let mut pts = Vec::new();
    let mut push_span = |s: SegmentId, fwd: bool, from: f32, to: f32| {
        let Some(seg) = roads.segments.get(s) else { return };
        let (from, to) = (from.clamp(0.0, seg.length), to.clamp(0.0, seg.length));
        let len = if fwd { to - from } else { from - to };
        if len < 0.0 {
            return;
        }
        let k = (len / step.max(0.5)).ceil().max(1.0) as usize;
        for i in 0..=k {
            let t = i as f32 / k as f32;
            let d = from + (to - from) * t;
            let p = seg.pose(d, if fwd { offset } else { -offset });
            pts.push(p.pos);
        }
    };
    let (s0, d0, fwd0) = start;
    let Some(seg0) = roads.segments.get(s0) else {
        return pts;
    };
    if route.is_empty() {
        push_span(s0, fwd0, d0, end_from_a);
        return pts;
    }
    push_span(s0, fwd0, d0, if fwd0 { seg0.length } else { 0.0 });
    let mut node = if fwd0 { seg0.b } else { seg0.a };
    let last = route.len() - 1;
    for (k, &s) in route.iter().enumerate() {
        let Some(seg) = roads.segments.get(s) else { break };
        let fwd = seg.a == node;
        let end = if k == last {
            end_from_a
        } else if fwd {
            seg.length
        } else {
            0.0
        };
        push_span(s, fwd, if fwd { 0.0 } else { seg.length }, end);
        node = if fwd { seg.b } else { seg.a };
    }
    pts
}

/// How well public transport serves a spot, 0..1 (`land::Hooks::transit`): the nearest stop with a running line
/// within `STOP_VALUE_M`, falling off with distance, less for a rare service.
pub fn coverage(world: &World, p: [f32; 2]) -> f32 {
    world.transit.cache.cover(&world.transit).at(p)
}

/// The cover of the whole map (shared, cheap to clone): for the fields' slice of a tick.
pub fn cover(world: &World) -> std::sync::Arc<table::Cover> {
    world.transit.cache.cover(&world.transit)
}

/// The day's figures over all lines.
pub fn figures(world: &World) -> (TransitDay, TransitDay) {
    (world.transit.today, world.transit.yesterday)
}

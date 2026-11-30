//! Taking a line command back exactly (`undo::EditRecord`): the stops and lines as they were (ids, the ids to come,
//! points, plans, service), while what lives on them (people waiting, today's figures, the vehicles) stays as it is
//! now; riders and vehicles whose calls are gone go on without.

use serde::{Deserialize, Serialize};

use super::*;
use crate::idmap::Changes;

/// What an action changed of the stops and lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitBack {
    stops: Changes<Stop>,
    lines: Changes<Line>,
}

fn same_stop(a: &Stop, b: &Stop) -> bool {
    (a.pos, a.segment, a.from_a, a.bay, a.seed) == (b.pos, b.segment, b.from_a, b.bay, b.seed)
}

fn same_line(a: &Line, b: &Line) -> bool {
    (
        a.number, a.colour, &a.points, a.looped, a.vehicles, a.fare, a.fleet, &a.plan,
    ) == (
        b.number, b.colour, &b.points, b.looped, b.vehicles, b.fare, b.fleet, &b.plan,
    )
}

/// What changed from `before` to `after` (`None`: nothing).
pub(crate) fn back_of(before: &Transit, after: &Transit) -> Option<TransitBack> {
    let stops = crate::IdMap::changes(&before.stops, &after.stops, same_stop);
    let lines = crate::IdMap::changes(&before.lines, &after.lines, same_line);
    (!stops.is_empty() || !lines.is_empty()).then_some(TransitBack { stops, lines })
}

/// Are the stops and lines still as the action left them?
pub(crate) fn holds(world: &World, b: &TransitBack) -> bool {
    world.transit.stops.holds(&b.stops, same_stop, false) && world.transit.lines.holds(&b.lines, same_line, false)
}

/// Put the stops and lines back as they were before the action.
pub(crate) fn put_back(world: &mut World, b: &TransitBack) {
    let t = &mut world.transit;
    let queues: Vec<(StopId, Vec<Waiting>)> = t.stops.iter().map(|(k, s)| (k, s.queue.clone())).collect();
    let days: Vec<(LineId, LineDay, LineDay, u64)> = t
        .lines
        .iter()
        .map(|(k, l)| (k, l.today, l.yesterday, l.dispatched))
        .collect();
    t.stops.put_back(&b.stops);
    t.lines.put_back(&b.lines);
    // What lives on them stays as it is now (nobody waits at a stop put back).
    for s in t.stops.values_mut() {
        s.queue.clear();
    }
    for (k, q) in queues {
        if let Some(s) = t.stops.get_mut(k) {
            s.queue = q;
        }
    }
    for (k, today, yesterday, dispatched) in days {
        if let Some(l) = t.lines.get_mut(k) {
            l.today = today;
            l.yesterday = yesterday;
            l.dispatched = dispatched;
        }
    }
    lines::stops_changed(world);
    mend(world);
}

/// Riders and vehicles whose line or calls are not what they were (after an undo): riders go on without, vehicles
/// head for their line's first call or home.
pub(crate) fn mend(world: &mut World) {
    let lost: Vec<CitizenId> =
        world
            .transit
            .riders
            .iter()
            .filter(|(_, r)| {
                r.legs.iter().any(|l| {
                    world.transit.lines.get(l.line).is_none_or(|x| {
                        l.board as usize >= x.plan.calls.len() || l.alight as usize >= x.plan.calls.len()
                    })
                })
            })
            .map(|(c, _)| c)
            .collect();
    for c in lost {
        ride::give_up(world, c);
    }
    // Queues hold only riders waiting there.
    let stops: Vec<StopId> = world.transit.stops.keys().collect();
    for s in stops {
        let keep: Vec<Waiting> = world.transit.stops[s]
            .queue
            .iter()
            .copied()
            .filter(|w| {
                world.transit.riders.get(w.who).is_some_and(|r| {
                    r.stage == RideStage::Waiting
                        && r.current().is_some_and(|l| {
                            world
                                .transit
                                .lines
                                .get(l.line)
                                .and_then(|x| x.plan.calls.get(l.board as usize))
                                .is_some_and(|c| c.stop == s)
                        })
                })
            })
            .collect();
        let dropped: Vec<CitizenId> = world.transit.stops[s]
            .queue
            .iter()
            .filter(|w| !keep.iter().any(|k| k.who == w.who))
            .map(|w| w.who)
            .collect();
        world.transit.stops[s].queue = keep;
        for c in dropped {
            if world
                .transit
                .riders
                .get(c)
                .is_some_and(|r| r.stage == RideStage::Waiting)
            {
                ride::give_up(world, c);
            }
        }
    }
    let buses: Vec<(VehicleId, LineId, u16)> = world.transit.buses.iter().map(|(v, b)| (v, b.line, b.call)).collect();
    for (v, line, call) in buses {
        match world.transit.lines.get(line) {
            None => bus::send_home(world, v),
            Some(l) if call as usize >= l.plan.calls.len() => {
                if let Some(b) = world.transit.buses.get_mut(v) {
                    b.call = 0;
                }
            }
            _ => {}
        }
    }
}

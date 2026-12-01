//! The stations' vehicles: real vehicles on the roads (`drive`), on trips of
//! `TripPurpose::Service`.
//!
//! A run: the vehicle leaves its station for the call (`Out`, lights on:
//! `Vehicle::siren`, priority in `drive`), works on the spot off the road at
//! the kerb (`Working`), and drives back (`Back`). A leg that cannot be
//! driven (no way through, stuck too long, its road removed) is finished
//! off the map in the time it was expected to take (`Away`). A run's trip
//! is found by its vehicle, or, before it pulls out, by its two buildings
//! and the tick it was asked for.

use super::civic::{Run, RunStage};
use super::{Service, incidents};
use crate::traffic::{Departure, Ended, Place, TripEnd, TripPurpose, VehicleClass, VehicleId};
use crate::{BuildingId, World, balance};

/// What each emergency service drives.
pub fn class_of(s: Service) -> VehicleClass {
    match s {
        Service::Fire => VehicleClass::FireEngine,
        Service::Police => VehicleClass::PoliceCar,
        _ => VehicleClass::Ambulance,
    }
}

fn ticks(s: f32) -> u64 {
    (s.max(0.0) * crate::TICKS_PER_SECOND as f32).round() as u64
}

/// Ask for a leg from `from` to `to` (to the front of the queue: service
/// vehicles pull out first).
fn leg(world: &mut World, from: BuildingId, to: BuildingId) -> Option<u64> {
    let (a, b) = (world.buildings.get(from)?, world.buildings.get(to)?);
    let (pa, pb) = (super::drive_point(a), super::drive_point(b));
    let mut d = Departure::new(world, TripPurpose::Service, Place::At(pa), Place::At(pb));
    d.from_building = Some(from);
    d.to_building = Some(to);
    let t = d.requested_tick;
    world.traffic.pending.push_front(d);
    Some(t)
}

/// Send a vehicle of `station` to `target` (for call `call`). Returns the
/// run.
pub(crate) fn send(
    world: &mut World,
    station: BuildingId,
    call: Option<u32>,
    target: BuildingId,
    estimate_s: f32,
    free_s: f32,
) -> u32 {
    let service = world
        .buildings
        .get(station)
        .and_then(|b| b.placed)
        .and_then(|p| p.facility.emergency())
        .unwrap_or(Service::Fire);
    let now = world.time.tick;
    let id = world.services.civic.id();
    let requested = leg(world, station, target).unwrap_or(now);
    let stage = if requested == now && world.buildings.contains_key(target) {
        RunStage::Out
    } else {
        RunStage::Away {
            until: now.saturating_add(ticks(estimate_s)),
            back: false,
        }
    };
    world.services.civic.runs.insert(
        id,
        Run {
            station,
            service,
            class: class_of(service),
            call,
            target,
            stage,
            requested,
            vehicle: None,
            dispatched: now,
            estimate_s,
            free_s,
            patient: None,
            patient_in_time: false,
        },
    );
    world.services.civic.version += 1;
    id
}

/// The run a departure waiting in the queue is for.
fn run_of_departure(world: &World, d: &Departure) -> Option<u32> {
    world
        .services
        .civic
        .runs
        .iter()
        .find(|(_, r)| {
            r.vehicle.is_none()
                && r.requested == d.requested_tick
                && match r.stage {
                    RunStage::Out => d.from_building == Some(r.station) && d.to_building == Some(r.target),
                    RunStage::Back => d.from_building == Some(r.target) && d.to_building == Some(r.station),
                    _ => false,
                }
        })
        .map(|(&k, _)| k)
}

/// The class of the vehicle a service departure is for (`None`: its run is
/// over: the departure is dropped).
pub(crate) fn departure_class(world: &World, d: &Departure) -> Option<VehicleClass> {
    if let Some(r) = run_of_departure(world, d) {
        return world.services.civic.runs.get(&r).map(|r| r.class);
    }
    super::waste::departure_round(world, d).then_some(VehicleClass::RefuseLorry)
}

/// A service departure's vehicle pulled out.
pub(crate) fn departed(world: &mut World, v: VehicleId, d: &Departure) {
    let Some(id) = run_of_departure(world, d) else {
        super::waste::departed(world, v, d);
        return;
    };
    let Some(r) = world.services.civic.runs.get_mut(&id) else {
        return;
    };
    r.vehicle = Some(v);
    let siren = r.stage == RunStage::Out;
    if let Some(x) = world.vehicles.get_mut(v) {
        x.siren = siren;
    }
}

/// The run a trip that ended was for.
fn run_of_trip(world: &World, e: &Ended) -> Option<u32> {
    if let Some(v) = e.vehicle
        && let Some((&k, _)) = world.services.civic.runs.iter().find(|(_, r)| r.vehicle == Some(v))
    {
        return Some(k);
    }
    world
        .services
        .civic
        .runs
        .iter()
        .find(|(_, r)| {
            r.vehicle.is_none()
                && r.requested == e.requested_tick
                && match r.stage {
                    RunStage::Out => e.from_building == Some(r.station) && e.to_building == Some(r.target),
                    RunStage::Back => e.from_building == Some(r.target) && e.to_building == Some(r.station),
                    _ => false,
                }
        })
        .map(|(&k, _)| k)
}

/// A service trip ended (traffic callback).
pub(crate) fn trip_ended(world: &mut World, e: Ended) {
    let Some(id) = run_of_trip(world, &e) else {
        super::waste::trip_ended(world, &e);
        return;
    };
    let now = world.time.tick;
    let Some(r) = world.services.civic.runs.get_mut(&id) else {
        return;
    };
    r.vehicle = None;
    let back = r.stage == RunStage::Back;
    match e.end {
        TripEnd::Arrived(_) => {
            if back {
                finish(world, id);
            } else {
                arrive(world, id);
            }
        }
        _ => {
            // Made off the map in the time it was expected to take.
            let left = if back {
                r.free_s * balance::COVER_SLOWDOWN_START
            } else {
                (r.estimate_s - now.saturating_sub(r.dispatched) as f32 / crate::TICKS_PER_SECOND as f32).max(20.0)
            };
            r.stage = RunStage::Away {
                until: now.saturating_add(ticks(left)),
                back,
            };
        }
    }
    world.services.civic.version += 1;
}

/// The vehicle is at its call: the crew starts work.
fn arrive(world: &mut World, id: u32) {
    let Some(call) = world.services.civic.runs.get(&id).map(|r| r.call) else {
        return;
    };
    let work = match call {
        Some(c) => incidents::reached(world, c, id),
        None => 3.0,
    };
    let now = world.time.tick;
    if let Some(r) = world.services.civic.runs.get_mut(&id) {
        r.stage = RunStage::Working {
            until: now.saturating_add(ticks(work)),
        };
    }
}

/// Back at the station: the patient goes to a bed; the vehicle is free.
fn finish(world: &mut World, id: u32) {
    let Some(r) = world.services.civic.runs.remove(&id) else {
        return;
    };
    if let Some(p) = r.patient {
        incidents::admit(world, p, r.station, r.patient_in_time);
    }
}

/// Every check: work done, legs off the map arrived, runs of stations
/// that went.
pub(crate) fn step(world: &mut World) {
    let now = world.time.tick;
    let ids: Vec<u32> = world.services.civic.runs.keys().copied().collect();
    for id in ids {
        let Some(r) = world.services.civic.runs.get(&id).cloned() else {
            continue;
        };
        if !world.buildings.contains_key(r.station) {
            // Its station went: the vehicle finishes its drive and is gone.
            if let Some(c) = r.call
                && let Some(i) = world.services.civic.incidents.get_mut(&c)
            {
                i.state = super::civic::CallState::Waiting;
                i.run = None;
            }
            world.services.civic.runs.remove(&id);
            world.services.civic.version += 1;
            continue;
        }
        match r.stage {
            RunStage::Working { until } if now >= until => {
                let patient = r.call.and_then(|c| incidents::work_done(world, c));
                let requested = leg(world, r.target, r.station);
                let Some(x) = world.services.civic.runs.get_mut(&id) else {
                    continue;
                };
                x.call = None;
                if let Some((p, ok)) = patient {
                    x.patient = Some(p);
                    x.patient_in_time = ok;
                }
                match requested {
                    Some(t) => {
                        x.stage = RunStage::Back;
                        x.requested = t;
                    }
                    None => {
                        // The call's building went: straight home off the map.
                        x.stage = RunStage::Away {
                            until: now.saturating_add(ticks(x.free_s * balance::COVER_SLOWDOWN_START)),
                            back: true,
                        };
                    }
                }
                world.services.civic.version += 1;
            }
            RunStage::Away { until, back } if now >= until => {
                if back {
                    finish(world, id);
                } else {
                    arrive(world, id);
                }
                world.services.civic.version += 1;
            }
            _ => {}
        }
    }
}

/// After a load: the runs' trips and departures get their purpose back
/// (saves write it as `MoveOut`), their vehicles their class and lights.
pub(crate) fn restore_trips(w: &mut World) {
    let runs: Vec<Run> = w.services.civic.runs.values().cloned().collect();
    for r in &runs {
        if let Some(v) = r.vehicle {
            if let Some(t) = w.traffic.trips.get_mut(v) {
                t.purpose = TripPurpose::Service;
            }
            if let Some(x) = w.vehicles.get_mut(v) {
                x.class = r.class;
                x.siren = r.stage == RunStage::Out;
            }
        }
    }
    for d in w.traffic.pending.iter_mut() {
        if d.purpose != TripPurpose::MoveOut || d.household.is_some() {
            continue;
        }
        let is_run = runs.iter().any(|r| {
            r.vehicle.is_none()
                && r.requested == d.requested_tick
                && match r.stage {
                    RunStage::Out => d.from_building == Some(r.station) && d.to_building == Some(r.target),
                    RunStage::Back => d.from_building == Some(r.target) && d.to_building == Some(r.station),
                    _ => false,
                }
        });
        if is_run {
            d.purpose = TripPurpose::Service;
        }
    }
}

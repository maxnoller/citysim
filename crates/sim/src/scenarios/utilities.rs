//! The scripted cities' utility player: power stations (and, with water, pumps and sewage works) placed as a
//! sensible player would, first on the land beside the highway stub by the river, then on the free road land
//! nearest the highway. Every placement goes through `Command::Place`.

use crate::services::{self, Facility, Service};
use crate::{CommandError, World, Zone};

/// Place `f` on the free road land nearest the highway's end that takes it (and is on the highway's network).
/// `Ok(true)` when placed.
pub fn place_near_highway(w: &mut World, f: Facility) -> Result<bool, CommandError> {
    let Some(end) = w.roads.entry.and_then(|e| w.roads.nodes.get(e)).map(|n| n.pos) else {
        return Ok(false);
    };
    // The highway stub's far end (where the town begins).
    let end = w
        .roads
        .segments
        .values()
        .find(|s| s.kind == crate::RoadKind::Highway)
        .map(|s| {
            let (a, b) = (w.roads.nodes[s.a].pos, w.roads.nodes[s.b].pos);
            if crate::geom::dist(a, end) > crate::geom::dist(b, end) {
                a
            } else {
                b
            }
        })
        .unwrap_or(end);
    let mut cells: Vec<(f32, crate::CellRef)> = w
        .zoning
        .cells()
        .filter(|(_, x)| x.free() && x.fronts != 0 && x.zone != Some(Zone::Square))
        .filter_map(|(c, _)| w.zoning.cell_center(c).map(|p| (crate::geom::dist(p, end), c)))
        .filter(|(d, _)| *d < 900.0)
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut tried = std::collections::BTreeSet::new();
    for (_, c) in cells {
        let Some(p) = w.zoning.cell_center(c) else { continue };
        for turn in 0..2 {
            let Some((cell, facing)) = services::snap(w, f, p, turn) else {
                continue;
            };
            if !tried.insert((cell, facing as u8)) {
                continue;
            }
            if services::plot(w, f, cell, facing).is_err() {
                continue;
            }
            let cmd = crate::Command::Place {
                facility: f,
                cell,
                facing,
            };
            return match w.apply(cmd) {
                Ok(_) => Ok(true),
                Err(e @ CommandError::InsufficientFunds { .. }) => Err(e),
                Err(_) => continue,
            };
        }
    }
    Ok(false)
}

/// Firm power: what the placed gas and coal stations (at their funding) and the highway connection can give.
fn firm_power(w: &World) -> f32 {
    let plants: f32 = w
        .buildings
        .values()
        .filter_map(|b| b.placed)
        .filter(|p| matches!(p.facility, Facility::GasPlant | Facility::CoalPlant))
        .map(|p| p.spec().provides.map_or(0.0, |x| x.1) * p.share())
        .sum();
    plants + crate::balance::IMPORT_CAPACITY[0]
}

/// The evening peak of the power the town's buildings would draw now, with a margin for growth.
fn power_peak(w: &World) -> f32 {
    let mut mw = 0.0;
    for b in w.buildings.values() {
        // Homes as if full: the town grows into them.
        let mut x = b.clone();
        for u in x.uses.iter_mut() {
            u.occupied = u.capacity;
        }
        mw += services::need(w, &x, Service::Power, 19.0);
    }
    mw * 1.15
}

/// Is a power station wanted (the evening peak near what the stations make)?
fn power_planned(w: &World) -> bool {
    power_peak(w) > firm_power(w) * 0.8
}

/// Is one needed soon (what the town draws now near what the stations make)? A player saving for it builds
/// nothing else meanwhile.
pub fn power_wanted(w: &World) -> bool {
    services::totals(w, Service::Power).demand > firm_power(w) * 0.8
}

/// Every in-game hour, before anything else is built: a power station more when the evening peak would come near
/// what the stations make, as long as `reserve` dollars stay. Gas first, coal (cheaper to run) once the town is
/// big enough for it and can afford it. Returns how many were placed.
pub fn keep_services(w: &mut World, reserve: i64) -> u32 {
    if !w.time.tick.is_multiple_of(crate::balance::TICKS_PER_HOUR as u64) {
        return 0;
    }
    let mut placed = 0;
    for _ in 0..3 {
        if !power_planned(w) {
            break;
        }
        let coal = w.stats.population >= Facility::CoalPlant.spec().unlock
            && w.economy.money >= Facility::CoalPlant.spec().price + 3 * reserve;
        let f = if coal { Facility::CoalPlant } else { Facility::GasPlant };
        if w.economy.money < f.spec().price + reserve {
            break;
        }
        match place_near_highway(w, f) {
            Ok(true) => placed += 1,
            _ => break,
        }
    }
    placed
}

/// After a static layout is built (inside `prebuilt`): enough power stations for its zoned land once it is
/// grown (about a level-3 town on half the zoned cells), so a town that is only stepped is never short.
pub fn supply_for_layout(w: &mut World) {
    let mut kw = 0.0f32;
    for (_, x) in w.zoning.cells() {
        if !x.usable() {
            continue;
        }
        kw += match x.zone {
            Some(Zone::Residential | Zone::Mixed) => 9.0 * 0.5 * 1.4,
            Some(Zone::Houses) => 4.0 * 0.5 * 1.4,
            Some(Zone::Commercial) => 8.0 * 0.6,
            Some(Zone::Industrial) => 10.0 * 1.0,
            _ => 0.0,
        };
    }
    // Lots are a front and a yard: about half the cells carry a building, at up to level 3.
    let need = kw / 1000.0;
    for _ in 0..40 {
        if firm_power(w) >= need {
            break;
        }
        if !matches!(place_near_highway(w, Facility::GasPlant), Ok(true)) {
            break;
        }
    }
}

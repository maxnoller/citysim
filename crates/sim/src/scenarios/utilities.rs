//! The scripted cities' utility player: power stations (and, with water, pumps and sewage works) placed as a
//! sensible player would, first on the land beside the highway stub by the river, then on the free road land
//! nearest the highway. Every placement goes through `Command::Place`.

use crate::services::{self, Facility, Service};
use crate::{CommandError, World, Zone};

/// Place `f` on the free road land nearest the highway's end that takes it (and is on the highway's network).
/// `Ok(true)` when placed.
pub fn place_near_highway(w: &mut World, f: Facility) -> Result<bool, CommandError> {
    place_toward(w, f, 0.0)
}

/// [`place_near_highway`], preferring land upstream (north, `toward` < 0: water intakes) or downstream (south,
/// `toward` > 0: what goes back into the river) by that many metres per metre north or south.
pub fn place_toward(w: &mut World, f: Facility, toward: f32) -> Result<bool, CommandError> {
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
    // The river flows south: an outfall only below every pump, a pump only
    // above every outfall (else the town drinks its own sewage).
    let ys = |of: Facility| {
        w.buildings
            .values()
            .filter(|b| b.placed.is_some_and(|p| p.facility == of))
            .map(|b| b.center()[1])
            .collect::<Vec<f32>>()
    };
    let (pumps, outfalls) = (ys(Facility::WaterPump), ys(Facility::Outfall));
    let river_ok = |y: f32| match f {
        Facility::Outfall => pumps.iter().all(|&p| y > p + 2.0 * crate::CELL_SIZE),
        Facility::WaterPump => outfalls.iter().all(|&o| y < o - 2.0 * crate::CELL_SIZE),
        _ => true,
    };
    // A river site only from cells near enough the river for a lot snapped
    // from them to stand by it (the others could only fail).
    let river_reach = (f.spec().site == services::Site::River).then(|| services::RIVER_SITE_M + snap_reach(w, f));
    let mut cells: Vec<(f32, crate::CellRef)> = w
        .zoning
        .cells()
        .filter(|(_, x)| x.free() && x.fronts != 0 && x.zone != Some(Zone::Square))
        .filter(|&(c, _)| {
            w.zoning
                .cell_center(c)
                .is_some_and(|p| river_ok(p[1]) && river_reach.is_none_or(|r| p[0] <= r))
        })
        .filter_map(|(c, _)| {
            w.zoning
                .cell_center(c)
                .map(|p| (crate::geom::dist(p, end) - toward * (p[1] - end[1]), c))
        })
        // (Within 900 m of the highway's end on the standard map; as much
        // further as the map is larger.)
        .filter(|(d, _)| *d < (900.0 + toward.abs() * 900.0) * reach_scale(w))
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

/// How far from the pointer the middle of a lot `services::snap` gives for
/// `f` can lie, once `lots::placed` has moved it clear of the roads: the
/// snap's reach, and six moves of at most the deepest reserve (a road's or a
/// roundabout's) each.
fn snap_reach(w: &World, f: Facility) -> f32 {
    let deepest = w
        .roads
        .segments
        .values()
        .map(|s| s.reserve().half())
        .chain(crate::roundabout::reserves(w).into_iter().map(|r| r.2))
        .fold(0.0f32, f32::max);
    services::snap_reach(f) + 6.0 * (deepest + 0.02) + 1.0
}

/// How much further than on the standard map the player looks for land for
/// its works: as much as the map is larger (1 on the standard map).
fn reach_scale(w: &World) -> f32 {
    w.map.cells() as f32 / crate::MAP_CELLS as f32
}

/// What the player keeps back when a service is needed today rather than planned.
const URGENT_RESERVE: i64 = 5_300;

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

/// Is one needed soon (today's peak near what the stations make)? A player saving for it builds nothing else
/// meanwhile, as long as money is what is missing (`saving_for_services`).
pub fn power_wanted(w: &World) -> bool {
    // Today's peaks with the residents there are now: the evening for power, breakfast for water.
    let (mut power, mut water) = (0.0, 0.0);
    for b in w.buildings.values() {
        power += services::need(w, b, Service::Power, 19.0);
        water += services::need(w, b, Service::Water, 7.0);
    }
    power > firm_power(w) * 0.85
        || water > firm(w, Service::Water) * 0.85
        || water * crate::balance::SEWAGE_SHARE > firm(w, Service::Sewage) * 0.85
}

/// What the town's own works and the highway can give of water (pumps, wells) or take of sewage (works; an
/// outfall takes any amount).
fn firm(w: &World, s: Service) -> f32 {
    let mut a = crate::balance::IMPORT_CAPACITY[s.index().min(2)];
    for p in w.buildings.values().filter_map(|b| b.placed) {
        match (p.spec().provides, p.facility) {
            (_, Facility::Outfall) if s == Service::Sewage => return f32::INFINITY,
            (Some((x, amount)), _) if x == s => a += amount * p.share(),
            _ => {}
        }
    }
    a
}

/// The breakfast peak of water the town's buildings would draw now (homes full), with a margin for growth.
fn water_peak(w: &World) -> f32 {
    let mut m3h = 0.0;
    for b in w.buildings.values() {
        let mut x = b.clone();
        for u in x.uses.iter_mut() {
            u.occupied = u.capacity;
        }
        m3h += services::need(w, &x, Service::Water, 7.0);
    }
    m3h * 1.15
}

/// A pumping station (upstream, north of the town) when what the town draws comes near what the pumps give,
/// and somewhere for the sewage to go (sewage works downstream once the town is big enough for them, an outfall
/// before that). Returns how many were placed.
fn keep_water(w: &mut World, reserve: i64) -> u32 {
    let mut placed = 0;
    let peak = water_peak(w);
    // (By what the town draws now: a pump is dear, and the breakfast peak of
    // a town still filling its homes comes later than its homes promise.)
    let firm_water = firm(w, Service::Water);
    let today: f32 = w
        .buildings
        .values()
        .map(|b| services::need(w, b, Service::Water, 7.0))
        .sum();
    let now = today > firm_water * 0.8;
    // (Or ahead, by the breakfast peak its homes promise, when the money is
    // there to spare.)
    let ahead = peak > firm_water * 0.8 && w.economy.money >= Facility::WaterPump.spec().price + 2 * reserve;
    // (Needed today: a little less is kept back.)
    let keep = if now { reserve.min(URGENT_RESERVE) } else { reserve };
    let well = Facility::Well.spec().price;
    if now && w.economy.money < Facility::WaterPump.spec().price + keep && w.economy.money >= 2 * well + keep {
        // Short of money for a pump: two wells in town for today.
        for _ in 0..2 {
            if matches!(place_near_highway(w, Facility::Well), Ok(true)) {
                placed += 1;
            }
        }
    } else if (now || ahead) && w.economy.money >= Facility::WaterPump.spec().price + keep {
        // A pump by the river, else (no river land left) wells in town.
        if matches!(place_toward(w, Facility::WaterPump, -1.0), Ok(true)) {
            placed += 1;
        } else {
            for _ in 0..4 {
                if matches!(place_near_highway(w, Facility::Well), Ok(true)) {
                    placed += 1;
                }
            }
        }
    }
    let sewage = peak * crate::balance::SEWAGE_SHARE;
    let works = w.stats.population >= Facility::TreatmentWorks.spec().unlock;
    let treated: f32 = crate::balance::IMPORT_CAPACITY[2]
        + w.buildings
            .values()
            .filter_map(|b| b.placed)
            .filter(|p| p.facility == Facility::TreatmentWorks)
            .map(|p| p.spec().provides.map_or(0.0, |x| x.1) * p.share())
            .sum::<f32>();
    // (The works when the money is plentiful: until then the outfall takes the sewage, untreated.)
    let rich = w.economy.money >= Facility::TreatmentWorks.spec().price + 4 * reserve;
    if works && sewage > treated * 0.8 && rich {
        if matches!(place_toward(w, Facility::TreatmentWorks, 1.0), Ok(true)) {
            placed += 1;
        }
    } else if sewage > firm(w, Service::Sewage) * 0.8 && w.economy.money >= Facility::Outfall.spec().price + reserve {
        // (An outfall until the works can be paid for: untreated, downstream.)
        if matches!(place_toward(w, Facility::Outfall, 1.0), Ok(true)) {
            placed += 1;
        }
    }
    placed
}

/// Is the player saving for a power station, pump or works it needs today and cannot pay for yet? (With the money
/// for the dearest of them in hand and still wanting one, it has nowhere to put it: it does not wait.)
pub fn saving_for_services(w: &World) -> bool {
    power_wanted(w) && w.economy.money < Facility::TreatmentWorks.spec().price + 2 * URGENT_RESERVE
}

/// Every in-game hour, before anything else is built: a power station more when the evening peak would come near
/// what the stations make, as long as `reserve` dollars stay. Gas first, coal (cheaper to run) once the town is
/// big enough for it and can afford it. Returns how many were placed.
pub fn keep_services(w: &mut World, reserve: i64) -> u32 {
    if !w.time.tick.is_multiple_of(crate::balance::TICKS_PER_HOUR as u64) {
        return 0;
    }
    let mut placed = 0;
    let reserve = if power_wanted(w) {
        reserve.min(URGENT_RESERVE)
    } else {
        reserve
    };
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
    placed + keep_water(w, reserve)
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
    // Water: pumps upstream for the same town (about 9 residents' worth of water per kW of its power), and an
    // outfall downstream (sewage works open with the town's size).
    // (The outfall first, as far downstream as it goes: the pumps then go
    // above it.)
    let water = need * 1000.0 / 0.7 * crate::balance::WATER_M3H_PER_RESIDENT * 1.7;
    if firm(w, Service::Sewage) < water {
        let _ = place_toward(w, Facility::Outfall, 1.0);
    }
    for _ in 0..20 {
        if firm(w, Service::Water) >= water {
            break;
        }
        if !matches!(place_toward(w, Facility::WaterPump, -1.0), Ok(true)) {
            break;
        }
    }
    // The pumps run on power.
    let pumps: f32 = w
        .buildings
        .values()
        .filter_map(|b| b.placed)
        .flat_map(|p| p.spec().needs.iter())
        .filter(|n| n.0 == Service::Power)
        .map(|n| n.1)
        .sum();
    for _ in 0..4 {
        if firm_power(w) >= need + pumps {
            break;
        }
        if !matches!(place_near_highway(w, Facility::GasPlant), Ok(true)) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The river sites `place_toward` leaves out could only fail: every lot
    /// `services::snap` gives from a cell has its middle (as laid out and
    /// moved clear of the roads) within `snap_reach` of that cell.
    #[test]
    fn lots_snapped_from_a_cell_lie_within_the_snap_reach() {
        let mut w = World::new(5);
        crate::scenarios::prebuilt(&mut w, |w| {
            crate::scenarios::european(w);
        });
        for f in [Facility::WaterPump, Facility::Outfall, Facility::TreatmentWorks] {
            let reach = snap_reach(&w, f);
            let mut n = 0;
            for (c, x) in w.zoning.cells() {
                if !x.free() || x.fronts == 0 {
                    continue;
                }
                let p = w.zoning.cell_center(c).expect("a cell has a centre");
                for turn in 0..2 {
                    let Some((cell, facing)) = services::snap(&w, f, p, turn) else {
                        continue;
                    };
                    let fp = services::layout(&w, f, cell, facing).expect("a snapped lot lays out");
                    let d = crate::geom::dist(fp.center, p);
                    assert!(d <= reach, "{f:?} from {c:?}: {d} m > {reach} m");
                    n += 1;
                }
            }
            assert!(n > 1000, "{n}");
        }
    }
}

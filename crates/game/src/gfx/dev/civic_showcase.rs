//! Dev aid (`CITYSIM_GFX_CIVIC=1`, or `=x,z` for the spot): the fire, police and health services in a real town,
//! for stills. Once the town has loaded, near the spot (by default the middle of its buildings) it burns a building
//! out (a ruin) and damages another before any station stands (nobody comes), then places a main fire station, a
//! fire station, a police station, a clinic and a hospital on free land near the spot, raises a fire, a break-in and
//! an illness there and runs the town until the fire engines work at the fire, then raises a second fire whose
//! engines are still on their way. It logs where everything is (`civic showcase:` lines) for `CITYSIM_GFX_POSE`.
//! It changes the world as the interface's dev shots do: never in a game. `CITYSIM_GFX_CIVIC_MAP=fire|police|health`
//! holds that service's map on (over what the stills ask for); `CITYSIM_GFX_CIVIC_DARK=1` darkens the street
//! lamps west of the spot as a brown-out would (`BrownoutGrid`, held over what the town's power says).
//!
//! `CITYSIM_GFX_WASTE=1` (or `=x,z`): the refuse service in the same way. The town's refuse has waited five days
//! (its service starts then), so bags pile up at every front; a refuse depot, a recycling yard, a waste incinerator
//! (with refuse in its bunker: it smokes) and a landfill (half full: its mound) go on free land near the spot, and the
//! town runs until a lorry stands at a stop emptying the bins, held there for a few minutes of game time. It logs
//! where everything is (`waste showcase:` lines). `CITYSIM_GFX_CIVIC_MAP=waste` holds the refuse map on.
//!
//! `CITYSIM_GFX_SCHOOL=1` (or `=x,z`): the schools. A primary school, a secondary school and a college go on free land
//! near the spot (the town's bins emptied just before, so no refuse piles up in the pictures); the town runs through a
//! night (the children get their places at the night's review) to the next school day's morning, then minute by minute
//! to 8:45, and is kept as it was at the minute from 7:30 with the most children walking near the primary school,
//! paused, so the stills catch them on their way (`CITYSIM_GFX_SCHOOL_HOURS=a,b` sets the hours searched). It logs where everything is (`school showcase:` lines:
//! each school's lot, its front, its places taken and a pose looking at it; the children on foot to the primary school,
//! nearest first). `CITYSIM_GFX_CIVIC_MAP=education` holds the education map on.

use bevy::prelude::*;
use citysim_sim::services::{self, IncidentKind};
use citysim_sim::{BuildingId, Command, Facility, World};

use crate::shared::{GameSet, OverlayMode, SimWorld};

pub struct CivicShowcasePlugin;

impl Plugin for CivicShowcasePlugin {
    fn build(&self, app: &mut App) {
        if std::env::var("CITYSIM_GFX_CIVIC").is_ok() {
            app.add_systems(Update, showcase);
            if let Some(a) = Alarm::from_env() {
                app.insert_resource(a).add_systems(Update, alarm.after(showcase));
            }
        }
        if std::env::var("CITYSIM_GFX_WASTE").is_ok() {
            app.add_systems(Update, waste_showcase);
        }
        if std::env::var("CITYSIM_GFX_SCHOOL").is_ok() {
            app.add_systems(Update, school_showcase);
        }
        let map = match std::env::var("CITYSIM_GFX_CIVIC_MAP").as_deref() {
            Ok("fire") => Some(citysim_sim::Service::Fire),
            Ok("police") => Some(citysim_sim::Service::Police),
            Ok("health") => Some(citysim_sim::Service::Health),
            Ok("waste") => Some(citysim_sim::Service::Waste),
            Ok("education") => Some(citysim_sim::Service::Education),
            _ => None,
        };
        if std::env::var("CITYSIM_GFX_CIVIC_DARK").is_ok() {
            app.add_systems(Update, dark_west.in_set(GameSet::Render));
        }
        if let Some(s) = map {
            // (After the stills have asked for theirs, before anything draws.)
            app.add_systems(
                Update,
                (move |mut mode: ResMut<OverlayMode>| {
                    mode.set_if_neq(OverlayMode::Service(s));
                })
                .in_set(GameSet::Hover),
            );
        }
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    Vec2::from(a).distance(Vec2::from(b))
}

/// Run the town for `secs` seconds of game time.
fn run(w: &mut World, secs: f32) {
    for _ in 0..(secs * citysim_sim::TICKS_PER_SECOND as f32) as u32 {
        w.step();
    }
}

/// The zoned buildings nearest `p` (none of the player's), nearest first.
fn nearest(w: &World, p: [f32; 2], skip: &[BuildingId]) -> Vec<BuildingId> {
    let mut v: Vec<(f32, BuildingId)> = w
        .buildings
        .iter()
        .filter(|(id, b)| !b.is_placed() && !skip.contains(id))
        .map(|(id, b)| (dist(b.center(), p), id))
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|x| x.1).collect()
}

/// Place `f` on free land as near `p` as it fits; its lot's middle.
fn place_near(w: &mut World, f: Facility, p: [f32; 2]) -> Option<[f32; 2]> {
    let mut sites: Vec<(f32, citysim_sim::CellRef, citysim_sim::Facing, [f32; 2])> = Vec::new();
    for (c, x) in w.zoning.cells() {
        if !(x.free() && x.fronts != 0) {
            continue;
        }
        let Some(at) = w.zoning.cell_center(c) else { continue };
        if dist(at, p) > 500.0 {
            continue;
        }
        let Some((cell, facing)) = services::snap(w, f, at, 0) else {
            continue;
        };
        let Ok(plot) = services::plot(w, f, cell, facing) else {
            continue;
        };
        let mid = plot.footprint.center;
        sites.push((dist(mid, p), cell, facing, mid));
    }
    sites.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, cell, facing, mid) in sites.into_iter().take(60) {
        if w.apply(Command::Place {
            facility: f,
            cell,
            facing,
        })
        .is_ok()
        {
            return Some(mid);
        }
    }
    None
}

/// The spot `var` names (`x,z`), else the middle of the town's buildings.
fn spot(w: &World, var: &str) -> [f32; 2] {
    std::env::var(var)
        .ok()
        .and_then(|s| {
            let (x, z) = s.split_once(',')?;
            Some([x.trim().parse().ok()?, z.trim().parse().ok()?])
        })
        .unwrap_or_else(|| {
            let n = w.buildings.len().max(1) as f32;
            let s = w.buildings.iter().fold([0.0f32; 2], |a, (_, b)| {
                let c = b.center();
                [a[0] + c[0], a[1] + c[1]]
            });
            [s[0] / n, s[1] / n]
        })
}

/// The player's building of `f` whose lot's middle is nearest `p`.
fn placed_at(w: &World, f: Facility, p: [f32; 2]) -> Option<BuildingId> {
    w.buildings
        .iter()
        .filter(|(_, b)| b.placed.is_some_and(|x| x.facility == f))
        .min_by(|a, b| dist(a.1.center(), p).total_cmp(&dist(b.1.center(), p)))
        .map(|(id, _)| id)
}

/// The refuse service's showcase (`CITYSIM_GFX_WASTE`, see the module).
fn waste_showcase(mut sim: ResMut<SimWorld>, mut done: Local<bool>) {
    use citysim_sim::services::waste::{self, RoundStage};
    if *done || sim.world.buildings.len() < 50 {
        return;
    }
    *done = true;
    let w = &mut sim.world;
    let p = spot(w, "CITYSIM_GFX_WASTE");
    info!("waste showcase: spot {p:?}");
    w.economy.money = w.economy.money.max(5_000_000);
    let now = w.time.tick;
    w.services.civic.grace_until = w.services.civic.grace_until.min(now);
    // Nobody has emptied a bin for five days.
    w.services.waste.epoch = now.saturating_sub(5 * citysim_sim::balance::TICKS_PER_DAY as u64);
    w.services.waste.seg_last.clear();
    for f in [
        Facility::WasteDepot,
        Facility::RecyclingYard,
        Facility::Incinerator,
        Facility::Landfill,
    ] {
        // (Unlocked for the showcase whatever the town's size.)
        let pop = w.stats.population;
        w.stats.population = pop.max(f.spec().unlock);
        let at = place_near(w, f, p);
        w.stats.population = pop;
        info!("waste showcase: {f:?} at {at:?}");
        let Some(id) = at.and_then(|at| placed_at(w, f, at)) else {
            continue;
        };
        match f {
            Facility::Landfill => {
                let holds = f.spec().holds;
                w.services.waste.filled.insert(id, holds * 0.55);
            }
            Facility::Incinerator => {
                w.services.waste.bunker.insert(id, 30.0);
            }
            _ => {}
        }
    }
    // Run until a lorry stands at a stop; hold it there a few minutes.
    for _ in 0..400 {
        run(w, 2.0);
        let standing = waste::rounds(w)
            .into_iter()
            .find(|r| r.at.is_some() && matches!(r.stage, RoundStage::Collecting { .. }));
        if let Some(r) = standing {
            let hold = w.time.tick + 240 * citysim_sim::TICKS_PER_SECOND as u64;
            if let Some(x) = w.services.waste.rounds.get_mut(&r.round)
                && let RoundStage::Collecting { stop, .. } = x.stage
            {
                x.stage = RoundStage::Collecting { stop, until: hold };
            }
            info!("waste showcase: lorry collecting at {:?}", r.at);
            break;
        }
    }
    for (_, v) in w.vehicles.iter() {
        if v.class == citysim_sim::VehicleClass::RefuseLorry {
            info!("waste showcase: refuse lorry on the road at {:?}", v.pos);
        }
    }
    let over = w
        .buildings
        .iter()
        .filter(|(id, _)| waste::days_waiting(w, *id) > citysim_sim::balance::WASTE_OVERDUE_DAYS)
        .count();
    info!("waste showcase: {over} buildings with refuse overdue");
    // Piles near the spot, as far from every depot as may be (the last streets the lorries come to).
    let depots: Vec<[f32; 2]> = w
        .buildings
        .values()
        .filter(|b| b.placed.is_some_and(|x| x.facility.is_depot()))
        .map(|b| b.center())
        .collect();
    let far = |c: [f32; 2]| depots.iter().map(|&d| dist(c, d)).fold(f32::INFINITY, f32::min);
    if let Some(b) = nearest(w, p, &[])
        .into_iter()
        .take(400)
        .filter(|&b| waste::days_waiting(w, b) > citysim_sim::balance::WASTE_OVERDUE_DAYS + 0.8)
        .max_by(|&a, &b| {
            let c = |x: BuildingId| w.buildings.get(x).map_or(0.0, |x| far(x.center()));
            c(a).total_cmp(&c(b))
        })
    {
        info!(
            "waste showcase: piles at {:?}",
            w.buildings.get(b).map(|x| crate::gfx::buildings::lot_of(x).c)
        );
    }
}

/// The schools' showcase (`CITYSIM_GFX_SCHOOL`, see the module).
fn school_showcase(mut sim: ResMut<SimWorld>, mut clock: ResMut<crate::shared::SimClock>, mut done: Local<bool>) {
    use citysim_sim::balance::TICKS_PER_HOUR;
    use citysim_sim::services::education;
    if *done || sim.world.buildings.len() < 50 {
        return;
    }
    *done = true;
    let w = &mut sim.world;
    let p = spot(w, "CITYSIM_GFX_SCHOOL");
    info!("school showcase: spot {p:?}");
    w.economy.money = w.economy.money.max(5_000_000);
    // The bins emptied just now, so no piles of refuse stand in the pictures.
    w.services.waste.epoch = w.time.tick;
    w.services.waste.seg_last.clear();
    let mut placed = Vec::new();
    for f in [Facility::PrimarySchool, Facility::SecondarySchool, Facility::College] {
        // (Unlocked for the showcase whatever the town's size.)
        let pop = w.stats.population;
        w.stats.population = pop.max(f.spec().unlock);
        let at = place_near(w, f, p);
        w.stats.population = pop;
        if let Some(id) = at.and_then(|at| placed_at(w, f, at)) {
            placed.push((f, id));
        } else {
            info!("school showcase: no room for a {f:?}");
        }
    }
    // The moment to look for (`CITYSIM_GFX_SCHOOL_HOURS=a,b`, in-game hours of the school day's morning).
    let (from_h, to_h) = std::env::var("CITYSIM_GFX_SCHOOL_HOURS")
        .ok()
        .and_then(|s| {
            let (a, b) = s.split_once(',')?;
            Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
        })
        .unwrap_or((7.5, 8.75));
    // Through the night (places are given at the night's review) to the next school day, half an hour before.
    let minute = (TICKS_PER_HOUR / 60).max(1);
    let start = w.time.day;
    let early = (from_h - 0.5).max(0.0);
    while !(w.time.day > start && education::school_day(w.time.day) && w.time.hour() >= early) {
        for _ in 0..minute * 10 {
            w.step();
        }
    }
    // Minute by minute while the children walk to the primary school, until `to_h`: the world is kept as it was at
    // the minute from `from_h` with the most of them near it (within 30 m, then 60 m, then any).
    let primary = placed.iter().find(|x| x.0 == Facility::PrimarySchool).map(|x| x.1);
    let at = primary
        .and_then(|s| w.buildings.get(s))
        .map(|b| b.center())
        .unwrap_or(p);
    let walking = |w: &World, near: f32| {
        primary.map_or(0, |s| {
            w.walking
                .walkers
                .iter()
                .filter(|(_, x)| x.to == s && dist(x.pos, at) < near)
                .map(|(_, x)| 1 + x.party.len())
                .sum::<usize>()
        })
    };
    let mut best: Option<(usize, World)> = None;
    let mut logged = -1i64;
    while w.time.hour() < to_h {
        for _ in 0..minute {
            w.step();
        }
        let quarter = (w.time.hour() * 4.0) as i64;
        if quarter != logged {
            logged = quarter;
            info!(
                "school showcase: {:.2} h: {} on foot to the primary school, {} within 60 m, {} within 30 m",
                w.time.hour(),
                walking(w, f32::INFINITY),
                walking(w, 60.0),
                walking(w, 30.0)
            );
        }
        if w.time.hour() < from_h {
            continue;
        }
        let n = walking(w, 30.0) * 1_000_000 + walking(w, 60.0) * 1000 + walking(w, f32::INFINITY);
        if best.as_ref().is_none_or(|b| n > b.0) {
            best = Some((n, w.clone()));
        }
    }
    if let Some((_, kept)) = best {
        *w = kept;
    }
    clock.paused = true;
    info!(
        "school showcase: day {} {:.2} h, paused; {} on foot to the primary school, {} within 60 m, {} within 30 m",
        w.time.day,
        w.time.hour(),
        walking(w, f32::INFINITY),
        walking(w, 60.0),
        walking(w, 30.0)
    );
    for &(f, id) in &placed {
        let Some(b) = w.buildings.get(id) else { continue };
        let lot = crate::gfx::buildings::lot_of(b);
        // A pose looking at the front from a little to its right (`CITYSIM_GFX_POSE`: x, z, yaw, pitch, distance).
        let yaw = lot.f.x.atan2(lot.f.y) + 0.45;
        let d = lot.half.max_element() * 2.6;
        info!(
            "school showcase: {f:?} at {:.0},{:.0} front {:.2},{:.2}; {}/{} places; pose {:.0},{:.0},{:.2},0.4,{:.0}",
            lot.c.x,
            lot.c.y,
            lot.f.x,
            lot.f.y,
            education::taken(w, id),
            education::places(w, id),
            lot.c.x,
            lot.c.y,
            yaw,
            d
        );
    }
    if let Some(s) = primary {
        let mut near: Vec<_> = w.walking.walkers.iter().filter(|(_, x)| x.to == s).collect();
        near.sort_by(|a, b| dist(a.1.pos, at).total_cmp(&dist(b.1.pos, at)));
        for (_, x) in near.into_iter().take(12) {
            info!(
                "school showcase: walking to the primary school at {:.0},{:.0} (and {} with them)",
                x.pos[0],
                x.pos[1],
                x.party.len()
            );
        }
    }
}

fn showcase(mut sim: ResMut<SimWorld>, mut alarm: Option<ResMut<Alarm>>, mut done: Local<bool>) {
    if *done || sim.world.buildings.len() < 50 {
        return;
    }
    *done = true;
    let w = &mut sim.world;
    let p = spot(w, "CITYSIM_GFX_CIVIC");
    info!("civic showcase: spot {p:?}");
    w.economy.money = w.economy.money.max(5_000_000);
    // Out of the grace, so an unanswered fire does harm.
    let now = w.time.tick;
    w.services.civic.grace_until = w.services.civic.grace_until.min(now);
    // A ruin and a damaged building, before any station.
    let near = nearest(w, p, &[]);
    let (ruin, scorched) = (near.get(6).copied(), near.get(9).copied());
    for b in [ruin, scorched].into_iter().flatten() {
        let at = w.buildings.get(b).map(|x| x.center());
        info!("civic showcase: burning {b:?} at {at:?}");
        let _ = services::incidents::raise(w, IncidentKind::Fire, b);
    }
    // Break-ins nobody answers leave crime on the police map.
    for &b in near.iter().skip(20).step_by(7).take(8) {
        let _ = services::incidents::raise(w, IncidentKind::Crime, b);
    }
    run(w, 450.0);
    if let Some(b) = ruin {
        let _ = services::incidents::raise(w, IncidentKind::Fire, b);
        run(w, 450.0);
    }
    info!(
        "civic showcase: {} ruins, {} damaged, crime in {} cells",
        w.services.civic.ruins.len(),
        w.services.civic.damaged.len(),
        w.services.civic.crime.len()
    );
    // The stations.
    for f in [
        Facility::FireHq,
        Facility::FireStation,
        Facility::PoliceStation,
        Facility::Clinic,
        Facility::Hospital,
    ] {
        let at = place_near(w, f, p);
        info!("civic showcase: {f:?} at {at:?}");
    }
    // Calls near the spot: a fire fought, a break-in, an illness; then a fire the engines are still driving to.
    // (With the alarm, no fire now: the alarm's is the only one.)
    let skip: Vec<BuildingId> = [ruin, scorched].into_iter().flatten().collect();
    let near = nearest(w, p, &skip);
    if let Some(a) = alarm.as_mut() {
        a.building = match a.near {
            Some(q) => nearest(w, q, &skip).first().copied(),
            None => near.get(14).copied(),
        };
        info!(
            "civic alarm: a fire at {:?} {:.1} s after the scene is ready (game time {:.2} h now)",
            a.building.and_then(|b| w.buildings.get(b)).map(|x| x.center()),
            a.at_s,
            w.time.hour()
        );
    } else if let Some(&b) = near.first() {
        let _ = services::incidents::raise(w, IncidentKind::Fire, b);
        info!("civic showcase: fire at {:?}", w.buildings.get(b).map(|x| x.center()));
    }
    for (k, kind) in [(3, IncidentKind::Crime), (5, IncidentKind::Illness)] {
        for &b in near.iter().skip(k).take(20) {
            if services::incidents::raise(w, kind, b).is_some() {
                info!(
                    "civic showcase: {kind:?} at {:?}",
                    w.buildings.get(b).map(|x| x.center())
                );
                break;
            }
        }
    }
    if alarm.is_some() {
        // Until no other fire burns, so the alarm's is the only one in the pictures.
        let burning = |w: &World| {
            w.services
                .civic
                .incidents
                .values()
                .filter(|i| i.kind == IncidentKind::Fire)
                .count()
        };
        let mut waited = 0;
        while burning(w) > 0 && waited < 1200 {
            run(w, 5.0);
            waited += 5;
        }
        info!(
            "civic alarm: {waited} s run until no fire burns ({} still burning)",
            burning(w)
        );
    } else {
        for _ in 0..120 {
            run(w, 5.0);
            if services::at_work(w)
                .iter()
                .any(|a| a.class == citysim_sim::VehicleClass::FireEngine)
            {
                break;
            }
        }
        if let Some(&b) = near.get(14) {
            let _ = services::incidents::raise(w, IncidentKind::Fire, b);
            info!(
                "civic showcase: second fire at {:?}",
                w.buildings.get(b).map(|x| x.center())
            );
        }
    }
    run(w, 4.0);
    for a in services::at_work(w) {
        info!("civic showcase: at work {:?} at {:?}", a.class, a.pos);
    }
    for (_, v) in w.vehicles.iter() {
        if v.siren {
            info!("civic showcase: {:?} on its way, siren", v.class);
        }
    }
}

/// `CITYSIM_GFX_CIVIC_ALARM=s[,x,z]`: instead of the showcase's two fires, one fire raised `s` seconds of game time
/// after the scene is ready (in the building nearest `x,z`, else one near the spot), for a video of the alarm: its
/// engine turning out, driving there with its siren, the crew at work and the fire put out. Each step of it is logged
/// (`civic alarm:` lines, seconds after the call), with the engine's position every two seconds on the way.
#[derive(Resource)]
struct Alarm {
    at_s: f32,
    near: Option<[f32; 2]>,
    building: Option<BuildingId>,
    /// The tick the scene was ready on, and the call once raised (its id and tick).
    ready_tick: Option<u64>,
    call: Option<(u32, u64)>,
    said: String,
    next_pos_s: f32,
}

impl Alarm {
    fn from_env() -> Option<Alarm> {
        let v: Vec<f32> = std::env::var("CITYSIM_GFX_CIVIC_ALARM")
            .ok()?
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        let at_s = *v.first()?;
        Some(Alarm {
            at_s,
            near: (v.len() >= 3).then(|| [v[1], v[2]]),
            building: None,
            ready_tick: None,
            call: None,
            said: String::new(),
            next_pos_s: 0.0,
        })
    }
}

/// Raise the alarm's fire when its time comes, then log how the call goes.
fn alarm(mut sim: ResMut<SimWorld>, ready: Res<crate::shared::SceneReady>, mut a: ResMut<Alarm>) {
    let Some(b) = a.building else { return };
    if !ready.0 {
        return;
    }
    let w = &mut sim.world;
    let tps = citysim_sim::TICKS_PER_SECOND as u64;
    let ready_tick = *a.ready_tick.get_or_insert(w.time.tick);
    let Some((id, raised)) = a.call else {
        if w.time.tick >= ready_tick + (a.at_s * tps as f32) as u64 {
            a.call = services::incidents::raise(w, IncidentKind::Fire, b).map(|id| (id, w.time.tick));
            info!(
                "civic alarm: fire at {:?} (game time {:.2} h, tick {}, the scene ready at tick {ready_tick})",
                w.buildings.get(b).map(|x| x.center()),
                w.time.hour(),
                w.time.tick
            );
        }
        return;
    };
    let s = w.time.tick.saturating_sub(raised) as f32 / tps as f32;
    let civic = &w.services.civic;
    let call = civic.incidents.get(&id);
    let run = call
        .and_then(|c| c.run)
        .and_then(|r| civic.runs.get(&r).map(|x| (r, x)));
    let vehicle = run.and_then(|(_, r)| r.vehicle).and_then(|v| w.vehicles.get(v));
    let line = match (call, run) {
        (None, _) => "the call is over (the fire is out)".to_string(),
        (Some(c), None) => format!("{:?}", c.state),
        (Some(c), Some((r, x))) => format!(
            "{:?}, run {r} from the station at {:?}: {:?}{}",
            c.state,
            w.buildings.get(x.station).map(|b| b.center()),
            x.stage,
            if vehicle.is_some() { ", on the road" } else { "" }
        ),
    };
    if line != a.said {
        info!("civic alarm: +{s:.1} s: {line}");
        a.said = line;
    }
    if let Some(v) = vehicle
        && s >= a.next_pos_s
    {
        let at = citysim_sim::drive::vehicle_pose(w, v).0;
        info!("civic alarm: +{s:.1} s: the engine at {:.0},{:.0}", at[0], at[1]);
        a.next_pos_s = s + 2.0;
    }
}

/// The brown-out grid dark west of the spot (`CITYSIM_GFX_CIVIC_DARK`).
fn dark_west(sim: Res<SimWorld>, mut grid: ResMut<crate::gfx::city_material::BrownoutGrid>) {
    use crate::gfx::city_material::{BROWNOUT_CELL_M, BROWNOUT_N};
    let x = std::env::var("CITYSIM_GFX_CIVIC")
        .ok()
        .and_then(|s| s.split_once(',').and_then(|(x, _)| x.trim().parse::<f32>().ok()))
        .unwrap_or_else(|| {
            let n = sim.world.buildings.len().max(1) as f32;
            sim.world.buildings.iter().map(|(_, b)| b.center()[0]).sum::<f32>() / n
        });
    let mut next = crate::gfx::city_material::BrownoutGrid::default();
    for (k, v) in next.0.iter_mut().enumerate() {
        if ((k % BROWNOUT_N) as f32 + 0.5) * BROWNOUT_CELL_M < x {
            *v = 1.0;
        }
    }
    if *grid != next {
        *grid = next;
    }
}

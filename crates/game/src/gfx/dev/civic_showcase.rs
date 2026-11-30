//! Dev aid (`CITYSIM_GFX_CIVIC=1`, or `=x,z` for the spot): the fire, police and health services in a real town,
//! for stills. Once the town has loaded, near the spot (by default the middle of its buildings) it burns a building
//! out (a ruin) and damages another before any station stands (nobody comes), then places a main fire station, a
//! fire station, a police station, a clinic and a hospital on free land near the spot, raises a fire, a break-in and
//! an illness there and runs the town until the fire engines work at the fire, then raises a second fire whose
//! engines are still on their way. It logs where everything is (`civic showcase:` lines) for `CITYSIM_GFX_POSE`.
//! It changes the world as the interface's dev shots do: never in a game. `CITYSIM_GFX_CIVIC_MAP=fire|police|health`
//! holds that service's map on (over what the stills ask for); `CITYSIM_GFX_CIVIC_DARK=1` darkens the street
//! lamps west of the spot as a brown-out would (`BrownoutGrid`, held over what the town's power says).

use bevy::prelude::*;
use citysim_sim::services::{self, IncidentKind};
use citysim_sim::{BuildingId, Command, Facility, World};

use crate::shared::{GameSet, OverlayMode, SimWorld};

pub struct CivicShowcasePlugin;

impl Plugin for CivicShowcasePlugin {
    fn build(&self, app: &mut App) {
        if std::env::var("CITYSIM_GFX_CIVIC").is_ok() {
            app.add_systems(Update, showcase);
        }
        let map = match std::env::var("CITYSIM_GFX_CIVIC_MAP").as_deref() {
            Ok("fire") => Some(citysim_sim::Service::Fire),
            Ok("police") => Some(citysim_sim::Service::Police),
            Ok("health") => Some(citysim_sim::Service::Health),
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

fn showcase(mut sim: ResMut<SimWorld>, mut done: Local<bool>) {
    if *done || sim.world.buildings.len() < 50 {
        return;
    }
    *done = true;
    let w = &mut sim.world;
    let p = std::env::var("CITYSIM_GFX_CIVIC")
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
        });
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
    let skip: Vec<BuildingId> = [ruin, scorched].into_iter().flatten().collect();
    let near = nearest(w, p, &skip);
    if let Some(&b) = near.first() {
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

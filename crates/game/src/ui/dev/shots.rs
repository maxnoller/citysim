//! `CITYSIM_UI_SHOTS=dir` (best with `CITYSIM_DEMO=organic`): walks through
//! every interface state and saves `dir/NN-name.png` for each, then exits.
//! `CITYSIM_UI_SHOTS_ONLY=name,name` limits it to some states (names in
//! [`steps`]). `CITYSIM_UI_TOUR=1` plays a scripted walk through the tools
//! for videos.
//!
//! Drives the real ui through a synthetic cursor and forced tool state
//! (the points of a road being drawn, a held drag), so every state is
//! reproducible on any town.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
use citysim_sim::curve::right_of;
use citysim_sim::{Building, BuildingId, Command, Curve, LatticeId, RoadKind, Zone};

use crate::shared::{
    ActiveTool, BulldozeMode, CameraOverride, CameraPose, GameSet, OverlayMode, PerfDetail, RoadChoice, RoadMode,
    SimClock, SimCommand, SimWorld, ToolModes, WorldCamera, WorldHighlight, ZoneMode, sim_to_world,
};
use crate::ui::fsnap::{dist, rotate};
use crate::ui::shapes::{Draft, Shape};
use crate::ui::toasts::{Toast, ToastKind};
use crate::ui::tools::{Press, ToolState};
use crate::ui::widgets::{UiAction, UiButton};
use crate::ui::{CityPage, InfoTray, UiState};

/// The scenario's world while a step shows a modified copy (broke, day 1);
/// `reset` puts it back.
#[derive(Resource, Default)]
struct SavedWorld(Option<citysim_sim::World>);

/// The graphics quality the run started with (a step that changes it is
/// undone by `reset`).
#[derive(Resource, Default)]
struct SavedQuality(Option<crate::shared::GraphicsQuality>);

fn stash_world(w: &mut World) {
    let copy = w.resource::<SimWorld>().world.clone();
    let mut saved = w.resource_mut::<SavedWorld>();
    if saved.0.is_none() {
        saved.0 = Some(copy);
    }
}

pub struct ShotsPlugin {
    pub dir: PathBuf,
}

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        let only: Option<Vec<String>> = std::env::var("CITYSIM_UI_SHOTS_ONLY")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| s.split(',').map(|p| p.trim().to_string()).collect());
        let steps: Vec<Step> = steps()
            .into_iter()
            .filter(|s| only.as_ref().is_none_or(|o| o.iter().any(|n| n == s.name)))
            .collect();
        app.insert_resource(Runner {
            dir: self.dir.clone(),
            steps,
            index: 0,
            t: 0.0,
            entered: false,
            shot: false,
            frames: 0,
        })
        .init_resource::<Pointer>()
        .init_resource::<SavedWorld>()
        .init_resource::<SavedQuality>()
        .add_systems(
            Update,
            run_shots
                .in_set(GameSet::Input)
                .before(crate::ui::widgets::button_clicks),
        )
        .add_systems(
            Update,
            drive_pointer
                .in_set(GameSet::Input)
                .after(run_shots)
                .before(crate::ui::widgets::button_clicks),
        );
    }
}

/// Where the synthetic pointer is, whether the left button is held, and
/// tool state forced every frame.
#[derive(Resource, Default, Clone)]
struct Pointer {
    target: PointerTarget,
    hold: bool,
    /// Glide towards the target instead of jumping (tour mode).
    smooth: bool,
    current: Option<Vec2>,
    /// A road being drawn (re-applied every frame: a tool change resets it).
    draft: Option<Draft>,
    /// A held press (drags).
    press: Option<Press>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum PointerTarget {
    #[default]
    None,
    Ground([f32; 2]),
    Button(UiAction),
    /// A point stored in `TourData`.
    Data(usize),
}

type Setup = fn(&mut World);

struct Step {
    name: &'static str,
    /// Seconds to let the state settle before the capture.
    wait: f32,
    setup: Setup,
}

#[derive(Resource)]
struct Runner {
    dir: PathBuf,
    steps: Vec<Step>,
    index: usize,
    t: f32,
    entered: bool,
    shot: bool,
    frames: u32,
}

fn sim(w: &World) -> &citysim_sim::World {
    &w.resource::<SimWorld>().world
}

/// Middle of the town (mean of the buildings), or the highway's end.
fn town_focus(w: &World) -> [f32; 2] {
    let s = sim(w);
    if s.buildings.is_empty() {
        return [150.0, 1028.0];
    }
    let n = s.buildings.len() as f32;
    let (x, y) = s
        .buildings
        .values()
        .fold((0.0, 0.0), |a, b| (a.0 + b.center()[0], a.1 + b.center()[1]));
    [x / n, y / n]
}

fn pose_at(p: [f32; 2], distance: f32) -> CameraPose {
    CameraPose {
        focus: sim_to_world(p, 0.0),
        yaw: 0.35,
        pitch: 0.92,
        distance,
    }
}

fn look(w: &mut World, p: [f32; 2], distance: f32) {
    w.resource_mut::<CameraOverride>().0 = Some(pose_at(p, distance));
}

fn point(w: &mut World, p: Option<[f32; 2]>) {
    if let Some(p) = p {
        w.resource_mut::<Pointer>().target = PointerTarget::Ground(p);
    }
}

fn reset(world: &mut World) {
    if let Some(saved) = world.resource_mut::<SavedWorld>().0.take() {
        world.resource_mut::<SimWorld>().replace(saved);
    }
    let f = town_focus(world);
    look(world, f, 380.0);
    *world.resource_mut::<ActiveTool>() = ActiveTool::Inspect;
    *world.resource_mut::<OverlayMode>() = OverlayMode::None;
    world.resource_mut::<ToolState>().reset();
    *world.resource_mut::<ToolModes>() = ToolModes::default();
    *world.resource_mut::<RoadChoice>() = RoadChoice::Street;
    world.resource_mut::<crate::ui::tools::ToolOptions>().ring_brush = None;
    world.resource_mut::<WorldHighlight>().selected = None;
    let mut ui = world.resource_mut::<UiState>();
    ui.tray = None;
    ui.window = None;
    ui.before_demolish = None;
    ui.hint_visible = false;
    ui.menu_open = false;
    ui.settings_open = false;
    ui.keys_open = false;
    ui.new_game_open = false;
    ui.new_map = 0;
    ui.following = false;
    ui.perf = PerfDetail::Off;
    let quality = *world.resource::<crate::shared::GraphicsQuality>();
    let first = *world.resource_mut::<SavedQuality>().0.get_or_insert(quality);
    if quality != first {
        *world.resource_mut::<crate::shared::GraphicsQuality>() = first;
    }
    // Directly (a ClosePeople message would also drop a selection the
    // step makes this frame).
    let generation = world.resource::<SimWorld>().generation;
    let mut view = world.resource_mut::<crate::ui::panel::PeopleView>();
    view.stack.clear();
    // The panel's world is the one put back (steps select on it straight away).
    view.generation = generation;
    world.resource_mut::<SimClock>().paused = false;
    world.resource_mut::<crate::ui::top::PinnedAlert>().0 = None;
    world.resource_mut::<crate::ui::loading::HoldLoading>().0 = false;
    *world.resource_mut::<Pointer>() = Pointer::default();
}

/// The building nearest to the town's middle that matches `pred`.
fn building_where(w: &World, pred: impl Fn(&Building) -> bool) -> Option<BuildingId> {
    let f = town_focus(w);
    let s = sim(w);
    s.buildings
        .iter()
        .filter(|(_, b)| pred(b))
        .min_by(|a, b| dist(a.1.center(), f).total_cmp(&dist(b.1.center(), f)))
        .map(|(id, _)| id)
}

fn building_pos(w: &World, id: Option<BuildingId>) -> Option<[f32; 2]> {
    Some(sim(w).buildings.get(id?)?.center())
}

/// Open land (no road within `half` metres, no buildings) near the town:
/// its centre.
fn open_land(w: &World, half: f32) -> Option<[f32; 2]> {
    let s = sim(w);
    let f = town_focus(w);
    for k in 0..60 {
        let r = 100.0 + k as f32 * 20.0;
        for a in 0..24 {
            let d = rotate([r, 0.0], a as f32 * 15.0);
            let p = [f[0] + d[0], f[1] + d[1]];
            let edge = s.map.size_m() - half - 20.0;
            if p[0] < half + 20.0 || p[1] < half + 20.0 || p[0] > edge || p[1] > edge {
                continue;
            }
            if s.roads.nearest_segment(p, half).is_some() {
                continue;
            }
            if !s.buildings.values().any(|b| dist(b.center(), p) < half) {
                return Some(p);
            }
        }
    }
    None
}

/// A point in the middle of a long street near the town's middle (curved
/// when `curved`), and its direction.
fn street_spot(w: &World, curved: bool) -> Option<([f32; 2], [f32; 2])> {
    let s = sim(w);
    let f = town_focus(w);
    s.roads
        .segments
        .values()
        .filter(|g| g.kind != RoadKind::Highway && g.length > 60.0 && g.curve.is_straight() != curved)
        .min_by(|a, b| {
            let ma = a.curve.point_at(a.length * 0.5, 0.0);
            let mb = b.curve.point_at(b.length * 0.5, 0.0);
            dist(ma, f).total_cmp(&dist(mb, f))
        })
        .map(|g| {
            let p = g.curve.pose_at(g.length * 0.5, 0.0);
            (p.pos, p.dir)
        })
}

/// The straight street near the town's middle with the most homes an avenue would take down (#35): the two ends of
/// the stretch the upgrade tool drags over (all but its ends).
fn homes_street(w: &World) -> Option<([f32; 2], [f32; 2])> {
    let s = sim(w);
    let f = town_focus(w);
    s.roads
        .segments
        .values()
        .filter(|g| g.kind == RoadKind::Street && g.curve.is_straight() && g.length > 60.0)
        .filter(|g| dist(g.curve.point_at(g.length * 0.5, 0.0), f) < 700.0)
        .map(|g| {
            let n = s
                .buildings_in_reserve(&g.curve, RoadKind::Avenue)
                .into_iter()
                .filter(|&b| s.buildings[b].has_homes())
                .count();
            (n, g)
        })
        .filter(|(n, _)| *n > 0)
        .max_by_key(|(n, g)| (*n, (g.length * 10.0) as i64))
        .map(|(_, g)| {
            (
                g.curve.point_at(g.length * 0.15, 0.0),
                g.curve.point_at(g.length * 0.85, 0.0),
            )
        })
}

fn mid(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

/// A steeper, closer look than `look`.
fn look_close(w: &mut World, p: [f32; 2], distance: f32) {
    w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
        focus: sim_to_world(p, 0.0),
        yaw: 0.35,
        pitch: 1.0,
        distance,
    });
}

/// A home near the town's middle with a straight piece of `kind` that could be built from the road in front of it
/// out through its lot: the point on the road and the direction to the home.
fn home_front(w: &World, kind: RoadKind) -> Option<([f32; 2], [f32; 2])> {
    let s = sim(w);
    let f = town_focus(w);
    let base = crate::ui::plan::scratch(s);
    let mut homes: Vec<&Building> = s
        .buildings
        .values()
        .filter(|b| b.has_homes() && b.residents() > 0)
        .collect();
    homes.sort_by(|a, b| dist(a.center(), f).total_cmp(&dist(b.center(), f)));
    homes.into_iter().take(40).find_map(|b| {
        let c = b.center();
        let (seg, _, _) = s.roads.nearest_segment(c, 40.0)?;
        let p = s.roads.segments[seg].nearest(c).2;
        let d = citysim_sim::curve::unit([c[0] - p[0], c[1] - p[1]]);
        let op = crate::ui::plan::road_op(Curve::straight(p, add(p, d, 40.0)), kind);
        crate::ui::plan::evaluate(&base, &[op])
            .0
            .first_error()
            .is_none()
            .then_some((p, d))
    })
}

/// Reset, then a window of `w` x `h` at interface size `scale` (an index into `settings::UI_SCALES`).
fn window_at(world: &mut World, w: u32, h: u32, scale: usize) {
    reset(world);
    world.resource_mut::<UiState>().ui_scale = scale;
    if let Ok(mut win) = world
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(world)
    {
        win.resolution.set(w as f32, h as f32);
    }
}

/// An avenue curve being drawn across open land (as `road-curve`: its price has four digits).
fn avenue_curve(w: &mut World) {
    let Some(o) = open_land(w, 150.0) else { return };
    let a = add(o, [-1.0, 0.0], 130.0);
    let corner = add(o, [0.0, -1.0], 40.0);
    let d = rotate(citysim_sim::curve::unit([corner[0] - a[0], corner[1] - a[1]]), 90.0);
    drawing(w, RoadMode::Curve, Shape::Curve, &[a, corner], &[]);
    *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
    point(w, Some(add(add(corner, d, 110.0), [d[1], -d[0]], 3.0)));
    look(w, add(o, [-1.0, 0.0], 30.0), 380.0);
}

/// The zone fill tool beside a street (as `zone-fill`).
fn zone_fill(w: &mut World) {
    let Some((p, d)) = street_spot(w, false) else { return };
    *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Industrial));
    w.resource_mut::<ToolModes>().zone = ZoneMode::Fill;
    point(w, Some(add(p, right_of(d), 12.0)));
    look(w, p, 260.0);
}

/// Centre and half-size of a set of points.
fn extent(pts: &[[f32; 2]]) -> ([f32; 2], f32) {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    (c, ((hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.5).max(1.0))
}

fn add(a: [f32; 2], b: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

/// A new game with an avenue from the highway's end, the road tool in its
/// junction mode with the grand ring picked over the joint (`built`: the
/// ring built, the tool still over it).
fn gateway_ring(w: &mut World, built: bool) {
    reset(w);
    stash_world(w);
    let mut fresh = citysim_sim::World::new(1);
    let end = fresh
        .highway_entry_cell()
        .offset(citysim_sim::balance::HIGHWAY_STUB_CELLS - 1, 0)
        .center();
    let _ = fresh.apply(Command::BuildCurve {
        curve: Curve::straight(end, add(end, [1.0, 0.0], 320.0)),
        kind: RoadKind::Avenue,
    });
    let node = fresh.roads.node_at(end);
    if built && let Some(node) = node {
        let _ = fresh.apply(Command::SetRoundabout {
            node,
            size: Some(citysim_sim::RoundaboutSize::Grand),
        });
        for _ in 0..citysim_sim::balance::TICKS_PER_HOUR {
            fresh.step();
        }
    }
    w.resource_mut::<SimWorld>().replace(fresh);
    *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
    w.resource_mut::<ToolModes>().road = RoadMode::Junction;
    w.resource_mut::<crate::ui::tools::ToolOptions>().ring_brush = Some(citysim_sim::RoundaboutSize::Grand);
    point(w, Some(end));
    w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
        focus: sim_to_world(add(end, [1.0, 0.0], 20.0), 0.0),
        yaw: 0.5,
        pitch: 0.95,
        distance: 170.0,
    });
}

/// A new town east of the highway's end: the highway built on 640 m, an
/// avenue on from it into a grid of streets, a ramp off the highway 260 m
/// on down to the grid's first street. `grown`: zoned, grown to its second
/// morning rush and the ramp in use; else the road tool drawing the ramp.
fn ramp_town(w: &mut World, grown: bool) {
    reset(w);
    stash_world(w);
    let mut fresh = citysim_sim::World::new(4);
    fresh.economy.money = 2_000_000;
    let end = fresh
        .highway_entry_cell()
        .offset(citysim_sim::balance::HIGHWAY_STUB_CELLS - 1, 0)
        .center();
    let at = |dx: f32, dy: f32| [end[0] + dx, end[1] + dy];
    let road = |w: &mut citysim_sim::World, a: [f32; 2], b: [f32; 2], kind: RoadKind| {
        let _ = w.apply(Command::BuildCurve {
            curve: Curve::straight(a, b),
            kind,
        });
    };
    road(&mut fresh, end, at(640.0, 0.0), RoadKind::Highway);
    road(&mut fresh, at(640.0, 0.0), at(1040.0, 0.0), RoadKind::Avenue);
    // The grid south of the highway: streets 80 m apart.
    for k in 0..5 {
        let y = 64.0 + 80.0 * k as f32;
        road(&mut fresh, at(460.0, y), at(1040.0, y), RoadKind::Street);
    }
    for k in 0..8 {
        let x = 480.0 + 80.0 * k as f32;
        road(
            &mut fresh,
            at(x, if k >= 2 { 0.0 } else { 64.0 }),
            at(x, 384.0),
            RoadKind::Street,
        );
    }
    let ramp = (at(260.0, 0.0), at(480.0, 64.0));
    if grown {
        road(&mut fresh, ramp.0, ramp.1, RoadKind::Ramp);
        let zone = |w: &mut citysim_sim::World, x0: f32, y0: f32, x1: f32, y1: f32, z: Zone| {
            let _ = w.apply(Command::ZoneArea {
                quad: [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)],
                zone: Some(z),
            });
        };
        zone(&mut fresh, 470.0, 70.0, 1040.0, 300.0, Zone::Residential);
        zone(&mut fresh, 470.0, 300.0, 1040.0, 390.0, Zone::Houses);
        zone(&mut fresh, 640.0, -60.0, 1040.0, -6.0, Zone::Industrial);
        zone(&mut fresh, 640.0, 6.0, 1040.0, 60.0, Zone::Mixed);
        let until = citysim_sim::balance::TICKS_PER_DAY as u64 * 5 + 8 * citysim_sim::balance::TICKS_PER_HOUR as u64;
        while fresh.time.tick < until - citysim_sim::balance::START_TICK_OF_DAY as u64 {
            fresh.step();
        }
    }
    w.resource_mut::<SimWorld>().replace(fresh);
    if grown {
        w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
            focus: sim_to_world(at(420.0, 60.0), 0.0),
            yaw: 0.0,
            pitch: 1.1,
            distance: 300.0,
        });
        return;
    }
    *w.resource_mut::<RoadChoice>() = RoadChoice::Ramp;
    drawing(w, RoadMode::Straight, Shape::Straight, &[ramp.0], &[]);
    point(w, Some(ramp.1));
    w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
        focus: sim_to_world(at(360.0, 30.0), 0.0),
        yaw: 0.35,
        pitch: 0.95,
        distance: 260.0,
    });
}

/// A 3 x 3 grid of `kind` at 45 degrees on open land, 100 m apart, and the
/// zone tool (rectangle) over its middle (`zone-grid-*`).
fn zone_grid(w: &mut World, kind: RoadKind) {
    reset(w);
    let Some(o) = open_land(w, 180.0) else { return };
    // `CITYSIM_SHOT_GRID=spacing,degrees` (100, 45).
    let g: Vec<f32> = std::env::var("CITYSIM_SHOT_GRID")
        .unwrap_or_default()
        .split(',')
        .filter_map(|x| x.parse().ok())
        .collect();
    let (spacing, deg) = (g.first().copied().unwrap_or(100.0), g.get(1).copied().unwrap_or(45.0));
    let (u, v) = (rotate([1.0, 0.0], deg), rotate([0.0, 1.0], deg));
    let p = |i: f32, j: f32| add(add(o, u, (i - 1.0) * spacing), v, (j - 1.0) * spacing);
    let mut cmds = Vec::new();
    for k in 0..3 {
        let k = k as f32;
        cmds.push(Command::BuildCurve {
            curve: Curve::straight(p(0.0, k), p(2.0, k)),
            kind,
        });
        cmds.push(Command::BuildCurve {
            curve: Curve::straight(p(k, 0.0), p(k, 2.0)),
            kind,
        });
    }
    // Joined to the town so the land is zoneable.
    if let Some((s, _, _)) = sim(w).roads.nearest_segment(o, 2000.0) {
        let q = sim(w).roads.segments[s].nearest(p(0.0, 0.0)).2;
        cmds.push(Command::BuildCurve {
            curve: Curve::straight(q, p(0.0, 0.0)),
            kind: RoadKind::Street,
        });
    }
    // `CITYSIM_SHOT_ZONE_FIRST=1`: as a player might, the first road built
    // and the land along it zoned before the rest of the grid.
    if std::env::var("CITYSIM_SHOT_ZONE_FIRST").is_ok() {
        let first = cmds.remove(0);
        let link = cmds.pop();
        build_now(w, &[first]);
        let quad = [p(-0.2, -0.6), p(2.2, -0.6), p(2.2, 0.6), p(-0.2, 0.6)];
        let _ = w.resource_mut::<SimWorld>().world.apply(Command::ZoneArea {
            quad,
            zone: Some(Zone::Residential),
        });
        cmds.extend(link);
    }
    build_now(w, &cmds);
    *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Residential));
    w.resource_mut::<ToolModes>().zone = ZoneMode::Marquee;
    point(w, Some(add(o, [1.0, 0.0], 20.0)));
    w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
        focus: sim_to_world(o, 0.0),
        yaw: 0.6,
        pitch: 0.85,
        distance: 230.0,
    });
}

/// A gently curved street built across open land (kept for `reset`).
fn new_curve(w: &mut World) -> Option<Curve> {
    let o = open_land(w, 130.0)?;
    let c = Curve::through_corner(
        add(o, [-1.0, 0.3], 120.0),
        add(o, [0.2, -1.0], 30.0),
        add(o, [1.0, 0.5], 120.0),
    );
    build_now(
        w,
        &[Command::BuildCurve {
            curve: c,
            kind: RoadKind::Street,
        }],
    );
    Some(c)
}

/// Keep the scenario's world for `reset`, then apply `cmds` to the live
/// one (with money to spare).
fn build_now(w: &mut World, cmds: &[Command]) {
    stash_world(w);
    let mut sim = w.resource_mut::<SimWorld>();
    let money = sim.world.economy.money;
    sim.world.economy.money = money.max(0) + 1_000_000;
    for c in cmds {
        let _ = sim.world.apply(c.clone());
    }
    sim.world.economy.money = money;
}

/// Set the road tool and a mode, then force a road being drawn.
fn drawing(w: &mut World, mode: RoadMode, shape: Shape, points: &[[f32; 2]], pieces: &[Curve]) {
    *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
    w.resource_mut::<ToolModes>().road = mode;
    let block_m = w.resource::<crate::ui::tools::ToolOptions>().block_m();
    let mut d = Draft::new(shape, block_m);
    d.pieces = pieces.to_vec();
    d.points = points.to_vec();
    if shape == Shape::Continuous {
        d.start_dir = pieces.last().map(|c| c.end_dir());
    }
    w.resource_mut::<Pointer>().draft = Some(d);
}

/// Hold the button down from `at` (a drag in progress).
fn press(w: &mut World, at: [f32; 2]) {
    let lattice = sim(w).zoning.cell_at(at).map_or(LatticeId::WORLD, |c| c.lattice);
    let mut p = w.resource_mut::<Pointer>();
    p.press = Some(Press {
        at,
        time: 0.0,
        moved: true,
        lattice,
    });
    p.hold = true;
}

/// The owner's chosen mockup in the real game: a curved avenue being
/// drawn while a driving resident is shown in the side panel.
fn mockup(w: &mut World) {
    reset(w);
    // A driver near open land, so the road being drawn has room.
    let spot = open_land(w, 45.0).unwrap_or_else(|| town_focus(w));
    let s = sim(w);
    let who = s
        .citizens
        .iter()
        .filter_map(|(id, c)| match &c.location {
            citysim_sim::citizens::Location::Travelling(j)
                if c.job.is_some() && j.vehicle.is_some_and(|v| s.vehicles.contains_key(v)) =>
            {
                let at = crate::ui::people::person_position(s, id)?;
                Some((dist(at, spot), id, at))
            }
            _ => None,
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let focus = match who {
        Some((_, id, at)) => {
            w.write_message(UiAction::Person(id));
            at
        }
        None => spot,
    };
    *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
    // Screen axes of the shot camera (yaw 0.35): right and down, sim metres.
    let (s35, c35) = 0.35f32.sin_cos();
    let right = [c35, -s35];
    let down = [s35, c35];
    let at = |x: f32, y: f32| add(add(focus, right, x), down, y);
    // A curve across the open land, left of the side panel and above the
    // tray, ending at the cursor.
    let rel = |p: [f32; 2]| {
        let d = [p[0] - focus[0], p[1] - focus[1]];
        (d[0] * right[0] + d[1] * right[1], d[0] * down[0] + d[1] * down[1])
    };
    let (sx, sy) = rel(spot);
    let a = at(sx - 40.0, sy - 10.0);
    let corner = at(sx + 5.0, sy - 12.0);
    drawing(w, RoadMode::Curve, Shape::Curve, &[a, corner], &[]);
    point(w, Some(at(sx + 22.0, sy + 18.0)));
    // The car right of the middle of the screen, held still; the ribbon
    // says what the hour is like (the clock is paused for the picture).
    look(w, at(sx - 22.0, sy - 16.0), 190.0);
    w.resource_mut::<SimClock>().paused = true;
    let rush = crate::ui::top::Alert {
        kind: crate::ui::top::AlertKind::Warning,
        text: "Evening rush is building on the avenue".into(),
    };
    w.resource_mut::<crate::ui::top::PinnedAlert>().0 = Some(rush);
}

fn steps() -> Vec<Step> {
    vec![
        Step {
            name: "idle",
            wait: 6.0,
            setup: reset,
        },
        Step {
            name: "mockup",
            wait: 2.0,
            setup: mockup,
        },
        Step {
            name: "maps",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::Traffic;
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            },
        },
        Step {
            name: "maps-air",
            wait: 2.5,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::Air;
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            },
        },
        Step {
            name: "maps-noise",
            wait: 2.5,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::Noise;
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            },
        },
        Step {
            name: "maps-value",
            wait: 2.5,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::LandValue;
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            },
        },
        Step {
            // The panel of the home whose land is worst (and of the best with
            // `CITYSIM_SHOT_LAND=best`): what its land is worth and why.
            name: "land-home",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let best = std::env::var("CITYSIM_SHOT_LAND").as_deref() == Ok("best");
                let s = sim(w);
                let id = s
                    .buildings
                    .iter()
                    .filter(|(_, b)| b.has_homes() && b.residents() >= 3)
                    .map(|(id, b)| (id, citysim_sim::land::value_at(s, citysim_sim::land::spot_of(b))))
                    .min_by(|a, b| if best { b.1.total_cmp(&a.1) } else { a.1.total_cmp(&b.1) })
                    .map(|(id, _)| id);
                let Some(id) = id else { return };
                w.write_message(UiAction::Place(id));
                let p = building_pos(w, Some(id)).unwrap_or_default();
                look(w, p, 160.0);
                // The cursor out on the open land, off the panel.
                point(w, Some([p[0] - 400.0, p[1] - 400.0]));
            },
        },
        Step {
            name: "maps-zones",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::Zones;
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            },
        },
        Step {
            // T with the maps drawer open turns the traffic map off; the
            // drawer shows "Off".
            name: "maps-traffic-off-by-key",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::Traffic;
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
                w.write_message(UiAction::MapKey(Some(OverlayMode::Traffic)));
            },
        },
        Step {
            name: "stats",
            wait: 1.2,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().window = Some(CityPage::Stats);
            },
        },
        Step {
            name: "perf-small",
            wait: 4.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().perf = PerfDetail::Small;
            },
        },
        Step {
            name: "perf-full",
            wait: 4.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().perf = PerfDetail::Full;
            },
        },
        Step {
            name: "perf-full-busy",
            wait: 4.0,
            setup: |w| {
                // Next to the selection panel and the budget drawer.
                reset(w);
                w.resource_mut::<UiState>().perf = PerfDetail::Full;
                w.resource_mut::<UiState>().window = Some(CityPage::Budget);
                if let Some(id) = building_where(w, |b| b.residents() >= 3) {
                    w.write_message(UiAction::Place(id));
                }
            },
        },
        Step {
            name: "perf-spike",
            wait: 2.0,
            setup: |w| {
                // A real stall: another graphics quality (every pipeline
                // is specialised again); `reset` switches it back.
                reset(w);
                w.resource_mut::<UiState>().perf = PerfDetail::Full;
                w.write_message(UiAction::Quality(crate::shared::GraphicsQuality::Low));
            },
        },
        Step {
            name: "keys",
            wait: 1.0,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::OpenMenu);
                w.write_message(UiAction::Keys);
            },
        },
        Step {
            name: "inspect-junction",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let f = town_focus(w);
                let node = s
                    .roads
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.segments.len() >= 3)
                    .min_by(|a, b| dist(a.1.pos, f).total_cmp(&dist(b.1.pos, f)))
                    .map(|(id, n)| (id, n.pos));
                if let Some((node, pos)) = node {
                    w.resource_mut::<WorldHighlight>().selected =
                        Some(crate::shared::WorldTarget::Junction { node, pos });
                    look(w, pos, 160.0);
                }
            },
        },
        Step {
            name: "inspect-home",
            wait: 1.0,
            setup: |w| {
                reset(w);
                let b = building_where(w, |b| b.has_homes() && b.level > 1 && b.residents() > 0);
                let p = building_pos(w, b);
                point(w, p);
            },
        },
        Step {
            name: "inspect-shop",
            wait: 1.0,
            setup: |w| {
                reset(w);
                let p = building_pos(w, building_where(w, |b| b.has_customers()));
                point(w, p);
            },
        },
        Step {
            name: "inspect-cutoff",
            wait: 1.0,
            setup: |w| {
                reset(w);
                stash_world(w);
                // The sim's own countdown for a home found cut off from the
                // network 7 in-game hours ago (paused, so the hourly check
                // does not clear it again).
                w.resource_mut::<SimClock>().paused = true;
                let b = building_where(w, |b| b.residents() > 0);
                let p = building_pos(w, b);
                let world = &mut w.resource_mut::<SimWorld>().into_inner().world;
                if let Some(id) = b {
                    let hour = citysim_sim::balance::TICKS_PER_HOUR as u64;
                    let since = (world.time.tick / hour).saturating_sub(7) * hour;
                    world.growth.meta.entry(id).unreachable_since = Some(since);
                }
                point(w, p);
            },
        },
        Step {
            name: "inspect-road",
            wait: 1.0,
            setup: |w| {
                reset(w);
                let p = street_spot(w, true).map(|s| s.0);
                point(w, p);
            },
        },
        Step {
            name: "inspect-car",
            wait: 1.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<SimClock>().paused = true;
                let f = town_focus(w);
                let s = sim(w);
                let car = s
                    .vehicles
                    .values()
                    .filter(|v| v.segment.is_some())
                    .min_by(|a, b| dist(a.pos, f).total_cmp(&dist(b.pos, f)))
                    .map(|v| citysim_sim::drive::vehicle_pose(s, v).0);
                if let Some(c) = car {
                    look(w, c, 120.0);
                }
                point(w, car);
            },
        },
        Step {
            name: "tooltip",
            wait: 1.2,
            setup: |w| {
                reset(w);
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::Tool(ActiveTool::Road));
            },
        },
        Step {
            name: "road-straight",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                let r = right_of(d);
                let a = add(p, d, 12.0);
                drawing(w, RoadMode::Straight, Shape::Straight, &[a], &[]);
                // Nearly at right angles: the snap pulls it square.
                point(w, Some(add(add(a, r, 92.0), d, 5.0)));
                look(w, add(a, r, 45.0), 220.0);
            },
        },
        Step {
            name: "road-curve",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some(o) = open_land(w, 150.0) else { return };
                // Start, corner placed; the end near the right angle from
                // the corner, so its guide shows.
                let a = add(o, [-1.0, 0.0], 130.0);
                let corner = add(o, [0.0, -1.0], 40.0);
                let d = crate::ui::fsnap::rotate(citysim_sim::curve::unit([corner[0] - a[0], corner[1] - a[1]]), 90.0);
                drawing(w, RoadMode::Curve, Shape::Curve, &[a, corner], &[]);
                *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
                point(w, Some(add(add(corner, d, 110.0), [d[1], -d[0]], 3.0)));
                look(w, add(o, [-1.0, 0.0], 30.0), 380.0);
            },
        },
        Step {
            name: "road-continuous",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some(o) = open_land(w, 140.0) else { return };
                let a = add(o, [-1.0, 0.0], 120.0);
                let c1 = Curve::continuing(a, [1.0, 0.3], add(o, [-0.3, -1.0], 30.0));
                let c2 = Curve::continuing(c1.end(), c1.end_dir(), add(o, [1.0, -0.2], 70.0));
                drawing(w, RoadMode::Continuous, Shape::Continuous, &[c2.end()], &[c1, c2]);
                // Near straight on from the last piece: its guide shows.
                let dir = c2.end_dir();
                point(w, Some(add(add(c2.end(), dir, 72.0), right_of(dir), 3.0)));
                look(w, add(o, dir, 30.0), 360.0);
            },
        },
        Step {
            name: "road-grid",
            wait: 1.4,
            setup: |w| {
                reset(w);
                let Some(o) = open_land(w, 150.0) else { return };
                // A grid turned by 27°.
                let u = rotate([1.0, 0.0], 27.0);
                let a = add(add(o, u, -100.0), right_of(u), -60.0);
                let b = add(a, u, 200.0);
                drawing(w, RoadMode::Grid, Shape::Grid, &[a, b], &[]);
                point(w, Some(add(b, right_of(u), 125.0)));
                look(w, o, 380.0);
            },
        },
        Step {
            name: "road-refused-tight",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some(o) = open_land(w, 120.0) else { return };
                *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
                let a = add(o, [-1.0, 0.0], 70.0);
                let corner = add(o, [1.0, 0.0], 10.0);
                drawing(w, RoadMode::Curve, Shape::Curve, &[a, corner], &[]);
                point(w, Some(add(corner, [-0.6, 1.0], 26.0)));
                look(w, o, 220.0);
            },
        },
        Step {
            name: "road-refused-close",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                let r = right_of(d);
                // Alongside the street, 5 m off its centre line.
                let a = add(add(p, d, -50.0), r, 5.0);
                drawing(w, RoadMode::Straight, Shape::Straight, &[a], &[]);
                point(w, Some(add(add(p, d, 40.0), r, 5.0)));
                look(w, p, 200.0);
            },
        },
        Step {
            name: "road-broke",
            wait: 1.2,
            setup: |w| {
                reset(w);
                stash_world(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                w.resource_mut::<SimWorld>().world.economy.money = -420;
                let r = right_of(d);
                drawing(w, RoadMode::Straight, Shape::Straight, &[p], &[]);
                point(w, Some(add(p, r, 80.0)));
                look(w, add(p, r, 40.0), 220.0);
            },
        },
        Step {
            // A chain whose first piece runs through homes and whose live piece is refused: nothing would be
            // built, so no home is marked as going.
            name: "road-chain-refused",
            wait: 1.4,
            setup: |w| {
                reset(w);
                let Some((p, d)) = home_front(w, RoadKind::Avenue) else {
                    return;
                };
                *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
                let b = add(p, d, 40.0);
                // A curve on from the first piece, bending too tightly for an avenue.
                let corner = add(b, d, 10.0);
                drawing(w, RoadMode::Curve, Shape::Curve, &[b, corner], &[Curve::straight(p, b)]);
                point(w, Some(add(add(corner, d, -16.0), right_of(d), 26.0)));
                look(w, add(p, d, 25.0), 170.0);
            },
        },
        Step {
            name: "road-upgrade",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some(c) = new_curve(w) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
                w.resource_mut::<ToolModes>().road = RoadMode::Upgrade;
                *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
                let len = c.length();
                press(w, c.point_at(len * 0.25, 0.0));
                point(w, Some(c.point_at(len * 0.8, 0.0)));
                look(w, c.point_at(len * 0.5, 0.0), 300.0);
            },
        },
        // A lived-in street upgraded to an avenue: its preview marks the
        // homes within the avenue's wider reserve (#35), then the result.
        Step {
            name: "road-upgrade-homes",
            wait: 5.0,
            setup: |w| {
                reset(w);
                let Some((a, b)) = homes_street(w) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
                w.resource_mut::<ToolModes>().road = RoadMode::Upgrade;
                *w.resource_mut::<RoadChoice>() = RoadChoice::Avenue;
                press(w, a);
                point(w, Some(b));
                look_close(w, mid(a, b), 150.0);
            },
        },
        Step {
            name: "road-upgrade-homes-done",
            wait: 6.0,
            setup: |w| {
                reset(w);
                let Some((a, b)) = homes_street(w) else { return };
                let s = sim(w);
                let Some((seg, _, _)) = s.roads.nearest_segment(mid(a, b), 2.0) else {
                    return;
                };
                let (from_m, to_m) = (s.roads.segments[seg].nearest(a).0, s.roads.segments[seg].nearest(b).0);
                build_now(
                    w,
                    &[Command::Clearing(Box::new(Command::SetRoadKind {
                        segment: seg,
                        from_m: from_m.min(to_m),
                        to_m: from_m.max(to_m),
                        kind: RoadKind::Avenue,
                    }))],
                );
                look_close(w, mid(a, b), 150.0);
            },
        },
        // #135: the Roads tab in its junction mode with the ring sizes, a
        // grand roundabout where the highway meets a new game's first road
        // (being placed, then built), and a ring where two roads join.
        Step {
            name: "gateway-ring",
            wait: 2.5,
            setup: |w| gateway_ring(w, false),
        },
        Step {
            name: "gateway-ring-built",
            wait: 3.0,
            setup: |w| gateway_ring(w, true),
        },
        Step {
            name: "joint-ring",
            wait: 3.0,
            setup: |w| {
                reset(w);
                let Some(o) = open_land(w, 160.0) else { return };
                let a = add(o, [-1.0, 0.0], 150.0);
                let joint = o;
                let b = add(o, rotate([1.0, 0.0], 35.0), 150.0);
                build_now(
                    w,
                    &[
                        Command::BuildCurve {
                            curve: Curve::straight(a, joint),
                            kind: RoadKind::Avenue,
                        },
                        Command::BuildCurve {
                            curve: Curve::straight(joint, b),
                            kind: RoadKind::Avenue,
                        },
                    ],
                );
                let node = sim(w).roads.node_at(joint);
                if let Some(node) = node {
                    let mut sim = w.resource_mut::<SimWorld>();
                    let money = sim.world.economy.money;
                    sim.world.economy.money = money.max(0) + 1_000_000;
                    let _ = sim.world.apply(Command::SetRoundabout {
                        node,
                        size: Some(citysim_sim::RoundaboutSize::Medium),
                    });
                    sim.world.economy.money = money;
                }
                *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
                w.resource_mut::<ToolModes>().road = RoadMode::Junction;
                point(w, Some(joint));
                look_close(w, joint, 120.0);
            },
        },
        // #115: a town on a highway built on from the stub, a ramp off it to
        // the town's streets: the ramp being drawn, then the morning rush.
        Step {
            name: "ramp-tool",
            wait: 2.5,
            setup: |w| ramp_town(w, false),
        },
        Step {
            name: "ramp-traffic",
            wait: 3.0,
            setup: |w| ramp_town(w, true),
        },
        Step {
            name: "junction-tool",
            wait: 1.5,
            setup: |w| {
                reset(w);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
                w.resource_mut::<ToolModes>().road = RoadMode::Junction;
                let f = town_focus(w);
                let j = crate::ui::tools::junction_near(sim(w), f, 2000.0).map(|j| j.1);
                if let Some(j) = j {
                    look(w, j, 160.0);
                }
                point(w, j);
            },
        },
        // The junction tool with a roundabout size: a junction where it
        // fits, one where it does not, one where it takes buildings down,
        // and an existing roundabout (`CITYSIM_DEMO=rings`).
        // The placing tool: a car park where it fits, a gas power station
        // where houses are in the way, a pumping station away from the river.
        Step {
            name: "place-ok",
            wait: 1.5,
            setup: |w| place_shot(w, citysim_sim::Facility::CarPark, true),
        },
        Step {
            name: "place-refused",
            wait: 1.5,
            setup: |w| place_shot(w, citysim_sim::Facility::GasPlant, false),
        },
        Step {
            name: "place-water",
            wait: 1.5,
            setup: |w| place_shot(w, citysim_sim::Facility::WaterTower, true),
        },
        // A dense district's parking map before and after a garage is
        // placed there and the town has lived with it for two hours
        // (best on `european`).
        // Power: the stations by the highway; the town short of power (every
        // station at half funding) on the power map, from above (at night with
        // `CITYSIM_DEMO_HOUR=21`: the brown-out), and the budget's lines.
        Step {
            name: "power-plants",
            wait: 2.0,
            setup: |w| power_shot(w, 0),
        },
        Step {
            name: "power-short",
            wait: 2.0,
            setup: |w| power_shot(w, 1),
        },
        Step {
            name: "power-dark",
            wait: 2.0,
            setup: |w| power_shot(w, 2),
        },
        Step {
            name: "power-budget",
            wait: 2.0,
            setup: |w| power_shot(w, 3),
        },
        // Water: the pumping station, a tower and sewage works by the river;
        // the water map; the river fouled downstream of the town's outfall.
        Step {
            name: "water-works",
            wait: 2.0,
            setup: |w| water_shot(w, 0),
        },
        Step {
            name: "water-map",
            wait: 2.0,
            setup: |w| water_shot(w, 1),
        },
        Step {
            name: "water-foul",
            wait: 2.0,
            setup: |w| water_shot(w, 2),
        },
        // Fire, police and health: a fire station, police station, clinic and hospital near the middle of the town
        // (placed if the town has none), a fire and a patient raised by hand; the station's panel with its engine
        // out, the engine's and the ambulance's panels, the hospital's, the safety page, the three maps, a home's
        // safety lines, the drawer's card, the budget's lines, the alarm's toast and the patient's panel.
        Step {
            name: "safety-station",
            wait: 2.0,
            setup: |w| safety_shot(w, 0),
        },
        Step {
            name: "safety-engine",
            wait: 2.0,
            setup: |w| safety_shot(w, 1),
        },
        Step {
            name: "safety-ambulance",
            wait: 2.0,
            setup: |w| safety_shot(w, 2),
        },
        Step {
            name: "safety-hospital",
            wait: 2.0,
            setup: |w| safety_shot(w, 3),
        },
        Step {
            name: "safety-page",
            wait: 2.0,
            setup: |w| safety_shot(w, 4),
        },
        Step {
            name: "safety-fire-map",
            wait: 2.0,
            setup: |w| safety_shot(w, 5),
        },
        Step {
            name: "safety-police-map",
            wait: 2.0,
            setup: |w| safety_shot(w, 6),
        },
        Step {
            name: "safety-health-map",
            wait: 2.0,
            setup: |w| safety_shot(w, 7),
        },
        Step {
            name: "safety-home",
            wait: 2.0,
            setup: |w| safety_shot(w, 8),
        },
        Step {
            name: "safety-drawer",
            wait: 2.0,
            setup: |w| safety_shot(w, 9),
        },
        Step {
            name: "safety-budget",
            wait: 2.0,
            setup: |w| safety_shot(w, 10),
        },
        Step {
            name: "safety-toast",
            wait: 2.0,
            setup: |w| safety_shot(w, 11),
        },
        Step {
            name: "safety-patient",
            wait: 2.0,
            setup: |w| safety_shot(w, 12),
        },
        // Refuse: a depot and a landfill near the town (placed if it has none), stepped until a lorry is on its
        // round (and, for the landfill, the page and the budget, until refuse has been buried); the depot's panel,
        // the landfill's, the waste map, the refuse page, a lorry followed, a building whose refuse is overdue, the
        // drawer's landfill card and the budget's refuse line.
        Step {
            name: "waste-depot",
            wait: 2.0,
            setup: |w| waste_shot(w, 0),
        },
        Step {
            name: "waste-landfill",
            wait: 2.0,
            setup: |w| waste_shot(w, 1),
        },
        Step {
            name: "waste-map",
            wait: 2.0,
            setup: |w| waste_shot(w, 2),
        },
        Step {
            name: "waste-page",
            wait: 2.0,
            setup: |w| waste_shot(w, 3),
        },
        Step {
            name: "waste-lorry",
            wait: 2.0,
            setup: |w| waste_shot(w, 4),
        },
        Step {
            name: "waste-home",
            wait: 2.0,
            setup: |w| waste_shot(w, 5),
        },
        Step {
            name: "waste-drawer",
            wait: 2.0,
            setup: |w| waste_shot(w, 6),
        },
        Step {
            name: "waste-budget",
            wait: 2.0,
            setup: |w| waste_shot(w, 7),
        },
        // Education: a primary and a secondary school near the middle of the town (placed if it has none), stepped
        // until pupils are in the primary one; its panel, a pupil's panel, the education page, the education map with
        // its legend and a home's card under it, the drawer's primary school card, and the panel of a home with a
        // child without a place.
        Step {
            name: "school-panel",
            wait: 2.0,
            setup: |w| education_shot(w, 0),
        },
        Step {
            name: "school-pupil",
            wait: 2.0,
            setup: |w| education_shot(w, 1),
        },
        Step {
            name: "school-page",
            wait: 2.0,
            setup: |w| education_shot(w, 2),
        },
        Step {
            name: "school-map",
            wait: 2.5,
            setup: |w| education_shot(w, 3),
        },
        Step {
            name: "school-drawer",
            wait: 2.0,
            setup: |w| education_shot(w, 4),
        },
        Step {
            name: "school-home",
            wait: 2.0,
            setup: |w| education_shot(w, 5),
        },
        Step {
            name: "carpark-before",
            wait: 2.0,
            setup: |w| carpark_shot(w, false),
        },
        Step {
            name: "carpark-after",
            wait: 2.0,
            setup: |w| carpark_shot(w, true),
        },
        Step {
            name: "ring-fits",
            wait: 1.5,
            setup: |w| ring_shot(w, |p| p.as_ref().is_ok_and(|p| p.buildings.is_empty()), 170.0),
        },
        Step {
            name: "ring-refused",
            wait: 1.5,
            setup: |w| ring_shot(w, |p| p.is_err(), 170.0),
        },
        Step {
            name: "ring-buildings",
            wait: 1.5,
            setup: |w| ring_shot(w, |p| p.as_ref().is_ok_and(|p| !p.buildings.is_empty()), 190.0),
        },
        Step {
            name: "ring-existing",
            wait: 1.5,
            setup: |w| {
                reset(w);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
                w.resource_mut::<ToolModes>().road = RoadMode::Junction;
                let s = sim(w);
                let f = town_focus(w);
                let j = citysim_sim::junction::junction_nodes(s)
                    .filter(|&n| citysim_sim::roundabout::roundabout(s, n) == Some(citysim_sim::RoundaboutSize::Small))
                    .map(|n| s.roads.nodes[n].pos)
                    .min_by(|a, b| dist(*a, f).total_cmp(&dist(*b, f)));
                if let Some(j) = j {
                    look(w, j, 150.0);
                    point(w, Some(j));
                }
            },
        },
        Step {
            name: "zone-paint",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, true) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Residential));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Paint;
                let r = right_of(d);
                let cells: Vec<_> = (0..12)
                    .filter_map(|k| sim(w).zoning.cell_at(add(add(p, d, -30.0 + k as f32 * 5.0), r, 10.0)))
                    .collect();
                press(w, add(p, r, 10.0));
                w.resource_mut::<ToolState>().stroke = cells;
                point(w, Some(add(add(p, d, 30.0), r, 10.0)));
                look(w, p, 160.0);
            },
        },
        Step {
            name: "zone-mixed",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Mixed));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Paint;
                let r = right_of(d);
                let cells: Vec<_> = (0..12)
                    .filter_map(|k| sim(w).zoning.cell_at(add(add(p, d, -30.0 + k as f32 * 5.0), r, 10.0)))
                    .collect();
                press(w, add(p, r, 10.0));
                w.resource_mut::<ToolState>().stroke = cells;
                point(w, Some(add(add(p, d, 30.0), r, 10.0)));
                look(w, p, 160.0);
            },
        },
        Step {
            name: "zone-frontage-curve",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some(c) = new_curve(w) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Residential));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Frontage;
                let mid = c.pose_at(c.length() * 0.5, 0.0);
                point(w, Some(add(mid.pos, right_of(mid.dir), 10.0)));
                look(w, mid.pos, 300.0);
            },
        },
        // A grid of avenues at 45 degrees, square blocks 100 m apart, the zone
        // tool over it: the zoneable land drawn faint, cell by cell (#136);
        // `zone-grid-streets` the same with streets.
        Step {
            name: "zone-grid-avenues",
            wait: 2.5,
            setup: |w| zone_grid(w, RoadKind::Avenue),
        },
        Step {
            name: "zone-grid-streets",
            wait: 2.5,
            setup: |w| zone_grid(w, RoadKind::Street),
        },
        Step {
            name: "zone-fill",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Industrial));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Fill;
                point(w, Some(add(p, right_of(d), 12.0)));
                look(w, p, 260.0);
            },
        },
        Step {
            // Right after `zone-fill`, with the pointer on the same spot: another world comes in whose version
            // counters, day and building count are those of the one before (as a load can), a dead-end street
            // into the filled land. The fill must be this world's (tool caches are keyed on the generation).
            name: "zone-fill-new-world",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                let at = add(p, right_of(d), 12.0);
                let old = sim(w).clone();
                let base = crate::ui::plan::scratch(&old);
                let before = citysim_sim::zoning::fill_area(&old, at, 6000);
                // A dead end into the land beside the street that takes no building and changes the fill.
                let cut = (-6..=6).find_map(|k| {
                    let from = add(p, d, k as f32 * 16.0);
                    let op =
                        crate::ui::plan::road_op(Curve::straight(from, add(from, right_of(d), 48.0)), RoadKind::Street);
                    let (e, after) = crate::ui::plan::evaluate(&base, std::slice::from_ref(&op));
                    let fits = e.first_error().is_none() && e.buildings().is_empty();
                    (fits && citysim_sim::zoning::fill_area(&after, at, 6000) != before)
                        .then(|| e.steps.iter().filter_map(|s| s.cmd.clone()).collect::<Vec<_>>())
                });
                let Some(cmds) = cut else { return };
                stash_world(w);
                let mut new = old.clone();
                new.economy.money += 1_000_000;
                for c in cmds {
                    let _ = new.apply(c);
                }
                new.economy.money = old.economy.money;
                new.versions = old.versions.clone();
                w.resource_mut::<SimWorld>().replace(new);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Industrial));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Fill;
                point(w, Some(at));
                look(w, p, 260.0);
            },
        },
        Step {
            // The hovered-cell frame and the fill preview on land cut where
            // two roads' rows meet at an angle (`zoning::cell_shape`).
            name: "zone-cut",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let f = town_focus(w);
                let cut = citysim_sim::zoning::cell_shapes(s)
                    .into_iter()
                    .filter(|(c, p)| {
                        p.len() >= 3
                            && s.zoning
                                .cell(*c)
                                .is_some_and(|z| z.zone.is_none() && z.building.is_none())
                    })
                    .map(|(_, p)| {
                        let n = p.len() as f32;
                        let at = [
                            p.iter().map(|q| q[0]).sum::<f32>() / n,
                            p.iter().map(|q| q[1]).sum::<f32>() / n,
                        ];
                        (dist(at, f), at)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((_, at)) = cut else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Residential));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Fill;
                point(w, Some(at));
                look(w, at, 110.0);
            },
        },
        Step {
            name: "zone-marquee",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some(c) = new_curve(w) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(Some(Zone::Commercial));
                w.resource_mut::<ToolModes>().zone = ZoneMode::Marquee;
                // Along the straight start of the new road, on its left.
                let p0 = c.pose_at(6.0, 0.0);
                let p1 = c.pose_at(60.0, 0.0);
                press(w, add(p0.pos, right_of(p0.dir), -6.0));
                point(w, Some(add(p1.pos, right_of(p1.dir), -18.0)));
                look(w, p1.pos, 220.0);
            },
        },
        Step {
            name: "dezone-frontage",
            wait: 1.2,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, true) else { return };
                *w.resource_mut::<ActiveTool>() = ActiveTool::Zone(None);
                w.resource_mut::<ToolModes>().zone = ZoneMode::Frontage;
                point(w, Some(add(p, right_of(d), -10.0)));
                look(w, p, 260.0);
            },
        },
        Step {
            name: "bulldoze-road-part",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Bulldoze;
                w.resource_mut::<ToolModes>().bulldoze = BulldozeMode::Road;
                let Some((p, d)) = street_spot(w, false) else { return };
                press(w, add(p, d, -25.0));
                point(w, Some(add(p, d, 25.0)));
                look(w, p, 200.0);
            },
        },
        Step {
            name: "bulldoze-area",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Bulldoze;
                w.resource_mut::<ToolModes>().bulldoze = BulldozeMode::Area;
                let Some(b) = building_pos(w, building_where(w, |_| true)) else {
                    return;
                };
                press(w, add(b, [-1.0, -1.0], 18.0));
                point(w, Some(add(b, [1.0, 1.0], 14.0)));
                look(w, b, 180.0);
            },
        },
        Step {
            name: "demolish-switch",
            wait: 1.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::Demolish);
            },
        },
        Step {
            name: "demolish-on",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Bulldoze;
                w.resource_mut::<ToolModes>().bulldoze = BulldozeMode::Road;
                let Some((p, d)) = street_spot(w, true) else { return };
                point(w, Some(p));
                look(w, add(p, d, 20.0), 240.0);
            },
        },
        Step {
            name: "demolish-building",
            wait: 1.2,
            setup: |w| {
                reset(w);
                *w.resource_mut::<ActiveTool>() = ActiveTool::Bulldoze;
                w.resource_mut::<ToolModes>().bulldoze = BulldozeMode::Road;
                let Some(b) = building_pos(w, building_where(w, |b| b.residents() >= 3)) else {
                    return;
                };
                point(w, Some(b));
                look(w, b, 170.0);
            },
        },
        Step {
            name: "window-stats",
            wait: 1.5,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::Stats);
            },
        },
        Step {
            name: "window-people",
            wait: 1.5,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::CityPeople);
            },
        },
        Step {
            name: "window-budget",
            wait: 1.5,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::ToggleBudget);
                // A column of the day-by-day chart read out.
                w.resource_mut::<Pointer>().target = PointerTarget::None;
            },
        },
        Step {
            name: "window-beside-perf",
            wait: 3.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().perf = PerfDetail::Full;
                w.write_message(UiAction::Stats);
            },
        },
        Step {
            // With the side panel open there is no room beside the full
            // performance panel: it shows as its small strip meanwhile.
            name: "window-perf-crowded",
            wait: 3.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().perf = PerfDetail::Full;
                if let Some(b) = building_where(w, |b| b.residents() > 0) {
                    w.write_message(UiAction::Place(b));
                }
                w.write_message(UiAction::Stats);
            },
        },
        Step {
            name: "route-car",
            wait: 2.0,
            setup: |w| {
                reset(w);
                // A car with a long way still to go, near the middle.
                let s = sim(w);
                let f = town_focus(w);
                let car = s
                    .vehicles
                    .keys()
                    .filter_map(|id| {
                        let pts = crate::ui::route::vehicle_path(s, id)?;
                        let len = crate::ui::route::path_length(&pts);
                        (len > 250.0).then_some((id, pts))
                    })
                    .min_by(|a, b| dist(a.1[0], f).total_cmp(&dist(b.1[0], f)));
                w.resource_mut::<SimClock>().paused = true;
                if let Some((id, pts)) = car {
                    w.write_message(UiAction::Vehicle(id));
                    let (c, r) = extent(&pts);
                    look(w, c, (r * 2.2).clamp(160.0, 900.0));
                }
            },
        },
        Step {
            name: "route-person-home",
            wait: 2.0,
            setup: |w| {
                reset(w);
                // Someone at home whose next trip is known.
                let s = sim(w);
                let who = s
                    .citizens
                    .iter()
                    .filter(|(_, c)| c.job.is_some())
                    .filter_map(|(id, _)| {
                        let t = crate::ui::route::person_trip(s, id)?;
                        (t.state == crate::shared::RouteState::Planned && t.points.len() > 4).then_some((id, t.points))
                    })
                    .nth(2);
                w.resource_mut::<SimClock>().paused = true;
                if let Some((id, pts)) = who {
                    w.write_message(UiAction::Person(id));
                    let (c, r) = extent(&pts);
                    look(w, c, (r * 2.2).clamp(160.0, 900.0));
                }
            },
        },
        Step {
            name: "inspect-pinned",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let Some((p, _)) = street_spot(w, false) else { return };
                let t = crate::ui::tools::target_at(sim(w), p, 6.0);
                w.resource_mut::<WorldHighlight>().selected = t;
                look(w, p, 220.0);
            },
        },
        Step {
            name: "people-home",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let Some(id) = building_where(w, |b| b.residents() >= 3) else {
                    return;
                };
                w.write_message(UiAction::Place(id));
                let p = building_pos(w, Some(id)).unwrap_or_default();
                look(w, p, 160.0);
            },
        },
        Step {
            name: "people-workplace",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let Some(id) = building_where(w, |b| b.uses.workers() >= 4) else {
                    return;
                };
                w.write_message(UiAction::Place(id));
                let p = building_pos(w, Some(id)).unwrap_or_default();
                look(w, p, 160.0);
            },
        },
        Step {
            name: "people-mixed",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let Some(id) = building_where(w, |b| b.uses.len() >= 2 && b.residents() >= 3 && b.uses.workers() >= 1)
                else {
                    return;
                };
                w.write_message(UiAction::Place(id));
                let p = building_pos(w, Some(id)).unwrap_or_default();
                look(w, p, 160.0);
            },
        },
        Step {
            name: "inspect-mixed",
            wait: 1.0,
            setup: |w| {
                reset(w);
                let b = building_where(w, |b| b.uses.len() >= 2 && b.residents() > 0);
                let p = building_pos(w, b);
                point(w, p);
            },
        },
        Step {
            name: "people-person",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let who = s
                    .citizens
                    .iter()
                    .filter(|(_, c)| c.job.is_some() && c.journal.len() >= 2)
                    .map(|(id, _)| id)
                    .next();
                if let Some(id) = who {
                    w.write_message(UiAction::Person(id));
                }
            },
        },
        Step {
            name: "people-follow-car",
            wait: 2.0,
            setup: |w| {
                reset(w);
                // Someone driving with the longest way still to go.
                let s = sim(w);
                let now = s.time.tick;
                let who = s
                    .citizens
                    .iter()
                    .filter_map(|(id, c)| match &c.location {
                        citysim_sim::citizens::Location::Travelling(j)
                            if j.vehicle.is_some_and(|v| s.vehicles.contains_key(v)) =>
                        {
                            Some((j.due_tick.saturating_sub(now), id))
                        }
                        _ => None,
                    })
                    .max_by_key(|x| x.0)
                    .map(|x| x.1);
                if let Some(id) = who {
                    w.write_message(UiAction::Person(id));
                    w.write_message(UiAction::Follow);
                    let at = crate::ui::people::person_position(sim(w), id).unwrap_or_default();
                    w.write_message(crate::shared::CameraGoTo {
                        focus: at,
                        distance: Some(110.0),
                    });
                }
                w.resource_mut::<CameraOverride>().0 = None;
                // Hold the moment: people get out on the calendar long
                // before their car finishes its drive.
                w.resource_mut::<SimClock>().paused = true;
            },
        },
        Step {
            // Someone under way off the map (on foot if anyone is): the
            // camera on where they should be by now, the line from there.
            name: "people-follow-walker",
            wait: 2.5,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let now = s.time.tick;
                let who = s
                    .citizens
                    .iter()
                    .filter_map(|(id, c)| match &c.location {
                        citysim_sim::citizens::Location::Travelling(j)
                            if j.from.is_some() && !j.vehicle.is_some_and(|v| s.vehicles.contains_key(v)) =>
                        {
                            let walking = j.mode == citysim_sim::TravelMode::Walking;
                            Some(((walking, j.due_tick.saturating_sub(now)), id))
                        }
                        _ => None,
                    })
                    .max_by_key(|x| x.0)
                    .map(|x| x.1);
                if let Some(id) = who {
                    w.write_message(UiAction::Person(id));
                    w.write_message(UiAction::Follow);
                }
                w.resource_mut::<CameraOverride>().0 = None;
            },
        },
        Step {
            // Someone walking on the map, followed: the panel, the ring and
            // marker on the figure, the way along the pavements and zebras.
            name: "people-walker",
            wait: 3.0,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let who = s
                    .walking
                    .walkers
                    .iter()
                    .filter(|(_, x)| x.done_m() > 3.0)
                    .max_by_key(|(_, x)| (x.route.marks.len().min(3), (x.left_m() * 10.0) as u32))
                    .map(|(id, _)| *id);
                if let Some(id) = who {
                    let at = s.walking.walkers.get(&id).map(|x| x.pos).unwrap_or_default();
                    w.write_message(UiAction::Person(id));
                    w.write_message(UiAction::Follow);
                    w.write_message(crate::shared::CameraGoTo {
                        focus: at,
                        distance: Some(42.0),
                    });
                }
                w.resource_mut::<CameraOverride>().0 = None;
            },
        },
        Step {
            // F6 into the selection panel.
            name: "panel-focus",
            wait: 1.5,
            setup: |w| {
                reset(w);
                if let Some(b) = building_where(w, |b| b.residents() > 4) {
                    w.write_message(UiAction::Place(b));
                }
                w.resource_mut::<SimClock>().paused = true;
                let mut ui = w.resource_mut::<UiState>();
                ui.focus = Some(crate::ui::tray::FocusArea::Panel);
            },
        },
        Step {
            name: "people-car",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let f = town_focus(w);
                let car = s
                    .vehicles
                    .iter()
                    .filter(|(id, v)| {
                        v.segment.is_some() && citysim_sim::inspect::vehicle(s, *id).is_some_and(|x| x.occupants >= 2)
                    })
                    .min_by(|a, b| dist(a.1.pos, f).total_cmp(&dist(b.1.pos, f)))
                    .map(|(id, v)| (id, citysim_sim::drive::vehicle_pose(s, v).0));
                w.resource_mut::<SimClock>().paused = true;
                if let Some((id, at)) = car {
                    w.write_message(UiAction::Vehicle(id));
                    look(w, add(at, [1.0, 0.0], 30.0), 140.0);
                }
            },
        },
        Step {
            // Someone driving on a midday trip (demo hour 12): the panel names
            // it by its reason ("Driving out for lunch").
            name: "people-lunch",
            wait: 1.5,
            setup: |w| {
                use citysim_sim::inspect::{self, TripReason};
                reset(w);
                let s = sim(w);
                let f = town_focus(w);
                let who = s
                    .vehicles
                    .iter()
                    .filter(|(_, v)| v.segment.is_some())
                    .filter_map(|(id, v)| {
                        let x = inspect::vehicle(s, id)?;
                        let lunch = matches!(
                            x.reason,
                            TripReason::LunchBreak
                                | TripReason::BackToWork
                                | TripReason::OutForLunch
                                | TripReason::HomeFromLunch
                        );
                        lunch.then_some((x.driver?, citysim_sim::drive::vehicle_pose(s, v).0))
                    })
                    .min_by(|a, b| dist(a.1, f).total_cmp(&dist(b.1, f)));
                w.resource_mut::<SimClock>().paused = true;
                if let Some((id, at)) = who {
                    w.write_message(UiAction::Person(id));
                    look(w, add(at, [1.0, 0.0], 30.0), 140.0);
                }
            },
        },
        Step {
            // Someone walking from their door to their parked car (`parking`).
            name: "people-to-car",
            wait: 1.5,
            setup: |w| {
                use citysim_sim::parking::{self, CarStage};
                reset(w);
                let s = sim(w);
                let f = town_focus(w);
                let who = s
                    .walking
                    .walkers
                    .iter()
                    .filter(|(id, x)| parking::stage(s, **id) == Some(CarStage::WalkingToCar) && x.left_m() > 15.0)
                    .map(|(id, x)| (*id, x.pos))
                    .min_by(|a, b| dist(a.1, f).total_cmp(&dist(b.1, f)));
                w.resource_mut::<SimClock>().paused = true;
                if let Some((id, at)) = who {
                    w.write_message(UiAction::Person(id));
                    look(w, add(at, [1.0, 0.0], 12.0), 45.0);
                }
            },
        },
        Step {
            // A driver looking for parking on a full street, their space a
            // block from where they are going (`parking`).
            name: "people-parking",
            wait: 1.5,
            setup: |w| {
                use citysim_sim::parking::{self, CarStage};
                reset(w);
                let s = sim(w);
                let f = town_focus(w);
                let who = s
                    .citizens
                    .iter()
                    .filter(|(id, _)| parking::stage(s, *id) == Some(CarStage::LookingForParking))
                    .filter_map(|(id, c)| {
                        let j = c.location.journey()?;
                        let car = citysim_sim::drive::vehicle_pose(s, s.vehicles.get(j.vehicle?)?).0;
                        let space = parking::spot_pose(s, parking::held_space(s, id)?)?.0;
                        let door = citysim_sim::walk::door(s.buildings.get(j.to)?);
                        Some((id, car, space, dist(space, door)))
                    })
                    // A block away (over 35 m) and near the town's middle,
                    // else whoever parks furthest from their door.
                    .min_by(|a, b| {
                        let key = |x: &(_, [f32; 2], [f32; 2], f32)| {
                            (x.3 <= 35.0, if x.3 > 35.0 { dist(x.1, f) } else { -x.3 })
                        };
                        let (ka, kb) = (key(a), key(b));
                        ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
                    });
                w.resource_mut::<SimClock>().paused = true;
                if let Some((id, car, space, _)) = who {
                    w.write_message(UiAction::Person(id));
                    let mid = [(car[0] + space[0]) * 0.5, (car[1] + space[1]) * 0.5];
                    look(w, add(mid, [1.0, 0.0], 20.0), 90.0);
                }
            },
        },
        Step {
            name: "people-city",
            wait: 1.5,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::CityPeople);
            },
        },
        Step {
            name: "fiscal-deficit",
            wait: 1.2,
            setup: |w| {
                reset(w);
                stash_world(w);
                let mut sim = w.resource_mut::<SimWorld>();
                let f = &mut sim.world.economy.fiscal;
                f.state = citysim_sim::FiscalState::Deficit;
                f.reason = citysim_sim::FiscalReason::RunningAtALoss;
                f.days_in_deficit = 2;
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::ToggleBudget);
            },
        },
        Step {
            name: "fiscal-crisis",
            wait: 1.5,
            setup: |w| {
                reset(w);
                stash_world(w);
                let mut sim = w.resource_mut::<SimWorld>();
                sim.world.economy.money = -2_400;
                let f = &mut sim.world.economy.fiscal;
                f.state = citysim_sim::FiscalState::Crisis;
                f.reason = citysim_sim::FiscalReason::ResidentsLeaving;
                f.service_level = 0.55;
                f.days_in_debt = 4;
                f.left_last_night = 23;
                w.resource_mut::<UiState>().window = Some(CityPage::Budget);
            },
        },
        Step {
            name: "settings",
            wait: 1.2,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::OpenMenu);
                w.write_message(UiAction::OpenSettings);
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::UiScale(1));
            },
        },
        Step {
            name: "new-game",
            wait: 1.2,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::OpenMenu);
                w.write_message(UiAction::NewGame);
                // The 8 km map chosen, the pointer on it.
                w.write_message(UiAction::MapSize(3));
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::MapSize(3));
            },
        },
        Step {
            name: "traffic-overlay",
            wait: 1.5,
            setup: |w| {
                reset(w);
                *w.resource_mut::<OverlayMode>() = OverlayMode::Traffic;
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::Overlay(OverlayMode::Traffic));
            },
        },
        Step {
            name: "budget",
            wait: 1.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().window = Some(CityPage::Budget);
            },
        },
        Step {
            name: "budget-day1",
            wait: 1.0,
            setup: |w| {
                reset(w);
                stash_world(w);
                // A fresh city half a day into day 1: one street, homes and
                // shops zoned beside it.
                let mut fresh = citysim_sim::World::new(1);
                let _ = fresh.apply(Command::BuildCurve {
                    curve: Curve::straight([92.0, 1028.0], [320.0, 1028.0]),
                    kind: RoadKind::Street,
                });
                let _ = fresh.apply(Command::ZoneArea {
                    quad: [[110.0, 1008.0], [310.0, 1008.0], [310.0, 1024.0], [110.0, 1024.0]],
                    zone: Some(Zone::Residential),
                });
                let _ = fresh.apply(Command::ZoneArea {
                    quad: [[110.0, 1032.0], [250.0, 1032.0], [250.0, 1048.0], [110.0, 1048.0]],
                    zone: Some(Zone::Commercial),
                });
                for _ in 0..citysim_sim::balance::TICKS_PER_DAY / 2 {
                    fresh.step();
                }
                w.resource_mut::<SimWorld>().replace(fresh);
                w.resource_mut::<UiState>().window = Some(CityPage::Budget);
            },
        },
        Step {
            name: "toasts",
            wait: 0.8,
            setup: |w| {
                reset(w);
                w.write_message(Toast::new(ToastKind::Success, "City saved"));
                // A real rejected command: a road through a building.
                if let Some(b) = building_pos(w, building_where(w, |_| true)) {
                    w.write_message(SimCommand(Command::BuildCurve {
                        curve: Curve::straight(add(b, [0.0, -1.0], 30.0), add(b, [0.0, 1.0], 30.0)),
                        kind: RoadKind::Street,
                    }));
                }
            },
        },
        Step {
            name: "save-load",
            wait: 1.2,
            setup: |w| {
                reset(w);
                // Only into a scratch slot: never over the player's save.
                if std::env::var_os("CITYSIM_SAVE_DIR").is_some_and(|d| !d.is_empty()) {
                    w.write_message(UiAction::Save);
                    w.write_message(UiAction::Load);
                }
            },
        },
        Step {
            name: "pause-menu",
            wait: 1.0,
            setup: |w| {
                reset(w);
                w.write_message(UiAction::OpenMenu);
                // Keyboard focus on "Load game", the pointer over "Save game".
                w.resource_mut::<crate::ui::menu::MenuFocus>().0 = Some(2);
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::Save);
            },
        },
        Step {
            name: "loading",
            wait: 1.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<crate::ui::loading::HoldLoading>().0 = true;
            },
        },
        Step {
            name: "first-run",
            wait: 1.0,
            setup: |w| {
                reset(w);
                stash_world(w);
                w.resource_mut::<SimWorld>().replace(citysim_sim::World::new(1));
                w.resource_mut::<UiState>().hint_visible = true;
                w.resource_mut::<SimClock>().paused = true;
            },
        },
        Step {
            name: "1440p",
            wait: 3.0,
            setup: |w| {
                reset(w);
                w.resource_mut::<UiState>().window = Some(CityPage::Budget);
                w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::ToggleBudget);
                if let Ok(mut win) = w.query_filtered::<&mut Window, With<PrimaryWindow>>().single_mut(w) {
                    win.resolution.set(2560.0, 1440.0);
                }
            },
        },
        Step {
            name: "1440p-road",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let Some((p, d)) = street_spot(w, false) else { return };
                let r = right_of(d);
                let a = add(p, d, 12.0);
                let corner = add(a, r, 100.0);
                drawing(w, RoadMode::Curve, Shape::Curve, &[a, corner], &[]);
                point(w, Some(add(corner, d, 90.0)));
                look(w, corner, 300.0);
            },
        },
        Step {
            name: "1440p-person",
            wait: 1.5,
            setup: |w| {
                reset(w);
                let s = sim(w);
                let who = s
                    .citizens
                    .iter()
                    .filter(|(_, c)| c.job.is_some())
                    .map(|(id, _)| id)
                    .nth(3);
                if let Some(id) = who {
                    w.write_message(UiAction::Person(id));
                }
            },
        },
        // The drawer at the narrowest wide layout (just above `theme::COMPACT_W`) and at the narrowest compact one
        // (`theme::MIN_LAYOUT`: 1280x720 at 130 %), each with its widest page: roads with a four-digit price, zones.
        Step {
            name: "tight-roads",
            wait: 2.0,
            setup: |w| {
                window_at(w, 1830, 1029, 1);
                avenue_curve(w);
            },
        },
        Step {
            name: "tight-zones",
            wait: 1.5,
            setup: |w| {
                window_at(w, 1830, 1029, 1);
                zone_fill(w);
            },
        },
        Step {
            name: "min-roads",
            wait: 2.0,
            setup: |w| {
                window_at(w, 1280, 720, 3);
                avenue_curve(w);
            },
        },
        Step {
            name: "min-zones",
            wait: 1.5,
            setup: |w| {
                window_at(w, 1280, 720, 3);
                zone_fill(w);
            },
        },
    ]
}

fn run_shots(world: &mut World) {
    let dt = world.resource::<Time<Real>>().delta_secs().min(0.25);
    let mut r = world.remove_resource::<Runner>().expect("runner");
    r.frames += 1;
    if r.frames == 1
        && let Some((x, y)) = std::env::var("CITYSIM_SHOT_SIZE").ok().and_then(|s| {
            let (a, b) = s.split_once('x')?;
            Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
        })
        && let Ok(mut win) = world
            .query_filtered::<&mut Window, With<PrimaryWindow>>()
            .single_mut(world)
    {
        // `CITYSIM_SHOT_SIZE=1920x1080`: the window size for the shots.
        win.resolution.set_physical_resolution(x, y);
    }
    // Count from the moment the scene really draws.
    if r.frames > 3 && world.resource::<crate::shared::SceneReady>().0 {
        r.t += dt;
    }
    if r.index >= r.steps.len() {
        if r.t > 1.0 {
            info!("ui shots done");
            world.write_message(AppExit::Success);
        }
        world.insert_resource(r);
        return;
    }
    let step = &r.steps[r.index];
    if !r.entered {
        r.entered = true;
        r.t = 0.0;
        (step.setup)(world);
    } else if !r.shot && r.t >= step.wait {
        r.shot = true;
        let path = r.dir.join(format!("{:02}-{}.png", r.index + 1, step.name));
        info!("ui shot {}", path.display());
        world.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    } else if r.shot && r.t >= step.wait + 0.6 {
        r.index += 1;
        r.entered = false;
        r.shot = false;
        r.t = 0.0;
    }
    world.insert_resource(r);
}

#[allow(clippy::too_many_arguments)]
fn drive_pointer(
    time: Res<Time<Real>>,
    mut pointer: ResMut<Pointer>,
    data: Option<Res<TourData>>,
    mut tools: ResMut<ToolState>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<WorldCamera>>,
    buttons: Query<(&UiButton, &UiGlobalTransform, &InheritedVisibility)>,
) {
    if let Some(d) = &pointer.draft
        && (tools.draft.points != d.points || tools.draft.pieces != d.pieces)
    {
        tools.draft = d.clone();
    }
    let forced_press = pointer.press.is_some();
    if let Some(p) = pointer.press
        && tools.press != Some(p)
    {
        tools.press = Some(p);
    }
    let Ok(mut win) = window.single_mut() else { return };
    let ground = |p: [f32; 2]| {
        cams.single()
            .ok()
            .and_then(|(cam, tf)| cam.world_to_viewport(tf, sim_to_world(p, 0.0)).ok())
    };
    let target = match pointer.target {
        // Park the pointer over open land at the right, away from every
        // panel (X ignores warps outside the window).
        PointerTarget::None => Some(Vec2::new(win.width() * 0.86, win.height() * 0.42)),
        PointerTarget::Ground(p) => ground(p),
        PointerTarget::Data(i) => data.as_ref().and_then(|d| d.points.get(i).copied()).and_then(ground),
        PointerTarget::Button(a) => buttons
            .iter()
            .find(|(b, _, v)| b.action == a && v.get())
            .map(|(_, tf, _)| tf.translation / win.scale_factor()),
    };
    let pos = match (pointer.smooth, pointer.current, target) {
        (true, Some(cur), Some(t)) if t.x >= 0.0 => {
            let k = crate::ui::widgets::approach(time.delta_secs().min(0.1), 0.16);
            let next = cur + (t - cur) * k;
            Some(if next.distance(t) < 0.5 { t } else { next })
        }
        _ => target,
    };
    pointer.current = pos;
    let pos = pos.map(|p| p.round());
    if win.cursor_position().map(|p| p.round()) != pos {
        win.set_cursor_position(pos);
    }
    if pointer.hold {
        if !mouse.pressed(MouseButton::Left) {
            mouse.press(MouseButton::Left);
            if forced_press {
                // The press is forced above, not a click at the cursor.
                mouse.clear_just_pressed(MouseButton::Left);
            }
        }
    } else if mouse.pressed(MouseButton::Left) {
        mouse.release(MouseButton::Left);
    }
}

// ---------------------------------------------------------------- tour (video)

/// Points the tour computed from the live town.
#[derive(Resource, Default)]
struct TourData {
    points: Vec<[f32; 2]>,
    focus: Option<[f32; 2]>,
}

#[derive(Clone, Copy)]
enum Op {
    /// Glide to a target over about this many seconds (waits for it).
    Go(PointerTarget, f32),
    Click,
    Up,
    Key(KeyCode),
    Wait(f32),
    Run(Setup),
}

#[derive(Resource)]
struct Tour {
    ops: Vec<Op>,
    index: usize,
    t: f32,
    total: f32,
    release_keys: Vec<KeyCode>,
}

pub struct TourPlugin;

impl Plugin for TourPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Tour {
            ops: tour_ops(),
            index: 0,
            t: 0.0,
            total: 0.0,
            release_keys: Vec::new(),
        })
        .init_resource::<TourData>()
        .init_resource::<SavedWorld>()
        .init_resource::<SavedQuality>()
        .insert_resource(Pointer {
            smooth: true,
            ..default()
        })
        .add_systems(
            Update,
            run_tour
                .in_set(GameSet::Input)
                .before(crate::ui::widgets::button_clicks),
        )
        .add_systems(
            Update,
            drive_pointer
                .in_set(GameSet::Input)
                .after(run_tour)
                .before(crate::ui::widgets::button_clicks),
        );
    }
}

/// The tour's points: a curved road across open land (0 start, 1 corner,
/// 2 end), a point beside it to zone (3), a building (4).
fn tour_setup(w: &mut World) {
    reset(w);
    w.resource_mut::<Pointer>().smooth = true;
    let o = open_land(w, 130.0).unwrap_or([600.0, 600.0]);
    let a = add(o, [-1.0, 0.2], 110.0);
    let corner = add(o, [0.3, -1.0], 40.0);
    let end = add(o, [1.0, 0.4], 110.0);
    let c = Curve::through_corner(a, corner, end);
    let mid = c.pose_at(c.length() * 0.5, 0.0);
    let beside = add(mid.pos, right_of(mid.dir), 12.0);
    let house = building_pos(w, building_where(w, |b| b.zone == Zone::Residential)).unwrap_or(o);
    let mut data = w.resource_mut::<TourData>();
    data.points = vec![a, corner, end, beside, house];
    data.focus = Some(o);
}

fn tour_ops() -> Vec<Op> {
    use Op::*;
    use PointerTarget::{Button, Data};
    vec![
        Run(tour_setup),
        Wait(1.0),
        // A curved avenue across open land.
        Go(Button(UiAction::Tool(ActiveTool::Road)), 0.65),
        Click,
        Wait(0.3),
        Go(Button(UiAction::RoadMode(RoadMode::Curve)), 0.65),
        Click,
        Go(Button(UiAction::RoadKind(RoadChoice::Avenue)), 0.65),
        Click,
        Go(Data(0), 0.9),
        Click,
        Go(Data(1), 0.9),
        Click,
        Go(Data(2), 1.2),
        Wait(0.6),
        Click,
        Key(KeyCode::Enter),
        Wait(1.0),
        // Zone along it.
        Go(Button(UiAction::ZoneTool), 0.65),
        Click,
        Go(Button(UiAction::ZoneMode(ZoneMode::Frontage)), 0.65),
        Click,
        Go(Data(3), 1.0),
        Wait(1.0),
        Click,
        Wait(0.8),
        // A house and its people.
        Go(Button(UiAction::Tool(ActiveTool::Inspect)), 0.65),
        Click,
        Go(Data(4), 0.9),
        Wait(0.6),
        Click,
        Wait(2.0),
        Key(KeyCode::Escape),
        Wait(0.5),
        Go(Button(UiAction::CityPeople), 0.65),
        Click,
        Wait(2.0),
        Click,
        Wait(0.5),
    ]
}

fn run_tour(world: &mut World) {
    let dt = world.resource::<Time<Real>>().delta_secs().min(0.1);
    let mut tour = world.remove_resource::<Tour>().expect("tour");
    tour.total += dt;
    // Slow orbit for some life in the picture.
    if let Some(f) = world.resource::<TourData>().focus {
        let mut p = pose_at(f, 380.0);
        p.yaw += tour.total * 0.012;
        world.resource_mut::<CameraOverride>().0 = Some(p);
    }
    {
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        for k in tour.release_keys.drain(..) {
            keys.release(k);
        }
    }
    tour.t += dt;
    let mut guard = 0;
    while let Some(&op) = tour.ops.get(tour.index) {
        guard += 1;
        let done = match op {
            Op::Run(f) => {
                f(world);
                true
            }
            Op::Wait(s) => tour.t >= s,
            Op::Go(target, s) => {
                world.resource_mut::<Pointer>().target = target;
                tour.t >= s
            }
            Op::Click => {
                world
                    .resource_mut::<ButtonInput<MouseButton>>()
                    .press(MouseButton::Left);
                world.resource_mut::<Pointer>().hold = true;
                // Release next frame.
                tour.ops[tour.index] = Op::Up;
                tour.t = 0.0;
                break;
            }
            Op::Up => {
                world.resource_mut::<Pointer>().hold = false;
                true
            }
            Op::Key(k) => {
                world.resource_mut::<ButtonInput<KeyCode>>().press(k);
                tour.release_keys.push(k);
                true
            }
        };
        if !done {
            break;
        }
        tour.index += 1;
        tour.t = 0.0;
        // One input event per frame; a release never shares a frame with a move.
        if matches!(op, Op::Up) || guard > 1 && !matches!(op, Op::Run(_)) {
            break;
        }
    }
    if tour.index >= tour.ops.len() {
        info!("ui tour finished after {:.1} s", tour.total);
        world.write_message(AppExit::Success);
    }
    world.insert_resource(tour);
}

/// Junction tool, ring brush: the junction nearest the town's focus whose
/// preview of some size passes `want` (bigger sizes first), hovered.
fn ring_shot(w: &mut World, want: fn(&Result<citysim_sim::Preview, citysim_sim::CommandError>) -> bool, dist_m: f32) {
    use citysim_sim::RoundaboutSize as R;
    reset(w);
    *w.resource_mut::<ActiveTool>() = ActiveTool::Road;
    w.resource_mut::<ToolModes>().road = RoadMode::Junction;
    let s = sim(w);
    let f = town_focus(w);
    let mut nodes: Vec<citysim_sim::NodeId> = citysim_sim::junction::junction_nodes(s)
        .filter(|&n| citysim_sim::roundabout::roundabout(s, n).is_none())
        .collect();
    nodes.sort_by(|a, b| dist(s.roads.nodes[*a].pos, f).total_cmp(&dist(s.roads.nodes[*b].pos, f)));
    let found = nodes.iter().find_map(|&n| {
        [R::Large, R::Medium, R::Small, R::Mini].into_iter().find_map(|size| {
            let p = s.preview(&citysim_sim::Command::SetRoundabout {
                node: n,
                size: Some(size),
            });
            want(&p).then_some((n, size))
        })
    });
    let Some((n, size)) = found else { return };
    let at = sim(w).roads.nodes[n].pos;
    w.resource_mut::<crate::ui::tools::ToolOptions>().ring_brush = Some(size);
    look(w, at, dist_m);
    point(w, Some(at));
}

/// The placing tool over a lot near the middle of the town where `facility` may stand (`ok`), or where buildings
/// stand in its way.
fn place_shot(w: &mut World, facility: citysim_sim::Facility, ok: bool) {
    reset(w);
    *w.resource_mut::<ActiveTool>() = ActiveTool::Place(facility);
    w.resource_mut::<crate::ui::tools::ToolOptions>().service_group = facility.spec().group;
    let s = sim(w);
    let f = town_focus(w);
    let mut cells: Vec<(f32, [f32; 2])> = s
        .zoning
        .cells()
        .filter(|(_, x)| x.usable() && x.fronts != 0)
        .filter_map(|(c, _)| s.zoning.cell_center(c).map(|p| (dist(p, f), p)))
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let pick = cells.into_iter().find_map(|(_, p)| {
        let (cell, facing) = citysim_sim::services::snap(s, facility, p, 0)?;
        let fits = citysim_sim::services::plot(s, facility, cell, facing).is_ok();
        let blocked = !citysim_sim::services::in_the_way(s, facility, cell, facing).is_empty();
        let fp = citysim_sim::services::layout(s, facility, cell, facing)?;
        ((ok && fits) || (!ok && blocked)).then_some(fp.center)
    });
    if let Some(p) = pick {
        look(w, p, 130.0);
        point(w, Some(p));
    }
}

/// Where a garage helps most: the free lot beside a road with the most household cars out of sight (no space found)
/// whose homes are within 120 m.
fn garage_site(s: &citysim_sim::World) -> Option<(citysim_sim::CellRef, citysim_sim::Facing, [f32; 2])> {
    use citysim_sim::parking::CarAt;
    let f = citysim_sim::Facility::Garage;
    let away: Vec<[f32; 2]> = s
        .parking
        .cars
        .iter()
        .filter(|(_, c)| c.at == CarAt::Away)
        .filter_map(|(k, _)| {
            s.households
                .get(k.0)
                .and_then(|h| s.buildings.get(h.home))
                .map(|b| b.center())
        })
        .collect();
    let mut best: Option<(usize, citysim_sim::CellRef, citysim_sim::Facing, [f32; 2])> = None;
    for (c, x) in s.zoning.cells() {
        if !(x.free() && x.fronts != 0) || x.zone == Some(Zone::Square) {
            continue;
        }
        let Some(p) = s.zoning.cell_center(c) else { continue };
        let Some((cell, facing)) = citysim_sim::services::snap(s, f, p, 0) else {
            continue;
        };
        let Ok(plot) = citysim_sim::services::plot(s, f, cell, facing) else {
            continue;
        };
        let at = plot.footprint.center;
        let n = away.iter().filter(|&&h| dist(h, at) < 120.0).count();
        if best.as_ref().is_none_or(|b| n > b.0) {
            best = Some((n, cell, facing, at));
        }
    }
    best.map(|b| (b.1, b.2, b.3))
}

/// The parking map over the district a garage helps most; `after`: with the garage, two hours later.
fn carpark_shot(w: &mut World, after: bool) {
    reset(w);
    let Some((cell, facing, at)) = garage_site(sim(w)) else {
        return;
    };
    if after {
        stash_world(w);
        let mut sw = w.resource_mut::<SimWorld>();
        let world = &mut sw.world;
        world.economy.money = world.economy.money.max(100_000);
        let _ = world.apply(citysim_sim::Command::Place {
            facility: citysim_sim::Facility::Garage,
            cell,
            facing,
        });
        for _ in 0..(2 * citysim_sim::balance::TICKS_PER_HOUR) {
            world.step();
        }
    }
    *w.resource_mut::<OverlayMode>() = OverlayMode::Parking;
    w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
    w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
        focus: Vec3::new(at[0], 0.0, at[1] + 30.0),
        yaw: 0.7,
        pitch: 0.85,
        distance: 170.0,
    });
}

/// Power pictures (`which`): 0 the stations by the highway (a wind turbine, a solar field and a coal station added
/// beside the town's gas stations); 1 the power map with every station at half funding; 2 the same town from high
/// above without the map; 3 the budget page.
fn power_shot(w: &mut World, which: u8) {
    use citysim_sim::{Facility, Service, services};
    reset(w);
    stash_world(w);
    {
        let mut sw = w.resource_mut::<SimWorld>();
        let world = &mut sw.world;
        world.economy.money = world.economy.money.max(500_000);
        if which == 0 {
            for f in [
                Facility::WindTurbine,
                Facility::WindTurbine,
                Facility::SolarField,
                Facility::CoalPlant,
            ] {
                let _ = citysim_sim::scenarios::place_near_highway(world, f);
            }
        } else if which <= 2 {
            let ids: Vec<_> = world
                .buildings
                .iter()
                .filter(|(_, b)| b.is_placed())
                .map(|(k, _)| k)
                .collect();
            for b in ids {
                let _ = world.apply(Command::SetFunding {
                    building: b,
                    percent: 50,
                });
            }
        }
        for _ in 0..(services::ROUND_TICKS + 1) {
            world.step();
        }
        let _ = services::totals(world, Service::Power);
    }
    let s = sim(w);
    let plants: Vec<[f32; 2]> = s
        .buildings
        .values()
        .filter(|b| {
            b.placed
                .and_then(|p| p.spec().provides)
                .is_some_and(|p| p.0 == Service::Power)
        })
        .map(|b| b.center())
        .collect();
    let mid = if plants.is_empty() {
        town_focus(w)
    } else {
        let n = plants.len() as f32;
        [
            plants.iter().map(|p| p[0]).sum::<f32>() / n,
            plants.iter().map(|p| p[1]).sum::<f32>() / n,
        ]
    };
    match which {
        0 => {
            w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
                focus: Vec3::new(mid[0] + 20.0, 0.0, mid[1]),
                yaw: 0.9,
                pitch: 0.6,
                distance: 150.0,
            });
        }
        1 => {
            *w.resource_mut::<OverlayMode>() = OverlayMode::Service(Service::Power);
            w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            let f = town_focus(w);
            look(w, f, 900.0);
        }
        2 => {
            let f = town_focus(w);
            w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
                focus: Vec3::new(f[0], 0.0, f[1]),
                yaw: 0.5,
                pitch: 1.2,
                distance: 700.0,
            });
        }
        _ => {
            w.resource_mut::<UiState>().window = Some(crate::ui::CityPage::Budget);
        }
    }
}

/// Fire, police and health pictures (`which`, the `safety-*` steps): the stations placed near the middle of the town
/// if it has none, then a fire near the fire station and a patient near the hospital raised by hand
/// (`services::raise`) and the town stepped until an engine is on the road (and, for the ambulance, until it drives
/// back with its patient aboard).
fn safety_shot(w: &mut World, which: u8) {
    use citysim_sim::services::{self, IncidentKind};
    use citysim_sim::{Facility, Service};
    reset(w);
    stash_world(w);
    let f = town_focus(w);
    let near = |s: &citysim_sim::World, at: [f32; 2], homes: bool| {
        s.buildings
            .iter()
            .filter(|(_, b)| !b.is_placed() && !b.uses.is_empty() && (!homes || b.residents() > 0))
            .map(|(id, b)| (dist(b.center(), at), id))
            .filter(|x| x.0 > 60.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    let station = |s: &citysim_sim::World, fac: Facility| {
        s.buildings
            .iter()
            .filter(|(_, b)| b.placed.is_some_and(|p| p.facility == fac))
            .map(|(id, b)| (dist(b.center(), f), id))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    let (fire_st, hospital) = {
        let mut sw = w.resource_mut::<SimWorld>();
        let world = &mut sw.world;
        world.economy.money = world.economy.money.max(2_000_000);
        for fac in [
            Facility::FireStation,
            Facility::PoliceStation,
            Facility::Clinic,
            Facility::Hospital,
        ] {
            if station(world, fac).is_none() {
                let _ = citysim_sim::scenarios::place_near(world, fac, f, 700.0);
            }
        }
        for _ in 0..(services::ROUND_TICKS * 2 + 1) {
            world.step();
        }
        let fire_st = station(world, Facility::FireStation);
        let hospital = station(world, Facility::Hospital).or_else(|| station(world, Facility::Clinic));
        if let Some(at) = fire_st.and_then(|b| world.buildings.get(b)).map(|b| b.center())
            && let Some(b) = near(world, at, false)
        {
            let _ = services::incidents::raise(world, IncidentKind::Fire, b);
        }
        if let Some(at) = hospital.and_then(|b| world.buildings.get(b)).map(|b| b.center())
            && let Some(b) = near(world, at, true)
        {
            let _ = services::incidents::raise(world, IncidentKind::Illness, b);
        }
        // Until a fire engine drives (then a few seconds more), or the ambulance drives back with its patient.
        let driving = |world: &citysim_sim::World, s: Service, patient: bool| {
            world
                .services
                .civic
                .runs
                .values()
                .any(|r| r.service == s && r.vehicle.is_some() && (!patient || r.patient.is_some()))
        };
        let mut extra = 0;
        for _ in 0..12_000 {
            world.step();
            let done = if which == 2 || which == 12 {
                driving(world, Service::Health, true)
            } else {
                driving(world, Service::Fire, false)
            };
            if done {
                extra += 1;
                if extra > 60 {
                    break;
                }
            }
        }
        (fire_st, hospital)
    };
    let s = sim(w);
    let vehicle_of = |sv: Service| {
        s.services
            .civic
            .runs
            .values()
            .filter(|r| r.service == sv)
            .find_map(|r| r.vehicle.filter(|v| s.vehicles.contains_key(*v)))
    };
    match which {
        0 | 3 => {
            let b = if which == 0 { fire_st } else { hospital };
            if let Some(b) = b {
                w.write_message(UiAction::Place(b));
                let p = building_pos(w, Some(b)).unwrap_or(f);
                look(w, p, 170.0);
            }
        }
        1 | 2 => {
            let v = vehicle_of(if which == 1 { Service::Fire } else { Service::Health });
            if let Some(v) = v {
                w.write_message(UiAction::Vehicle(v));
                w.write_message(UiAction::Follow);
                w.resource_mut::<CameraOverride>().0 = None;
                let at = citysim_sim::drive::vehicle_pose(sim(w), &sim(w).vehicles[v]).0;
                w.write_message(crate::shared::CameraGoTo {
                    focus: at,
                    distance: Some(110.0),
                });
            }
            w.resource_mut::<SimClock>().paused = true;
        }
        4 => w.resource_mut::<UiState>().window = Some(CityPage::Safety),
        5..=7 => {
            let sv = Service::EMERGENCY[which as usize - 5];
            *w.resource_mut::<OverlayMode>() = OverlayMode::Service(sv);
            w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            look(w, f, 900.0);
        }
        8 => {
            let b = building_where(w, |b| b.residents() >= 2 && !b.is_placed());
            if let Some(b) = b {
                w.write_message(UiAction::Place(b));
                let p = building_pos(w, Some(b)).unwrap_or(f);
                look(w, p, 160.0);
            }
        }
        9 => {
            *w.resource_mut::<ActiveTool>() = ActiveTool::Place(Facility::FireStation);
            w.resource_mut::<crate::ui::tools::ToolOptions>().service_group = Facility::FireStation.spec().group;
            w.resource_mut::<Pointer>().target =
                PointerTarget::Button(UiAction::Tool(ActiveTool::Place(Facility::FireStation)));
        }
        10 => w.resource_mut::<UiState>().window = Some(CityPage::Budget),
        12 => {
            // The patient aboard the ambulance (or anyone ill).
            let who = s
                .services
                .civic
                .runs
                .values()
                .find_map(|r| r.patient)
                .or_else(|| s.services.civic.sick.keys().next().copied());
            if let Some(c) = who {
                w.write_message(UiAction::Person(c));
            }
        }
        _ => {
            // A fresh fire: its alarm comes in while the step settles.
            let b = building_where(w, |b| !b.is_placed() && !b.uses.is_empty());
            if let Some(b) = b {
                let p = building_pos(w, Some(b)).unwrap_or(f);
                let _ = services::incidents::raise(&mut w.resource_mut::<SimWorld>().world, IncidentKind::Fire, b);
                look(w, p, 300.0);
            }
        }
    }
}

/// Refuse pictures (`which`, the `waste-*` steps): a depot and a landfill placed near the middle of the town if it
/// has none, then the town stepped until a lorry drives its round (for the landfill, the page and the budget, until
/// a lorry has unloaded at a tip, or out of town).
fn waste_shot(w: &mut World, which: u8) {
    use citysim_sim::Facility;
    use citysim_sim::services;
    reset(w);
    stash_world(w);
    let f = town_focus(w);
    let nearest = |s: &citysim_sim::World, fac: Facility| {
        s.buildings
            .iter()
            .filter(|(_, b)| b.placed.is_some_and(|p| p.facility == fac))
            .map(|(id, b)| (dist(b.center(), f), id))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    let (depot, landfill) = {
        let mut sw = w.resource_mut::<SimWorld>();
        let world = &mut sw.world;
        world.economy.money = world.economy.money.max(2_000_000);
        for (fac, reach) in [(Facility::WasteDepot, 700.0), (Facility::Landfill, 1_400.0)] {
            if nearest(world, fac).is_none() {
                let placed = citysim_sim::scenarios::place_near(world, fac, f, reach);
                if !matches!(placed, Ok(true)) {
                    let _ = citysim_sim::scenarios::place_near_highway(world, fac);
                }
            }
        }
        for _ in 0..(services::ROUND_TICKS * 2 + 1) {
            world.step();
        }
        // Until a lorry drives (then a few seconds more), or until one has tipped its load.
        let tipped = |world: &citysim_sim::World| {
            let wst = &world.services.waste;
            wst.filled.values().sum::<f32>() + wst.bunker.values().sum::<f32>() + wst.today.exported > 0.0
        };
        let driving = |world: &citysim_sim::World| world.services.waste.rounds.values().any(|r| r.vehicle.is_some());
        let mut extra = 0;
        for _ in 0..60_000 {
            world.step();
            // (The lorry followed: one on the road with refuse aboard, part way through its round.)
            let laden = |world: &citysim_sim::World| {
                world
                    .services
                    .waste
                    .rounds
                    .values()
                    .any(|r| r.vehicle.is_some() && r.load > 1.0)
            };
            let done = match which {
                1 | 3 | 7 => tipped(world) && driving(world),
                4 => laden(world),
                _ => driving(world),
            };
            if done {
                extra += 1;
                if extra > 60 {
                    break;
                }
            }
        }
        (nearest(world, Facility::WasteDepot), nearest(world, Facility::Landfill))
    };
    let s = sim(w);
    let lorry = s
        .services
        .waste
        .rounds
        .values()
        .filter(|r| Some(r.depot) == depot || depot.is_none())
        .filter(|r| r.vehicle.is_some_and(|v| s.vehicles.contains_key(v)))
        .max_by(|a, b| a.load.total_cmp(&b.load))
        .and_then(|r| r.vehicle);
    match which {
        0 | 1 => {
            let b = if which == 0 { depot } else { landfill };
            if let Some(b) = b {
                w.write_message(UiAction::Place(b));
                let p = building_pos(w, Some(b)).unwrap_or(f);
                look(w, p, if which == 0 { 170.0 } else { 230.0 });
            }
        }
        2 => {
            *w.resource_mut::<OverlayMode>() = OverlayMode::Service(citysim_sim::Service::Waste);
            w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            look(w, f, 900.0);
        }
        3 => w.resource_mut::<UiState>().window = Some(CityPage::Waste),
        4 => {
            if let Some(v) = lorry {
                w.write_message(UiAction::Vehicle(v));
                w.write_message(UiAction::Follow);
                w.resource_mut::<CameraOverride>().0 = None;
                let at = citysim_sim::drive::vehicle_pose(sim(w), &sim(w).vehicles[v]).0;
                w.write_message(crate::shared::CameraGoTo {
                    focus: at,
                    distance: Some(110.0),
                });
            }
            w.resource_mut::<SimClock>().paused = true;
        }
        5 => {
            // The building whose refuse has waited longest (overdue where the lorries have not come yet).
            let s = sim(w);
            let b = s
                .buildings
                .iter()
                .filter(|(_, b)| !b.is_placed() && !b.uses.is_empty())
                .map(|(id, _)| (services::waste::days_waiting(s, id), id))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|x| x.1);
            if let Some(b) = b {
                w.write_message(UiAction::Place(b));
                let p = building_pos(w, Some(b)).unwrap_or(f);
                look(w, p, 160.0);
            }
            // (Held: a lorry passing would empty its bins before the picture.)
            w.resource_mut::<SimClock>().paused = true;
        }
        6 => {
            *w.resource_mut::<ActiveTool>() = ActiveTool::Place(Facility::Landfill);
            w.resource_mut::<crate::ui::tools::ToolOptions>().service_group = Facility::Landfill.spec().group;
            w.resource_mut::<Pointer>().target =
                PointerTarget::Button(UiAction::Tool(ActiveTool::Place(Facility::Landfill)));
        }
        _ => w.resource_mut::<UiState>().window = Some(CityPage::Budget),
    }
}

/// Education pictures (`which`): a primary and a secondary school near the middle of the town (each placed if it has
/// none), the town stepped until some pupils are in the primary school; 0 its panel, 1 the panel of a pupil there, 2
/// the education page, 3 the education map with its legend and the card of the home without a place nearest the
/// middle, 4 the drawer's primary school card and its tooltip, 5 that home's panel.
fn education_shot(w: &mut World, which: u8) {
    use citysim_sim::citizens::Location;
    use citysim_sim::{Education, Facility};
    reset(w);
    stash_world(w);
    let f = town_focus(w);
    let nearest = |s: &citysim_sim::World, fac: Facility| {
        s.buildings
            .iter()
            .filter(|(_, b)| b.placed.is_some_and(|p| p.facility == fac))
            .map(|(id, b)| (dist(b.center(), f), id))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    let primary = crate::ui::education::facility_of(Education::Primary);
    let school = {
        let mut sw = w.resource_mut::<SimWorld>();
        let world = &mut sw.world;
        world.economy.money = world.economy.money.max(2_000_000);
        // (A secondary school too, so the map has more than grey to show.)
        for fac in [primary, crate::ui::education::facility_of(Education::Secondary)] {
            if nearest(world, fac).is_none() {
                let placed = citysim_sim::scenarios::place_near(world, fac, f, 700.0);
                if !matches!(placed, Ok(true)) {
                    let _ = citysim_sim::scenarios::place_near_highway(world, fac);
                }
            }
        }
        let school = nearest(world, primary);
        // Until a school day's morning after a night has given out the places: some pupils in the school.
        let there = |world: &citysim_sim::World| {
            school.map_or(0, |b| {
                world
                    .services
                    .schools
                    .pupils
                    .iter()
                    .filter(|(c, p)| {
                        p.school == b && world.citizens.get(**c).is_some_and(|c| c.location == Location::In(b))
                    })
                    .count()
            })
        };
        let mut extra = 0;
        for i in 0..(citysim_sim::balance::TICKS_PER_DAY * 4) {
            if extra > 0 || (i % 20 == 0 && there(world) >= 8) {
                extra += 1;
                if extra > 40 {
                    break;
                }
            }
            world.step();
        }
        school
    };
    match which {
        0 => {
            if let Some(b) = school {
                w.write_message(UiAction::Place(b));
                let p = building_pos(w, Some(b)).unwrap_or(f);
                look(w, p, 190.0);
            }
        }
        1 => {
            // The pupil there with the most school days behind them.
            let s = sim(w);
            let who = school.and_then(|b| {
                s.services
                    .schools
                    .pupils
                    .iter()
                    .filter(|(c, p)| {
                        p.school == b && s.citizens.get(**c).is_some_and(|c| c.location == Location::In(b))
                    })
                    .max_by_key(|(c, p)| (p.attended, std::cmp::Reverse(**c)))
                    .map(|(c, _)| *c)
            });
            if let Some(c) = who {
                w.write_message(UiAction::Person(c));
            }
            let p = building_pos(w, school).unwrap_or(f);
            look(w, p, 190.0);
            w.resource_mut::<SimClock>().paused = true;
        }
        2 => w.resource_mut::<UiState>().window = Some(CityPage::Education),
        3 | 5 => {
            if which == 3 {
                *w.resource_mut::<OverlayMode>() = OverlayMode::Service(citysim_sim::Service::Education);
                w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            }
            // The home with a child without a place nearest the middle (else the home nearest it), under the pointer.
            let s = sim(w);
            let lacking = |id: BuildingId| {
                s.households.values().filter(|h| h.home == id).any(|h| {
                    h.citizens
                        .iter()
                        .any(|&c| crate::ui::education::wants_place(s, c).is_some_and(|l| l != Education::Higher))
                })
            };
            let home = s
                .buildings
                .iter()
                .filter(|(_, b)| !b.is_placed() && b.residents() > 0)
                .map(|(id, b)| (dist(b.center(), f) + if lacking(id) { 0.0 } else { 1e6 }, id))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|x| x.1);
            let p = building_pos(w, home).unwrap_or(f);
            if which == 3 {
                look(w, p, 520.0);
                point(w, Some(p));
            } else if let Some(h) = home {
                w.write_message(UiAction::Place(h));
                look(w, p, 160.0);
                // The pointer on the home (parked at the right it would rest on the panel's rows and raise a tooltip).
                point(w, Some(p));
            }
            w.resource_mut::<SimClock>().paused = true;
        }
        _ => {
            *w.resource_mut::<ActiveTool>() = ActiveTool::Place(primary);
            w.resource_mut::<crate::ui::tools::ToolOptions>().service_group = primary.spec().group;
            w.resource_mut::<Pointer>().target = PointerTarget::Button(UiAction::Tool(ActiveTool::Place(primary)));
        }
    }
}

/// Water pictures (`which`): 0 the waterworks by the river (sewage works and a tower added to the town's pump and
/// outfall); 1 the water map; 2 the river below the outfall, the works not built.
fn water_shot(w: &mut World, which: u8) {
    use citysim_sim::{Facility, Service, services};
    reset(w);
    stash_world(w);
    {
        let mut sw = w.resource_mut::<SimWorld>();
        let world = &mut sw.world;
        world.economy.money = world.economy.money.max(500_000);
        if which == 0 {
            let _ = citysim_sim::scenarios::place_toward(world, Facility::TreatmentWorks, 1.0);
            let _ = citysim_sim::scenarios::place_toward(world, Facility::WaterTower, -1.0);
        }
        if which == 2
            && !world
                .buildings
                .values()
                .any(|b| b.placed.is_some_and(|p| p.facility == Facility::Outfall))
        {
            let _ = citysim_sim::scenarios::place_toward(world, Facility::Outfall, 1.0);
        }
        for _ in 0..(services::ROUND_TICKS * 2 + 1) {
            world.step();
        }
    }
    let s = sim(w);
    let at = |f: Facility| {
        s.buildings
            .values()
            .find(|b| b.placed.is_some_and(|p| p.facility == f))
            .map(|b| b.center())
    };
    match which {
        0 => {
            let p = at(Facility::WaterPump).unwrap_or(town_focus(w));
            let q = at(Facility::TreatmentWorks).unwrap_or(p);
            w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
                focus: Vec3::new((p[0] + q[0]) * 0.5, 0.0, (p[1] + q[1]) * 0.5),
                yaw: std::f32::consts::PI - 0.5,
                pitch: 0.7,
                distance: 230.0,
            });
        }
        1 => {
            *w.resource_mut::<OverlayMode>() = OverlayMode::Service(Service::Water);
            w.resource_mut::<UiState>().tray = Some(InfoTray::Maps);
            let f = town_focus(w);
            look(w, f, 900.0);
        }
        _ => {
            let p = at(Facility::Outfall).unwrap_or(town_focus(w));
            w.resource_mut::<CameraOverride>().0 = Some(CameraPose {
                focus: Vec3::new(-40.0, 0.0, p[1] + 120.0),
                yaw: -0.25,
                pitch: 0.7,
                distance: 260.0,
            });
        }
    }
}

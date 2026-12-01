//! Tram track on the map (`citysim_sim::transit::track`): the rails set in the road surface along the lane trams
//! use, the reserved strip (the avenue's inner lanes laid with grass between low kerbs), the masts and the contact
//! wire above each track, and the platforms where a tram line stops on a strip (an island in the avenue's middle,
//! a shelter on it). The rails run on through a junction from a tracked piece to the tracked piece straight on.
//!
//! Made again when the stops, lines, tracks or roads change (`Transit::version`, `versions.roads`): a town has a
//! few kilometres of track, a few milliseconds of work on a click.

use bevy::prelude::*;
use citysim_sim::transit::{TrackKind, track_on};
use citysim_sim::{RoadKind, SegmentId, World};

use super::mesh_util::{MeshBuilder, add_gpu};
use super::road_geom::{ROAD_Y, WALK_Y, shelter};
use super::scene::WorldMaterials;
use crate::shared::{GameSet, SimWorld};

/// Standard gauge, metres between the rails' inner faces (drawn to their centres).
const GAUGE: f32 = 1.435 + 0.07;
const RAIL_W: f32 = 0.075;
const STEEL: Color = Color::srgb(0.52, 0.53, 0.55);
const GROOVE: Color = Color::srgb(0.16, 0.16, 0.17);
const GRASS: Color = Color::srgb(0.36, 0.52, 0.27);
const KERB: Color = Color::srgb(0.78, 0.77, 0.74);
const MAST: Color = Color::srgb(0.30, 0.33, 0.32);
const WIRE: Color = Color::srgb(0.18, 0.19, 0.20);
const PLATFORM: Color = Color::srgb(0.70, 0.69, 0.66);
const TACTILE: Color = Color::srgb(0.86, 0.84, 0.78);
/// Metres between masts.
const MAST_EVERY: f32 = 32.0;
/// Metres between points along a curve.
const STEP: f32 = 2.0;

pub struct TrackGfxPlugin;

impl Plugin for TrackGfxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TrackMesh>()
            .add_systems(Update, track_mesh.in_set(GameSet::Render));
    }
}

#[derive(Resource, Default)]
struct TrackMesh {
    key: Option<(u64, u64, u64)>,
    entity: Option<Entity>,
}

fn lift(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}

/// The lateral offset (to the right of `a -> b`) of the lane a tram runs in, each way.
fn tram_offset(kind: RoadKind) -> f32 {
    citysim_sim::drive::lane_offset(kind, citysim_sim::drive::tram_lane(kind), 0.0)
}

/// Points along a piece between its stop lines: `(position, direction)` every `STEP` metres.
fn samples(world: &World, s: SegmentId) -> Vec<(Vec2, Vec2)> {
    let Some(seg) = world.roads.segments.get(s) else {
        return Vec::new();
    };
    let t0 = citysim_sim::junction::setback(world, seg.a, s).min(seg.length * 0.5);
    let t1 = (seg.length - citysim_sim::junction::setback(world, seg.b, s)).max(seg.length * 0.5);
    let n = (((t1 - t0) / STEP).ceil() as usize).max(1);
    (0..=n)
        .map(|i| {
            let t = t0 + (t1 - t0) * i as f32 / n as f32;
            let p = seg.pose(t, 0.0);
            (Vec2::new(p.pos[0], p.pos[1]), Vec2::new(p.dir[0], p.dir[1]))
        })
        .collect()
}

/// A flat band from offset `o0` to `o1` (to the right of travel) along the points, at height `y`.
fn band(m: &mut MeshBuilder, pts: &[(Vec2, Vec2)], o0: f32, o1: f32, y: f32, col: Color) {
    for w in pts.windows(2) {
        let (pa, da) = w[0];
        let (pb, db) = w[1];
        let (ra, rb) = (Vec2::new(-da.y, da.x), Vec2::new(-db.y, db.x));
        m.quad_facing(
            [
                lift(pa + ra * o0, y),
                lift(pb + rb * o0, y),
                lift(pb + rb * o1, y),
                lift(pa + ra * o1, y),
            ],
            Vec3::Y,
            col,
        );
    }
}

/// The two rails of a track centred `off` metres right of the points.
fn rails(m: &mut MeshBuilder, pts: &[(Vec2, Vec2)], off: f32, y: f32) {
    for r in [-GAUGE * 0.5, GAUGE * 0.5] {
        let o = off + r;
        band(m, pts, o - RAIL_W * 0.5, o + RAIL_W * 0.5, y + 0.002, STEEL);
        m.detail_only(|m| band(m, pts, o - RAIL_W * 0.5 - 0.035, o - RAIL_W * 0.5, y + 0.001, GROOVE));
    }
}

/// A mast at `p` with an arm out to `reach` (signed metres right of `dir`), holding the wire.
fn mast(m: &mut MeshBuilder, p: Vec2, dir: Vec2, reach: [f32; 2], base: f32) {
    let top = citysim_sim::balance::TRAM_WIRE_HEIGHT_M + 0.7;
    m.cylinder(lift(p, base), 0.11, top - base, 8, MAST, MAST);
    let right = Vec2::new(-dir.y, dir.x);
    m.detail_only(|m| {
        let (a, b) = (p + right * reach[0], p + right * reach[1]);
        let yaw = (-(b - a).y).atan2((b - a).x);
        let mid = (a + b) * 0.5;
        m.box_yaw(
            lift(mid, top - 0.35),
            Vec3::new((b - a).length().max(0.2), 0.08, 0.08),
            yaw,
            MAST,
            MAST,
        );
    });
}

/// The contact wire over a track centred `off` metres right of the points.
fn wire(m: &mut MeshBuilder, pts: &[(Vec2, Vec2)], off: f32) {
    let y = citysim_sim::balance::TRAM_WIRE_HEIGHT_M;
    for w in pts.windows(2) {
        let (pa, da) = w[0];
        let (pb, db) = w[1];
        let a = pa + Vec2::new(-da.y, da.x) * off;
        let b = pb + Vec2::new(-db.y, db.x) * off;
        let yaw = (-(b - a).y).atan2((b - a).x);
        m.box_yaw(
            lift((a + b) * 0.5, y),
            Vec3::new((b - a).length() + 0.02, 0.025, 0.025),
            yaw,
            WIRE,
            WIRE,
        );
    }
}

/// The rails across a junction box from tracked piece `a` to the tracked piece `b` straight on, at node `n`: a
/// gentle curve between the two lanes' ends, each way.
fn through_box(m: &mut MeshBuilder, world: &World, n: citysim_sim::NodeId, a: SegmentId, b: SegmentId) {
    let (Some(sa), Some(sb)) = (world.roads.segments.get(a), world.roads.segments.get(b)) else {
        return;
    };
    let end = |s: SegmentId, seg: &citysim_sim::RoadSegment| -> (Vec2, Vec2) {
        let t = citysim_sim::junction::setback(world, n, s).min(seg.length * 0.5);
        let at = if seg.a == n { t } else { seg.length - t };
        let p = seg.pose(at, 0.0);
        // Out of the box along the piece.
        let d = Vec2::new(p.dir[0], p.dir[1]) * if seg.a == n { 1.0 } else { -1.0 };
        (Vec2::new(p.pos[0], p.pos[1]), d)
    };
    let ((pa, da), (pb, db)) = (end(a, sa), end(b, sb));
    let (oa, ob) = (tram_offset(sa.kind), tram_offset(sb.kind));
    // Travel from `a` into the box (`-da`) and on into `b` (`db`); right of travel on each side.
    for side in [1.0f32, -1.0] {
        let ra = Vec2::new(da.y, -da.x) * side;
        let rb = Vec2::new(-db.y, db.x) * side;
        let (p0, p3) = (pa + ra * oa, pb + rb * ob);
        let k = (p3 - p0).length() * 0.4;
        let (p1, p2) = (p0 - da * k, p3 - db * k);
        let n_pts = 8;
        let pts: Vec<(Vec2, Vec2)> = (0..=n_pts)
            .map(|i| {
                let t = i as f32 / n_pts as f32;
                let u = 1.0 - t;
                let p = p0 * u * u * u + p1 * 3.0 * u * u * t + p2 * 3.0 * u * t * t + p3 * t * t * t;
                let d = (p1 - p0) * 3.0 * u * u + (p2 - p1) * 6.0 * u * t + (p3 - p2) * 3.0 * t * t;
                (p, d.normalize_or(-da))
            })
            .collect();
        rails(m, &pts, 0.0, ROAD_Y + 0.012);
        wire(m, &pts, 0.0);
    }
}

fn build_tracks(world: &World) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    for (&s, t) in &world.transit.tracks {
        let Some(seg) = world.roads.segments.get(s) else {
            continue;
        };
        let pts = samples(world, s);
        if pts.len() < 2 {
            continue;
        }
        let off = tram_offset(seg.kind);
        let reserved = t.kind == TrackKind::Reserved;
        let y = if reserved { ROAD_Y + 0.05 } else { ROAD_Y + 0.012 };
        if reserved {
            // The strip: grass over both inner lanes, low kerbs along its edges.
            let edge = off + 1.375;
            let median = seg.kind.median_half_width_m();
            for side in [1.0f32, -1.0] {
                let (o0, o1) = (side * median, side * edge);
                band(&mut m, &pts, o0.min(o1), o0.max(o1), y, GRASS);
                let k = side * edge;
                band(&mut m, &pts, k - 0.09, k + 0.09, y + 0.04, KERB);
            }
        }
        // Both ways: the right-hand track of each direction of travel.
        for side in [1.0f32, -1.0] {
            rails(&mut m, &pts, side * off, y);
            wire(&mut m, &pts, side * off);
        }
        // Masts: in the middle of a strip or an avenue, at the kerbs of a street (an arm out over the track).
        let n = ((seg.length / MAST_EVERY).floor() as usize).max(1);
        for i in 0..n {
            let at = (i as f32 + 0.5) / n as f32;
            let (p, d) = pts[((pts.len() - 1) as f32 * at) as usize];
            let right = Vec2::new(-d.y, d.x);
            if seg.kind == RoadKind::Avenue {
                mast(&mut m, p, d, [-off, off], if reserved { y } else { WALK_Y });
            } else {
                let h = seg.kind.half_width_m() + 0.5;
                for side in [1.0f32, -1.0] {
                    mast(&mut m, p + right * side * h, d, [0.0, -side * (h - off * 0.5)], WALK_Y);
                }
            }
        }
    }
    // Through junctions: each tracked piece to the tracked piece straight on.
    for (n, node) in world.roads.nodes.iter() {
        let tracked: Vec<SegmentId> = node
            .segments
            .iter()
            .copied()
            .filter(|&s| track_on(world, s).is_some())
            .collect();
        for (i, &a) in tracked.iter().enumerate() {
            for &b in &tracked[i + 1..] {
                let (Some(sa), Some(sb)) = (world.roads.segments.get(a), world.roads.segments.get(b)) else {
                    continue;
                };
                let (da, db) = (sa.dir_from(n), sb.dir_from(n));
                let dot = da[0] * db[0] + da[1] * db[1];
                // Straight on, or a turn where only these two pieces carry track.
                if dot < -0.7 || tracked.len() == 2 {
                    through_box(&mut m, world, n, a, b);
                }
            }
        }
    }
    // Platforms where a tram line stops on a strip: an island in the middle with a shelter.
    for (s, st) in world.transit.stops.iter() {
        let tram = world
            .transit
            .lines
            .values()
            .any(|l| l.fleet.is_tram() && l.stops().any(|x| x == s));
        if !tram || track_on(world, st.segment) != Some(TrackKind::Reserved) {
            continue;
        }
        let Some(seg) = world.roads.segments.get(st.segment) else {
            continue;
        };
        let half = citysim_sim::balance::VEHICLE_BODY_M[8][0] * 0.5 + 1.0;
        let (t0, t1) = ((st.from_a - half).max(0.0), (st.from_a + half).min(seg.length));
        let k = (((t1 - t0) / STEP).ceil() as usize).max(1);
        let pts: Vec<(Vec2, Vec2)> = (0..=k)
            .map(|i| {
                let p = seg.pose(t0 + (t1 - t0) * i as f32 / k as f32, 0.0);
                (Vec2::new(p.pos[0], p.pos[1]), Vec2::new(p.dir[0], p.dir[1]))
            })
            .collect();
        let w = seg.kind.median_half_width_m().max(0.9) - 0.02;
        let top = WALK_Y;
        band(&mut m, &pts, -w, w, top, PLATFORM);
        m.detail_only(|m| {
            for side in [1.0f32, -1.0] {
                band(m, &pts, side * (w - 0.45), side * (w - 0.15), top + 0.003, TACTILE);
            }
        });
        // Its edge faces.
        for side in [1.0f32, -1.0] {
            for wv in pts.windows(2) {
                let (pa, da) = wv[0];
                let (pb, db) = wv[1];
                let a = pa + Vec2::new(-da.y, da.x) * side * w;
                let b = pb + Vec2::new(-db.y, db.x) * side * w;
                m.wall(a, b, ROAD_Y, top, KERB);
            }
        }
        let p = seg.pose(st.from_a, 0.0);
        let (c, d) = (Vec2::new(p.pos[0], p.pos[1]), Vec2::new(p.dir[0], p.dir[1]));
        // The shelter's back to the middle: one on each side of the island, back to back.
        for side in [1.0f32, -1.0] {
            let right = Vec2::new(-d.y, d.x) * side;
            shelter_small(&mut m, c + right * 0.05 + d * side * 3.0, d * side, right, top);
        }
    }
    m
}

/// A narrow shelter on an island platform: `back` its back edge's middle, facing `face`.
fn shelter_small(m: &mut MeshBuilder, back: Vec2, along: Vec2, face: Vec2, base: f32) {
    let mut s = MeshBuilder::new();
    shelter(&mut s, Vec2::ZERO, along, face);
    // The pavement shelter is drawn at pavement height; lift it to the platform.
    m.append(&s, lift(back, base - WALK_Y), 0.0, Vec3::new(1.0, 1.0, 1.0), [1.0; 4]);
}

fn track_mesh(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mut state: ResMut<TrackMesh>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Option<Res<WorldMaterials>>,
) {
    let Some(mats) = mats else { return };
    let w = &sim.world;
    let key = (sim.generation, w.transit.version, w.versions.roads);
    if state.key == Some(key) {
        return;
    }
    state.key = Some(key);
    if let Some(e) = state.entity.take() {
        commands.entity(e).despawn();
    }
    if w.transit.tracks.is_empty() {
        return;
    }
    let m = build_tracks(w);
    if m.is_empty() {
        return;
    }
    let handle = add_gpu(&mut meshes, m.build_gpu());
    let e = commands
        .spawn((Mesh3d(handle), MeshMaterial3d(mats.lit.clone()), Transform::IDENTITY))
        .id();
    state.entity = Some(e);
}

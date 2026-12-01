//! The river beyond the west edge of the map. The simulation has no water, so it lies outside the playable land,
//! where nothing can be built: a meandering river in a strip of ground that replaces the ground grid's
//! cells there, with sloping banks, reeds and willows, a bridge where the highway crosses, and quays (a brick
//! wall, a paved riverside walk and bollards) where a road runs close to it on the map.
//!
//! Its surface is tagged `Glow::Water` (`uv.y` metres from the shore): the city shader moves the waves, adds the
//! sun's glint and the sky's reflection, a lighter shallow band and foam at the shore. Nothing here runs per
//! frame: the river is meshed once, the quays when the roads change.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::mesh_util::{Glow, MeshBuilder, SOIL_EARTH};
use super::noise::Stream;
use super::palette::{self, lin, mix, shade};
use super::road_geom::{self, NodeKind, lift};
use super::scene::{OUTSIDE, WorldMaterials, grass_color, map_m};
use crate::shared::{GameSet, SimWorld};

/// Half the width of the water, metres.
pub const HALF: f32 = 20.0;
/// Height of the water surface.
pub const WATER_Y: f32 = -0.95;
/// From the water's edge to the top of a natural bank, metres across.
const BANK: f32 = 7.0;
/// Top of a quay and its walk.
const QUAY_Y: f32 = 0.22;
/// Width of the riverside walk on a quay.
const QUAY_WALK: f32 = 4.0;
/// A road whose centre line comes this close to the map's west edge gets a quay beside it.
const QUAY_REACH: f32 = 36.0;

/// The x of the river's centre line at `z` (both in metres, the map's frame): it meanders a few dozen metres
/// beyond the west edge along the map and bends away west beyond it.
pub fn centre_x(z: f32) -> f32 {
    let top = -4.0 - 9.0 * (1.0 + (z / 260.0 + 0.7).sin()) - 4.0 * (1.0 + (z / 83.0).sin());
    let off = (-250.0 - z).max(0.0) + (z - map_m() - 250.0).max(0.0);
    (top - BANK - HALF - off * off / 1500.0).max(strip_west() + BANK + HALF + 8.0)
}

/// Where the river's strip of ground begins in the west (the ground grid's own line there, so the two meet).
pub fn strip_west() -> f32 {
    super::scene::ground_axis()
        .into_iter()
        .filter(|&x| x <= -250.0)
        .fold(f32::MIN, f32::max)
}

/// Is `p` (map metres, `x, z`) on the river or its banks, with `margin` metres to spare?
pub fn near_river(p: Vec2, margin: f32) -> bool {
    (p.x - centre_x(p.y)).abs() < HALF + BANK + margin && p.x < 0.0
}

/// The z of each row of the strip: dense along the map, wider apart towards the fog.
fn rows() -> Vec<f32> {
    let (lo, hi) = (-300.0f32, map_m() + 300.0);
    let mut v = Vec::new();
    let mut z = lo;
    while z < hi {
        v.push(z);
        z += 12.0;
    }
    v.push(hi);
    let mut d = 16.0;
    let (mut a, mut b) = (lo, hi);
    while a > -OUTSIDE || b < map_m() + OUTSIDE {
        a = (a - d).max(-OUTSIDE);
        b = (b + d).min(map_m() + OUTSIDE);
        v.insert(0, a);
        v.push(b);
        d = (d * 1.25).min(400.0);
    }
    v.dedup_by(|x, y| (*x - *y).abs() < 1e-3);
    v
}

/// One cross-section point: x, height, colour, tag and the tag's first coordinate.
type Section = (f32, f32, [f32; 4], Glow, f32);

/// The strip from `strip_west()` to the map edge at row `z`, west to east.
fn section(z: f32) -> Vec<Section> {
    let c = centre_x(z);
    let g = |x: f32| lin(grass_color(x, z));
    let mud = palette::RIVER_MUD;
    let ground = Glow::Ground;
    let soil = Glow::Soil;
    let mut v = vec![(strip_west(), 0.0, g(strip_west()), ground, 0.0)];
    for side in [-1.0f32, 1.0] {
        // West bank going down, then (mirrored) east bank going up.
        let pts = [(BANK, 0.0, 0.0), (2.5, -0.55, 0.55), (-0.6, -1.25, 1.0)];
        let mut bank: Vec<Section> = pts
            .iter()
            .map(|&(o, y, k)| {
                let x = c + side * (HALF + o);
                let col = lin(mix(grass_color(x, z), mud, k));
                (
                    x,
                    y,
                    col,
                    if k > 0.0 { soil } else { ground },
                    if k > 0.0 { SOIL_EARTH } else { 0.0 },
                )
            })
            .collect();
        if side > 0.0 {
            bank.reverse();
        }
        v.extend(bank);
    }
    v.push((0.0, 0.0, g(0.0), ground, 0.0));
    v
}

/// The river's ground strip, banks and water, in map metres.
pub fn river_mesh() -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let rows = rows();
    let water = lin(palette::WATER);
    let secs: Vec<Vec<Section>> = rows.iter().map(|&z| section(z)).collect();
    for k in 0..rows.len() - 1 {
        let (z0, z1) = (rows[k], rows[k + 1]);
        let (a, b) = (&secs[k], &secs[k + 1]);
        for i in 0..a.len().min(b.len()) - 1 {
            // A band takes the tag of its outer (higher) side.
            let tag = if a[i].3 == Glow::Soil || a[i + 1].3 == Glow::Soil {
                Glow::Soil
            } else {
                Glow::Ground
            };
            let mode = if tag == Glow::Soil { SOIL_EARTH } else { 0.0 };
            m.glow(tag, mode, |m| {
                let v = |s: &Section, z: f32| (Vec3::new(s.0, s.1, z), s.2, [mode, 1.0]);
                m.quad_surf_up([v(&a[i], z0), v(&b[i], z1), v(&b[i + 1], z1), v(&a[i + 1], z0)]);
            });
        }
        // The water: from each shore (a little under the bank) to the middle.
        let (c0, c1) = (centre_x(z0), centre_x(z1));
        m.glow(Glow::Water, 0.0, |m| {
            for side in [-1.0f32, 1.0] {
                let e = HALF + 0.6;
                let v = |x: f32, z: f32, shore: f32| (Vec3::new(x, WATER_Y, z), water, [shore, 1.0]);
                m.quad_surf_up([
                    v(c0 + side * e, z0, -0.6),
                    v(c1 + side * e, z1, -0.6),
                    v(c1, z1, HALF),
                    v(c0, z0, HALF),
                ]);
            }
        });
    }
    reeds_and_willows(&mut m);
    m
}

/// Reed beds at the water's edge and a few willows on the banks, along the map.
fn reeds_and_willows(m: &mut MeshBuilder) {
    let mut rng = Stream::new(0x5EED_4EED);
    let mut z = -200.0;
    while z < map_m() + 200.0 {
        for side in [-1.0f32, 1.0] {
            let c = centre_x(z);
            if rng.chance(0.55) {
                // A clump of reeds standing in the shallows.
                let base = c + side * (HALF - 0.4);
                for _ in 0..7 {
                    let p = Vec3::new(
                        base + rng.range(-1.2, 1.0) * side,
                        WATER_Y - 0.1,
                        z + rng.range(-3.0, 3.0),
                    );
                    let col = mix(palette::REED, palette::GRASS_LIGHT, rng.f() * 0.4);
                    m.cone(p, rng.range(0.12, 0.2), rng.range(1.4, 2.2), 3, col, rng.f());
                }
            }
            if rng.chance(0.12) {
                let p = Vec3::new(c + side * (HALF + rng.range(3.5, 6.0)), -0.3, z + rng.range(-4.0, 4.0));
                let canopy = mix(palette::CANOPIES[1], palette::REED, 0.35);
                super::props::round_tree(m, p, rng.range(0.85, 1.1), canopy, rng.range(0.0, 6.0));
            }
        }
        z += rng.range(14.0, 26.0);
    }
}

/// The bridge carrying a road over the river along `p + t d` (`d` pointing away from the map), `hw` metres
/// either side of its centre line to the outside of its verges, with parapets at `parapet`.
pub fn bridge(m: &mut MeshBuilder, p: Vec2, d: Vec2, hw: f32, parapet: f32) {
    // Where the line crosses the river: march out from the map edge.
    let at = |t: f32| p + d * t;
    let inside = |t: f32| {
        let q = at(t);
        (q.x - centre_x(q.y)).abs() < HALF + BANK
    };
    let (mut t0, mut t) = (None, 0.0);
    while t < 400.0 {
        if inside(t) {
            t0.get_or_insert(t);
        } else if t0.is_some() {
            break;
        }
        t += 0.5;
    }
    let Some(t0) = t0 else { return };
    let (t0, t1) = (t0 - 1.5, t + 1.5);
    let n = Vec2::new(-d.y, d.x);
    let concrete = palette::BARRIER;
    let deck_y = road_geom::ROAD_Y - 0.01;
    let corners = |o0: f32, o1: f32| [at(t0) + n * o0, at(t1) + n * o0, at(t1) + n * o1, at(t0) + n * o1];
    // Deck: top just under the road surface, a fascia down each side.
    let q = corners(-hw, hw);
    m.quad_up(q.map(|v| lift(v, deck_y)), lin(shade(concrete, 0.9)));
    for side in [-1.0f32, 1.0] {
        let (a, b) = (at(t0) + n * side * hw, at(t1) + n * side * hw);
        road_geom::vface(m, a, b, -0.9, deck_y, n * side, shade(concrete, 0.95));
        // Parapet wall with a coping.
        let (a, b) = (at(t0) + n * side * parapet, at(t1) + n * side * parapet);
        let w = n * 0.2;
        m.prism(
            &[a - w, b - w, b + w, a + w],
            deck_y,
            1.0,
            concrete,
            Some(shade(concrete, 1.08)),
        );
    }
    // Underside, seen from the banks.
    m.quad_facing(q.map(|v| lift(v, -0.9)), Vec3::NEG_Y, shade(concrete, 0.7));
    // Piers in the water.
    let mid = (t0 + t1) * 0.5;
    for k in [-0.5f32, 0.5] {
        let c = at(mid + k * (t1 - t0) * 0.45);
        let r = [
            c - n * (hw - 1.0) - d * 0.8,
            c + n * (hw - 1.0) - d * 0.8,
            c + n * (hw - 1.0) + d * 0.8,
        ];
        let o = [r[0], r[1], r[2], c - n * (hw - 1.0) + d * 0.8];
        m.prism(&o, WATER_Y - 0.5, -0.9, shade(concrete, 0.85), None);
    }
}

/// Quays beside the roads that run close to the river: for each stretch of `z` where a road's centre line comes
/// within `QUAY_REACH` of the map's west edge, a brick wall rising from the water, a paved walk along its top
/// with granite coping and bollards, and a low wall down to the bank behind it.
pub fn quays(m: &mut MeshBuilder, spans: &[(f32, f32)]) {
    let brick = palette::QUAY_BRICK;
    let stone = lin(palette::KERB);
    let walk = lin(palette::SIDEWALK);
    for &(z0, z1) in spans {
        let steps = ((z1 - z0) / 4.0).ceil().max(1.0) as usize;
        let zs: Vec<f32> = (0..=steps).map(|k| z0 + (z1 - z0) * k as f32 / steps as f32).collect();
        let wall = |z: f32| centre_x(z) + HALF + 0.4;
        for w in zs.windows(2) {
            let (za, zb) = (w[0], w[1]);
            let (xa, xb) = (wall(za), wall(zb));
            // The wall's face over the water (brick courses in the shader).
            m.glow(Glow::Brick, 0.0, |m| {
                m.quad_facing(
                    [
                        Vec3::new(xa, WATER_Y - 0.3, za),
                        Vec3::new(xb, WATER_Y - 0.3, zb),
                        Vec3::new(xb, QUAY_Y - 0.08, zb),
                        Vec3::new(xa, QUAY_Y - 0.08, za),
                    ],
                    Vec3::NEG_X,
                    brick,
                );
            });
            // Granite coping, then the walk's slabs (metres along = z, across from the wall).
            m.glow(Glow::Kerb, 0.0, |m| {
                let v = |x: f32, y: f32, z: f32| (Vec3::new(x, y, z), stone, [z, 0.0]);
                m.quad_surf_up([
                    v(xa - 0.1, QUAY_Y, za),
                    v(xb - 0.1, QUAY_Y, zb),
                    v(xb + 0.35, QUAY_Y, zb),
                    v(xa + 0.35, QUAY_Y, za),
                ]);
                m.quad_surf_facing(
                    [
                        v(xa - 0.1, QUAY_Y - 0.08, za),
                        v(xb - 0.1, QUAY_Y - 0.08, zb),
                        v(xb - 0.1, QUAY_Y, zb),
                        v(xa - 0.1, QUAY_Y, za),
                    ],
                    Vec3::NEG_X,
                );
            });
            m.glow(Glow::Paving, 0.0, |m| {
                let v = |x: f32, z: f32, across: f32| (Vec3::new(x, QUAY_Y, z), walk, [z, across]);
                m.quad_surf_up([
                    v(xa + 0.35, za, 0.6),
                    v(xb + 0.35, zb, 0.6),
                    v(xb + QUAY_WALK, zb, QUAY_WALK + 0.25),
                    v(xa + QUAY_WALK, za, QUAY_WALK + 0.25),
                ]);
            });
            // The walk's back edge down to the bank.
            road_geom::vface(
                m,
                Vec2::new(xa + QUAY_WALK, za),
                Vec2::new(xb + QUAY_WALK, zb),
                -0.7,
                QUAY_Y,
                Vec2::X,
                shade(brick, 0.9),
            );
        }
        // Ends of the quay.
        for (z, toward) in [(z0, -1.0f32), (z1, 1.0)] {
            let x = wall(z);
            road_geom::vface(
                m,
                Vec2::new(x - 0.1, z),
                Vec2::new(x + QUAY_WALK, z),
                WATER_Y - 0.3,
                QUAY_Y,
                Vec2::Y * toward,
                brick,
            );
        }
        // Bollards along the edge, and a lamp now and then.
        let mut z = z0 + 2.0;
        let mut k = 0;
        while z < z1 - 1.0 {
            let x = wall(z) + 0.6;
            m.cylinder(
                Vec3::new(x, QUAY_Y, z),
                0.13,
                0.55,
                6,
                palette::METAL_DARK,
                palette::METAL_DARK,
            );
            if k % 6 == 3 {
                let base = Vec3::new(x + QUAY_WALK - 1.2, QUAY_Y, z);
                m.cylinder(base, 0.07, 3.6, 6, palette::METAL_DARK, palette::METAL_DARK);
                m.glow(Glow::Lamp, 0.0, |m| {
                    m.cylinder(
                        base + Vec3::Y * 3.6,
                        0.22,
                        0.35,
                        6,
                        palette::LAMP_GLASS,
                        palette::LAMP_GLASS,
                    )
                });
            }
            z += 3.0;
            k += 1;
        }
    }
}

/// The stretches of `z` (merged) where a road on the map runs within `QUAY_REACH` of its west edge.
pub fn quay_spans<'a>(
    segs: impl Iterator<Item = &'a road_geom::SegLayout>,
    nodes: impl Iterator<Item = &'a road_geom::NodeLayout>,
) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = Vec::new();
    for s in segs.filter(|s| s.id.is_some() && !s.style.highway) {
        let (t0, t1) = s.span();
        let mut t = t0;
        while t <= t1 {
            let p = s.frame.at(t, 0.0);
            if p.x < QUAY_REACH && (0.0..=map_m()).contains(&p.y) {
                spans.push((p.y - 14.0, p.y + 14.0));
            }
            t += 4.0;
        }
    }
    // Keep clear of the highway's bridge.
    let bridges: Vec<f32> = nodes.filter(|n| n.kind == NodeKind::Entry).map(|n| n.pos.y).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (a, b) in spans {
        match merged.last_mut() {
            Some(last) if a <= last.1 + 6.0 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let mut out = Vec::new();
    for (a, b) in merged {
        let mut pieces = vec![(a, b)];
        for &z in &bridges {
            pieces = pieces
                .into_iter()
                .flat_map(|(a, b)| {
                    let (lo, hi) = (z - 26.0, z + 26.0);
                    if b <= lo || a >= hi {
                        vec![(a, b)]
                    } else {
                        [(a, lo), (hi, b)].into_iter().filter(|(a, b)| b - a > 8.0).collect()
                    }
                })
                .collect();
        }
        out.extend(pieces);
    }
    out
}

#[derive(Component)]
struct Quays;

#[derive(Default)]
struct WaterState {
    key: Option<(u64, u64)>,
    /// The layout update the quays were last looked at for.
    serial: Option<u64>,
}

/// The river's mesh (made again for a map of another size:
/// `scene::follow_map_size`).
#[derive(Component)]
pub struct River;

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (spawn_river, spawn_foul))
            .add_systems(Update, (update_quays, update_foul).in_set(GameSet::Render));
    }
}

fn spawn_river(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mats: Res<WorldMaterials>) {
    commands.spawn((
        Name::new("River"),
        River,
        Mesh3d(meshes.add(river_mesh().build())),
        MeshMaterial3d(mats.ground.clone()),
        Transform::default(),
        NotShadowCaster,
    ));
    commands.spawn((
        Name::new("Quays and bridge"),
        Quays,
        Transform::default(),
        Visibility::Hidden,
        MeshMaterial3d(mats.lit.clone()),
    ));
}

/// Re-mesh the quays and the bridge when the roads change (a few hundred triangles; once per road edit).
fn update_quays(
    mut commands: Commands,
    sim: Res<SimWorld>,
    shared: Res<super::roads::SharedLayout>,
    mut meshes: ResMut<Assets<Mesh>>,
    entity: Query<Entity, With<Quays>>,
    mut state: Local<WaterState>,
) {
    let _t = crate::gfx::dev::systimes::time("water::update_quays");
    let key = sim.key(sim.world.versions.roads);
    if state.key == Some(key) || shared.key != Some(key) {
        return;
    }
    state.key = Some(key);
    // Only an edit along the west edge (or at the highway's entry) moves
    // the quays or the bridge.
    let near_edge = match shared.change_since(state.serial) {
        Some(ch) => ch.boxes.iter().any(|(lo, _)| lo.x < QUAY_REACH + 40.0),
        None => true,
    };
    state.serial = Some(shared.serial);
    if !near_edge {
        return;
    }
    let Ok(e) = entity.single() else { return };
    let layout = &shared.live;
    let mut m = MeshBuilder::new();
    quays(&mut m, &quay_spans(layout.segs(), layout.nodes()));
    for n in layout.nodes().filter(|n| n.kind == NodeKind::Entry) {
        let Some(arm) = n.arms.first() else { continue };
        let st = arm.style;
        let edge = st.h + road_geom::surface::SHOULDER;
        bridge(
            &mut m,
            n.pos,
            -arm.dir,
            edge + 1.0 + road_geom::surface::VERGE_W,
            edge + 0.7,
        );
    }
    if m.is_empty() {
        commands.entity(e).insert(Visibility::Hidden);
    } else {
        commands
            .entity(e)
            .insert((Mesh3d(meshes.add(m.build())), Visibility::Inherited));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_river_stays_off_the_map_and_its_strip_meets_the_ground_grid() {
        let w = strip_west();
        assert!(super::super::scene::ground_axis().contains(&w));
        let mut z = -2000.0;
        while z < map_m() + 2000.0 {
            let c = centre_x(z);
            assert!(c + HALF + BANK <= -3.9, "{z}: east bank top {}", c + HALF + BANK);
            assert!(c - HALF - BANK > w, "{z}: west bank past the strip");
            z += 7.0;
        }
        // Every row's section runs west to east.
        for z in rows() {
            let s = section(z);
            assert!(s.windows(2).all(|p| p[0].0 < p[1].0), "{z}");
        }
    }

    #[test]
    fn a_road_along_the_west_edge_gets_a_quay_but_not_over_the_bridge() {
        use citysim_sim::{Cell, Command, RoadKind, World};
        let mut w = World::new(1);
        w.economy.money = 1_000_000;
        w.apply(Command::BuildRoad {
            from: Cell::new(3, 100),
            to: Cell::new(3, 160),
            kind: RoadKind::Street,
        })
        .expect("road");
        let l = road_geom::layout(&w);
        let spans = quay_spans(l.segs.iter(), l.nodes.iter());
        assert!(!spans.is_empty());
        let entry = l.nodes.iter().find(|n| n.kind == NodeKind::Entry).expect("entry").pos.y;
        for (a, b) in &spans {
            assert!(
                *b <= entry - 26.0 + 1e-3 || *a >= entry + 26.0 - 1e-3,
                "{a}..{b} over the bridge"
            );
        }
        let mut m = MeshBuilder::new();
        quays(&mut m, &spans);
        assert!(m.triangle_count() > 50);
        assert!(m.pos.iter().all(|p| p[0] < 1.0));
    }
}

/// The river fouled by untreated sewage (`citysim_sim::services`: `world.services.river`, each outfall's place and
/// flow): a brown, scummy plume on the water from the outfall downstream (south, the way the river runs), longer
/// and darker the more goes in, fading out.
#[derive(Component)]
struct Foul;

fn spawn_foul(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        Name::new("Fouled river"),
        Foul,
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.9,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
}

/// The plume's mesh for outfalls at `(map y, m³/h)`.
fn foul_mesh(outfalls: &[(f32, f32)]) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let brown = lin(Color::srgb(0.36, 0.30, 0.16));
    for &(y0, flow) in outfalls {
        let len = (250.0 + flow * 6.0).min(1400.0);
        let strength = (0.35 + flow / 120.0).min(0.85);
        let n = (len / 8.0).ceil() as usize;
        for k in 0..n {
            let (z0, z1) = (y0 + len * k as f32 / n as f32, y0 + len * (k + 1) as f32 / n as f32);
            let fade = |z: f32| {
                let t = ((z - y0) / len).clamp(0.0, 1.0);
                // Spreading across the river, thinning out downstream.
                (strength * (1.0 - t).powf(1.4), (0.35 + 0.65 * (t * 6.0).min(1.0)))
            };
            let (a0, w0) = fade(z0);
            let (a1, w1) = fade(z1);
            let (c0, c1) = (centre_x(z0), centre_x(z1));
            let y = WATER_Y + 0.15;
            let col = |a: f32| [brown[0], brown[1], brown[2], a];
            // (Counter-clockwise seen from above.)
            m.quad_c(
                [
                    Vec3::new(c0 - HALF * w0, y, z0),
                    Vec3::new(c1 - HALF * w1, y, z1),
                    Vec3::new(c1 + HALF * w1, y, z1),
                    Vec3::new(c0 + HALF * w0, y, z0),
                ],
                [col(a0), col(a1), col(a1), col(a0)],
            );
        }
    }
    m
}

/// What the plume was last meshed for: the world, and each outfall's place and rounded flow.
type FoulKey = (u64, Vec<(u32, u32)>);

fn update_foul(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<(Entity, &mut Visibility), With<Foul>>,
    mut last: Local<Option<FoulKey>>,
) {
    let Ok((e, mut vis)) = q.single_mut() else { return };
    let river = &sim.world.services.river;
    // (Flows rounded, so a plume is not re-meshed for every small change.)
    let key: Vec<(u32, u32)> = river
        .iter()
        .map(|&(p, f)| (p[1].to_bits(), (f / 5.0).round() as u32))
        .collect();
    if last.as_ref().is_some_and(|l| l.0 == sim.generation && l.1 == key) {
        return;
    }
    *last = Some((sim.generation, key));
    let m = foul_mesh(&river.iter().map(|&(p, f)| (p[1], f)).collect::<Vec<_>>());
    if m.is_empty() {
        vis.set_if_neq(Visibility::Hidden);
    } else {
        commands.entity(e).insert(Mesh3d(meshes.add(m.build())));
        vis.set_if_neq(Visibility::Inherited);
    }
}

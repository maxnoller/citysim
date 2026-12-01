//! Junction control as the player sees it: traffic lights at every
//! signalled junction (a pole at each approach's stop line, a mast arm over
//! avenues) whose heads show exactly the aspect the sim reports, and
//! give-way markings and signs on the yielding arms of priority junctions and
//! roundabouts, the priority road's diamond on the major arms, and the signs
//! (and bollards) where a 30 zone or a pedestrian zone begins
//! (`road_geom::signs`).
//!
//! Static furniture (poles, housings, signs, shark teeth) is one mesh per
//! junction, rebuilt only when that junction's control or geometry changes
//! (control re-checked four times a second). Each signal head has one small
//! entity for its lit lens, which swaps mesh and material when the aspect
//! changes (checked every frame).

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use citysim_sim::junction::{self, JunctionControl};
use citysim_sim::{Aspect, NodeId, RoadKind, SegmentId};

use super::city_material::{CityMaterial, city_material};
use super::mesh_util::{Glow, MeshBuilder};
use super::palette::{self, lin};
use super::road_geom::{self, MARK_Y, NodeLayout, WALK_Y, signs};
use super::scene::WorldMaterials;
use crate::shared::{GameSet, SimWorld};

/// Height of a pole-mounted head's centre and of a mast arm's head.
const POLE_HEAD_Y: f32 = WALK_Y + 2.9;
const MAST_HEAD_Y: f32 = WALK_Y + 5.6;
/// Distance between lens centres in a head.
const LENS_STEP: f32 = 0.3;
/// A signal pole stands this far inside the stop line (towards the node,
/// short of the zebra, which starts 0.4 m inside the cut) and this far out
/// from the kerb.
const POLE_INSIDE: f32 = 0.2;
const POLE_OUT: f32 = 0.55;

/// Lit-lens meshes and materials per aspect (red, yellow, green).
#[derive(Resource)]
struct SignalAssets {
    lens: [Handle<Mesh>; 3],
    mats: [Handle<CityMaterial>; 3],
}

fn aspect_index(a: Aspect) -> usize {
    match a {
        Aspect::Red => 0,
        Aspect::Yellow => 1,
        Aspect::Green => 2,
    }
}

/// One signal head showing the aspect of `segment`'s approach (`left`:
/// the head over an avenue's left lane, showing the left-turn aspect).
#[derive(Component)]
struct SignalHead {
    node: NodeId,
    segment: SegmentId,
    left: bool,
    shown: Option<usize>,
}

#[derive(Default)]
struct Junctions {
    roads_key: Option<(u64, u64)>,
    /// The layout update and the sim's control version the furniture was
    /// last checked against.
    serial: Option<u64>,
    control: Option<(u64, u64)>,
    /// Node -> (content hash, furniture entity, head entities).
    spawned: HashMap<NodeId, (u64, Entity, Vec<Entity>)>,
}

pub struct SignalsPlugin;

impl Plugin for SignalsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, (sync_junctions, update_aspects).chain().in_set(GameSet::Render));
    }
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<CityMaterial>>,
    world_mats: Res<WorldMaterials>,
) {
    let colors = [
        Color::srgb(1.0, 0.16, 0.1),
        Color::srgb(1.0, 0.62, 0.08),
        Color::srgb(0.2, 1.0, 0.45),
    ];
    let lens = [0, 1, 2].map(|i| meshes.add(lens_mesh(i).build()));
    let mats = colors.map(|c| {
        mats.add(city_material(
            StandardMaterial {
                base_color: c,
                perceptual_roughness: 0.4,
                ..default()
            },
            world_mats.day.clone(),
        ))
    });
    commands.insert_resource(SignalAssets { lens, mats });
}

/// Lit lens of aspect `i` (0 red top .. 2 green bottom) in the head's local
/// frame (head centre at the origin, facing +z), plus a lit cap on top of
/// the housing so the aspect also reads from above.
fn lens_mesh(i: usize) -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let y = (1.0 - i as f32) * LENS_STEP;
    m.glow(Glow::Always, 0.0, |m| {
        m.cuboid(
            Vec3::new(-0.09, y - 0.09, 0.125),
            Vec3::new(0.09, y + 0.09, 0.17),
            Color::WHITE,
        );
        m.quad_up(
            [
                Vec3::new(-0.12, 0.53, -0.08),
                Vec3::new(0.12, 0.53, -0.08),
                Vec3::new(0.12, 0.53, 0.1),
                Vec3::new(-0.12, 0.53, 0.1),
            ],
            [1.0; 4],
        );
    });
    m
}

/// Dark housing with unlit lenses, centred at `c`, facing `face` (unit, xz).
fn housing(m: &mut MeshBuilder, c: Vec3, face: Vec2) {
    let yaw = -face.y.atan2(face.x) + std::f32::consts::FRAC_PI_2;
    let body = Color::srgb_u32(0x2A2E33);
    m.box_yaw(c - Vec3::Y * 0.5, Vec3::new(0.34, 1.02, 0.24), yaw, body, body);
    let rot = Quat::from_rotation_y(yaw);
    let fwd = Vec3::new(face.x, 0.0, face.y);
    for k in 0..3 {
        let y = (1 - k) as f32 * LENS_STEP;
        let p = c + Vec3::Y * y + fwd * 0.121;
        let r = rot * Vec3::X * 0.1;
        m.quad_facing(
            [
                p - r - Vec3::Y * 0.1,
                p + r - Vec3::Y * 0.1,
                p + r + Vec3::Y * 0.1,
                p - r + Vec3::Y * 0.1,
            ],
            fwd,
            Color::srgb_u32(0x15181B),
        );
        // Visor.
        m.box_yaw(
            p + Vec3::Y * 0.1 + fwd * 0.05,
            Vec3::new(0.24, 0.03, 0.12),
            yaw,
            body,
            body,
        );
    }
}

/// Transform of a head entity at `c` facing `face`.
fn head_transform(c: Vec3, face: Vec2) -> Transform {
    Transform::from_translation(c).with_rotation(Quat::from_rotation_y(
        -face.y.atan2(face.x) + std::f32::consts::FRAC_PI_2,
    ))
}

/// A near-side signal for the model sheet: a pole with a head facing `+z`,
/// its red lens lit, standing at the origin.
pub fn sheet_signal() -> MeshBuilder {
    let mut m = MeshBuilder::new();
    let pole = palette::LAMP;
    m.cylinder(Vec3::Y * WALK_Y, 0.09, POLE_HEAD_Y + 0.65 - WALK_Y, 6, pole, pole);
    let face = Vec2::Y;
    let c = Vec3::new(0.0, POLE_HEAD_Y, 0.18);
    housing(&mut m, c, face);
    // The lit lens is white in the vertices (its material gives the colour
    // in the game); here the vertices carry the red.
    m.append(&lens_mesh(0), c, 0.0, Vec3::ONE, lin(Color::srgb(1.0, 0.16, 0.1)));
    m
}

/// Upward triangle helper in the xz plane.
fn tri2(m: &mut MeshBuilder, a: Vec2, b: Vec2, c: Vec2, y: f32, col: [f32; 4]) {
    m.tri_up(
        Vec3::new(a.x, y, a.y),
        Vec3::new(b.x, y, b.y),
        Vec3::new(c.x, y, c.y),
        col,
    );
}

/// Static furniture of one junction, and where its heads go:
/// (segment, centre, facing, left-lane head).
#[allow(clippy::type_complexity)]
fn furniture(
    node: &NodeLayout,
    control: JunctionControl,
    major: &HashMap<SegmentId, bool>,
) -> (MeshBuilder, Vec<(SegmentId, Vec3, Vec2, bool)>) {
    let mut m = MeshBuilder::new();
    let mut heads = Vec::new();
    let pole = palette::LAMP;
    // A priority junction without a major road (equal streets crossing):
    // nobody has priority, so it is left unsigned, as such a junction is on
    // a European residential street.
    let unsigned = control == JunctionControl::Priority && !major.values().any(|&m| m);
    for arm in &node.arms {
        let st = arm.style;
        if st.highway {
            continue;
        }
        // Travel towards the node is -dir; its right is (dir.y, -dir.x)
        // in sim space (traffic drives on the right).
        let right = Vec2::new(arm.dir.y, -arm.dir.x);
        // The sim's stop line; the signal pole stands at it on the right
        // (European practice: the head at the stop line, on the near side),
        // on the pavement between the line and the zebra.
        let stop = if arm.stop > 0.0 { arm.stop } else { arm.setback };
        let pole_at = (stop - POLE_INSIDE).max(0.5) - arm.setback;
        let base = arm.center + arm.dir * pole_at + right * (st.h + POLE_OUT);
        // Give-way and priority signs stand just behind the line (clear of a
        // roundabout's zebra and splitter island).
        let sign_at = (stop + 0.9).max(arm.setback + 0.4) - arm.setback;
        let sign_base = arm.center + arm.dir * sign_at + right * (st.h + POLE_OUT);
        let white = lin(palette::MARKING);
        let lane_lo = st.median + 0.15;
        let lane_hi = st.h - 0.25;
        let across = |m: &mut MeshBuilder, t0: f32, t1: f32, o0: f32, o1: f32| {
            let q = [
                arm.center + arm.dir * (t0 - arm.setback) + right * o0,
                arm.center + arm.dir * (t1 - arm.setback) + right * o0,
                arm.center + arm.dir * (t1 - arm.setback) + right * o1,
                arm.center + arm.dir * (t0 - arm.setback) + right * o1,
            ];
            m.glow(Glow::Paint, 0.0, |m| {
                m.quad_up(q.map(|p| Vec3::new(p.x, MARK_Y + 0.004, p.y)), white)
            });
        };
        match control {
            JunctionControl::Signal => {
                // Solid stop line across the arriving lanes.
                across(&mut m, stop, stop + 0.4, lane_lo, lane_hi);
                let foot = Vec3::new(base.x, WALK_Y, base.y);
                let avenue = st.median > 0.0;
                let top = if avenue { MAST_HEAD_Y + 0.7 } else { POLE_HEAD_Y + 0.65 };
                m.cylinder(foot, 0.09, top - WALK_Y, 6, pole, pole);
                // Faces the traffic arriving along -dir.
                let face = arm.dir;
                let c = Vec3::new(base.x, POLE_HEAD_Y, base.y) + Vec3::new(face.x, 0.0, face.y) * 0.18;
                housing(&mut m, c, face);
                heads.push((arm.seg, c, face, false));
                if avenue {
                    // A wide avenue: a mast arm from the same pole over the
                    // approach lanes, its head over the left-turn lanes.
                    let tip = arm.center + arm.dir * pole_at + right * (st.h * 0.42);
                    let mid = (base + tip) * 0.5;
                    let d = tip - base;
                    let yaw = -d.y.atan2(d.x);
                    m.box_yaw(
                        Vec3::new(mid.x, MAST_HEAD_Y + 0.55, mid.y),
                        Vec3::new(d.length() + 0.2, 0.14, 0.14),
                        yaw,
                        pole,
                        pole,
                    );
                    let c = Vec3::new(tip.x, MAST_HEAD_Y, tip.y);
                    housing(&mut m, c, face);
                    heads.push((arm.seg, c, face, true));
                } else if let Some(c) = repeater_spot(node, arm) {
                    // Elsewhere a repeater on a short pole across the
                    // junction, on the right of the way straight on.
                    let foot = Vec3::new(c.x, WALK_Y, c.y);
                    m.cylinder(foot, 0.07, POLE_HEAD_Y + 0.55 - WALK_Y, 6, pole, pole);
                    let c = Vec3::new(c.x, POLE_HEAD_Y, c.y) + Vec3::new(face.x, 0.0, face.y) * 0.15;
                    housing(&mut m, c, face);
                    heads.push((arm.seg, c, face, false));
                }
            }
            // Every arm of a roundabout gives way to the ring.
            JunctionControl::Priority if unsigned => {}
            JunctionControl::Priority | JunctionControl::Roundabout => {
                let foot = Vec3::new(sign_base.x, WALK_Y, sign_base.y);
                if control == JunctionControl::Priority && major.get(&arm.seg).copied().unwrap_or(true) {
                    // The major road: the priority road's yellow diamond.
                    signs::on_pole(&mut m, foot, arm.dir, signs::priority_road);
                    continue;
                }
                // Give-way line (dashed) with triangles ("shark teeth")
                // behind it, across the arriving lanes.
                let mut o = lane_lo;
                while o + 0.5 <= lane_hi + 1e-3 {
                    across(&mut m, stop, stop + 0.3, o, o + 0.5);
                    o += 0.9;
                }
                let (lo, hi) = (lane_lo + 0.1, lane_hi - 0.1);
                let mut o = lo;
                while o + 0.45 <= hi + 1e-3 {
                    let a = arm.center + arm.dir * (stop + 0.6 - arm.setback) + right * o;
                    let b = a + right * 0.45;
                    let tip = (a + b) * 0.5 + arm.dir * 0.65;
                    // Point towards the arriving driver.
                    m.glow(Glow::Paint, 0.0, |m| tri2(m, a, b, tip, MARK_Y + 0.004, white));
                    o += 0.7;
                }
                signs::on_pole(&mut m, foot, arm.dir, signs::give_way);
            }
        }
    }
    zone_entries(&mut m, node);
    (m, heads)
}

/// Where the far-side repeater for traffic arriving on `arm` stands: on the
/// pavement across the junction, right of the way straight on, just beyond
/// that arm's zebra (which lies inside its cut). `None` when no arm leads
/// straight on (a T from its stem) or it is a highway.
fn repeater_spot(node: &NodeLayout, arm: &road_geom::Arm) -> Option<Vec2> {
    let ahead = node
        .arms
        .iter()
        .filter(|b| b.seg != arm.seg && !b.style.highway)
        .min_by(|a, b| a.dir.dot(arm.dir).total_cmp(&b.dir.dot(arm.dir)))?;
    if ahead.dir.dot(arm.dir) > -0.8 {
        return None;
    }
    // Leaving along `ahead` the right is `perp(ahead.dir)`, `at`'s positive
    // side; just outside its cut, where the kerb runs straight.
    Some(ahead.at(0.3, ahead.style.h + POLE_OUT))
}

/// Entries to a 30 zone (narrow residential streets) and to a pedestrian zone: the zone's sign on the right
/// of the way in, facing whoever turns in from the junction, where the junction has an arm outside the zone;
/// and at a pedestrian street's entry a bollard either side of the way delivery vans use.
fn zone_entries(m: &mut MeshBuilder, node: &NodeLayout) {
    let outside = |kind: RoadKind| {
        node.arms
            .iter()
            .any(|a| a.kind != kind && a.kind != RoadKind::Pedestrian && !a.style.highway)
    };
    for arm in &node.arms {
        let st = arm.style;
        let draw: fn(&mut MeshBuilder, &signs::Plate) = match arm.kind {
            RoadKind::Narrow if outside(RoadKind::Narrow) => signs::zone_30,
            RoadKind::Pedestrian if outside(RoadKind::Pedestrian) => signs::pedestrian_zone,
            _ => continue,
        };
        // Right of the way in (away from the node) is `perp(dir)`; beyond a
        // roundabout's zebra out on the arm.
        let along = if node.ring.is_some() {
            super::ring_geom::ZEBRA_SPAN.1 + 1.2
        } else {
            1.8
        };
        let p = arm.at(along, st.h + 0.45);
        signs::on_pole(m, Vec3::new(p.x, WALK_Y, p.y), -arm.dir, draw);
        if arm.kind == RoadKind::Pedestrian {
            for o in [-1.0f32, 1.0] {
                let q = arm.at(along - 0.6, o * (st.h - 0.35));
                road_geom::bollard(m, Vec3::new(q.x, road_geom::ROAD_Y, q.y));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_junctions(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mut state: Local<Junctions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Res<WorldMaterials>,
    assets: Res<SignalAssets>,
    shared: Res<super::roads::SharedLayout>,
) {
    let _t = crate::gfx::dev::systimes::time("signals::sync_junctions");
    let world = &sim.world;
    let key = sim.key(world.versions.roads);
    // Control changes without a road edit (player override, the sim's
    // daily auto choice) move the sim's control version.
    let control = (sim.generation, world.traffic.control_version);
    if (state.roads_key == Some(key) && state.control == Some(control)) || shared.key != Some(key) {
        return;
    }
    let state = &mut *state;
    // Which junctions to look at: those the road edit laid out again; every
    // one for a new world, a missed update or a change of control.
    let nodes: Vec<NodeId> = match shared.change_since(state.serial) {
        Some(ch) if state.control == Some(control) => ch.nodes.clone(),
        _ => {
            let mut v: Vec<NodeId> = junction::junction_nodes(world).collect();
            v.extend(state.spawned.keys().copied());
            v.sort();
            v.dedup();
            v
        }
    };
    state.roads_key = Some(key);
    state.serial = Some(shared.serial);
    state.control = Some(control);
    for n in nodes {
        let spawned = &mut state.spawned;
        let wanted = world
            .roads
            .nodes
            .get(n)
            .is_some_and(|x| x.segments.len() >= 3)
            .then(|| junction::junction(world, n).zip(shared.live.node(n)))
            .flatten();
        let Some((j, node)) = wanted else {
            if let Some((_, e, heads)) = spawned.remove(&n) {
                commands.entity(e).despawn();
                for h in heads {
                    commands.entity(h).despawn();
                }
            }
            continue;
        };
        let major: HashMap<SegmentId, bool> = j.arms.iter().map(|a| (a.segment, a.major)).collect();
        let mut h = DefaultHasher::new();
        (j.control == JunctionControl::Signal).hash(&mut h);
        road_geom::hash_node(node, &mut h);
        for a in &j.arms {
            a.major.hash(&mut h);
        }
        for a in &node.arms {
            a.kind.hash(&mut h);
        }
        let hash = h.finish();
        if spawned.get(&n).is_some_and(|(old, _, _)| *old == hash) {
            continue;
        }
        if let Some((_, e, heads)) = spawned.remove(&n) {
            commands.entity(e).despawn();
            for h in heads {
                commands.entity(h).despawn();
            }
        }
        let (m, head_spots) = furniture(node, j.control, &major);
        let e = commands
            .spawn((
                Name::new("Junction furniture"),
                Mesh3d(meshes.add(m.build())),
                MeshMaterial3d(mats.lit.clone()),
                Transform::default(),
            ))
            .id();
        let heads = head_spots
            .into_iter()
            .map(|(seg, c, face, left)| {
                commands
                    .spawn((
                        SignalHead {
                            node: n,
                            segment: seg,
                            left,
                            shown: Some(0),
                        },
                        Mesh3d(assets.lens[0].clone()),
                        MeshMaterial3d(assets.mats[0].clone()),
                        head_transform(c, face),
                        NotShadowCaster,
                    ))
                    .id()
            })
            .collect();
        spawned.insert(n, (hash, e, heads));
    }
}

/// Show each head's current aspect (main or left-turn), as the sim
/// reports it per approach.
fn update_aspects(
    sim: Res<SimWorld>,
    assets: Res<SignalAssets>,
    mut heads: Query<(&mut SignalHead, &mut Mesh3d, &mut MeshMaterial3d<CityMaterial>)>,
    mut views: Local<HashMap<NodeId, junction::JunctionView>>,
    mut tick: Local<u64>,
) {
    let world = &sim.world;
    if *tick != world.time.tick {
        *tick = world.time.tick;
        views.clear();
    }
    for (mut head, mut mesh, mut mat) in &mut heads {
        let view = views.entry(head.node).or_insert_with(|| {
            junction::junction_view(world, head.node).unwrap_or(junction::JunctionView {
                node: head.node,
                control: JunctionControl::Priority,
                setting: Default::default(),
                approaches: Vec::new(),
                phase: None,
                phase_count: 0,
                peak_per_minute: 0,
            })
        });
        let a = view
            .approaches
            .iter()
            .find(|a| a.segment == head.segment)
            .and_then(|a| if head.left { a.left_aspect } else { a.aspect })
            .map(aspect_index);
        if a == head.shown {
            continue;
        }
        head.shown = a;
        let i = a.unwrap_or(0);
        mesh.0 = assets.lens[i].clone();
        mat.0 = assets.mats[i].clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::{Cell, Command, World};

    fn crossing(kind: RoadKind) -> NodeLayout {
        let mut w = World::new(1);
        w.economy.money = 1_000_000;
        for (a, b) in [((30, 120), (30, 140)), ((20, 130), (40, 130))] {
            w.apply(Command::BuildRoad {
                from: Cell::new(a.0, a.1),
                to: Cell::new(b.0, b.1),
                kind,
            })
            .expect("road");
        }
        road_geom::layout(&w)
            .nodes
            .into_iter()
            .find(|n| n.degree == 4)
            .expect("the crossing")
    }

    /// Every approach has its head at its own stop line on its right (the near side), facing the arriving
    /// drivers; a street's approach also has a repeater across the junction on the right of the way straight on,
    /// an avenue's a head on a mast arm over its lanes.
    #[test]
    fn signal_heads_stand_at_the_stop_line_on_the_right() {
        for kind in [RoadKind::Street, RoadKind::Avenue] {
            let node = crossing(kind);
            let (_, heads) = furniture(&node, JunctionControl::Signal, &HashMap::new());
            assert_eq!(heads.len(), 2 * node.arms.len(), "{kind:?}");
            for arm in &node.arms {
                let right = -road_geom::perp(arm.dir);
                let mine: Vec<_> = heads.iter().filter(|h| h.0 == arm.seg).collect();
                assert_eq!(mine.len(), 2);
                for h in &mine {
                    assert!(h.2.dot(arm.dir) > 0.99, "faces the arriving traffic");
                }
                let near = mine[0].1;
                let rel = Vec2::new(near.x, near.z) - arm.center;
                assert!(rel.dot(arm.dir).abs() < 0.6, "{kind:?}: at the stop line, {rel}");
                assert!(rel.dot(right) > arm.style.h, "{kind:?}: on the pavement to the right");
                let second = mine[1];
                let rel = Vec2::new(second.1.x, second.1.z) - arm.center;
                if kind == RoadKind::Avenue {
                    assert!(second.3, "the mast arm's head shows the left turn");
                    assert!(rel.dot(right) > arm.style.median && rel.dot(right) < arm.style.h);
                    assert!(second.1.y > near.y + 2.0);
                } else {
                    assert!(!second.3);
                    assert!(rel.dot(-arm.dir) > 2.0 * arm.style.h, "across the junction: {rel}");
                    assert!(rel.dot(right) > arm.style.h, "right of the way straight on");
                }
            }
        }
    }
}

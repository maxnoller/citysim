//! Small greens on the land roads enclose but no lot can use (the middle
//! of a small ring, the middle of a wide block, the corner rows leave in a
//! triangle): the simulation finds it (`faces::leftovers`), this draws it
//! as a deliberate little park: a lawn with a smooth edge, a path loop
//! where there is room, trees, benches and in the bigger ones a fountain or
//! a pavilion in the middle. Wild trees keep out of it (`trees` reads
//! [`Greens`]).
//!
//! Recomputed per face only when its roads or blocks change (the
//! simulation gives each face a signature).

use std::collections::HashMap;

use bevy::prelude::*;
use citysim_sim::faces::{self, Leftover};

use super::mesh_util::{GROUND_MOWN, Glow, MeshBuilder, SOIL_GRAVEL, SOIL_WORN};
use super::noise::{self, Stream};
use super::palette::{self, lin, mix, shade};
use super::props;
use super::scene::WorldMaterials;
use crate::shared::{GameSet, SimWorld};

/// Ground heights (under lot markers and the zone overlay).
const Y_LAWN: f32 = 0.026;
const Y_PATH: f32 = 0.031;
const Y_INNER: f32 = 0.036;

/// The current greens, for the renderers that keep out of them.
#[derive(Resource, Default)]
pub struct Greens {
    /// Bumped whenever the set changes.
    pub version: u64,
    pub areas: Vec<Leftover>,
}

impl Greens {
    pub fn contains(&self, p: Vec2) -> bool {
        self.areas.iter().any(|a| a.contains(p.into()))
    }
}

/// Runs before the trees.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GreensUpdate;

/// A face of the road graph and its signature (see `faces::leftover_faces`).
type FaceKey = ((citysim_sim::SegmentId, bool), u64);

/// A face's leftover land and its green's entity (once made).
type Green = (Option<Leftover>, Option<Entity>);

#[derive(Default)]
struct GreenState {
    key: Option<(u64, u64)>,
    /// The road layout update the faces follow.
    serial: Option<u64>,
    /// Each face's leftover and green.
    book: FaceBook<Green>,
    /// Faces found that are still to be made (their leftover and green), a
    /// few a frame within the shared rebuild budget, in order.
    pending: std::collections::BTreeSet<FaceKey>,
    /// Segments whose faces are still to be walked again (`WALK_MS` a
    /// frame: a grid laid through a district touches hundreds).
    walk_queue: std::collections::BTreeSet<citysim_sim::SegmentId>,
}

/// Milliseconds a frame may walk queued faces (at least one batch).
const WALK_MS: f64 = 1.5;
/// Segments walked again at a time.
const WALK_BATCH: usize = 16;

/// The faces of the road graph a renderer keeps, each with a value, and the
/// faces round each segment: after an edit only the faces round the
/// segments it touched are walked again.
struct FaceBook<V> {
    /// Face -> its value and segments.
    by_face: HashMap<FaceKey, (V, Vec<citysim_sim::SegmentId>)>,
    by_seg: HashMap<citysim_sim::SegmentId, Vec<FaceKey>>,
}

impl<V> Default for FaceBook<V> {
    fn default() -> Self {
        FaceBook {
            by_face: HashMap::new(),
            by_seg: HashMap::new(),
        }
    }
}

/// What [`FaceBook::refresh`] gives: the new faces with their segments, and
/// the values of the faces gone.
type Refreshed<V> = (Vec<(FaceKey, Vec<citysim_sim::SegmentId>)>, Vec<(FaceKey, V)>);

impl<V> FaceBook<V> {
    /// Walk again the faces round `segs` (every face: `None`). A face found
    /// as it was keeps its value; the faces found that are new are returned
    /// with their segments (the caller makes their values and
    /// [`FaceBook::insert`]s them), with the values of the faces gone.
    fn refresh(&mut self, world: &citysim_sim::World, segs: Option<Vec<citysim_sim::SegmentId>>) -> Refreshed<V> {
        let (faces_now, mut old) = match segs {
            Some(segs) => {
                // The faces round those segments go (kept aside: one found
                // again as it was is kept).
                let mut old = HashMap::new();
                for s in &segs {
                    for k in self.by_seg.get(s).cloned().unwrap_or_default() {
                        if let Some(v) = self.by_face.remove(&k) {
                            for x in &v.1 {
                                if let Some(f) = self.by_seg.get_mut(x) {
                                    f.retain(|f| *f != k);
                                }
                            }
                            old.insert(k, v);
                        }
                    }
                }
                (faces::leftover_faces_of(world, segs), old)
            }
            None => {
                self.by_seg.clear();
                let old = std::mem::take(&mut self.by_face);
                (faces::leftover_faces_of(world, world.roads.segments.keys()), old)
            }
        };
        let mut new = Vec::new();
        for (face, sig, segs) in faces_now {
            let k = (face, sig);
            match old.remove(&k) {
                Some((v, _)) => self.insert(k, v, segs),
                None => new.push((k, segs)),
            }
        }
        self.by_seg.retain(|_, f| !f.is_empty());
        (new, old.into_iter().map(|(k, (v, _))| (k, v)).collect())
    }

    fn insert(&mut self, k: FaceKey, v: V, segs: Vec<citysim_sim::SegmentId>) {
        for &x in &segs {
            self.by_seg.entry(x).or_default().push(k);
        }
        self.by_face.insert(k, (v, segs));
    }
}

/// The segments whose faces a frame must walk again: those the road layout
/// redid and those whose blocks the frame's zoning changes reach; `None`
/// when everything must be walked (a new world, a missed layout update, a
/// zoning change the log cannot place).
fn touched_segments(
    layout: &super::roads::SharedLayout,
    seen: Option<u64>,
    grid: &citysim_sim::changes::Dirty,
) -> Option<Vec<citysim_sim::SegmentId>> {
    use citysim_sim::changes::Dirty;
    let ch = layout.change_since(seen)?;
    let mut segs = ch.segs.clone();
    match grid {
        Dirty::All => return None,
        Dirty::Clean => {}
        Dirty::Areas(areas) => {
            let boxes: Vec<(Vec2, Vec2)> = areas.iter().map(|&(lo, hi)| (Vec2::from(lo), Vec2::from(hi))).collect();
            segs.extend(layout.live.segs_in_any(&boxes));
        }
    }
    segs.sort();
    segs.dedup();
    Some(segs)
}

pub struct GreensPlugin;

impl Plugin for GreensPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Greens>()
            // (Its parks share the rebuild budget; the trees read them.)
            .configure_sets(
                Update,
                GreensUpdate
                    .in_set(GameSet::Render)
                    .after(super::follow::Rebuild::Yards)
                    .before(super::follow::Rebuild::Trees),
            )
            .add_systems(Update, update_greens.in_set(GreensUpdate));
    }
}

#[allow(clippy::too_many_arguments)]
fn update_greens(
    mut commands: Commands,
    sim: Res<SimWorld>,
    mats: Res<WorldMaterials>,
    mut state: Local<GreenState>,
    mut greens: ResMut<Greens>,
    mut meshes: ResMut<Assets<Mesh>>,
    layout: Option<Res<super::roads::SharedLayout>>,
    changes: Option<Res<super::follow::WorldChanges>>,
    rebuild: Option<Res<super::follow::RebuildBudget>>,
) {
    let _t = crate::gfx::dev::systimes::time("greens::update_greens");
    let world = &sim.world;
    let key = sim.key(world.versions.roads);
    if state.key == Some(key) && state.pending.is_empty() && state.walk_queue.is_empty() {
        return;
    }
    let share = rebuild.as_deref().map(|r| r.share());
    let mut changed = false;
    if state.key != Some(key) {
        let _w = crate::gfx::dev::systimes::time("greens::walk");
        changed |= follow_roads(
            &mut state,
            &sim,
            key,
            layout.as_deref(),
            changes.as_deref(),
            &mut commands,
        );
    }
    if !state.walk_queue.is_empty() {
        let _w = crate::gfx::dev::systimes::time("greens::walk");
        changed |= walk_queued(&mut state, world, &mut commands);
    }
    // The parks of new faces, as many as the budget allows (at least one).
    let _p = crate::gfx::dev::systimes::time("greens::parks");
    let mut n = 0;
    while let Some(&k) = state.pending.first() {
        if share.as_ref().is_some_and(|s| !s.may_start(n)) {
            break;
        }
        n += 1;
        state.pending.remove(&k);
        let left = faces::leftover(world, k.0, k.1);
        changed |= left.is_some();
        let entity = left.as_ref().and_then(|l| {
            let (mesh, centre) = park_mesh(l)?;
            Some(
                commands
                    .spawn((
                        Name::new("Green"),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(mats.lit.clone()),
                        Transform::from_translation(centre),
                        Visibility::default(),
                    ))
                    .id(),
            )
        });
        if let Some(v) = state.book.by_face.get_mut(&k) {
            v.0 = (left, entity);
        }
    }
    if changed {
        let mut areas: Vec<Leftover> = state
            .book
            .by_face
            .values()
            .filter_map(|((l, _), _)| l.clone())
            .collect();
        areas.sort_by_key(|l| l.face);
        greens.areas = areas;
        greens.version += 1;
    }
}

/// The book follows a road edit: the faces round what it touched walked
/// again, new ones queued, gone ones taken down. Whether a green went.
fn follow_roads(
    state: &mut GreenState,
    sim: &SimWorld,
    key: (u64, u64),
    layout: Option<&super::roads::SharedLayout>,
    changes: Option<&super::follow::WorldChanges>,
    commands: &mut Commands,
) -> bool {
    let world = &sim.world;
    let same_world = state.key.is_some_and(|k| k.0 == key.0);
    state.key = Some(key);
    // The faces to look at again (see `touched_segments`).
    let layout = layout.filter(|l| l.key == Some(key));
    let local = match (&layout, &changes) {
        (Some(l), Some(c)) if same_world && !c.new_world => {
            touched_segments(l, state.serial, &c.dirty[citysim_sim::changes::Kind::Grid as usize])
        }
        _ => None,
    };
    state.serial = layout.as_ref().map(|l| l.serial);
    if !same_world {
        state.pending.clear();
    }
    match local {
        // Everything at once (a new world: behind the loading card).
        None => {
            state.walk_queue.clear();
            let (new, gone) = state.book.refresh(world, None);
            take_refresh(state, new, gone, commands)
        }
        // A few a frame (`walk_queued`).
        Some(segs) => {
            state.walk_queue.extend(segs);
            false
        }
    }
}

/// Walk the faces round queued segments again, a batch at a time for up to
/// `WALK_MS`.
fn walk_queued(state: &mut GreenState, world: &citysim_sim::World, commands: &mut Commands) -> bool {
    let t0 = std::time::Instant::now();
    let mut changed = false;
    while !state.walk_queue.is_empty() {
        let batch: Vec<citysim_sim::SegmentId> = state.walk_queue.iter().take(WALK_BATCH).copied().collect();
        for s in &batch {
            state.walk_queue.remove(s);
        }
        let (new, gone) = state.book.refresh(world, Some(batch));
        changed |= take_refresh(state, new, gone, commands);
        if t0.elapsed().as_secs_f64() * 1000.0 > WALK_MS {
            break;
        }
    }
    changed
}

/// New faces wait for their parks; faces gone lose theirs.
fn take_refresh(
    state: &mut GreenState,
    new: Vec<(FaceKey, Vec<citysim_sim::SegmentId>)>,
    gone: Vec<(FaceKey, Green)>,
    commands: &mut Commands,
) -> bool {
    for (k, segs) in new {
        state.book.insert(k, (None, None), segs);
        state.pending.insert(k);
    }
    let mut changed = false;
    for (k, (left, e)) in gone {
        state.pending.remove(&k);
        changed |= left.is_some();
        if let Some(e) = e {
            commands.entity(e).despawn();
        }
    }
    changed
}

/// Distance (metres) of every inside sample to the nearest outside one
/// (chamfer); outside samples are 0.
fn distance_field(l: &Leftover) -> Vec<f32> {
    let (w, h) = (l.size[0] as i32, l.size[1] as i32);
    let s = l.step;
    let mut d: Vec<f32> = l.inside.iter().map(|&i| if i { 1e6 } else { 0.0 }).collect();
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let get = |d: &Vec<f32>, x: i32, y: i32| {
        if x < 0 || y < 0 || x >= w || y >= h {
            0.0
        } else {
            d[at(x, y)]
        }
    };
    let diag = s * std::f32::consts::SQRT_2;
    for y in 0..h {
        for x in 0..w {
            let v = d[at(x, y)];
            if v == 0.0 {
                continue;
            }
            let m = v
                .min(get(&d, x - 1, y) + s)
                .min(get(&d, x, y - 1) + s)
                .min(get(&d, x - 1, y - 1) + diag)
                .min(get(&d, x + 1, y - 1) + diag);
            d[at(x, y)] = m;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let v = d[at(x, y)];
            if v == 0.0 {
                continue;
            }
            let m = v
                .min(get(&d, x + 1, y) + s)
                .min(get(&d, x, y + 1) + s)
                .min(get(&d, x + 1, y + 1) + diag)
                .min(get(&d, x - 1, y + 1) + diag);
            d[at(x, y)] = m;
        }
    }
    d
}

/// The region where the sampled field reaches `t`, as triangles (each grid
/// square clipped by the linearly interpolated field), at height `y`.
fn region(m: &mut MeshBuilder, l: &Leftover, f: &[f32], t: f32, y: f32, color: Color) {
    let (w, h) = (l.size[0] as i32, l.size[1] as i32);
    let s = l.step;
    let c = lin(color);
    let p = |x: i32, z: i32| Vec2::new(l.origin[0] + x as f32 * s, l.origin[1] + z as f32 * s);
    for z in 0..h - 1 {
        for x in 0..w - 1 {
            let corners = [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)];
            let v = corners.map(|(a, b)| f[(b * w + a) as usize]);
            if v.iter().all(|&k| k < t) {
                continue;
            }
            let mut poly: Vec<Vec2> = Vec::with_capacity(6);
            for k in 0..4 {
                let (a, b) = (k, (k + 1) % 4);
                let (pa, pb) = (p(corners[a].0, corners[a].1), p(corners[b].0, corners[b].1));
                if v[a] >= t {
                    poly.push(pa);
                }
                if (v[a] >= t) != (v[b] >= t) {
                    let u = (t - v[a]) / (v[b] - v[a]);
                    poly.push(pa + (pb - pa) * u);
                }
            }
            for k in 1..poly.len().saturating_sub(1) {
                m.tri_up(
                    Vec3::new(poly[0].x, y, poly[0].y),
                    Vec3::new(poly[k + 1].x, y, poly[k + 1].y),
                    Vec3::new(poly[k].x, y, poly[k].y),
                    c,
                );
            }
        }
    }
}

/// A path worn into the grass from `a` to `b`, `w` wide: the shader wears
/// the middle to soil and frays its edges into the lawn (`grass`).
fn worn_path(m: &mut MeshBuilder, a: Vec2, b: Vec2, w: f32, y: f32, grass: [f32; 4]) {
    let d = (b - a).normalize_or(Vec2::X);
    let n = Vec2::new(-d.y, d.x) * (w * 0.5);
    // Split along so the frayed edge has room to wander.
    let len = a.distance(b);
    let steps = (len / 4.0).ceil().max(1.0) as usize;
    m.glow(Glow::Soil, SOIL_WORN, |m| {
        for k in 0..steps {
            let (p, q) = (
                a + d * (len * k as f32 / steps as f32),
                a + d * (len * (k + 1) as f32 / steps as f32),
            );
            let v = |p: Vec2, side: f32| (Vec3::new(p.x, y, p.y), grass, [SOIL_WORN, side]);
            m.quad_surf_up([v(p - n, -1.0), v(q - n, -1.0), v(q + n, 1.0), v(p + n, 1.0)]);
        }
    });
}

/// The park on one leftover, local to its centre.
fn park_mesh(l: &Leftover) -> Option<(Mesh, Vec3)> {
    let f = distance_field(l);
    let s = l.step;
    let w = l.size[0] as usize;
    let max = f.iter().copied().fold(0.0f32, f32::max);
    if max < s {
        return None;
    }
    let seed = noise::hash((l.signature ^ (l.signature >> 32)) as u32 ^ 0x9a7e);
    let mut rng = Stream::new(seed);
    let mut m = MeshBuilder::new();
    let lawn = mix(palette::GRASS_LIGHT, Color::srgb_u32(0x9CCB6A), 0.5);
    m.glow(Glow::Ground, GROUND_MOWN, |m| region(m, l, &f, s * 0.5, Y_LAWN, lawn));
    // A gravel path loop a little in from the edge where there is room, the
    // inner lawn mown a shade lighter.
    let path = max >= 7.0;
    let (p0, p1) = (2.6, 4.2);
    if path {
        m.glow(Glow::Soil, SOIL_GRAVEL, |m| region(m, l, &f, p0, Y_PATH, palette::PATH));
        m.glow(Glow::Ground, GROUND_MOWN, |m| {
            region(m, l, &f, p1, Y_INNER, shade(lawn, 1.04))
        });
    }
    let pos = |i: usize| {
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        Vec2::new(l.origin[0] + x * s, l.origin[1] + y * s)
    };
    // A path worn across the lawn where people cut through: between the
    // two edge points furthest apart (on a large enough green).
    let edge: Vec<Vec2> = f
        .iter()
        .enumerate()
        .filter(|(_, v)| (s * 0.5..=s * 1.5).contains(*v))
        .map(|(i, _)| pos(i))
        .collect();
    let worn = edge
        .iter()
        .min_by(|a, b| (a.x + a.y).total_cmp(&(b.x + b.y)))
        .and_then(|&a| {
            let b = edge
                .iter()
                .copied()
                .max_by(|p, q| p.distance_squared(a).total_cmp(&q.distance_squared(a)))?;
            (a.distance(b) > 18.0 && max >= 5.0).then_some((a, b))
        });
    if let Some((a, b)) = worn {
        worn_path(&mut m, a, b, 1.3, Y_INNER + 0.004, lin(shade(lawn, 0.96)));
    }
    // The middle: a fountain or a pavilion.
    let (centre_i, _) = f
        .iter()
        .enumerate()
        .fold((0, 0.0f32), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
    let middle = pos(centre_i);
    let feature = max >= 9.0;
    if feature {
        let c = Vec3::new(middle.x, 0.0, middle.y);
        if rng.chance(0.5) {
            let stone = palette::PAVING;
            m.cylinder(c, 3.0, 0.5, 14, shade(stone, 0.9), stone);
            m.cylinder(
                c + Vec3::Y * 0.5,
                2.6,
                0.02,
                14,
                Color::srgb_u32(0x5FB6D6),
                Color::srgb_u32(0x6FC3E0),
            );
            m.cylinder(c, 0.35, 1.6, 6, stone, stone);
            m.cylinder(c + Vec3::Y * 1.6, 0.9, 0.12, 8, stone, Color::srgb_u32(0x6FC3E0));
        } else {
            let wood = Color::srgb_u32(0xEDE6D6);
            for k in 0..6 {
                let a = k as f32 / 6.0 * std::f32::consts::TAU;
                m.cylinder(
                    c + Vec3::new(a.cos() * 2.4, 0.0, a.sin() * 2.4),
                    0.12,
                    2.6,
                    5,
                    wood,
                    wood,
                );
            }
            m.cylinder(c, 2.9, 0.25, 6, shade(wood, 0.92), palette::PAVING);
            m.cone(c + Vec3::Y * 2.6, 3.3, 1.6, 6, Color::srgb_u32(0x6E7F8C), 0.0);
        }
    }
    // Trees on the lawn, spaced, clear of the path and the middle.
    let mut trees: Vec<Vec2> = Vec::new();
    for (i, &v) in f.iter().enumerate() {
        let ok_band = if path {
            v >= p1 + 1.8 || (1.6..=p0 - 0.8).contains(&v)
        } else {
            v >= 1.8
        };
        if !ok_band {
            continue;
        }
        let p = pos(i);
        let jitter = Vec2::new(rng.range(-0.8, 0.8), rng.range(-0.8, 0.8));
        let q = p + jitter;
        if feature && q.distance(middle) < 6.0 {
            continue;
        }
        if trees.iter().any(|t| t.distance(q) < 6.5) {
            continue;
        }
        if let Some((a, b)) = worn
            && super::land::point_seg(q, a, b) < 2.0
        {
            continue;
        }
        if !rng.chance(0.35) {
            continue;
        }
        trees.push(q);
        let canopy = rng.pick(&palette::CANOPIES);
        let yaw = rng.range(0.0, std::f32::consts::TAU);
        let sc = rng.range(0.6, 0.95);
        if rng.chance(0.8) {
            props::round_tree(&mut m, Vec3::new(q.x, 0.0, q.y), sc, canopy, yaw);
        } else {
            props::pine_tree(&mut m, Vec3::new(q.x, 0.0, q.y), sc, canopy, yaw);
        }
    }
    // Benches along the inside of the path, facing the middle.
    if path {
        let mut benches: Vec<Vec2> = Vec::new();
        for (i, &v) in f.iter().enumerate() {
            if !(p1 + 0.2..=p1 + 1.4).contains(&v) {
                continue;
            }
            let p = pos(i);
            if benches.iter().any(|b| b.distance(p) < 14.0) || trees.iter().any(|t| t.distance(p) < 2.5) {
                continue;
            }
            benches.push(p);
            let to = (middle - p).normalize_or(Vec2::X);
            let yaw = -to.y.atan2(to.x);
            let wood = Color::srgb_u32(0x7A5A3E);
            m.box_yaw(
                Vec3::new(p.x, 0.0, p.y),
                Vec3::new(0.5, 0.45, 1.7),
                yaw,
                wood,
                shade(wood, 1.1),
            );
        }
    }
    // Low bushes around the edge.
    for (i, &v) in f.iter().enumerate() {
        if (s * 0.9..=s * 1.1).contains(&v) && (i % w + i / w).is_multiple_of(4) && rng.chance(0.4) {
            let p = pos(i);
            props::bush(
                &mut m,
                Vec3::new(p.x, 0.0, p.y),
                rng.range(0.8, 1.2),
                palette::HEDGE,
                0.0,
            );
        }
    }
    if m.is_empty() {
        return None;
    }
    let centre = Vec3::new(
        l.origin[0] + l.size[0] as f32 * s * 0.5,
        0.0,
        l.origin[1] + l.size[1] as f32 * s * 0.5,
    );
    m.translate(-centre);
    Some((m.build(), centre))
}

#[cfg(test)]
mod tests {
    use super::*;
    use citysim_sim::changes::{ChangeCursor, Kind};
    use citysim_sim::{Command, Curve, RoadKind, World};

    /// Follow the world as `update_greens` does: the faces the book keeps
    /// after each step are those a full walk finds.
    struct Follower {
        layout: super::super::roads::SharedLayout,
        cursor: ChangeCursor,
        serial: Option<u64>,
        book: FaceBook<()>,
    }

    impl Follower {
        fn new(w: &World) -> Follower {
            let mut f = Follower {
                layout: Default::default(),
                cursor: ChangeCursor::default(),
                serial: None,
                book: FaceBook::default(),
            };
            f.step(w, "start");
            f
        }

        fn step(&mut self, w: &World, what: &str) {
            let ch = self.layout.live.update(w);
            self.layout.change = ch;
            self.layout.serial += 1;
            let dirty = w.changes_since(&mut self.cursor);
            let local = touched_segments(&self.layout, self.serial, &dirty[Kind::Grid as usize]);
            self.serial = Some(self.layout.serial);
            // In the batches `walk_queued` walks them in.
            let batches: Vec<Option<Vec<citysim_sim::SegmentId>>> = match local {
                None => vec![None],
                Some(segs) => segs.chunks(WALK_BATCH).map(|c| Some(c.to_vec())).collect(),
            };
            for b in batches {
                let (new, _) = self.book.refresh(w, b);
                for (k, segs) in new {
                    self.book.insert(k, (), segs);
                }
            }
            let mut have: Vec<FaceKey> = self.book.by_face.keys().copied().collect();
            let mut want = faces::leftover_faces(w);
            have.sort();
            want.sort();
            assert_eq!(have, want, "{what}: faces");
            for (k, (_, segs)) in &self.book.by_face {
                for s in segs {
                    assert!(self.book.by_seg[s].contains(k), "{what}: {k:?} filed under {s:?}");
                }
            }
        }
    }

    /// Towns built, given rings, bulldozed by district and cut by a grid,
    /// each step followed locally and checked against a full walk.
    #[test]
    fn greens_follow_edits_face_by_face_as_a_full_walk_finds_them() {
        for build in [
            citysim_sim::scenarios::european as fn(&mut World) -> _,
            citysim_sim::scenarios::organic,
        ] {
            let mut w = World::new(5);
            w.economy.money = i64::MAX / 4;
            let mut f = Follower::new(&w);
            build(&mut w);
            f.step(&w, "built");
            citysim_sim::scenarios::add_roundabouts(&mut w, false, 0);
            f.step(&w, "rings");
            let (lo, hi) = w
                .roads
                .nodes
                .values()
                .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), n| {
                    (
                        [lo[0].min(n.pos[0]), lo[1].min(n.pos[1])],
                        [hi[0].max(n.pos[0]), hi[1].max(n.pos[1])],
                    )
                });
            let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
            for (k, d) in [[0.0f32, 0.0], [120.0, 60.0], [-150.0, -90.0]].into_iter().enumerate() {
                let (x, y) = (c[0] + d[0], c[1] + d[1]);
                let quad = [
                    [x - 70.0, y - 50.0],
                    [x + 70.0, y - 50.0],
                    [x + 70.0, y + 50.0],
                    [x - 70.0, y + 50.0],
                ];
                if w.apply(Command::BulldozeArea { quad }).is_ok() {
                    f.step(&w, &format!("bulldozed {k}"));
                }
            }
            for i in 0..6 {
                let x = c[0] - 100.0 + i as f32 * 40.0;
                let _ = w.apply(Command::Clearing(Box::new(Command::BuildCurve {
                    curve: Curve::straight([x, c[1] - 120.0], [x, c[1] + 120.0]),
                    kind: RoadKind::Street,
                })));
                f.step(&w, &format!("grid {i}"));
                // Two edits between two looks.
                let _ = w.apply(Command::Clearing(Box::new(Command::BuildCurve {
                    curve: Curve::straight(
                        [c[0] - 120.0, c[1] - 100.0 + i as f32 * 40.0],
                        [c[0] + 120.0, c[1] - 100.0 + i as f32 * 40.0],
                    ),
                    kind: RoadKind::Narrow,
                })));
                let _ = w.apply(Command::Clearing(Box::new(Command::BuildCurve {
                    curve: Curve::straight([x + 20.0, c[1] - 60.0], [x + 20.0, c[1] + 60.0]),
                    kind: RoadKind::Street,
                })));
                f.step(&w, &format!("grid {i} across"));
            }
            // Streets taken out one by one.
            let ids: Vec<_> = w.roads.segments.keys().step_by(7).take(12).collect();
            for (k, s) in ids.into_iter().enumerate() {
                if let Some(len) = w.roads.segments.get(s).map(|x| x.length)
                    && w.apply(Command::RemoveRoad {
                        segment: s,
                        from_m: 0.0,
                        to_m: len,
                    })
                    .is_ok()
                {
                    f.step(&w, &format!("removed {k}"));
                }
            }
        }
    }
}

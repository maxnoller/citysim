//! Drawing many small things as one mesh per chunk beyond the camera's near
//! band (`docs/graphics.md`, "Merged far meshes"; the first half of the
//! drawing plan in `docs/scale.md`).
//!
//! Bevy's per-frame cost on the main thread follows the number of entities
//! with a mesh: visibility, the visibility ranges, extraction and batching
//! walk every one of them each frame. Buildings and parked cars are many
//! thousands, so near the camera each is an entity with a shared mesh (they
//! batch, and their levels of detail cross-fade one by one), and beyond the
//! distance where every one of them shows its distant model anyway, a chunk
//! of them is one entity holding their distant models merged ([`append`]).
//! A chunk switches between the two in one frame and looks the same either
//! way: the merged mesh holds exactly the models the entities showed.
//!
//! What an entity carried per instance is baked into the merged vertices:
//! the share of lit windows hashed from each model's origin goes into the
//! window vertices' alpha ([`window_hash`]), and a building without power
//! has its glowing parts' tags moved up by [`DARK_KIND`] (both read in
//! `city.wesl`).

use bevy::math::Affine3A;
use bevy::prelude::*;

use super::mesh_util::{Glow, MeshBuilder};

/// Added to the glow tag (`uv.x`) of a merged model's windows, shop fronts,
/// signs, lamps and distant body when its building has no power (what
/// `buildings::TAG_DARK` does for an entity); `city.wesl` takes it off again.
pub const DARK_KIND: f32 = 64.0;

/// The share of lit windows of a model standing at `origin`: the hash
/// `city.wesl` takes of an entity's origin, for a merged model's windows
/// (it reads it from their vertex alpha). Kept below 0.999, which the
/// shader takes as "not set".
pub fn window_hash(origin: Vec3) -> f32 {
    let p = (Vec2::new(origin.x, origin.z) * 0.37).floor() + Vec2::new(3.1, 7.7);
    // (`fract` as in WGSL: x - floor(x).)
    let fract = |v: f32| v - v.floor();
    let q = p * Vec2::new(123.34, 456.21);
    let mut q = Vec2::new(fract(q.x), fract(q.y));
    q += q.dot(q + 45.32);
    fract(q.x * q.y).min(0.998)
}

/// Tags of what a building without power keeps dark.
fn darkens(kind: f32) -> bool {
    [Glow::Window, Glow::Lamp, Glow::Sign, Glow::Shop, Glow::Body]
        .iter()
        .any(|g| (kind - *g as u32 as f32).abs() < 0.5)
}

/// Append `model` placed by `xf` (into the merged mesh's own frame) to
/// `out`. `origin` is where the model's entity would stand (for its windows'
/// lit share); `dark` keeps its lights off.
pub fn append(out: &mut MeshBuilder, model: &MeshBuilder, xf: Affine3A, origin: Vec3, dark: bool) {
    let base = out.pos.len() as u32;
    let normal = Mat3::from(xf.matrix3).inverse().transpose();
    let hb = window_hash(origin);
    let window = Glow::Window as u32 as f32;
    out.pos.reserve(model.pos.len());
    out.nrm.reserve(model.pos.len());
    out.col.reserve(model.pos.len());
    out.uv.reserve(model.pos.len());
    for (((p, n), c), uv) in model.pos.iter().zip(&model.nrm).zip(&model.col).zip(&model.uv) {
        out.pos.push(xf.transform_point3(Vec3::from(*p)).to_array());
        out.nrm.push((normal * Vec3::from(*n)).normalize_or(Vec3::Y).to_array());
        let mut c = *c;
        let mut uv = *uv;
        if (uv[0] - window).abs() < 0.5 {
            c[3] = hb;
        }
        if dark && darkens(uv[0]) {
            uv[0] += DARK_KIND;
        }
        out.col.push(c);
        out.uv.push(uv);
    }
    out.idx.extend(model.idx.iter().map(|i| i + base));
}

/// What a model is drawn as (dev aid `CITYSIM_GFX_SHOW_BANDS=1` tints each:
/// `scene::WorldMaterials::shown`).
#[derive(Clone, Copy, Debug)]
pub enum Shown {
    Near,
    Mid,
    Far,
    Merged,
    MergedDistant,
    ParkedCar,
    ParkedMerged,
}

impl Shown {
    pub const ALL: [Shown; 7] = [
        Shown::Near,
        Shown::Mid,
        Shown::Far,
        Shown::Merged,
        Shown::MergedDistant,
        Shown::ParkedCar,
        Shown::ParkedMerged,
    ];

    /// The tint of the dev aid.
    pub fn tint(self) -> Color {
        match self {
            Shown::Near => Color::srgb(0.45, 1.0, 0.45),
            Shown::Mid => Color::srgb(1.0, 0.95, 0.35),
            Shown::Far => Color::srgb(0.45, 0.75, 1.0),
            Shown::Merged => Color::srgb(1.0, 0.45, 1.0),
            Shown::MergedDistant => Color::srgb(1.0, 0.35, 0.3),
            Shown::ParkedCar => Color::srgb(0.35, 1.0, 1.0),
            Shown::ParkedMerged => Color::srgb(1.0, 0.6, 0.2),
        }
    }
}

/// `model` without its windows' glass (every triangle with a `Glow::Window`
/// vertex), for the most distant merged meshes: there a window is a pixel
/// or less, the wall is behind it, and at night the distant body's glow
/// (`Glow::Body`) carries the lit windows' light. `docs/scale.md`: beyond
/// a kilometre or so, no windows.
pub fn without_windows(model: &MeshBuilder) -> MeshBuilder {
    let window = Glow::Window as u32 as f32;
    let is_window = |i: u32| (model.uv[i as usize][0] - window).abs() < 0.5;
    let mut out = MeshBuilder {
        lod: model.lod,
        ..default()
    };
    let mut map: Vec<Option<u32>> = vec![None; model.pos.len()];
    for t in model.idx.as_chunks::<3>().0 {
        if t.iter().any(|&i| is_window(i)) {
            continue;
        }
        for &i in t {
            let j = *map[i as usize].get_or_insert_with(|| {
                let k = out.pos.len() as u32;
                out.pos.push(model.pos[i as usize]);
                out.nrm.push(model.nrm[i as usize]);
                out.col.push(model.col[i as usize]);
                out.uv.push(model.uv[i as usize]);
                k
            });
            out.idx.push(j);
        }
    }
    out
}

/// Distance from `eye` to the nearest point of the ground square of chunk
/// `c` (`size` metres).
pub fn chunk_distance(eye: Vec3, c: IVec2, size: f32) -> f32 {
    let lo = c.as_vec2() * size;
    let hi = lo + Vec2::splat(size);
    let p = Vec2::new(eye.x, eye.z).clamp(lo, hi);
    Vec3::new(p.x, 0.0, p.y).distance(eye)
}

/// The centre of chunk `c` on the ground.
pub fn chunk_centre(c: IVec2, size: f32) -> Vec3 {
    let m = (c.as_vec2() + 0.5) * size;
    Vec3::new(m.x, 0.0, m.y)
}

/// Where a chunk is drawn as entities: its nearest point within `enter` of
/// the camera, and until it is beyond `leave` again.
#[derive(Clone, Copy, Debug)]
pub struct Band {
    pub size: f32,
    pub enter: f32,
    pub leave: f32,
}

impl Band {
    /// Should chunk `c` be drawn as entities (it is now if `now`)? Without a
    /// camera (tests, a scene not ready) everything is.
    pub fn entities(&self, eye: Option<Vec3>, c: IVec2, now: bool) -> bool {
        let Some(eye) = eye else { return true };
        chunk_distance(eye, c, self.size) < if now { self.leave } else { self.enter }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_models_land_where_their_entities_stood() {
        let mut m = MeshBuilder::new();
        m.quad_up(
            [
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(0.0, 1.0, 1.0),
            ],
            [1.0; 4],
        );
        let tf = Transform::from_xyz(10.0, 0.0, 5.0)
            .with_rotation(Quat::from_rotation_y(0.7))
            .with_scale(Vec3::new(0.9, 1.0, 1.1));
        let mut out = MeshBuilder::new();
        append(&mut out, &m, tf.compute_affine(), tf.translation, false);
        for (a, b) in m.pos.iter().zip(&out.pos) {
            let want = tf.transform_point(Vec3::from(*a));
            assert!(want.distance(Vec3::from(*b)) < 1e-5);
        }
        for n in &out.nrm {
            assert!(Vec3::from(*n).distance(Vec3::Y) < 1e-5);
        }
    }

    #[test]
    fn a_dark_building_keeps_its_glow_tags_apart_and_windows_carry_their_hash() {
        let mut m = MeshBuilder::new();
        m.glow(Glow::Window, 0.3, |m| {
            m.quad_up([Vec3::ZERO, Vec3::X, Vec3::ONE, Vec3::Z], [1.0; 4]);
        });
        m.glow(Glow::Paint, 0.0, |m| {
            m.quad_up([Vec3::ZERO, Vec3::X, Vec3::ONE, Vec3::Z], [1.0; 4]);
        });
        let mut out = MeshBuilder::new();
        let o = Vec3::new(123.0, 0.0, 456.0);
        append(&mut out, &m, Affine3A::IDENTITY, o, true);
        assert!((out.uv[0][0] - (Glow::Window as u32 as f32 + DARK_KIND)).abs() < 1e-6);
        assert!((out.col[0][3] - window_hash(o)).abs() < 1e-6);
        let last = out.uv.len() - 1;
        assert!((out.uv[last][0] - Glow::Paint as u32 as f32).abs() < 1e-6);
        assert!((out.col[last][3] - 1.0).abs() < 1e-6);
        assert!((0.0..0.999).contains(&window_hash(o)));
    }

    #[test]
    fn the_most_distant_models_lose_their_windows_and_nothing_else() {
        let mut m = MeshBuilder::new();
        m.quad_up([Vec3::ZERO, Vec3::X, Vec3::new(1.0, 0.0, 1.0), Vec3::Z], [1.0; 4]);
        m.glow(Glow::Window, 0.3, |m| {
            m.quad_up(
                [Vec3::Y, Vec3::new(1.0, 1.0, 0.0), Vec3::ONE, Vec3::new(0.0, 1.0, 1.0)],
                [1.0; 4],
            );
        });
        let d = without_windows(&m);
        assert_eq!(d.triangle_count(), m.triangle_count() / 2);
        assert!(d.pos.iter().all(|p| p[1] == 0.0));
        assert!(d.idx.iter().all(|&i| (i as usize) < d.pos.len()));
    }

    #[test]
    fn a_chunk_stays_drawn_as_entities_until_it_is_beyond_the_band() {
        let band = Band {
            size: 64.0,
            enter: 500.0,
            leave: 560.0,
        };
        let eye = Some(Vec3::new(0.0, 100.0, 0.0));
        let c = IVec2::new(8, 0); // 512 m away along x, 100 m up: ~522 m
        assert!(!band.entities(eye, c, false));
        assert!(band.entities(eye, c, true));
        assert!(band.entities(None, c, false));
    }
}

//! The simulation's fields drawn: the air, noise and land value maps
//! (`OverlayMode::Air`, `Noise`, `LandValue`), haze over polluted districts
//! and spoilt ground under the works.
//!
//! Each is a textured layer whose texture holds one pixel per field cell
//! (`citysim_sim::fields::FIELD_M`, 16 m), filtered smoothly: a map is one
//! quad over the map coloured by the scale in `shared::field_scale` (the
//! legend's); the haze is one layer at roof height whose opacity follows the
//! live air (so it drifts with the wind), the spoilt ground a dull brown wash
//! where the ground is polluted. Those two are blended over everything under
//! them, so they cover only the tiles (`TILE` cells square) where there is
//! something to show, and nothing (hidden) where the air and ground are
//! clean. Textures are rewritten a band of rows a frame
//! ([`ROWS_PER_FRAME`]), a whole texture every second or four: the cost per
//! frame is fixed, whatever the size of the city, and re-meshing is a few
//! quads when a pass finds other tiles to show.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use citysim_sim::fields::{FIELD_M, Fields, Layer};

use crate::shared::{GameSet, GraphicsQuality, OverlayMode, SimWorld, field_color, field_scale};

/// Rows of a texture rewritten per frame.
const ROWS_PER_FRAME: usize = 32;
/// Heights of the map, the haze layers and the spoilt ground (m).
const MAP_Y: f32 = 0.26;
/// (One layer at the middle height of the three it replaced, as thick as
/// the three together: a third of the blended pixels.)
const HAZE_Y: [f32; 1] = [31.0];
const STAIN_Y: f32 = 0.055;
/// The haze's colour, and how thick it gets (per layer) in bad air.
const HAZE_RGB: [f32; 3] = [0.66, 0.61, 0.53];
const HAZE_MAX_ALPHA: f32 = 0.14;
/// Air (index points) where haze starts and where it is thickest.
const HAZE_AIR: [f32; 2] = [10.0, 55.0];
const STAIN_RGB: [f32; 3] = [0.40, 0.35, 0.26];
const STAIN_MAX_ALPHA: f32 = 0.55;

/// One texture kept in step with the fields, a band of rows at a time.
struct Painted {
    image: Handle<Image>,
    /// Next row to paint.
    row: usize,
    /// Seconds since the last full pass began.
    since: f32,
    /// Tiles (`TILE` pixels square) with anything to show, found in the
    /// pass under way, and those of the last full pass (what is drawn).
    seen: Vec<bool>,
    shown: Vec<bool>,
}

impl Painted {
    fn new(image: Handle<Image>, n: usize) -> Self {
        let t = tiles(n);
        Painted {
            image,
            row: 0,
            since: 0.0,
            seen: vec![false; t * t],
            shown: vec![false; t * t],
        }
    }
}

/// Pixels (field cells) per side of a tile of the haze and spoilt ground:
/// they are drawn only over tiles with something to show (and those next to
/// them, for the smooth filtering), not as quads over the whole map.
const TILE: usize = 16;

/// Dev aid (`CITYSIM_GFX_SHOW_BLEND=tiles|full`): the haze and spoilt
/// ground in flat magenta, to see what the transparent pass covers; `full`
/// draws them as before they were tiled (three haze layers and the ground,
/// each over the whole map, always shown).
fn show_blend() -> Option<&'static str> {
    static V: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *V.get_or_init(|| match std::env::var("CITYSIM_GFX_SHOW_BLEND").as_deref() {
        Ok("tiles") => Some("tiles"),
        Ok("full") => Some("full"),
        _ => None,
    })
}

/// A tile is drawn when a pixel of it is at least this opaque (of 255): the
/// faintest wash (under 1.6 %) cannot be seen, and drew whole tiles over a
/// town with a little traffic.
const SHOW_ALPHA: u8 = 4;

fn tiles(n: usize) -> usize {
    n.div_ceil(TILE)
}

/// Quads at height `y` over the shown tiles (each grown by a pixel on every
/// side, so the filtered edge fades out inside it), UVs over the whole
/// texture: a mesh with nothing in it when nothing is shown.
fn tile_mesh(n: usize, shown: &[bool], y: f32) -> Mesh {
    let t = tiles(n);
    let (mut p, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for ty in 0..t {
        for tx in 0..t {
            if !shown[ty * t + tx] {
                continue;
            }
            let x0 = (tx * TILE) as f32;
            let y0 = (ty * TILE) as f32;
            let x1 = ((tx + 1) * TILE).min(n) as f32;
            let y1 = ((ty + 1) * TILE).min(n) as f32;
            let i = p.len() as u32;
            for (x, z) in [(x0, y0), (x0, y1), (x1, y1), (x1, y0)] {
                p.push([x * FIELD_M, y, z * FIELD_M]);
                uv.push([x / n as f32, z / n as f32]);
            }
            idx.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        }
    }
    let k = p.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; k])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// The tiles to draw: those seen with something in them, and their
/// neighbours (the filtered edge of a tile's pixels reaches into them).
fn grow(seen: &[bool], t: usize) -> Vec<bool> {
    let mut out = vec![false; t * t];
    for y in 0..t {
        for x in 0..t {
            if !seen[y * t + x] {
                continue;
            }
            for yy in y.saturating_sub(1)..=(y + 1).min(t - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(t - 1) {
                    out[yy * t + xx] = true;
                }
            }
        }
    }
    out
}

#[derive(Resource)]
struct FieldTextures {
    n: usize,
    map: Painted,
    haze: Painted,
    stain: Painted,
}

#[derive(Component)]
pub(super) struct FieldMap;

#[derive(Component)]
pub(super) struct Haze;

#[derive(Component)]
pub(super) struct Stain;

pub struct FieldsPlugin;

impl Plugin for FieldsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, paint.in_set(GameSet::Render));
    }
}

/// A flat quad over the map at `y`, its texture covering the field grid
/// (`u` along sim x, `v` along sim y).
fn quad(size: f32, y: f32) -> Mesh {
    let p = [[0.0, y, 0.0], [0.0, y, size], [size, y, size], [size, y, 0.0]];
    let uv = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p.to_vec())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; 4])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv.to_vec())
        .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

fn image(n: usize) -> Image {
    let mut im = Image::new_fill(
        Extent3d {
            width: n as u32,
            height: n as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    im.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    im
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    // (One pixel per field cell: as many as the map has 16 m.)
    let n = (citysim_sim::MAP_SIZE_M / FIELD_M).ceil() as usize;
    let size = n as f32 * FIELD_M;
    let painted = |images: &mut Assets<Image>| Painted::new(images.add(image(n)), n);
    let tex = FieldTextures {
        n,
        map: painted(&mut images),
        haze: painted(&mut images),
        stain: painted(&mut images),
    };
    let map_mat = materials.add(StandardMaterial {
        base_color_texture: Some(tex.map.image.clone()),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    commands.spawn((
        Name::new("Field map"),
        FieldMap,
        Mesh3d(meshes.add(quad(size, MAP_Y))),
        MeshMaterial3d(map_mat),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
        NotShadowReceiver,
    ));
    let haze_mat = materials.add(StandardMaterial {
        base_color_texture: Some(tex.haze.image.clone()),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let shown = |materials: &mut Assets<StandardMaterial>, m: Handle<StandardMaterial>| match show_blend() {
        Some(_) => materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 0.0, 0.8, 0.22),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            double_sided: true,
            cull_mode: None,
            ..default()
        }),
        None => m,
    };
    let haze_mat = shown(&mut materials, haze_mat);
    let heights: &[f32] = if show_blend() == Some("full") {
        &[21.0, 31.0, 44.0]
    } else {
        &HAZE_Y
    };
    for (k, &y) in heights.iter().enumerate() {
        commands.spawn((
            Name::new(format!("Haze {k}")),
            Haze,
            Mesh3d(meshes.add(quad(size, y))),
            MeshMaterial3d(haze_mat.clone()),
            Transform::default(),
            Visibility::Hidden,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
    let stain_mat = materials.add(StandardMaterial {
        base_color_texture: Some(tex.stain.image.clone()),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        depth_bias: 2.0,
        ..default()
    });
    let stain_mat = shown(&mut materials, stain_mat);
    commands.spawn((
        Name::new("Spoilt ground"),
        Stain,
        Mesh3d(meshes.add(quad(size, STAIN_Y))),
        MeshMaterial3d(stain_mat),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    commands.insert_resource(tex);
}

/// sRGB 0..1 to bytes.
fn px(rgb: [f32; 3], a: f32) -> [u8; 4] {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [b(rgb[0]), b(rgb[1]), b(rgb[2]), b(a)]
}

/// The map's pixel for a cell.
fn map_px(f: &Fields, mode: OverlayMode, x: i32, y: i32) -> [u8; 4] {
    let (Some(layer), Some(scale)) = (mode.field(), field_scale(mode)) else {
        return [0; 4];
    };
    if !f.has(x, y) {
        return [0; 4];
    }
    let v = f.get(layer, x, y);
    let alpha = match mode {
        // Land value where there is town (work within reach), fading out.
        OverlayMode::LandValue => ((f.get(Layer::Work, x, y) - 0.45) * 5.0).clamp(0.0, 1.0) * 0.78,
        _ => ((v - scale.clear_below) / (scale.stops[0].0 - scale.clear_below)).clamp(0.0, 1.0) * 0.74,
    };
    px(field_color(scale, v), alpha)
}

fn haze_px(f: &Fields, x: i32, y: i32) -> [u8; 4] {
    let a = ((f.get(Layer::Air, x, y) - HAZE_AIR[0]) / (HAZE_AIR[1] - HAZE_AIR[0])).clamp(0.0, 1.0);
    // Three layers of `HAZE_MAX_ALPHA` each, seen through together.
    px(HAZE_RGB, 1.0 - (1.0 - a * HAZE_MAX_ALPHA).powi(3))
}

fn stain_px(f: &Fields, x: i32, y: i32) -> [u8; 4] {
    use citysim_sim::balance as b;
    let g = ((f.get(Layer::Ground, x, y) - b::GROUND_OK) / (b::GROUND_BAD - b::GROUND_OK)).clamp(0.0, 1.0);
    px(STAIN_RGB, g * STAIN_MAX_ALPHA)
}

/// Paint the next band of rows of `p` with `pixel`, starting a new pass
/// every `every` seconds. True when a pass ended with other tiles to show.
fn band(
    images: &mut Assets<Image>,
    p: &mut Painted,
    n: usize,
    dt: f32,
    every: f32,
    pixel: impl Fn(i32, i32) -> [u8; 4],
) -> bool {
    p.since += dt;
    if p.row >= n {
        if p.since < every {
            return false;
        }
        p.row = 0;
        p.since = 0.0;
        p.seen.iter_mut().for_each(|s| *s = false);
    }
    let Some(mut im) = images.get_mut(&p.image) else {
        return false;
    };
    let Some(data) = im.data.as_mut() else { return false };
    let t = tiles(n);
    let end = (p.row + ROWS_PER_FRAME).min(n);
    for y in p.row..end {
        for x in 0..n {
            let i = (y * n + x) * 4;
            let px = pixel(x as i32, y as i32);
            if px[3] >= SHOW_ALPHA {
                p.seen[(y / TILE) * t + x / TILE] = true;
            }
            data[i..i + 4].copy_from_slice(&px);
        }
    }
    p.row = end;
    if p.row < n {
        return false;
    }
    let shown = grow(&p.seen, t);
    let changed = shown != p.shown;
    p.shown = shown;
    changed
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn paint(
    time: Res<Time<Real>>,
    mode: Res<OverlayMode>,
    quality: Res<GraphicsQuality>,
    sim: Res<SimWorld>,
    mut tex: ResMut<FieldTextures>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut map: Query<&mut Visibility, (With<FieldMap>, Without<Haze>)>,
    mut haze: Query<(&mut Visibility, &Mesh3d), (With<Haze>, Without<FieldMap>)>,
    mut stain: Query<(&mut Visibility, &Mesh3d), (With<Stain>, Without<Haze>, Without<FieldMap>)>,
    mut last_mode: Local<Option<OverlayMode>>,
) {
    let _t = crate::gfx::dev::systimes::time("fields::paint");
    let dt = time.delta_secs();
    let f = &sim.world.fields;
    let tex = &mut *tex;
    let n = tex.n;
    let on = mode.field().is_some();
    for mut v in &mut map {
        v.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
    }
    // Haze is off on Low quality, while a map is shown and where the air is
    // clean.
    let hazy = *quality != GraphicsQuality::Low && *mode == OverlayMode::None;
    let full = show_blend() == Some("full");
    let shown = hazy && (full || tex.haze.shown.contains(&true));
    for (mut v, _) in &mut haze {
        v.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    if on {
        if *last_mode != Some(*mode) {
            // A new map: paint it all over again at once.
            tex.map.row = 0;
            tex.map.since = 0.0;
        }
        let m = *mode;
        band(&mut images, &mut tex.map, n, dt, 1.0, |x, y| map_px(f, m, x, y));
    }
    *last_mode = Some(*mode);
    // The layers' meshes cover the tiles with something to show (re-meshed
    // when that changes: a few quads).
    if hazy && band(&mut images, &mut tex.haze, n, dt, 1.0, |x, y| haze_px(f, x, y)) && !full {
        for ((_, m), y) in haze.iter().zip(HAZE_Y) {
            if tex.haze.shown.contains(&true)
                && let Some(mut mesh) = meshes.get_mut(&m.0)
            {
                *mesh = tile_mesh(n, &tex.haze.shown, y);
            }
        }
    }
    if band(&mut images, &mut tex.stain, n, dt, 4.0, |x, y| stain_px(f, x, y))
        && !full
        && tex.stain.shown.contains(&true)
        && let Ok((_, m)) = stain.single()
        && let Some(mut mesh) = meshes.get_mut(&m.0)
    {
        *mesh = tile_mesh(n, &tex.stain.shown, STAIN_Y);
    }
    // (An empty layer is hidden, not given a mesh without vertices.)
    let any = full || tex.stain.shown.contains(&true);
    if let Ok((mut v, _)) = stain.single_mut() {
        v.set_if_neq(if any { Visibility::Inherited } else { Visibility::Hidden });
    }
}

//! The simulation's fields drawn: the air, noise and land value maps
//! (`OverlayMode::Air`, `Noise`, `LandValue`), haze over polluted districts
//! and spoilt ground under the works.
//!
//! Each is one textured quad over the map whose texture holds one pixel per
//! field cell (`citysim_sim::fields::FIELD_M`, 16 m), filtered smoothly: a
//! map is coloured by the scale in `shared::field_scale` (the legend's), the
//! haze is three thin layers at roof height and above whose opacity follows
//! the live air (so it drifts with the wind), the spoilt ground a dull brown
//! wash where the ground is polluted. Textures are rewritten a band of rows
//! a frame ([`ROWS_PER_FRAME`]), a whole texture every second or two: the
//! cost per frame is fixed, whatever the size of the city, and nothing is
//! re-meshed.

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
const HAZE_Y: [f32; 3] = [21.0, 31.0, 44.0];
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
}

#[derive(Resource)]
struct FieldTextures {
    n: usize,
    map: Painted,
    haze: Painted,
    stain: Painted,
}

#[derive(Component)]
struct FieldMap;

#[derive(Component)]
struct Haze;

#[derive(Component)]
struct Stain;

/// The height of one of the quads over the map (made again for a map of
/// another size).
#[derive(Component)]
struct FieldQuad(f32);

pub struct FieldsPlugin;

impl Plugin for FieldsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(Update, (follow_map, paint).chain().in_set(GameSet::Render));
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
    // (One pixel per field cell: as many as the map has 16 m; the standard
    // map until a world of another size arrives, `follow_map`.)
    let n = pixels(citysim_sim::MapSize::STANDARD.size_m());
    let size = n as f32 * FIELD_M;
    let painted = |images: &mut Assets<Image>| Painted {
        image: images.add(image(n)),
        row: 0,
        since: 0.0,
    };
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
        FieldQuad(MAP_Y),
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
    for (k, y) in HAZE_Y.into_iter().enumerate() {
        commands.spawn((
            Name::new(format!("Haze {k}")),
            Haze,
            FieldQuad(y),
            Mesh3d(meshes.add(quad(size, y))),
            MeshMaterial3d(haze_mat.clone()),
            Transform::default(),
            Visibility::Inherited,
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
    commands.spawn((
        Name::new("Spoilt ground"),
        Stain,
        FieldQuad(STAIN_Y),
        Mesh3d(meshes.add(quad(size, STAIN_Y))),
        MeshMaterial3d(stain_mat),
        Transform::default(),
        Visibility::Inherited,
        NotShadowCaster,
    ));
    commands.insert_resource(tex);
}

/// Pixels a side of the field textures for a map `map_m` metres a side.
fn pixels(map_m: f32) -> usize {
    (map_m / FIELD_M).ceil() as usize
}

/// A world on a map of another size: textures of its size (under the same
/// handles, so the materials follow) painted again from the first row, and
/// the quads made again over it.
fn follow_map(
    sim: Res<SimWorld>,
    mut tex: ResMut<FieldTextures>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut quads: Query<(&FieldQuad, &mut Mesh3d)>,
) {
    let n = pixels(sim.world.map.size_m());
    if n == tex.n {
        return;
    }
    let tex = &mut *tex;
    tex.n = n;
    for p in [&mut tex.map, &mut tex.haze, &mut tex.stain] {
        let _ = images.insert(p.image.id(), image(n));
        p.row = 0;
        p.since = 0.0;
    }
    for (q, mut m) in &mut quads {
        m.0 = meshes.add(quad(n as f32 * FIELD_M, q.0));
    }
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
    px(HAZE_RGB, a * HAZE_MAX_ALPHA)
}

fn stain_px(f: &Fields, x: i32, y: i32) -> [u8; 4] {
    use citysim_sim::balance as b;
    let g = ((f.get(Layer::Ground, x, y) - b::GROUND_OK) / (b::GROUND_BAD - b::GROUND_OK)).clamp(0.0, 1.0);
    px(STAIN_RGB, g * STAIN_MAX_ALPHA)
}

/// Paint the next band of rows of `p` with `pixel`, starting a new pass
/// every `every` seconds.
fn band(
    images: &mut Assets<Image>,
    p: &mut Painted,
    n: usize,
    dt: f32,
    every: f32,
    pixel: impl Fn(i32, i32) -> [u8; 4],
) {
    p.since += dt;
    if p.row >= n {
        if p.since < every {
            return;
        }
        p.row = 0;
        p.since = 0.0;
    }
    let Some(mut im) = images.get_mut(&p.image) else { return };
    let Some(data) = im.data.as_mut() else { return };
    let end = (p.row + ROWS_PER_FRAME).min(n);
    for y in p.row..end {
        for x in 0..n {
            let i = (y * n + x) * 4;
            data[i..i + 4].copy_from_slice(&pixel(x as i32, y as i32));
        }
    }
    p.row = end;
}

#[allow(clippy::too_many_arguments)]
fn paint(
    time: Res<Time<Real>>,
    mode: Res<OverlayMode>,
    quality: Res<GraphicsQuality>,
    sim: Res<SimWorld>,
    mut tex: ResMut<FieldTextures>,
    mut images: ResMut<Assets<Image>>,
    mut map: Query<&mut Visibility, (With<FieldMap>, Without<Haze>)>,
    mut haze: Query<&mut Visibility, (With<Haze>, Without<FieldMap>)>,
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
    // Haze is off on Low quality and while a map is shown.
    let hazy = *quality != GraphicsQuality::Low && *mode == OverlayMode::None;
    for mut v in &mut haze {
        v.set_if_neq(if hazy {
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
    if hazy {
        band(&mut images, &mut tex.haze, n, dt, 1.0, |x, y| haze_px(f, x, y));
    }
    band(&mut images, &mut tex.stain, n, dt, 4.0, |x, y| stain_px(f, x, y));
}

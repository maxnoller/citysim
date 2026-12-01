//! The shared materials: `CityMaterial` (StandardMaterial + night glow and
//! cloud shadows, `assets/gfx/shaders/city.wesl`) for everything
//! vertex-coloured, and `SkyMaterial` for the sky dome (`sky.wesl`). Their
//! inputs are driven by `daynight`.
//!
//! The city material's time-of-day inputs live in a shared storage buffer
//! (`DayParams`), not in the material: changing a material asset makes Bevy
//! re-extract and re-specialise every mesh that uses it (thousands), while
//! rewriting the buffer's contents costs nothing. Brake lights are a
//! per-instance `MeshTag` (bit 0) for the same reason.

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

pub type CityMaterial = ExtendedMaterial<StandardMaterial, CityExt>;
pub type SkyMaterial = ExtendedMaterial<StandardMaterial, SkyExt>;

/// Night-time and weather inputs of the city shader (`CityParams` in
/// `city.wesl`), stored in the shared `WorldMaterials::day` buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayParams {
    /// 0 by day .. 1 at night (lamps, headlights, window glow strength).
    pub night: f32,
    /// Share of windows lit now.
    pub windows: f32,
    /// Cloud shadow strength, 0 = off.
    pub clouds: f32,
    /// Cloud drift (m/s, x and z), cloud size (m).
    pub wind: Vec3,
    /// Edge of the playable map, metres (the farmland starts beyond it).
    pub map_m: f32,
}

impl Default for DayParams {
    fn default() -> Self {
        DayParams {
            night: 0.0,
            windows: 0.0,
            clouds: 0.0,
            wind: Vec3::new(7.0, 3.0, 420.0),
            map_m: citysim_sim::MapSize::STANDARD.size_m(),
        }
    }
}

impl DayParams {
    /// The buffer contents: two vec4s, then the people's colours
    /// (`PERSON_COLOURS_AT`, read by `city.wesl`), then the brown-out grid
    /// (`BROWNOUT_AT`), all lit.
    pub fn to_buffer(self) -> Vec<[f32; 4]> {
        self.to_buffer_with(&BrownoutGrid::default())
    }

    /// The buffer contents with the brown-out grid `dark`.
    pub fn to_buffer_with(self, dark: &BrownoutGrid) -> Vec<[f32; 4]> {
        let mut out = vec![
            [self.night, self.windows, self.clouds, self.map_m],
            [self.wind.x, self.wind.y, self.wind.z, 0.0],
        ];
        out.extend(person_colours());
        debug_assert_eq!(out.len(), 2 + BROWNOUT_AT);
        out.extend(
            dark.0
                .chunks(4)
                .map(|c| [0, 1, 2, 3].map(|i| c.get(i).copied().unwrap_or(0.0))),
        );
        out
    }
}

/// Where the brown-out grid starts in the colours after the two parameter
/// vec4s (after the people's 40; keep in sync with `city.wesl`).
pub const BROWNOUT_AT: usize = 40;
/// The brown-out grid's cells, metres, and cells a side (over the map).
pub const BROWNOUT_CELL_M: f32 = 32.0;
pub const BROWNOUT_N: usize = (citysim_sim::MAP_SIZE_M / BROWNOUT_CELL_M) as usize;

/// Where street lamps and lit signs are dark at night for want of power
/// (`buildings::brownout_grid`): one value per `BROWNOUT_CELL_M` cell of
/// the map, row by row from the north-west (`z` rows, `x` along), 1 dark,
/// packed four to a vec4 into the day buffer at `BROWNOUT_AT`.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct BrownoutGrid(pub Vec<f32>);

impl Default for BrownoutGrid {
    fn default() -> Self {
        BrownoutGrid(vec![0.0; BROWNOUT_N * BROWNOUT_N])
    }
}

/// Where each person colour list starts in the colours after the two
/// parameter vec4s (skin, hair, top, bottom; keep in sync with
/// `city.wesl`).
pub const PERSON_COLOURS_AT: [usize; 4] = [0, 8, 16, 32];

/// The people's colour lists, laid out at `PERSON_COLOURS_AT` (40 vec4s).
fn person_colours() -> Vec<[f32; 4]> {
    use super::palette::{PERSON_BOTTOM, PERSON_HAIR, PERSON_SKIN, PERSON_TOP, lin};
    let mut out = vec![[1.0; 4]; 40];
    for (at, list) in PERSON_COLOURS_AT
        .iter()
        .zip([&PERSON_SKIN[..], &PERSON_HAIR, &PERSON_TOP, &PERSON_BOTTOM])
    {
        for (i, c) in list.iter().enumerate() {
            out[at + i] = lin(*c);
        }
    }
    out
}

/// A new buffer for the day parameters.
pub fn day_buffer(params: DayParams) -> ShaderBuffer {
    ShaderBuffer::from(params.to_buffer())
}

/// `MeshTag` bit: the vehicle's brake lights are on.
pub const TAG_BRAKE: u32 = 1;
/// `MeshTag` bit: a service vehicle's blue lights flash (`Glow::Beacon`).
pub const TAG_SIREN: u32 = 4;
/// `MeshTag` bit of a building's models: a fire damaged it (soot over the
/// walls, its windows dark; `city.wesl`). High, clear of the bits people's
/// tags use for their colours (`person_gen::person_tag`).
pub const TAG_SCORCHED: u32 = 1 << 20;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct CityExt {
    #[storage(100, read_only)]
    pub day: Handle<ShaderBuffer>,
}

impl MaterialExtension for CityExt {
    fn fragment_shader() -> ShaderRef {
        "gfx/shaders/city.wesl".into()
    }
}

/// Sky colours and the sun / moon (linear colours).
#[derive(ShaderType, Reflect, Debug, Clone, Copy, PartialEq, Default)]
pub struct SkyParams {
    pub horizon: Vec4,
    pub mid: Vec4,
    pub zenith: Vec4,
    /// Glow colour towards the sun (rgb) and strength (a).
    pub glow: Vec4,
    /// Towards the sun (xyz), disc brightness (w).
    pub sun: Vec4,
    /// Towards the moon (xyz), brightness (w).
    pub moon: Vec4,
    /// Stars brightness (x).
    pub stars: Vec4,
    /// Clouds: drift (m/s, x and z), size (m), cover (0 = clear). The same
    /// field the city shader's cloud shadows use (`DayParams::wind`).
    pub clouds: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct SkyExt {
    #[uniform(100)]
    pub params: SkyParams,
}

impl MaterialExtension for SkyExt {
    fn fragment_shader() -> ShaderRef {
        "gfx/shaders/sky.wesl".into()
    }

    fn enable_shadows() -> bool {
        false
    }

    fn enable_prepass() -> bool {
        false
    }
}

/// The lit, vertex-coloured base every city surface uses, reading the
/// shared day parameters from `day`.
pub fn city_material(base: StandardMaterial, day: Handle<ShaderBuffer>) -> CityMaterial {
    ExtendedMaterial {
        base,
        extension: CityExt { day },
    }
}

pub struct CityMaterialPlugin;

impl Plugin for CityMaterialPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BrownoutGrid>().add_plugins((
            MaterialPlugin::<CityMaterial>::default(),
            MaterialPlugin::<SkyMaterial>::default(),
        ));
    }
}

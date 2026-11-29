// Sky dome: a gradient from the horizon haze (= fog colour) to the zenith,
// a warm glow and disc towards the sun, and a moon and stars at night. All
// colours come from `gfx::daynight` as uniforms; the dome mesh only gives
// directions.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    mesh_view_bindings::{view, globals},
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
};

struct SkyParams {
    horizon: vec4<f32>,
    mid: vec4<f32>,
    zenith: vec4<f32>,
    // Glow towards the sun (rgb), its strength (a).
    glow: vec4<f32>,
    // Unit direction towards the sun (xyz), sun disc brightness (w).
    sun: vec4<f32>,
    // Unit direction towards the moon (xyz), moon brightness (w).
    moon: vec4<f32>,
    // Stars brightness (x), unused (yzw).
    stars: vec4<f32>,
    // Cloud drift (m/s: x, z), cloud size (m), cover (w).
    clouds: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> sky: SkyParams;

fn hash31(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q = q + dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q = q + dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Cloud density at ground point `xz` (the same field as the city shader's
// cloud shadows, with finer edges), 0..1.
fn cloud_density(xz: vec2<f32>) -> f32 {
    let p = (xz - sky.clouds.xy * globals.time) / sky.clouds.z;
    let n = vnoise(p) * 0.65 + vnoise(p * 2.3 + vec2<f32>(17.0, 3.0)) * 0.35;
    let detail = vnoise(p * 7.1 + vec2<f32>(3.0, 11.0)) - 0.5;
    return smoothstep(0.5, 0.74, n + 0.06 * detail);
}

fn stars(d: vec3<f32>) -> f32 {
    let cells = 260.0;
    let g = d * cells;
    let i = floor(g);
    let h = hash31(i);
    if h < 0.985 {
        return 0.0;
    }
    let c = i + vec3<f32>(hash31(i + 1.7), hash31(i + 5.3), hash31(i + 9.1)) * 0.6 + 0.2;
    let dist = length(g - c);
    let size = 0.10 + 0.12 * fract(h * 97.0);
    return smoothstep(size, 0.0, dist) * (0.4 + 0.6 * fract(h * 311.0));
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let d = normalize(in.world_position.xyz - view.world_position);
    let h = max(d.y, 0.0);
    let low = pow(clamp(h / 0.22, 0.0, 1.0), 0.55);
    let high = clamp((h - 0.22) / 0.78, 0.0, 1.0);
    var c = mix(sky.horizon.rgb, sky.mid.rgb, low);
    if h >= 0.22 {
        c = mix(sky.mid.rgb, sky.zenith.rgb, high);
    }
    // Warm glow on the horizon towards the sun, and a halo around it.
    let sd = dot(d, sky.sun.xyz);
    let toward = max(dot(normalize(vec2<f32>(d.x, d.z) + vec2<f32>(1e-5, 0.0)),
        normalize(vec2<f32>(sky.sun.x, sky.sun.z) + vec2<f32>(1e-5, 0.0))), 0.0);
    let glow = pow(toward, 4.0) * (1.0 - low * 0.85) * sky.glow.a + pow(max(sd, 0.0), 24.0) * 0.5 * sky.glow.a;
    c = mix(c, sky.glow.rgb, clamp(glow, 0.0, 1.0));
    // Sun disc with a soft corona.
    c = c + vec3<f32>(1.0, 0.92, 0.75) * smoothstep(0.9991, 0.9996, sd) * sky.sun.w;
    c = c + vec3<f32>(1.0, 0.85, 0.6) * pow(max(sd, 0.0), 900.0) * 0.6 * min(sky.sun.w, 1.0);
    // Moon: disc and soft halo.
    let md = dot(d, sky.moon.xyz);
    c = c + vec3<f32>(0.85, 0.9, 1.0) * smoothstep(0.99955, 0.99975, md) * sky.moon.w * 3.0;
    c = c + vec3<f32>(0.35, 0.45, 0.7) * pow(max(md, 0.0), 300.0) * sky.moon.w * 0.5;
    // Stars, fading towards the horizon haze.
    if sky.stars.x > 0.0 {
        c = c + vec3<f32>(0.9, 0.93, 1.0) * stars(d) * sky.stars.x * smoothstep(0.04, 0.3, d.y);
    }
    // Clouds on a layer 1.2 km up, drifting with the wind: white by day,
    // lit warm from below at dawn and dusk, dim and blue at night, melting
    // into the haze towards the horizon.
    if sky.clouds.w > 0.0 && d.y > 0.015 {
        let xz = view.world_position.xz + d.xz * (1200.0 / d.y);
        let k = cloud_density(xz) * sky.clouds.w * smoothstep(0.015, 0.16, d.y);
        let day = clamp(sky.sun.y * 4.0 + 0.4, 0.0, 1.0);
        let lit = mix(sky.zenith.rgb * 0.9 + vec3<f32>(0.03), vec3<f32>(1.0, 0.99, 0.96), day);
        let warm = sky.glow.rgb * sky.glow.a * (1.0 - smoothstep(0.0, 0.35, sky.sun.y));
        // Thicker middles are a little darker underneath.
        let under = 1.0 - 0.18 * smoothstep(0.6, 1.0, k);
        var cloud = mix(lit, lit * 0.6 + warm, 0.5 * (1.0 - day) + 0.35 * length(warm)) * under;
        cloud = mix(cloud, sky.horizon.rgb, 1.0 - smoothstep(0.02, 0.3, d.y));
        c = mix(c, cloud, k * 0.92);
    }
    pbr_input.material.base_color = vec4<f32>(c, 1.0);
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4<f32>(c, 1.0));
    return out;
}

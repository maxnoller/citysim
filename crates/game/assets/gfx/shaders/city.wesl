// The one shared material for everything vertex-coloured: StandardMaterial
// lighting plus night glow (windows, street lamps, car lights, signs, signal
// lenses) selected by the vertex `uv.x` tag (`gfx::mesh_util::Glow`), and soft
// drifting cloud shadows on the sunlight.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    mesh_functions::{get_world_from_local, get_tag},
    mesh_view_bindings::{globals, view},
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// Shared by every city material (a storage buffer, so the time of day can
// change without touching the materials; see `city_material.rs`).
struct CityParams {
    // 0 by day .. 1 at night: lamps and headlights.
    night: f32,
    // Share of windows lit right now (time of day).
    windows: f32,
    // Cloud shadow strength (0 = off).
    clouds: f32,
    // Edge of the playable map, metres (the world's size).
    map_m: f32,
    // Cloud drift speed, m/s (x, y), cloud size, m (z), unused (w).
    wind: vec4<f32>,
    // People's colours: skin from 0, hair from 8, clothes on top from 16,
    // below from 32 (`city_material::PERSON_COLOURS_AT`).
    people: array<vec4<f32>>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<storage, read> city: CityParams;

// The brown-out grid after the people's colours (`city_material::BROWNOUT_AT`, 32 m cells, 64 a side, four to a
// vec4): 1 where the street lamps and lit signs are dark for want of power.
fn brownout_at(xz: vec2<f32>) -> f32 {
    let c = vec2<i32>(floor(xz / 32.0));
    if c.x < 0 || c.y < 0 || c.x >= 64 || c.y >= 64 {
        return 0.0;
    }
    let i = u32(c.y * 64 + c.x);
    let v = city.people[40u + i / 4u];
    return v[i % 4u];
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

// 1 in the open, lower under a cloud.
fn cloud_shadow(xz: vec2<f32>) -> f32 {
    if city.clouds <= 0.0 {
        return 1.0;
    }
    let p = (xz - city.wind.xy * globals.time) / city.wind.z;
    let n = vnoise(p) * 0.65 + vnoise(p * 2.3 + vec2<f32>(17.0, 3.0)) * 0.35;
    return 1.0 - city.clouds * smoothstep(0.52, 0.72, n);
}

// Grass detail by `mode` (`mesh_util::GROUND_*`): 0 open grass (meadow
// tufts and seed heads, dry patches, wildflowers near the camera, farmland
// beyond the map), 1 a mown lawn (stripes), 2 a road verge (`a` 0 at the
// pavement .. 1 at its outer edge: longer, darker grass, a dirt line).
// `fw`: fwidth of the world position.
fn ground_color(base: vec3<f32>, wp: vec3<f32>, mode: f32, a: f32, fw: vec3<f32>) -> vec3<f32> {
    let p = wp.xz;
    let n1 = vnoise(p / 23.0);
    let n2 = vnoise(p / 6.5 + vec2<f32>(31.0, 7.0));
    var c = base * (0.96 + 0.16 * (n1 - 0.5) + 0.1 * (n2 - 0.5));
    let fine = pattern_fade(max(fw.x, fw.z) / 0.45);
    if mode > 0.5 && mode < 1.5 {
        // Mown lawn: light and dark bands from the mower, crisp and even.
        let band = step(0.5, fract(dot(p, vec2<f32>(0.6, 0.8)) / 3.4));
        let f = pattern_fade(max(fw.x, fw.z) / 1.7);
        return c * (1.0 + 0.05 * (band * 2.0 - 1.0) * f) * vec3<f32>(1.0, 1.02, 0.97);
    }
    // Clumps of uncut grass (soft), round darker tufts and pale seed heads
    // close by.
    let clump = vnoise(p / 1.7 + vec2<f32>(3.0, 17.0)) * 0.6 + vnoise(p / 0.6) * 0.4;
    c = c * (0.94 + 0.12 * clump * fine);
    let cell = floor(p / 0.5);
    let ht = hash21(cell + vec2<f32>(9.0, 2.0));
    let off = vec2<f32>(hash21(cell + 2.7), hash21(cell + 8.3)) * 0.5 + 0.25;
    let r = length(fract(p / 0.5) - off);
    let tiny = pattern_fade(max(fw.x, fw.z) / 0.12);
    c = c * (1.0 - 0.12 * step(0.72, ht) * (1.0 - smoothstep(0.12, 0.24, r)) * tiny);
    c = mix(c, vec3<f32>(0.66, 0.64, 0.42), step(ht, 0.05) * (1.0 - smoothstep(0.03, 0.06, r)) * tiny * 0.7);
    if mode > 1.5 {
        // Verge: longer, darker grass by the road, a strip of trodden dirt
        // right at the pavement edge.
        let k = 1.0 - smoothstep(0.05, 0.9, a + 0.15 * (vnoise(p / 1.3) - 0.5));
        c = c * (1.0 - 0.2 * k) * mix(vec3<f32>(1.0), vec3<f32>(0.95, 1.03, 0.88), k);
        let edge = a + 0.08 * (vnoise(p / 0.7) - 0.5);
        let dirt = 1.0 - smoothstep(0.07, 0.16, edge);
        return mix(c, vec3<f32>(0.2, 0.17, 0.12) * (0.9 + 0.2 * n2), dirt * 0.8);
    }
    // Drier, yellower patches.
    let dry = smoothstep(0.62, 0.86, vnoise(p / 57.0 + vec2<f32>(7.0, 3.0)));
    c = mix(c, c * vec3<f32>(1.12, 1.04, 0.74), dry * 0.45);
    // Farmland patchwork beyond the playable map (`map_m` square): fields in
    // regions of their own lie and size, hedgerows round them.
    let m = city.map_m;
    let out = max(max(-p.x, p.x - m), max(-p.y, p.y - m));
    let farm = smoothstep(70.0, 260.0, out);
    if farm > 0.0 {
        let rid = floor(p / 760.0);
        let rh = hash21(rid + vec2<f32>(5.0, 23.0));
        let ang = (rh - 0.5) * 1.1;
        let rot = mat2x2<f32>(cos(ang), sin(ang), -sin(ang), cos(ang));
        let size = vec2<f32>(120.0 + 110.0 * fract(rh * 7.0), 90.0 + 70.0 * fract(rh * 13.0));
        let pr = rot * p;
        let q = pr + vec2<f32>(vnoise(p / 90.0) * 24.0, vnoise(p / 90.0 + 11.0) * 24.0);
        let id = floor(q / size);
        let f = fract(q / size);
        let h = hash21(id + rid * 7.0 + vec2<f32>(17.0, 41.0));
        var crop = c * vec3<f32>(0.95, 1.0, 0.9);
        var rows = 0.06;
        if h < 0.2 {
            // Ripe wheat.
            crop = vec3<f32>(0.62, 0.48, 0.18);
        } else if h < 0.3 {
            // Rapeseed in flower.
            crop = vec3<f32>(0.78, 0.66, 0.06);
            rows = 0.03;
        } else if h < 0.45 {
            // Young barley.
            crop = vec3<f32>(0.27, 0.4, 0.11);
        } else if h < 0.57 {
            // Ploughed.
            crop = vec3<f32>(0.25, 0.17, 0.1);
            rows = 0.16;
        } else if h < 0.67 {
            // Maize.
            crop = vec3<f32>(0.2, 0.32, 0.08);
            rows = 0.12;
        } else if h < 0.75 {
            // Cut hay, pale.
            crop = vec3<f32>(0.5, 0.5, 0.24);
        }
        // Rows and furrows across the field.
        let along = select(q.x, q.y, hash21(id + 3.0) < 0.5);
        crop = crop * (1.0 - rows + 2.0 * rows * step(0.5, fract(along / 2.4)));
        crop = crop * (0.94 + 0.12 * vnoise(p / 31.0 + id));
        // Hedgerows on the field edges, a darker band on the region's.
        let edge = min(min(f.x, 1.0 - f.x) * size.x, min(f.y, 1.0 - f.y) * size.y);
        let rf = fract(p / 760.0);
        let redge = min(min(rf.x, 1.0 - rf.x), min(rf.y, 1.0 - rf.y)) * 760.0;
        crop = mix(vec3<f32>(0.08, 0.16, 0.05), crop, smoothstep(1.2, 2.6, min(edge, redge)));
        c = mix(c, crop, farm);
    }
    // Wildflowers: small clusters of specks in the meadowy parts, near the
    // camera only.
    let dist = distance(view.world_position, wp);
    if dist < 90.0 && farm < 0.5 {
        let cell = floor(p / 0.9);
        let h = hash21(cell);
        let meadow = smoothstep(0.45, 0.7, vnoise(p / 31.0 + vec2<f32>(5.0, 9.0)));
        if h > 1.0 - 0.12 * meadow {
            let o = vec2<f32>(hash21(cell + 1.3), hash21(cell + 7.1)) * 0.5 + 0.25;
            let l = length(fract(p / 0.9) - o);
            if l < 0.09 || length(fract(p / 0.9) - o - vec2<f32>(0.13, 0.05)) < 0.06 {
                let k = fract(h * 113.0);
                var fl = vec3<f32>(0.9, 0.88, 0.8);
                if k < 0.3 {
                    fl = vec3<f32>(0.85, 0.7, 0.1);
                } else if k < 0.5 {
                    fl = vec3<f32>(0.55, 0.3, 0.75);
                } else if k < 0.62 {
                    fl = vec3<f32>(0.8, 0.12, 0.1);
                }
                c = mix(c, fl, 1.0 - smoothstep(50.0, 90.0, dist));
            }
        }
    }
    return c;
}

// Bare ground by `mode` (`mesh_util::SOIL_*`): 0 soil, 1 gravel, 2 a path
// worn into grass (`base` is the grass; `a` runs -1..1 across the path).
fn soil_color(base: vec3<f32>, wp: vec3<f32>, mode: f32, a: f32, fw: vec3<f32>) -> vec3<f32> {
    let p = wp.xz;
    let fine = pattern_fade(max(fw.x, fw.z) / 0.12);
    if mode > 1.5 {
        let edge = abs(a) + 0.4 * (vnoise(p / 0.8) - 0.5) + 0.25 * (vnoise(p / 3.1) - 0.5);
        let w = 1.0 - smoothstep(0.3, 0.8, edge);
        let soil = vec3<f32>(0.22, 0.17, 0.11) * (0.88 + 0.24 * vnoise(p / 0.5));
        let grass = base * (0.9 + 0.1 * smoothstep(0.6, 1.2, edge));
        return mix(grass, soil, w);
    }
    if mode > 0.5 {
        // Gravel: stones of a hand's size, darker hollows and stains.
        let g = hash21(floor(p / 0.08)) - 0.5;
        var c = base * (1.0 + 0.24 * g * fine);
        c = c * (0.9 + 0.16 * vnoise(p / 5.0 + vec2<f32>(4.0, 1.0)));
        let stain = smoothstep(0.66, 0.86, vnoise(p / 3.3 + vec2<f32>(9.0, 9.0)));
        return c * (1.0 - 0.25 * stain);
    }
    // Soil: lumpy, clods and pebbles close by, tyre ruts.
    var c = base * (0.82 + 0.3 * vnoise(p / 2.3));
    let h = hash21(floor(p / 0.25) + vec2<f32>(1.0, 6.0));
    c = c * (1.0 - 0.18 * step(0.84, h) * fine + 0.2 * step(h, 0.04) * fine);
    return c;
}

// 0 where a pattern of period-1 coordinate `x` is finer than a pixel or
// two (no shimmer), 1 where it is drawn large.
fn pattern_fade(fw: f32) -> f32 {
    return 1.0 - smoothstep(0.18, 0.45, fw);
}

// Distance from the nearest line of a period-1 pattern at `x` (0..0.5).
fn line_dist(x: f32) -> f32 {
    return abs(fract(x + 0.5) - 0.5);
}

// Surface patterns of the detailed building models (`Glow::Roof` ..
// `Glow::Membrane`, tags 20-24): a brightness factor for the base colour.
// `fw`: fwidth of the world position (taken in uniform control flow).
fn surface_pattern(kind: u32, wp: vec3<f32>, n: vec3<f32>, fw: vec3<f32>) -> f32 {
    // Horizontal direction along the surface.
    let t2 = vec2<f32>(-n.z, n.x);
    let tl = length(t2);
    let t = select(vec2<f32>(1.0, 0.0), t2 / max(tl, 1e-4), tl > 0.05);
    let along = dot(wp.xz, t);
    let fa = dot(fw.xz, abs(t));
    if kind == 20u {
        // Roof tiles: courses up the slope with a shadow line under each,
        // staggered joints, a little colour per tile.
        let slope = max(sqrt(max(1.0 - n.y * n.y, 0.0)), 0.25);
        let s = wp.y / slope / 0.34;
        let course = floor(s);
        let j = along / 0.42 + 0.5 * course;
        let f = pattern_fade(fw.y / slope / 0.34);
        let shadow = 1.0 - 0.22 * (1.0 - smoothstep(0.0, 0.22, fract(s)));
        let joint = 1.0 - 0.1 * (1.0 - smoothstep(0.0, 0.06, line_dist(j))) * pattern_fade(fa / 0.42);
        let h = hash21(vec2<f32>(floor(j), course));
        return mix(1.0, shadow * joint * (0.95 + 0.1 * h), f);
    } else if kind == 21u {
        // Weatherboard: boards 0.24 m, a dark lap line under each.
        let y = wp.y / 0.24;
        let lap = 1.0 - 0.16 * (1.0 - smoothstep(0.0, 0.16, fract(y)));
        return mix(1.0, lap, pattern_fade(fw.y / 0.24));
    } else if kind == 22u {
        // Brick: courses 0.2 m, bricks 0.46 m, light mortar, some variety.
        let y = wp.y / 0.2;
        let course = floor(y);
        let x = along / 0.46 + 0.5 * course;
        let mortar = max(
            1.0 - smoothstep(0.0, 0.09, line_dist(y)),
            1.0 - smoothstep(0.0, 0.05, line_dist(x)),
        );
        let h = hash21(vec2<f32>(floor(x), course));
        let f = pattern_fade(max(fw.y / 0.2, fa / 0.46));
        return mix(1.0, (0.9 + 0.16 * h) * (1.0 + 0.22 * mortar), f);
    } else if kind == 23u {
        // Profiled metal sheet: ribs every 0.32 m, lit on one side.
        let x = along / 0.32;
        let r = fract(x);
        let rib = 0.94 + 0.1 * smoothstep(0.0, 0.25, r) * (1.0 - smoothstep(0.3, 0.45, r));
        return mix(1.0, rib, pattern_fade(fa / 0.32));
    } else if kind == 24u {
        // Flat roof: membrane panels with faint seams and weathering.
        let p = wp.xz / vec2<f32>(2.2, 1.6);
        let seam = 1.0 - 0.07 * (1.0 - smoothstep(0.0, 0.04, min(line_dist(p.x), line_dist(p.y))));
        let stain = 0.94 + 0.08 * vnoise(wp.xz / 3.7);
        return mix(1.0, seam * stain, pattern_fade(max(fw.x, fw.z) / 1.6));
    }
    return 1.0;
}

fn gauss(x: f32, w: f32) -> f32 {
    let k = x / w;
    return exp(-k * k);
}

// Road surfaces (`road_geom::surface`): `t` metres along the road, `a` the
// second coordinate (lane, metres from the kerb...), `ft`, `fa` their
// screen-space rates, `near` 1 where half-metre detail is drawn large.

// Asphalt: `a` is the lane coordinate counted from the kerb (lane k spans
// k..k+1; below 0 a hard shoulder; below -50 a junction box). `open`: no
// kerb, so no gutter.
fn asphalt_color(base: vec3<f32>, wp: vec3<f32>, t: f32, a: f32, open: bool, ft: f32, fa: f32, near: f32) -> vec3<f32> {
    let p = wp.xz;
    // Aggregate and laying: broad tone changes, a fine grain close by.
    let n1 = vnoise(p / 17.0);
    let n2 = vnoise(p / 3.3 + vec2<f32>(4.0, 9.0));
    let grain = hash21(floor(p / 0.12)) - 0.5;
    var c = base * (0.88 + 0.2 * n1 + 0.08 * (n2 - 0.5) + 0.08 * grain * pattern_fade(max(ft, fa * 2.7) / 0.12));
    // Older stretches a little warmer and paler, newer ones cooler.
    let age = vnoise(p / 61.0 + vec2<f32>(3.0, 3.0));
    c = c * mix(vec3<f32>(0.97, 0.98, 1.02), vec3<f32>(1.06, 1.03, 0.98), age);
    if a < -50.0 {
        // Junction box: darker and stained where cars stand and turn.
        c = c * 0.9;
        let stain = smoothstep(0.58, 0.82, vnoise(p / 2.1 + vec2<f32>(13.0, 2.0)));
        c = c * (1.0 - 0.22 * stain * near);
    } else if a < 0.0 {
        // Hard shoulder: lighter, coarser, a rumble strip by the edge line.
        c = c * (1.06 + 0.05 * grain);
        let rumble = step(-0.2, a) * step(0.5, fract(t / 0.35));
        c = c * (1.0 - 0.12 * rumble * pattern_fade(ft / 0.35));
    } else {
        let lane = floor(a);
        let fl = a - lane;
        let lanes = select(0.0, 1.0, a < 2.4);
        // Wheel tracks polished lighter; an oil line down the middle.
        let fade = pattern_fade(fa / 0.08);
        let track = gauss(fl - 0.22, 0.09) + gauss(fl - 0.78, 0.09);
        let oil = gauss(fl - 0.5, 0.08);
        c = c * (1.0 + (0.15 * track - 0.16 * oil) * lanes * fade);
        // Patches: rectangles of newer or older asphalt in some lane
        // stretches, with a dark sealed seam.
        let cell = floor(t / 11.0);
        let h = hash21(vec2<f32>(cell, lane + 31.0));
        if h > 0.72 && lanes > 0.0 {
            let s0 = cell * 11.0 + 1.0 + 5.0 * fract(h * 7.3);
            let len = 2.0 + 4.5 * fract(h * 13.1);
            let a0 = lane + 0.08 + 0.3 * fract(h * 3.7);
            let a1 = min(a0 + 0.35 + 0.4 * fract(h * 5.9), lane + 0.97);
            let inside = step(s0, t) * step(t, s0 + len) * step(a0, a) * step(a, a1);
            if inside > 0.0 {
                c = c * select(0.82, 1.14, fract(h * 17.0) > 0.5);
                let edge = min(min(t - s0, s0 + len - t), min(a - a0, a1 - a) * 2.75);
                c = c * (1.0 - 0.35 * (1.0 - smoothstep(0.03, 0.08, edge)) * near);
            }
        }
        // Cracks: thin dark lines where a slow noise crosses its middle.
        let q = vnoise(p / 1.9 + vec2<f32>(7.0, 1.0)) - 0.5;
        let crack = (1.0 - smoothstep(0.0, 0.012, abs(q))) * smoothstep(0.7, 0.88, vnoise(p / 4.5));
        c = c * (1.0 - 0.28 * crack * near);
        // The concrete gutter along the kerb, jointed every metre.
        if !open && a < 0.12 {
            var g = vec3<f32>(0.3, 0.29, 0.27) * (0.94 + 0.1 * n2);
            let joint = 1.0 - smoothstep(0.0, 0.025, line_dist(t));
            g = g * (1.0 - 0.3 * joint * pattern_fade(ft));
            c = mix(c, g, smoothstep(0.12, 0.105, a));
        }
    }
    return c;
}

// Pavement slabs: `t` along, `a` metres from the kerb edge (negative
// `-(d + 1)`: a dropped kerb's stretch, tactile paving in its first 0.6 m).
fn paving_color(base: vec3<f32>, wp: vec3<f32>, t: f32, a_in: f32, ft: f32, fa: f32) -> vec3<f32> {
    var a = a_in;
    var tactile = false;
    if a < 0.0 {
        a = -a - 1.0;
        tactile = a < 0.82;
    }
    if tactile {
        // Studded tiles in a pale buff, the studs catching the light.
        let col = vec3<f32>(0.62, 0.55, 0.42);
        let g = vec2<f32>(t, a) / 0.075;
        let d = length(fract(g) - 0.5);
        let stud = 1.0 - smoothstep(0.22, 0.32, d);
        let f = pattern_fade(max(ft, fa) / 0.075);
        return col * (0.92 + 0.14 * stud * f);
    }
    if a < 0.48 {
        // A band of small granite setts behind the kerb.
        let g = vec2<f32>(t / 0.14 + 0.5 * floor(a / 0.13), a / 0.13);
        let h = hash21(floor(g) + vec2<f32>(3.0, 1.0));
        let joint = max(1.0 - smoothstep(0.0, 0.08, line_dist(g.x)), 1.0 - smoothstep(0.0, 0.08, line_dist(g.y)));
        let f = pattern_fade(max(ft / 0.14, fa / 0.13));
        let sett = base * vec3<f32>(0.78, 0.77, 0.76) * (0.88 + 0.2 * h);
        return mix(base * 0.8, sett * (1.0 - 0.3 * joint), f);
    }
    // Square slabs of 0.5 m with dark joints, each its own shade; now and
    // then a stained or newer one.
    let g = vec2<f32>(t, a - 0.48) / 0.5;
    let id = floor(g);
    let h = hash21(id + vec2<f32>(11.0, 5.0));
    let joint = max(1.0 - smoothstep(0.0, 0.035, line_dist(g.x)), 1.0 - smoothstep(0.0, 0.035, line_dist(g.y)));
    let f = pattern_fade(max(ft, fa) / 0.5);
    var k = 0.95 + 0.09 * h;
    if h > 0.93 {
        k = k * 0.86;
    }
    let dirt = 0.95 + 0.08 * vnoise(wp.xz / 4.0);
    return base * mix(dirt, k * dirt * (1.0 - 0.22 * joint), f);
}

// Granite setts (`Glow::Setts`): `t` metres along, `a` metres across. Small
// setts laid in segmental arcs (rows bent into scallops 1.8 m wide), each
// sett its own shade of grey or buff; where `a` is negative a band of
// larger, darker setts in straight rows (a gutter or a border).
fn setts_color(base: vec3<f32>, wp: vec3<f32>, t: f32, a: f32, ft: f32, fa: f32) -> vec3<f32> {
    var g: vec2<f32>;
    var tone = 1.0;
    var size = 0.11;
    if a < 0.0 {
        size = 0.16;
        g = vec2<f32>(t / size + 0.5 * floor(-a / size), -a / size);
        tone = 0.8;
    } else {
        let u = fract(t / 1.8) * 2.0 - 1.0;
        let r = (a + 0.42 * (1.0 - u * u)) / size;
        g = vec2<f32>(t / (size * 1.1) + 0.5 * floor(r), r);
    }
    let id = floor(g);
    let h = hash21(id + vec2<f32>(7.0, 2.0));
    let h2 = hash21(id + vec2<f32>(1.0, 9.0));
    let joint = max(1.0 - smoothstep(0.0, 0.1, line_dist(g.x)), 1.0 - smoothstep(0.0, 0.1, line_dist(g.y)));
    let f = pattern_fade(max(ft, fa) / size);
    let buff = vec3<f32>(1.04, 1.0, 0.92);
    let grey = vec3<f32>(0.93, 0.95, 0.98);
    let sett = base * mix(grey, buff, h2) * (0.84 + 0.24 * h);
    let dirt = 0.94 + 0.1 * vnoise(wp.xz / 5.0);
    var c = tone * dirt * mix(base * 0.93, sett * (1.0 - 0.38 * joint), f);
    // Bands of darker granite every 6 m both ways, read from further off.
    if a >= 0.0 {
        let band = max(
            1.0 - smoothstep(0.022, 0.03, line_dist(t / 6.0)),
            1.0 - smoothstep(0.022, 0.03, line_dist(a / 6.0)),
        );
        c = mix(c, base * 0.72, band * pattern_fade(max(ft, fa) / 0.6));
    }
    return c;
}

// Kerb stones: granite, a metre long, each a little different.
fn kerb_color(base: vec3<f32>, wp: vec3<f32>, t: f32, ft: f32) -> vec3<f32> {
    let id = floor(t);
    let h = hash21(vec2<f32>(id, 3.0));
    let joint = 1.0 - smoothstep(0.0, 0.02, line_dist(t));
    let speck = hash21(floor(wp.xz / 0.05) + floor(wp.y / 0.05)) - 0.5;
    let f = pattern_fade(ft);
    return base * mix(1.0, (0.94 + 0.1 * h + 0.06 * speck * pattern_fade(ft / 0.05)) * (1.0 - 0.35 * joint), f);
}

// Road paint, worn by tyres in places.
fn paint_color(base: vec3<f32>, wp: vec3<f32>, near: f32) -> vec3<f32> {
    let wear = smoothstep(0.5, 0.85, vnoise(wp.xz / 1.4 + vec2<f32>(2.0, 8.0)));
    let chip = step(0.8, hash21(floor(wp.xz / 0.09)));
    let k = clamp(wear * 0.55 + chip * wear * 0.4, 0.0, 0.8) * near;
    return mix(base, vec3<f32>(0.05, 0.052, 0.056), k);
}

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let k = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return length(p - a - ab * k);
}

// Red cycle track: `t` metres along in the direction of travel, `a` 0..1
// across from the footway (1.1 m). Fine-grained red asphalt, a white line
// on the footway side, a white bicycle every 25 m.
fn cycle_color(base: vec3<f32>, wp: vec3<f32>, t: f32, a: f32, ft: f32, near: f32) -> vec3<f32> {
    let p = wp.xz;
    let grain = hash21(floor(p / 0.1)) - 0.5;
    var c = base * (0.9 + 0.14 * vnoise(p / 6.0) + 0.08 * grain * pattern_fade(ft / 0.1));
    let white = vec3<f32>(0.8, 0.79, 0.74);
    var ink = 1.0 - smoothstep(0.045, 0.07, a);
    let u = (fract(t / 25.0) - 0.5) * 25.0;
    if abs(u) < 0.7 {
        let q = vec2<f32>(u, (a - 0.5) * 1.1);
        let r = vec2<f32>(-0.32, -0.08);
        let f = vec2<f32>(0.32, -0.08);
        let cr = vec2<f32>(-0.03, -0.08);
        let st = vec2<f32>(-0.12, 0.16);
        let hb = vec2<f32>(0.24, 0.2);
        var d = min(abs(length(q - r) - 0.17), abs(length(q - f) - 0.17));
        d = min(d, min(seg_dist(q, r, cr), seg_dist(q, cr, st)));
        d = min(d, min(seg_dist(q, st, r), seg_dist(q, st, hb)));
        d = min(d, min(seg_dist(q, cr, hb), seg_dist(q, hb, f)));
        d = min(d, seg_dist(q, hb, hb + vec2<f32>(-0.08, 0.06)));
        ink = max(ink, 1.0 - smoothstep(0.025, 0.045, d));
    }
    c = mix(c, paint_color(white, wp, near), ink);
    return c;
}

// River water: `shore` metres from the bank. Returns the colour; `n` gets
// the wave normal. Waves run downstream (+z) with the time; sky and sun come
// from the lighting (a glossy surface) and a fresnel mix towards the sky.
fn water_color(base: vec3<f32>, wp: vec3<f32>, shore: f32, v: vec3<f32>, n: ptr<function, vec3<f32>>) -> vec3<f32> {
    let p = wp.xz;
    let t = globals.time;
    var g = vec2<f32>(0.0);
    // (direction, wavelength, amplitude, speed)
    let waves = array<vec4<f32>, 4>(
        vec4<f32>(0.2, 1.0, 7.0, 0.05),
        vec4<f32>(-0.45, 1.0, 3.1, 0.03),
        vec4<f32>(0.8, 0.6, 1.7, 0.016),
        vec4<f32>(-0.1, 1.0, 0.9, 0.008),
    );
    for (var i = 0; i < 4; i = i + 1) {
        let w = waves[i];
        let d = normalize(w.xy);
        let k = 6.2832 / w.z;
        let ph = dot(d, p) * k - t * sqrt(9.8 * k) * 0.55;
        g = g + d * (w.w * k * cos(ph));
    }
    // Fine ripples drifting downstream.
    let r = vec2<f32>(0.0, t * 0.6);
    let e = 0.15;
    let h0 = vnoise((p - r) * 2.2);
    g = g + vec2<f32>(vnoise((p - r + vec2<f32>(e, 0.0)) * 2.2) - h0, vnoise((p - r + vec2<f32>(0.0, e)) * 2.2) - h0) / e * 0.05;
    *n = normalize(vec3<f32>(-g.x, 1.0, -g.y));
    let depth = smoothstep(0.0, 9.0, shore);
    var c = mix(base * vec3<f32>(1.35, 1.4, 1.15) + vec3<f32>(0.02, 0.022, 0.01), base, depth);
    // The sky in the water, stronger at grazing angles.
    let fres = pow(1.0 - clamp(dot(*n, v), 0.0, 1.0), 4.0);
    let sky = mix(vec3<f32>(0.42, 0.58, 0.78), vec3<f32>(0.02, 0.035, 0.07), city.night);
    c = mix(c, sky, 0.15 + 0.6 * fres);
    // Foam and a pale wet band along the shore.
    let f = 1.0 - smoothstep(0.0, 1.4, shore + 0.9 * (vnoise(p * 1.3 + vec2<f32>(0.0, t * 0.4)) - 0.5));
    c = mix(c, vec3<f32>(0.75, 0.78, 0.76) * (1.0 - 0.85 * city.night), f * 0.55);
    return c;
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let wp = in.world_position.xyz;
    let fw = fwidth(wp);
    // A surface's second coordinate lives in the vertex alpha
    // (`MeshBuilder::tri_surf`); every city surface is opaque.
    var ca = 1.0;
@if(VERTEX_COLORS) {
    ca = in.color.a;
}
    pbr_input.material.base_color.a = 1.0;
    var cu = 0.0;
@if(VERTEX_UVS_A) {
    cu = in.uv.y;
}
    let fcu = fwidth(cu);
    let fca = fwidth(ca);
    // 1 where half-metre detail is drawn large, 0 far away.
    let near = pattern_fade(max(fw.x, fw.z) / 0.5);
    pbr_input.directional_shadow_factor = cloud_shadow(wp.xz);

    var glow = vec3<f32>(0.0);
@if(VERTEX_UVS_A) {
    let kind = u32(in.uv.x + 0.5);
    let base = pbr_input.material.base_color.rgb;
    if kind >= 20u && kind <= 24u {
        let k = surface_pattern(kind, wp, normalize(in.world_normal), fw);
        pbr_input.material.base_color = vec4<f32>(base * k, 1.0);
    } else if kind == 1u {
        // Glass reflects the sky: brighter at grazing angles, with a soft
        // diagonal sheen that moves as the camera does (by day).
        let v = normalize(view.world_position - wp);
        let ndv = abs(dot(normalize(in.world_normal), v));
        let fres = pow(1.0 - ndv, 3.0);
        let sheen = smoothstep(0.35, 0.5, fract(dot(wp, vec3<f32>(0.21, 0.27, 0.19)) + 0.12 * dot(v, vec3<f32>(1.0, 0.4, 1.0))));
        let sky = vec3<f32>(0.62, 0.74, 0.86);
        let day = 1.0 - city.night;
        pbr_input.material.base_color = vec4<f32>(mix(base, sky, (0.45 * fres + 0.12 * sheen) * day), 1.0);
        // Window: lit share varies per building (hash of the model origin).
        let o = get_world_from_local(in.instance_index)[3].xyz;
        let hb = hash21(floor(o.xz * 0.37) + vec2<f32>(3.1, 7.7));
        let share = clamp(city.windows * (0.3 + 1.4 * hb), 0.0, 0.92);
        let r = fract(in.uv.y * 7.31 + hb * 3.17);
        if r < share {
            let warm = vec3<f32>(1.0, 0.66, 0.32);
            let cool = vec3<f32>(0.92, 0.86, 0.72);
            let tint = mix(warm, cool, step(0.72, fract(in.uv.y * 13.7)));
            let k = 0.7 + 0.5 * fract(in.uv.y * 29.3);
            // Brighter from afar so a town at night still sparkles when
            // zoomed out (windows are only a pixel or two there).
            let far = clamp(distance(view.world_position, wp) / 500.0, 0.0, 2.5);
            glow = tint * (2.6 * k * city.night * (1.0 + far));
            pbr_input.material.base_color = vec4<f32>(base * (1.0 - 0.7 * city.night), 1.0);
        }
    } else if kind == 2u {
        glow = vec3<f32>(1.0, 0.76, 0.42) * (9.0 * city.night);
    } else if kind == 3u {
        glow = vec3<f32>(1.0, 0.95, 0.82) * (7.0 * city.night);
    } else if kind == 4u {
        // Tail lights: bright when the car's `MeshTag` says it brakes.
        let brake = f32(get_tag(in.instance_index) & 1u);
        glow = vec3<f32>(1.0, 0.06, 0.03) * (2.2 * city.night + 6.0 * brake);
    } else if kind == 5u {
        glow = base * (2.2 * city.night);
    } else if kind == 6u {
        glow = base * 5.0;
    } else if kind == 14u || kind == 16u {
        // A service vehicle's lights (`Glow::Beacon`, `AmberBeacon`): coloured
        // glass, flashing two by two (`uv.y` the lamp's phase) while its
        // `MeshTag` has `TAG_SIREN` (bit 2), by day as by night.
        let on = f32((get_tag(in.instance_index) >> 2u) & 1u);
        let f = fract(globals.time * 1.7 + in.uv.y);
        let flash = max(1.0 - smoothstep(0.0, 0.09, abs(f - 0.06)), 1.0 - smoothstep(0.0, 0.09, abs(f - 0.26)));
        var hue = vec3<f32>(0.12, 0.32, 1.0);
        if kind == 16u {
            // Amber: a steady turning beacon rather than a double flash.
            hue = vec3<f32>(1.0, 0.52, 0.08);
        }
        let lit = on * select(flash, 0.35 + 0.65 * smoothstep(0.2, 0.5, abs(fract(globals.time * 1.3 + in.uv.y) - 0.5) * 2.0), kind == 16u);
        glow = hue * (16.0 * lit) + base * (0.25 * city.night * on);
        pbr_input.material.base_color = vec4<f32>(mix(base, vec3<f32>(1.0), 0.6 * lit), 1.0);
    } else if kind == 15u {
        // Flames (`Glow::Flame`): their own colour, flickering in bands that
        // rise through them.
        let o = get_world_from_local(in.instance_index)[3].xyz;
        let n = vnoise(vec2<f32>((wp.x + wp.z) * 0.9, wp.y * 1.3 - globals.time * 5.0) + o.xz);
        let k = 0.55 + 0.9 * n;
        glow = base * (6.0 * k);
    } else if kind == 17u {
        // A street lamp's light pool (`Glow::Pool`, additive): warm light by the night, none in a brown-out.
        glow = base * vec3<f32>(1.0, 0.72, 0.4) * (0.42 * city.night * (1.0 - brownout_at(wp.xz)));
        pbr_input.material.base_color = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        pbr_input.material.reflectance = vec3<f32>(0.0);
    } else if kind == 25u || kind == 26u {
        let col = asphalt_color(base, wp, cu, ca, kind == 26u, fcu, fca, near);
        pbr_input.material.base_color = vec4<f32>(col, 1.0);
    } else if kind == 27u {
        pbr_input.material.base_color = vec4<f32>(paving_color(base, wp, cu, ca, fcu, fca), 1.0);
    } else if kind == 33u {
        pbr_input.material.base_color = vec4<f32>(setts_color(base, wp, cu, ca, fcu, fca), 1.0);
    } else if kind == 28u {
        pbr_input.material.base_color = vec4<f32>(kerb_color(base, wp, cu, fcu), 1.0);
    } else if kind == 30u {
        pbr_input.material.base_color = vec4<f32>(paint_color(base, wp, near), 1.0);
    } else if kind == 8u {
        pbr_input.material.base_color = vec4<f32>(ground_color(base, wp, cu, ca, fw), 1.0);
    } else if kind == 29u {
        var n = vec3<f32>(0.0, 1.0, 0.0);
        let col = water_color(base, wp, cu, pbr_input.V, &n);
        pbr_input.material.base_color = vec4<f32>(col, 1.0);
        pbr_input.N = n;
        pbr_input.material.perceptual_roughness = 0.07;
        pbr_input.material.reflectance = vec3<f32>(0.6);
    } else if kind == 32u {
        pbr_input.material.base_color = vec4<f32>(cycle_color(base, wp, cu, ca, fcu, near), 1.0);
    } else if kind == 31u {
        pbr_input.material.base_color = vec4<f32>(soil_color(base, wp, cu, ca, fw), 1.0);
    } else if kind == 9u {
        // Distant building body (the far model, past the LOD switch): at
        // night the walls carry the average light of windows too small to
        // draw, plus scattered warm specks, so a big city does not turn into
        // dark blocks when zoomed out.
        let far = smoothstep(400.0, 900.0, distance(view.world_position, wp));
        let wall = 1.0 - abs(in.world_normal.y);
        let warm = vec3<f32>(1.0, 0.62, 0.3);
        glow = warm * (0.32 * city.windows * city.night * wall * (0.5 + 0.5 * far));
        let h = hash21(floor(wp.xz / 2.6) + vec2<f32>(floor(wp.y / 2.6) * 7.3, 1.7));
        if h < city.windows * (0.14 + 0.4 * wall) {
            glow += warm * (2.4 * city.night * (0.4 + 0.6 * far));
        }
    } else if kind >= 10u && kind <= 13u {
        // A person's colour slot, picked by the entity's tag
        // (`person_gen::person_tag`); the vertex colour shades it.
        let tag = get_tag(in.instance_index);
        var idx = 32u + ((tag >> 5u) & 7u);
        if kind == 10u {
            idx = ((tag >> 8u) & 7u) % 6u;
        } else if kind == 11u {
            idx = 8u + ((tag >> 11u) & 7u);
        } else if kind == 12u {
            idx = 16u + ((tag >> 1u) & 15u);
        }
        let col = base * city.people[idx].rgb;
        pbr_input.material.base_color = vec4<f32>(col, 1.0);
        // Under the street lights at night: a faint lift so people read
        // against the dark pavement (not a glow).
        glow = col * (0.22 * city.night);
        } else if kind == 7u {
        // Shop fronts: a warm interior glow, kept low so a whole glazed
        // ground floor does not bloom into a white panel.
        // Panes along the facade (whichever way it faces) with mullions
        // between them, each lit a little differently.
        let along = (wp.x + wp.z) * select(1.0, -1.0, abs(in.world_normal.x - in.world_normal.z) < 0.2) + wp.x - wp.z;
        let pane = along / 2.4;
        let mullion = smoothstep(0.03, 0.09, fract(pane)) * (1.0 - smoothstep(0.91, 0.97, fract(pane)));
        let h = hash21(vec2<f32>(floor(pane), floor(wp.y / 3.0) + 5.0));
        let lit = select(0.12, 0.35 + 0.65 * h, h > 0.22);
        glow = vec3<f32>(1.0, 0.72, 0.44) * (0.42 * city.night * lit * mullion);
        pbr_input.material.base_color = vec4<f32>(base * (1.0 - 0.6 * city.night), 1.0);
    }
}
    // A building without power (`MeshTag` bit 1, `buildings::TAG_DARK`):
    // its windows, shop fronts, signs and lamps stay dark.
    if kind == 1u || kind == 2u || kind == 5u || kind == 7u || kind == 9u {
        glow = glow * (1.0 - f32((get_tag(in.instance_index) >> 1u) & 1u));
    }
    // Street lamps and lit signs in a brown-out (`city_material::BrownoutGrid`).
    if kind == 2u || kind == 5u {
        glow = glow * (1.0 - brownout_at(wp.xz));
    }
    // A building a fire damaged (`MeshTag` bit 20, `city_material::TAG_SCORCHED`): soot over its walls and roof,
    // heavier higher up and in streaks above the windows, the windows black and never lit.
    if (kind < 10u || kind > 16u) && ((get_tag(in.instance_index) >> 20u) & 1u) == 1u {
        let o = get_world_from_local(in.instance_index)[3].xyz;
        let up = clamp((wp.y - o.y - 1.0) / 7.0, 0.0, 1.0);
        let streak = vnoise(vec2<f32>((wp.x + wp.z) * 1.7, wp.y * 0.25));
        let blot = vnoise(wp.xz * 0.35 + vec2<f32>(wp.y * 0.2, 3.0));
        let soot = clamp(0.25 + 0.6 * up + 0.5 * streak * up + 0.4 * blot - 0.2, 0.0, 0.92);
        let charred = vec3<f32>(0.05, 0.045, 0.04);
        let b = pbr_input.material.base_color.rgb;
        var k = soot;
        if kind == 1u || kind == 7u {
            k = 0.95;
        }
        pbr_input.material.base_color = vec4<f32>(mix(b, charred, k), 1.0);
        if kind == 1u || kind == 2u || kind == 5u || kind == 7u || kind == 9u {
            glow = vec3<f32>(0.0);
        }
    }
    pbr_input.material.emissive = vec4<f32>(glow, 0.0);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

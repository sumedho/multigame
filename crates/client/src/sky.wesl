// The sky (see sky.rs): drawn on the inside of a big sphere that follows the camera.
//
// A gradient from the horizon colour up to a deeper blue overhead, a warm haze along the horizon
// towards the sun, the sun's disc and glow (bright enough to bloom), and a layer of drifting
// clouds: noise on a plane above the world, cut off sharply and shaded in two tones (lit towards
// the sun, shadowed away from it) for the flat, stylised look. Nothing here is lit or fogged.

import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};

struct SkySettings {
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    // Below the horizon (seen only between the mountains).
    ground: vec4<f32>,
    // rgb: the sun's colour (HDR); w: haze strength towards it.
    sun_color: vec4<f32>,
    // xyz: towards the sun; w: cosine of the disc's angular radius.
    sun_dir: vec4<f32>,
    // rgb: sunlit cloud colour; w: coverage threshold (higher = fewer clouds).
    cloud_lit: vec4<f32>,
    // rgb: shadowed cloud colour; w: drift speed.
    cloud_shade: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> sky: SkySettings;

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let b = hash(i + vec2<f32>(1.0, 0.0));
    let c = hash(i + vec2<f32>(0.0, 1.0));
    let d = hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var sum = 0.0;
    var amp = 0.55;
    var q = p;
    for (var i = 0; i < 4; i++) {
        sum += amp * noise(q);
        q = q * 2.03 + vec2<f32>(17.1, 9.2);
        amp *= 0.5;
    }
    return sum;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.world_position.xyz - view.world_position);
    let up = dir.y;
    let h = clamp(up, 0.0, 1.0);

    // The gradient: pale at the horizon, deepening quickly above it.
    var color = mix(sky.horizon.rgb, sky.zenith.rgb, pow(h, 0.5));
    color = mix(color, sky.ground.rgb, smoothstep(0.0, -0.06, up));

    // The sun: a warm haze low down on its side of the sky, a glow, and the disc.
    let sun = sky.sun_dir.xyz;
    let mu = max(dot(dir, sun), 0.0);
    let low = 1.0 - smoothstep(0.0, 0.35, h);
    color += sky.sun_color.rgb * sky.sun_color.w * pow(mu, 4.0) * low;
    color += sky.sun_color.rgb * (0.05 * pow(mu, 12.0) + 0.25 * pow(mu, 400.0));
    let disc = smoothstep(sky.sun_dir.w, sky.sun_dir.w + 0.0002, dot(dir, sun));
    color = mix(color, sky.sun_color.rgb, disc);

    // Clouds on a plane overhead (bigger and flatter towards the horizon, where they fade out).
    if up > 0.0 {
        let drift = vec2<f32>(1.0, 0.35) * globals.time * sky.cloud_shade.w;
        let p = dir.xz / (up + 0.12) * 1.7 + drift;
        let n = fbm(p);
        let cover = smoothstep(sky.cloud_lit.w, sky.cloud_lit.w + 0.04, n);
        // Lit where the cloud thins towards the sun: two tones, no gradient between.
        let towards = fbm(p + normalize(sun.xz + vec2<f32>(0.0001, 0.0)) * 0.08);
        let lit = step(towards, n + 0.015);
        var cloud = mix(sky.cloud_shade.rgb, sky.cloud_lit.rgb, lit);
        // Glowing at the edges near the sun.
        cloud += sky.sun_color.rgb * 0.06 * pow(mu, 8.0);
        let fade = smoothstep(0.0, 0.18, up);
        color = mix(color, cloud, cover * fade * 0.92);
    }
    return vec4<f32>(color, 1.0);
}

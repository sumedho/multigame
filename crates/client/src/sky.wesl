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
    // rgb: the horizon's colour on the sun's side; w: how strong (0 = the same all round).
    glow: vec4<f32>,
    // xyz: towards a ringed planet; w: its angular radius (0 = none).
    planet: vec4<f32>,
    // x: 1 for storm clouds; y: how bright a flash of lightning is lighting them; zw: which way it is.
    storm: vec4<f32>,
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

// The ringed planet, laid over the sky behind it: banded, lit from one side, its dark side lost in
// the sky, as a moon's is by day.
fn planet(dir: vec3<f32>, behind: vec3<f32>) -> vec3<f32> {
    let c = sky.planet.xyz;
    let r = sin(sky.planet.w);
    let away = length(dir - c * dot(dir, c)) / r;
    if dot(dir, c) < 0.0 || away > 2.6 {
        return behind;
    }
    let axis = normalize(vec3<f32>(0.42, 0.80, 0.36));
    let light = normalize(vec3<f32>(0.80, 0.35, 0.55));
    var color = behind;
    // The globe.
    let b = dot(dir, c);
    let t = b - sqrt(max(b * b - (1.0 - r * r), 0.0));
    let n = (dir * t - c) / r;
    let disc = 1.0 - smoothstep(0.985, 1.0, away);
    let lat = dot(n, axis);
    let bands = 0.5 + 0.5 * sin(lat * 19.0 + 1.3 * sin(lat * 7.0) + 0.5 * noise(n.xz * 5.0));
    let skin = mix(vec3<f32>(0.72, 0.42, 0.40), vec3<f32>(1.05, 0.82, 0.66), bands);
    let day = smoothstep(-0.12, 0.75, dot(n, light));
    color = mix(color, behind * 0.72 + skin * day * 0.95, disc);
    // The rings, in front of the near half and behind the far one.
    let across = dot(dir, axis);
    let s = dot(c, axis) / select(across, 0.0001, abs(across) < 0.0001);
    let q = (dir * s - c) / r;
    let d = length(q);
    let gaps = 0.55 + 0.45 * noise(vec2<f32>(d * 17.0, 3.0));
    let split = smoothstep(0.0, 0.03, abs(d - 1.86) - 0.02);
    let ring = smoothstep(1.32, 1.38, d) * (1.0 - smoothstep(2.24, 2.32, d)) * gaps * split;
    let hidden = disc * step(t, s);
    // The globe's shadow across them.
    let shaded = step(dot(q, light), 0.0) * (1.0 - smoothstep(0.92, 1.0, length(q - light * dot(q, light))));
    return mix(color, behind * 0.6 + vec3<f32>(0.95, 0.74, 0.60) * (1.0 - 0.8 * shaded), ring * 0.8 * (1.0 - hidden));
}

// Storm cloud: heavy, billowing folds in a few soft tones, right down to a strip of clear sky on
// the horizon; lightning lights them from inside.
fn storm(dir: vec3<f32>, behind: vec3<f32>) -> vec3<f32> {
    let up = max(dir.y, 0.0);
    let drift = vec2<f32>(1.0, 0.45) * globals.time * 0.012;
    let p = dir.xz / (up + 0.24) * 1.25 + drift;
    let q = p + 1.1 * vec2<f32>(fbm(p * 0.9 + 5.2), fbm(p * 0.9 + 11.7));
    let folds = 0.72 * fbm(q) + 0.28 * fbm(q * 2.7 - drift * 2.0);
    let t = smoothstep(0.34, 0.68, folds);
    // Half stepped, half smooth: stylised, but still cloud.
    let tone = mix(t, floor(t * 5.0 + 0.5) / 5.0, 0.55);
    var cloud = mix(sky.cloud_shade.rgb, sky.cloud_lit.rgb, tone);
    let level = normalize(dir.xz + vec2<f32>(0.0001, 0.0));
    // The light of the break in the clouds catches the undersides over it.
    let towards = pow(0.5 + 0.5 * dot(level, normalize(sky.sun_dir.xz)), 5.0);
    cloud += sky.glow.rgb * towards * tone * 0.30 * exp(-3.5 * up);
    let near = pow(0.5 + 0.5 * dot(level, sky.storm.zw), 5.0);
    cloud += vec3<f32>(0.62, 0.74, 1.05) * sky.storm.y * (0.12 + near) * (0.25 + 1.1 * tone);
    return mix(behind, cloud, smoothstep(0.03, 0.20, dir.y + 0.05 * (folds - 0.5)));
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
    if sky.glow.w > 0.0 {
        // (`sky::horizon_towards` has the same, for the mountains.)
        let level = normalize(dir.xz + vec2<f32>(0.0001, 0.0));
        let side = pow(0.5 + 0.5 * dot(level, normalize(sun.xz)), 3.0);
        color = mix(color, sky.glow.rgb, sky.glow.w * side * exp(-4.0 * h));
    }
    if sky.planet.w > 0.0 {
        // Thinning into the haze low down.
        color = mix(color, planet(dir, color), smoothstep(0.0, 0.25, up));
    }
    color += sky.sun_color.rgb * sky.sun_color.w * pow(mu, 4.0) * low;
    color += sky.sun_color.rgb * (0.05 * pow(mu, 12.0) + 0.25 * pow(mu, 400.0));
    let disc = smoothstep(sky.sun_dir.w, sky.sun_dir.w + 0.0002, dot(dir, sun));
    color = mix(color, sky.sun_color.rgb, disc);

    // Clouds on a plane overhead (bigger and flatter towards the horizon, where they fade out).
    if sky.storm.x > 0.0 {
        return vec4<f32>(storm(dir, color), 1.0);
    }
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

// The models (see model_material.rs): the standard PBR material, with detail worked out per pixel
// in the mesh's own space, so it stays put on a moving vehicle:
//
// - panel seams: thin dark lines on a grid across each face (along the two axes the face lies
//   in), fading out where they'd be thinner than a pixel; each panel a touch different;
// - a slight mottling of the colour and the roughness, so big faces aren't flat;
// - after lighting, a rim of sky light where a surface turns away from you (stronger on surfaces
//   facing up), so silhouettes stand out against the ground.
//
// Then the standard fog and tonemapping.

import bevy_pbr::render::{
    mesh_functions,
    mesh_bindings::mesh,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct ModelSettings {
    // x: panel size (m; 0 = none); y: rim strength; z: mottling.
    detail: vec4<f32>,
    // rgb: team colour, painted in stripes; w: how solidly (0 = none).
    paint: vec4<f32>,
}

// Bindless (native): an index table and an array of settings, indexed by the mesh's material
// slot. Otherwise (the browser): a uniform.
struct ModelIndices {
    settings: u32,
}

@if(BINDLESS) {
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> model_indices: array<ModelIndices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> model_settings: array<ModelSettings>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> model_uniform: ModelSettings;
}

const RIM: vec3<f32> = vec3<f32>(0.62, 0.74, 0.95);

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let r = q + dot(q, q.yxz + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
                mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
                mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

// A line every `size` along `s` (1 on it, 0 off it), faded out when it would be under a pixel.
// `fw` is `fwidth(s)`, taken outside any branch: browsers' WebGPU rejects derivatives in
// non-uniform control flow (see block.wesl).
fn seam(s: f32, size: f32, width: f32, fw: f32) -> f32 {
    let d = abs(fract(s / size + 0.5) - 0.5) * size;
    let aa = max(fw, 1e-5);
    let line = 1.0 - smoothstep(width, width + aa, d);
    return line * (1.0 - smoothstep(width * 1.5, width * 5.0, aa));
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    @if(BINDLESS)
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    @if(BINDLESS)
    let model = model_settings[model_indices[slot].settings];
    @else
    let model = model_uniform;

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var color = pbr_input.material.base_color.rgb;

    let local_from_world = mesh_functions::get_local_from_world(in.instance_index);
    let lp = (local_from_world * vec4<f32>(in.world_position.xyz, 1.0)).xyz;
    let ln = normalize((local_from_world * vec4<f32>(in.world_normal, 0.0)).xyz);

    // The crew's team colour: a pair of stripes along the top, slanted bars down the sides. Not on
    // the dark parts (glass, rubber, gun metal).
    if model.paint.w > 0.0 {
        let on_top = abs(ln.y) > 0.6;
        let stripe = smoothstep(0.16, 0.19, abs(lp.x)) * (1.0 - smoothstep(0.52, 0.55, abs(lp.x)));
        let slant = fract((lp.z - lp.y * 0.7) / 2.7);
        let bar = smoothstep(0.0, 0.015, slant) * (1.0 - smoothstep(0.27, 0.285, slant));
        let light = dot(color, vec3<f32>(0.3, 0.5, 0.2));
        color = mix(color, model.paint.rgb * 0.8, select(bar, stripe, on_top) * model.paint.w * smoothstep(0.012, 0.03, light));
    }

    let size = model.detail.x;
    // The two axes the face lies across.
    let a = abs(ln);
    let st = select(select(lp.xy, lp.xz, a.y >= a.z), lp.zy, a.x >= a.y && a.x >= a.z);
    let fw = fwidth(st);
    if size > 0.0 {
        let width = size * 0.018;
        let lines = max(seam(st.x, size * 1.5, width, fw.x), seam(st.y, size, width, fw.y));
        let cell = floor(vec3<f32>(st.x / (size * 1.5), st.y / size, dot(lp, ln) * 4.0));
        color *= 0.95 + 0.09 * hash3(cell);
        color *= 1.0 - 0.32 * lines;
    }
    color *= 1.0 + model.detail.z * (noise3(lp * 2.2) - 0.5);
    let r = pbr_input.material.perceptual_roughness + model.detail.z * 1.6 * (noise3(lp * 1.4 + 11.0) - 0.5);
    pbr_input.material.perceptual_roughness = clamp(r, 0.08, 1.0);
    pbr_input.material.base_color = vec4<f32>(color, pbr_input.material.base_color.a);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    let facing = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
    let rim = pow(1.0 - facing, 4.0) * (0.35 + 0.65 * clamp(pbr_input.N.y * 0.5 + 0.5, 0.0, 1.0));
    out.color = vec4<f32>(out.color.rgb + RIM * rim * model.detail.y, out.color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

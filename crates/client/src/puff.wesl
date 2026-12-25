// The pieces of an explosion (see explosions.rs): fire, smoke, sparks, dirt and spray.
//
// The mesh's tag says how hot the piece is, how far it's broken up, its own seed and what it's
// made of. Heat glows from white through orange to dull red, patchily (noise in the piece's own
// space) and cooler towards its edges, over smoke lit softly by the sun and sky. As it breaks
// up, holes grow in from its edges.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::lights,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_types,
    pbr_functions::{calculate_view, main_pass_post_lighting_processing},
};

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

const SUNLIGHT: vec3<f32> = vec3<f32>(1.05, 0.96, 0.82);
const SKYLIGHT: vec3<f32> = vec3<f32>(0.48, 0.56, 0.68);
const BOUNCE: vec3<f32> = vec3<f32>(0.20, 0.23, 0.18);

// Bright enough to bloom.
fn glow(h: f32) -> vec3<f32> {
    var c = vec3<f32>(0.9, 0.07, 0.01) * smoothstep(0.02, 0.25, h);
    c = mix(c, vec3<f32>(6.0, 1.1, 0.08), smoothstep(0.2, 0.45, h));
    c = mix(c, vec3<f32>(16.0, 5.5, 0.7), smoothstep(0.45, 0.7, h));
    return mix(c, vec3<f32>(34.0, 24.0, 12.0), smoothstep(0.75, 1.0, h));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let tag = mesh_functions::get_tag(in.instance_index);
    let heat = f32(tag & 255u) / 255.0;
    let gone = f32((tag >> 8u) & 255u) / 255.0;
    let seed = f32((tag >> 16u) & 255u);
    let stuff = (tag >> 24u) & 3u;

    let local_from_world = mesh_functions::get_local_from_world(in.instance_index);
    let lp = (local_from_world * vec4<f32>(in.world_position.xyz, 1.0)).xyz + seed * 3.7 + 40.0;
    let middle = mesh_functions::get_world_from_local(in.instance_index)[3].xyz;
    let outwards = normalize(in.world_position.xyz - middle);
    let n = 0.62 * noise3(lp * 2.3) + 0.38 * noise3(lp * 6.1);

    let N = normalize(in.world_normal);
    let V = calculate_view(in.world_position, false);
    let facing = clamp(dot(N, V), 0.0, 1.0);

    // Smoke (paler as it thins), dirt, spray.
    var albedo = mix(vec3<f32>(0.15, 0.14, 0.135), vec3<f32>(0.42, 0.41, 0.40), smoothstep(0.0, 0.7, gone));
    if stuff == 1u {
        albedo = mix(vec3<f32>(0.24, 0.17, 0.10), vec3<f32>(0.46, 0.39, 0.28), gone);
    } else if stuff == 2u {
        albedo = vec3<f32>(0.75, 0.86, 0.92);
    }

    // Lit softly, not like something solid: facets half smoothed away, sunlight wrapping round
    // to the far side, and sky light from above.
    let soft = normalize(N * 0.45 + outwards * 0.55);
    let sun = lights.directional_lights[0].direction_to_light;
    let wrap = clamp(dot(soft, sun) * 0.6 + 0.4, 0.0, 1.0);
    let light = SUNLIGHT * wrap + mix(BOUNCE, SKYLIGHT, soft.y * 0.5 + 0.5);
    var color = vec4<f32>(albedo * (0.8 + 0.4 * n) * light, 1.0);
    if heat > 0.0 {
        let h = heat * (0.72 + 0.4 * facing) + (n - 0.5) * 0.9 * min(heat * 3.0, 1.0) * (1.15 - heat);
        color = vec4<f32>(color.rgb + glow(clamp(h, 0.0, 1.0)), 1.0);
    }

    var out: FragmentOutput;
    // (For the fog.)
    var pbr = pbr_types::pbr_input_new();
    pbr.material.flags |= pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
    pbr.material.base_color = color;
    pbr.frag_coord = in.position;
    pbr.world_position = in.world_position;
    pbr.world_normal = N;
    pbr.N = N;
    pbr.V = V;
    out.color = main_pass_post_lighting_processing(pbr, color);
    // Holes, starting from a ragged outline.
    let body = n * 0.65 + clamp(dot(outwards, V), 0.0, 1.0) * 0.35;
    if body < mix(0.27, 0.88, gone) {
        discard;
    }
    return out;
}

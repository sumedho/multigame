// The terrain (see ground.rs): the standard PBR material, coloured by the mesh's vertex colours
// (sand / grass / rock by height and steepness, one colour per facet), with per-pixel detail:
//
// - grass: broad lush and dry patches tens of metres across, and fine speckle that fades out with
//   distance (no shimmer);
// - rock: faint streaks running down the slope;
// - damp, darker and glossier ground along the water;
// - contact shadow round the feet of the level's blocks (also taken off the ambient light).
//
// The damp and contact-shadow amounts come from a map baked at startup. Then the standard lighting,
// fog and tonemapping.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct GroundSettings {
    // xy: world x, z of the map's corner; z: 1 / its size (m).
    area: vec4<f32>,
    // rgb: what the colour's multiplied by in the lush and the dry patches.
    lush: vec4<f32>,
    dry: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> ground: GroundSettings;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var ground_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var ground_sampler: sampler;

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Smooth value noise, 0..1.
fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), u.x),
               mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xyz;
    let n = normalize(in.world_normal);
    var color = pbr_input.material.base_color.rgb;

    let baked = textureSample(ground_map, ground_sampler, (p.xz - ground.area.xy) * ground.area.z);
    let open = baked.r;
    let damp = baked.g;

    // Grass (flattish ground): broad lush / dry patches, and smaller clumps.
    let grass = smoothstep(0.66, 0.82, n.y);
    let broad = noise2(p.xz / 47.0 + 3.1) * 0.65 + noise2(p.xz / 13.0 + 17.3) * 0.35;
    let dry = smoothstep(0.38, 0.72, broad);
    let tint = mix(ground.lush.rgb, ground.dry.rgb, dry);
    color *= mix(vec3<f32>(1.0), tint, grass);
    color *= 1.0 + grass * 0.3 * (noise2(p.xz / 4.3 + 41.0) - 0.5);

    // Fine speckle, fading out once it's down to a pixel or two.
    let fine = p.xz * 1.9;
    let fade = 1.0 - clamp(length(fwidth(fine)) * 1.4, 0.0, 1.0);
    color *= 1.0 + fade * (0.24 * (noise2(fine) - 0.5) + 0.14 * (noise2(fine * 3.3 + 7.0) - 0.5));

    // Rock: streaks running down the slope.
    let rock = 1.0 - grass;
    let streak = noise2(vec2<f32>((p.x + p.z) * 0.7, p.y * 0.18));
    color *= 1.0 + rock * 0.18 * (streak - 0.5);

    // Damp ground along the water: darker, a little glossy.
    color *= mix(1.0, 0.62, damp);
    pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.5, damp);

    // Contact shadow round the blocks' feet: darken the ground itself a little, and take it off
    // the ambient light (which is what lights the ground in the shade).
    color *= mix(1.0, open, 0.5);
    pbr_input.diffuse_occlusion *= open;

    pbr_input.material.base_color = vec4<f32>(color, 1.0);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

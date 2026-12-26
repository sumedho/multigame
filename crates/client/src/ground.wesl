// The terrain (see ground.rs): the standard PBR material, painted like Battlefield 1942's ground.
// One soft, coarse picture of the whole map, and a fine repeating grain over it that fades out
// with distance. From the bottom up:
//
// - grass (or the sea bed's sand), coloured by the mesh's vertex colours, with broad lush and dry
//   patches;
// - sand, then damp ground, along the water;
// - bare earth where it's worn: round buildings and flags, and thinly here and there;
// - roads: pale, packed earth with two wheel ruts and a grassy crown, ragged at the edges;
// - scree, then rock in layers, by how steep it is;
// - contact shadow round the feet of the level's blocks (also taken off the ambient light).
//
// Every edge is broken up with noise, so nothing has a clean outline. Then the standard lighting,
// fog and tonemapping. All the texture reads are at the top, outside any branch: browsers' WebGPU
// rejects them in non-uniform control flow.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::globals,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct GroundSettings {
    // xy: world x, z of the map's corner; z: 1 / its size (m); w: how far above the water (m)
    // the paint's green runs out.
    area: vec4<f32>,
    // rgb: what the colour's multiplied by in the lush and the dry patches. (lush.w: and where it's damp;
    // dry.w: how much more of the open ground is bare.)
    lush: vec4<f32>,
    dry: vec4<f32>,
    // rgb: linear colours.
    dirt: vec4<f32>,
    road: vec4<f32>,
    sand: vec4<f32>,
    rock: array<vec4<f32>, 2>,
    // x: how much the drifting clouds' shadows darken the ground.
    clouds: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> ground: GroundSettings;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var ground_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var ground_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var grain_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var grain_sampler: sampler;

// Turned, so the grain's repeats don't line up with the map's axes or each other.
fn turn(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xyz;
    let n = normalize(in.world_normal);

    // The paint, and the grain at several sizes: close up, a few steps away, and as blotches
    // several and tens of metres across. (`cliff`: laid on the slope instead of the ground.)
    let paint = textureSample(ground_map, ground_sampler, (p.xz - ground.area.xy) * ground.area.z);
    let near = textureSample(grain_map, grain_sampler, turn(p.xz, 0.8, 0.6) / 4.0);
    let mid = textureSample(grain_map, grain_sampler, turn(p.xz, 0.6, -0.8) / 14.7);
    let blotch = textureSample(grain_map, grain_sampler, turn(p.xz, 0.28, 0.96) / 41.0).a - 0.5;
    let broad = textureSample(grain_map, grain_sampler, turn(p.xz, 0.96, -0.28) / 167.0).a - 0.5;
    let cliff = textureSample(grain_map, grain_sampler, vec2<f32>(p.x + p.z, p.y * 1.3) / 9.0);
    // The clouds' shadows: big soft shapes sliding over the ground.
    let sky_at = turn(p.xz, 0.8, -0.6) + vec2<f32>(3.2, 1.1) * globals.time;
    let cloud = textureSample(grain_map, grain_sampler, sky_at / 520.0).a * 0.75 + textureSample(grain_map, grain_sampler, sky_at / 190.0).a * 0.25;
    let open = paint.r;
    // Raggedness for the paint's edges, about -1..1.
    let ragged = blotch * 1.6 + (mid.a - 0.5) * 1.1 + (near.g - 0.5) * 0.5;

    // Grass, in lush and dry patches.
    var color = pbr_input.material.base_color.rgb;
    let dry = smoothstep(-0.32, 0.32, broad * 1.3 + blotch * 0.6);
    color *= mix(ground.lush.rgb, ground.dry.rgb, dry);
    color *= 1.0 + 0.7 * (near.r - 0.5) + 0.5 * (mid.r - 0.5) + 0.35 * blotch;

    // Sand along the water. (The pebbles are only in the close-up grain: at the larger size they
    // came out as pale blobs.)
    let earth_grain = 1.0 + 0.55 * (near.g - 0.5) + 0.4 * (mid.a - 0.5) + 0.25 * blotch;
    let sand = smoothstep(0.35, 0.62, paint.g + ragged * 0.22);
    color = mix(color, ground.sand.rgb * earth_grain, sand);

    // Worn to bare earth, and thin patches out in the open where it's driest.
    let thin = smoothstep(0.30, 0.62, blotch + broad * 0.7 + ground.dry.w) * (0.55 + ground.dry.w);
    let worn = max(smoothstep(0.28, 0.72, paint.b + ragged * 0.38 * step(0.004, paint.b)), thin);
    color = mix(color, ground.dirt.rgb * earth_grain, worn * 0.92);

    // Roads. `along` is 1 on the centre line and 0 where the paint ends.
    let along = paint.a;
    let road = smoothstep(0.14, 0.42, along + ragged * 0.2) * step(0.004, along);
    let rut = 1.0 - smoothstep(0.05, 0.13, abs(along - 0.76 + (mid.a - 0.5) * 0.05));
    let crown = smoothstep(0.86, 0.97, along + ragged * 0.1);
    var track = ground.road.rgb * earth_grain;
    track *= 1.0 - 0.24 * rut;
    track = mix(track, color, crown * 0.55);
    color = mix(color, track, road * 0.95);

    // Scree, then rock, as it gets steeper.
    let up = n.y + ragged * 0.05;
    let scree = 1.0 - smoothstep(0.80, 0.90, up);
    let bare = 1.0 - smoothstep(0.66, 0.78, up);
    let layer = smoothstep(0.35, 0.65, abs(fract(p.y / 3.4 + blotch * 0.9) - 0.5) * 2.0);
    let stone = mix(ground.rock[0].rgb, ground.rock[1].rgb, layer);
    let stone_grain = 1.0 + 0.75 * (cliff.b - 0.5) + 0.4 * (near.b - 0.5);
    color = mix(color, mix(stone, ground.dirt.rgb, 0.45) * earth_grain, scree * 0.8);
    color = mix(color, stone * stone_grain, bare);

    // Damp right by the water: darker, a little glossy.
    let damp = 1.0 - smoothstep(0.1, 0.56, (1.0 - paint.g) * ground.area.w);
    color *= mix(1.0, ground.lush.w, damp);
    pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.5, damp);

    // Contact shadow round the blocks' feet: darken the ground itself a little, and take it off
    // the ambient light (which is what lights the ground in the shade).
    color *= mix(1.0, open, 0.5);
    pbr_input.diffuse_occlusion *= open;
    color *= mix(vec3<f32>(1.0), vec3<f32>(0.52, 0.52, 0.58), ground.clouds.x * 1.6 * smoothstep(0.50, 0.60, cloud));

    pbr_input.material.base_color = vec4<f32>(max(color, vec3<f32>(0.0)), 1.0);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

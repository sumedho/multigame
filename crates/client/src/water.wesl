// The game's water: an extension of the standard PBR material (see water.rs).
//
// Vertex: bob the surface on two sine waves (scaled per vertex, so the shoreline stays put).
// Fragment: flat-shade each facet (its normal from screen-space derivatives), then colour by how
// much water there is between the surface and whatever is under it: read from the depth prepass
// when there is one (so rocks, bridge posts and the banks all get a foam line), otherwise from the
// depth baked into the mesh. Lighting, fog and tonemapping are the standard material's.

import bevy_pbr::render::{
    mesh_functions,
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::{position_world_to_clip, depth_ndc_to_view_z},
    mesh_view_bindings::globals,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
import bevy_pbr::prepass::utils;

struct WaterSettings {
    shallow: vec4<f32>,
    deep: vec4<f32>,
    foam: vec4<f32>,
    // x: depth (m) at which it's fully "deep"; y: foam width (m); z: wave speed; w: 1 to colour
    // it by no more than its real depth.
    params: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> water: WaterSettings;

// Wave height at a point, -1..1 (the CPU-side `water_surface` uses no waves; keep this the only
// definition).
fn wave(p: vec2<f32>, t: f32) -> f32 {
    return 0.5 * (sin(p.x * 0.45 + p.y * 0.12 + t * 1.6) + sin(p.y * 0.38 - p.x * 0.2 - t * 1.25));
}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    // uv.x: depth of water here (m); uv.y: how far it bobs (m).
    world.y += vertex.uv.y * wave(world.xz, globals.time * water.params.z);
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
    out.uv = vertex.uv;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex.instance_index;
    @if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
    return out;
}

@fragment
fn fragment(
    @if(MULTISAMPLED) @builtin(sample_index) sample_index: u32,
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    @if(!MULTISAMPLED) let sample_index = 0u;

    // Faceted: one normal per triangle, pointing up out of the water.
    var n = normalize(cross(dpdx(in.world_position.xyz), dpdy(in.world_position.xyz)));
    if n.y < 0.0 {
        n = -n;
    }
    var lit = in;
    lit.world_normal = n;
    var pbr_input = pbr_input_from_standard_material(lit, is_front);
    pbr_input.N = n;
    pbr_input.world_normal = n;

    // How much water is behind this pixel.
    var thickness = in.uv.x;
    @if(DEPTH_PREPASS) {
        let scene = depth_ndc_to_view_z(utils::prepass_depth(in.position, sample_index));
        let surface = depth_ndc_to_view_z(in.position.z);
        // View-space z is negative in front of the camera: the scene is further away (more negative).
        // That's along the line of sight; looking across the water it passes through a lot more
        // than the water is deep, so scale it back towards the vertical depth.
        thickness = max(surface - scene, 0.0) * max(abs(pbr_input.V.y), 0.2);
    }

    // Looking across it there's far more water in the way than it's deep: clear water goes by the
    // depth baked into the mesh instead, so shallows are still bright a long way off.
    // (Picked, not blended: with only sky behind the water its thickness is infinite.)
    let clear = select(thickness, min(thickness, in.uv.x + 0.2), water.params.w > 0.5);
    let t = smoothstep(0.0, water.params.x, clear);
    var color = mix(water.shallow, water.deep, t);
    // A foam line where the water meets something, wobbling a little with the waves.
    let width = water.params.y * (0.8 + 0.4 * wave(in.world_position.xz * 2.3, globals.time * 1.7));
    let foam = 1.0 - smoothstep(0.0, width, thickness);
    color = mix(color, water.foam, foam);
    pbr_input.material.base_color = color;

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

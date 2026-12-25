// The level's blocks (see block.rs): the standard PBR material, with surface detail worked out
// per pixel so every block can share one unit-cube mesh.
//
// Each face of the cube has UVs running 0..1 across it. From how the UVs and the world position
// change between neighbouring pixels we get the face's two axes in world space (metres per UV
// unit), so we know how far this pixel is from the face's edges and from the bottom of the block,
// in metres, whatever the block's size. From that:
//
// - worn edges: a lighter band along every edge, so boxes read as bevelled;
// - grime: side faces darken towards the bottom;
// - by style: panel seams (concrete, metal, floors), horizontal bands (rammed earth, sandbags),
//   or rock (a tint per facet-sized patch, and strata);
// - a broad, gentle mottling on everything.
//
// Then the standard lighting, fog and tonemapping.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct BlockSettings {
    // x: style (0 plain, 1 panels, 2 bands, 3 rock, 4 bags, 5 ribs); y: panel / band size (m);
    // z: edge wear (0..1); w: grime (0..1).
    style: vec4<f32>,
    // rgb: the seams' / alternate bands' colour multiplier; w: mottling strength.
    accent: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> block: BlockSettings;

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

// A thin line every `size` metres along `s`, antialiased over `fw` (`fwidth(s)`: how much `s`
// changes across a pixel; 1 at the line, 0 elsewhere).
//
// Derivatives (`fwidth`, `dpdx`) are all taken at the top of `fragment`, outside any branch on a
// per-pixel value: browsers' WebGPU rejects them in non-uniform control flow (native doesn't
// check), and this shader failing to build quit the game in the browser.
fn seam(s: f32, size: f32, width: f32, fw: f32) -> f32 {
    let d = abs(fract(s / size + 0.5) - 0.5) * size;
    let aa = max(fw, 0.001);
    return 1.0 - smoothstep(width, width + aa, d);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xyz;
    let n = normalize(in.world_normal);

    // The face's axes in world space, per UV unit: solve [dP/dx dP/dy] = [U V] [duv/dx duv/dy].
    let dpx = dpdx(p);
    let dpy = dpdy(p);
    let dux = dpdx(in.uv);
    let duy = dpdy(in.uv);
    let det = dux.x * duy.y - dux.y * duy.x;
    var edge = 1e3;
    var above = 1e3;
    if abs(det) > 1e-10 {
        let inv = 1.0 / det;
        let u_axis = (dpx * duy.y - dpy * dux.y) * inv;
        let v_axis = (dpy * dux.x - dpx * duy.x) * inv;
        let lu = length(u_axis);
        let lv = length(v_axis);
        // Distance to the nearest edge of the face, in metres.
        let to_u = min(in.uv.x, 1.0 - in.uv.x) * lu;
        let to_v = min(in.uv.y, 1.0 - in.uv.y) * lv;
        edge = min(to_u, to_v);
        // Height above the bottom of the face (side faces only).
        if abs(n.y) < 0.5 {
            let bottom = p.y - in.uv.x * u_axis.y - in.uv.y * v_axis.y + min(0.0, u_axis.y) + min(0.0, v_axis.y);
            above = p.y - bottom;
        }
    }

    var color = pbr_input.material.base_color.rgb;
    let style = u32(block.style.x + 0.5);
    let size = block.style.y;

    // Directions along the face: horizontal and vertical on walls, x and z on floors and roofs.
    let side = abs(n.y) < 0.5;
    let along = select(p.x, select(p.x, p.z, abs(n.x) > abs(n.z)), side);
    let across = select(p.z, p.y, side);
    // (Here, not in the branches below: see `seam`.)
    let fw_along = fwidth(along);
    let fw_across = fwidth(across);
    let fw_y = fwidth(p.y);

    if style == 1u && size > 0.0 {
        // Panels: seams both ways, and each panel a touch different.
        let lines = max(seam(along, size, 0.025, fw_along), seam(across, size, 0.025, fw_across));
        let cell = floor(vec3<f32>(along, across, dot(p, n)) / size);
        color *= 0.94 + 0.1 * hash3(cell);
        color = mix(color, color * block.accent.rgb, lines);
    } else if style == 2u && size > 0.0 {
        // Bands (rammed earth): alternate courses tinted, a thin dark line between them.
        let course = floor(p.y / size);
        let alt = f32(u32(abs(course)) % 2u);
        color = mix(color, color * block.accent.rgb, alt * 0.6);
        if side {
            color = mix(color, color * 0.8, seam(p.y, size, 0.02, fw_y));
        }
    } else if style == 3u {
        // Rock: a different tint for each rough patch (it reads as facets), and strata.
        let facet = hash3(floor(p * 0.9 + n * 3.0));
        color *= 0.82 + 0.3 * facet;
        let strata = f32(u32(abs(floor(p.y / 0.9))) % 2u);
        color = mix(color, color * block.accent.rgb, strata * 0.5);
    } else if style == 4u && size > 0.0 {
        // Sandbags: rows of bags, offset every other row, each bag darker at its seams.
        let row = floor(p.y / size);
        let shift = f32(u32(abs(row)) % 2u) * 0.5;
        let bag = seam(along / (size * 2.2) + shift, 1.0, 0.04, fw_along / (size * 2.2));
        color = mix(color, color * block.accent.rgb, max(bag, seam(p.y, size, 0.03, fw_y)));
        color *= 0.92 + 0.12 * hash3(vec3<f32>(floor(along / (size * 2.2) + shift), row, 0.0));
    } else if style == 5u && size > 0.0 && side {
        // Corrugated metal: a dark groove every `size` metres, fading out where the ribs get
        // finer than a pixel or two (no shimmer in the distance).
        let r = abs(fract(along / size) - 0.5) * 2.0;
        let fade = 1.0 - clamp(fw_along / size * 2.0, 0.0, 1.0);
        color *= mix(0.94, 0.86 + 0.14 * smoothstep(0.25, 0.75, r), fade);
    }

    // Broad mottling, so big faces aren't one flat colour.
    color *= 1.0 + block.accent.w * (noise3(p * 0.35) - 0.5);
    // Worn edges: lighter within a few centimetres of an edge.
    let wear = 1.0 - smoothstep(0.03, 0.09, edge);
    color = mix(color, min(color * 1.35 + 0.04, vec3<f32>(1.0)), wear * block.style.z);
    // Grime towards the bottom of walls.
    let grime = 1.0 - smoothstep(0.0, 1.4, above);
    color *= 1.0 - 0.32 * block.style.w * grime;

    pbr_input.material.base_color = vec4<f32>(color, pbr_input.material.base_color.a);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

// Rain (see storm.rs): streaks and splashes, placed here in a box that's wrapped round the camera.
//
// position: the drop's place in the box (0..1); normal.x: a number of its own; normal.y: 1 for a
// splash; uv: which corner of its quad.

import bevy_pbr::render::{
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> rain: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var shelter: texture_2d<f32>;

struct Drop {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) fade: f32,
}

const BOX: vec3<f32> = vec3<f32>(28.0, 18.0, 28.0);
const FALL: vec3<f32> = vec3<f32>(3.2, -15.0, 1.4);

// How high the ground, the water or a roof is there.
fn stops_at(p: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(shelter));
    let cell = clamp(vec2<i32>(floor(p + rain.x)), vec2<i32>(0), size - 1);
    let c = textureLoad(shelter, cell, 0);
    return rain.y + rain.z * (c.r * 65280.0 + c.g * 255.0) / 65535.0;
}

fn hash(p: vec2<f32>) -> vec2<f32> {
    let q = fract(p * vec2<f32>(0.1031, 0.1130));
    let r = q + dot(q, q.yx + 33.33);
    return fract(vec2<f32>((r.x + r.y) * r.x, (r.x + r.y) * r.y) * 7.13);
}

@vertex
fn vertex(in: Drop) -> Out {
    var out: Out;
    out.uv = in.uv;
    out.fade = 0.0;
    // (Off screen, unless it turns out to be seen.)
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let eye = view.world_position;
    let seed = in.normal.x;
    if in.normal.y < 0.5 {
        let fall = FALL * (0.85 + 0.3 * seed);
        let moved = in.position * BOX + fall * globals.time;
        let off = (fract((moved - eye) / BOX + 0.5) - 0.5) * BOX;
        let at = eye + off;
        if at.y < stops_at(at.xz) {
            return out;
        }
        let away = length(off);
        let axis = normalize(fall);
        let side = normalize(cross(off, axis));
        let width = 0.007 + 0.0017 * away;
        let world = at + axis * 0.85 * (in.uv.y - 0.5) + side * width * (in.uv.x - 0.5);
        // None right in your face, and thinning out to nothing at the edge of the box.
        out.fade = 0.55 * smoothstep(0.7, 2.2, away) * (1.0 - smoothstep(8.0, 13.5, length(off.xz)));
        out.position = position_world_to_clip(world);
        return out;
    }
    // A splash: somewhere new each time round.
    let beat = globals.time * (1.8 + seed) + seed * 17.0;
    let age = fract(beat);
    let place = fract(in.position.xz + hash(vec2<f32>(floor(beat) % 512.0, seed * 211.0)));
    let off = (fract((place * BOX.xz - eye.xz) / BOX.xz + 0.5) - 0.5) * BOX.xz;
    let xz = eye.xz + off;
    let at = vec3<f32>(xz.x, stops_at(xz) + 0.01, xz.y);
    let to = at - eye;
    let away = length(to);
    if abs(to.y) > 9.0 || away < 0.8 {
        return out;
    }
    let side = normalize(vec3<f32>(-to.z, 0.0, to.x));
    let size = 0.07 + 0.14 * age;
    let world = at + side * size * (in.uv.x - 0.5) + vec3<f32>(0.0, 0.14 * age * (1.3 - age), 0.0) * in.uv.y;
    out.fade = 0.65 * (1.0 - age) * (1.0 - smoothstep(6.0, 12.0, away));
    out.position = position_world_to_clip(world);
    return out;
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
    return vec4<f32>(0.74, 0.82, 0.92, in.fade * across);
}

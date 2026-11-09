//! Ground cover: pebbles and low shrubs scattered over the terrain, so the big slopes
//! read at human scale. Cosmetic only (you walk through it, shots pass through it), so nothing
//! here is tall enough to hide behind: shrubs stay under 0.6 m.
//!
//! Merged into one mesh per 50 m tile, so it's a few dozen draws (culled to the view), and none
//! of it casts shadows. (Hiding far tiles by toggling their visibility cost more than drawing
//! them: it hitched as tiles came and went.) Placement is deterministic, on
//! gentle, dry ground away from roads and structures.

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

pub struct ScatterPlugin;

impl Plugin for ScatterPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_scatter);
    }
}

const TILE: f32 = 50.0;
/// Slots per square metre of ground; one in `PEBBLE_EVERY` gets a pebble, one in `SHRUB_EVERY` a shrub.
const GRASS_DENSITY: f32 = 0.2;
const PEBBLE_EVERY: u32 = 17;
const SHRUB_EVERY: u32 = 71;

fn hash(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

#[derive(Default)]
struct Builder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
}

impl Builder {
    fn tri(&mut self, p: [Vec3; 3], n: Vec3, c: [Color; 3]) {
        for (v, c) in p.iter().zip(c) {
            self.positions.push(v.to_array());
            self.normals.push(n.to_array());
            self.colors.push(c.to_linear().to_f32_array());
        }
    }

    fn mesh(self) -> Mesh {
        let count = self.positions.len() as u32;
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
            .with_inserted_indices(Indices::U32((0..count).collect()))
    }

    /// A pebble or a shrub: a squashed, jittered octahedron.
    fn lump(&mut self, at: Vec3, size: Vec3, color: Vec3, seed: u32, mossy: bool) {
        let j = |k: u32| 0.75 + 0.5 * hash(seed + k);
        let ring: Vec<Vec3> = (0..5)
            .map(|i| {
                let a = (i as f32 + hash(seed + 20 + i) * 0.5) / 5.0 * core::f32::consts::TAU;
                Vec3::new(a.cos() * size.x * j(i), size.y * 0.35 * j(i + 10), a.sin() * size.z * j(i + 5))
            })
            .collect();
        let top = at + Vec3::Y * size.y * j(30);
        let bottom = at - Vec3::Y * size.y * 0.2;
        for i in 0..5 {
            let (a, b) = (at + ring[i], at + ring[(i + 1) % 5]);
            for (p, up) in [([a, b, top], true), ([b, a, bottom], false)] {
                let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                let shade = 0.85 + 0.3 * hash(seed + 40 + i as u32 * 2 + up as u32);
                let mut c = color * shade;
                if mossy && up {
                    c = c.lerp(Vec3::new(0.40, 0.50, 0.30), 0.4);
                }
                let c = Color::srgb(c.x, c.y, c.z);
                self.tri(p, n, [c, c, c]);
            }
        }
    }
}

/// Distance from `p` to the polyline `points`.
fn to_path(p: Vec2, points: &[[f32; 2]]) -> f32 {
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (Vec2::from(w[0]), Vec2::from(w[1]));
            let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-6)).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f32::INFINITY, f32::min)
}

fn spawn_scatter(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        // No shine: at a grazing angle it'd turn them sky-blue.
        reflectance: 0.0,
        // The lumps' triangles aren't all wound the same way round.
        cull_mode: None,
        ..default()
    });
    let map = shared::map::map();
    let half = map.half_size;
    let roads: Vec<(&[[f32; 2]], f32)> = map
        .features
        .iter()
        .filter_map(|f| match f {
            shared::map::Feature::Road { points, width } => Some((points.as_slice(), *width)),
            _ => None,
        })
        .collect();
    let blocks = shared::movement::level_blocks();
    let tiles = (2.0 * half / TILE).ceil() as i32;
    let per_tile = (TILE * TILE * GRASS_DENSITY) as u32;
    for tx in 0..tiles {
        for tz in 0..tiles {
            let origin = Vec2::new(-half + tx as f32 * TILE, -half + tz as f32 * TILE);
            let mut b = Builder::default();
            for k in 0..per_tile {
                // Only the slots that get something (the rest were grass tufts once; keeping the
                // slots keeps the placement).
                if k % SHRUB_EVERY != 0 && k % PEBBLE_EVERY != 0 {
                    continue;
                }
                let seed = ((tx * tiles + tz) as u32).wrapping_mul(100_003).wrapping_add(k * 7);
                let p2 = origin + Vec2::new(hash(seed), hash(seed + 1)) * TILE;
                // Not up the edge of the map, in water, on roads, or in / right next to blocks.
                if p2.x.abs() > half - 22.0 || p2.y.abs() > half - 22.0 {
                    continue;
                }
                if shared::terrain::water_level(p2.x, p2.y).is_some() {
                    continue;
                }
                if roads.iter().any(|(pts, w)| to_path(p2, pts) < w / 2.0 + 0.8) {
                    continue;
                }
                let y = shared::terrain::height(p2.x, p2.y);
                let at = Vec3::new(p2.x, y, p2.y);
                if blocks.iter().any(|bl| {
                    let a = bl.aabb();
                    at.x > a.min.x - 0.4 && at.x < a.max.x + 0.4 && at.z > a.min.z - 0.4 && at.z < a.max.z + 0.4 && a.max.y > y - 0.5
                }) {
                    continue;
                }
                // Gentle ground only (steep is rock).
                let slope = Vec2::new(
                    shared::terrain::height(p2.x + 1.0, p2.y) - shared::terrain::height(p2.x - 1.0, p2.y),
                    shared::terrain::height(p2.x, p2.y + 1.0) - shared::terrain::height(p2.x, p2.y - 1.0),
                ) / 2.0;
                let up = 1.0 / (1.0 + slope.length_squared()).sqrt();
                if up < 0.8 {
                    continue;
                }
                if k % SHRUB_EVERY == 0 {
                    let s = 0.35 + hash(seed + 3) * 0.3;
                    let green = Vec3::new(0.26, 0.40, 0.22) * (0.85 + 0.3 * hash(seed + 4));
                    b.lump(at, Vec3::new(s, s * 0.8, s), green, seed, false);
                } else {
                    let s = 0.08 + hash(seed + 3) * 0.14;
                    b.lump(at, Vec3::new(s, s * 0.6, s * 0.9), Vec3::new(0.52, 0.50, 0.46), seed, true);
                }
            }
            if b.positions.is_empty() {
                continue;
            }
            commands.spawn((
                Name::new("Ground cover"),
                Mesh3d(meshes.add(b.mesh())),
                MeshMaterial3d(material.clone()),
                Transform::default(),
                NotShadowCaster,
            ));
        }
    }
}

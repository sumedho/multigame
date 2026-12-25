//! The terrain's material: the standard one, extended by `ground.wesl` with detail worked out per
//! pixel (no extra triangles): broad lush / dry patches and finer speckle on the grass (fading out
//! with distance, so it doesn't shimmer), streaks on rock, damp ground along the water, and
//! darkening where the level's blocks stand on the ground (contact shadow, so walls and crates sit
//! in the ground instead of on it).
//!
//! The last two come from a small map baked once at startup from the level and the water (`bake`),
//! half a metre per texel: red is how open the ground is (1 = nothing nearby), green how damp.
//! It isn't updated as blocks are destroyed: rubble stays where they stood. Cosmetic only.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::image::ImageSampler;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat};
use bevy::shader::ShaderRef;

pub struct GroundPlugin;

impl Plugin for GroundPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "ground.wesl");
        app.add_plugins(MaterialPlugin::<GroundMaterial>::default());
    }
}

pub type GroundMaterial = ExtendedMaterial<StandardMaterial, GroundDetail>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct GroundDetail {
    #[uniform(100)]
    settings: GroundSettings,
    #[texture(101)]
    #[sampler(102)]
    map: Handle<Image>,
}

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
struct GroundSettings {
    /// xy: world x, z of the map's corner; z: 1 / its size (m); w: unused.
    area: Vec4,
    /// rgb: what the colour's multiplied by in the lush and the dry patches.
    lush: Vec4,
    dry: Vec4,
}

impl MaterialExtension for GroundDetail {
    fn fragment_shader() -> ShaderRef {
        "embedded://client/ground.wesl".into()
    }
}

/// The terrain's material (it takes its colours from the mesh's vertex colours).
pub fn ground_material(images: &mut Assets<Image>) -> GroundMaterial {
    let (image, origin, size) = bake();
    ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, ..default() },
        extension: GroundDetail {
            settings: GroundSettings { area: Vec4::new(origin, origin, 1.0 / size, 0.0),
                lush: crate::look::look().lush.extend(0.0),
                dry: crate::look::look().dry.extend(0.0),
            },
            map: images.add(image),
        },
    }
}

/// Metres per texel of the baked map (at most).
const TEXEL: f32 = 0.5;
const MAX_TEXELS: usize = 1024;

/// How far (m) the darkening round a block's foot reaches: a little more for tall ones.
fn reach(height: f32) -> f32 {
    0.9 + 0.25 * height.min(3.0)
}

/// How dark it gets right at a block's foot (0..1): low ones (sandbags, kerbs) less.
fn strength(height: f32) -> f32 {
    0.6 * (height / 1.5).clamp(0.35, 1.0)
}

/// Bake the ground map: (image, world x/z of its corner, its size in metres).
fn bake() -> (Image, f32, f32) {
    let g = shared::terrain::grid();
    let size = (g.n - 1) as f32 * g.cell;
    let res = ((size / TEXEL).ceil() as usize).clamp(16, MAX_TEXELS);
    let texel = size / res as f32;
    let at = |i: usize| g.origin + (i as f32 + 0.5) * texel;

    // Contact shadow round every block standing on the ground.
    let mut occlusion = vec![0f32; res * res];
    for b in shared::level::blocks() {
        let ground = g.height(b.center.x, b.center.z);
        if b.center.y - b.half_size.y > ground + 0.6 {
            continue;
        }
        let height = b.center.y + b.half_size.y - ground;
        if height <= 0.05 {
            continue;
        }
        let (reach, strength) = (reach(height), strength(height));
        let lo = Vec2::new(b.center.x - b.half_size.x, b.center.z - b.half_size.z);
        let hi = Vec2::new(b.center.x + b.half_size.x, b.center.z + b.half_size.z);
        let index = |v: f32| (((v - g.origin) / texel).floor().max(0.0) as usize).min(res - 1);
        for ix in index(lo.x - reach)..=index(hi.x + reach) {
            for iz in index(lo.y - reach)..=index(hi.y + reach) {
                let p = Vec2::new(at(ix), at(iz));
                let d = (lo - p).max(p - hi).max(Vec2::ZERO).length();
                if d < reach {
                    let o = strength * (1.0 - d / reach).powi(2);
                    let cell = &mut occlusion[iz * res + ix];
                    *cell = cell.max(o);
                }
            }
        }
    }

    let mut data = Vec::with_capacity(res * res * 4);
    for iz in 0..res {
        for ix in 0..res {
            let (x, z) = (at(ix), at(iz));
            // Damp within a metre or so above the water line (and under it).
            let wx = (((x - g.origin) / g.cell).round().max(0.0) as usize).min(g.n - 1);
            let wz = (((z - g.origin) / g.cell).round().max(0.0) as usize).min(g.n - 1);
            let level = g.water[wx * g.n + wz];
            let damp = if level.is_finite() {
                let above = g.height(x, z) - level;
                1.0 - ((above - 0.1) / 1.2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let open = 1.0 - occlusion[iz * res + ix];
            data.extend_from_slice(&[(open * 255.0) as u8, (damp * 255.0) as u8, 0, 255]);
        }
    }
    let mut image = Image::new(
        Extent3d { width: res as u32, height: res as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    (image, g.origin, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_darken_the_ground_round_their_feet() {
        let (image, origin, size) = bake();
        let res = image.width() as usize;
        let data = image.data.as_ref().unwrap();
        let open = |x: f32, z: f32| {
            let ix = ((x - origin) / size * res as f32) as usize;
            let iz = ((z - origin) / size * res as f32) as usize;
            data[(iz * res + ix) * 4]
        };
        // The ground right beside a wall standing on the ground is darkened.
        let g = shared::terrain::grid();
        let b = shared::level::blocks()
            .into_iter()
            .find(|b| b.half_size.x > 1.0 && b.half_size.y > 0.5 && b.center.y - b.half_size.y <= g.height(b.center.x, b.center.z) + 0.1)
            .expect("a wall on the ground");
        let edge = b.center.x + b.half_size.x + 0.3;
        assert!(open(edge, b.center.z) < 220, "no contact shadow beside {:?}", b.center);
        // Open ground far from everything is untouched.
        assert!(data.chunks(4).any(|t| t[0] == 255));
    }
}

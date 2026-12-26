//! The terrain's material, in the manner of Battlefield 1942: the whole map is painted once, softly
//! and at a coarse scale, and a fine repeating texture gives it grain close up. No extra triangles
//! and nothing standing on it. `ground.wesl` puts it together, extending the standard material.
//!
//! - **The paint** (`bake`, about half a metre per texel, from the level and the terrain): red is
//!   how open the ground is (1 = nothing nearby; the contact shadow round the blocks' feet), green
//!   how near the water's level, blue how worn to bare earth (round buildings, flags, where
//!   vehicles stand), alpha the roads (1 on the centre line, falling to 0 `ROAD_REACH` away, so the
//!   shader can draw ruts). It isn't updated as blocks are destroyed: rubble stays there.
//! - **The grain** (`detail`, a few metres across, repeating, with mipmaps so it fades out with
//!   distance instead of shimmering): red grass blades, green earth and pebbles, blue rock, alpha
//!   soft blotches (also stretched over tens of metres, to break up the paint's edges).
//!
//! Colours come from the map's `Look`. Cosmetic only.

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
    #[texture(103)]
    #[sampler(104)]
    detail: Handle<Image>,
}

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
struct GroundSettings {
    /// xy: world x, z of the map's corner; z: 1 / its size (m); w: how far above the
    /// water (m) the paint's green runs out.
    area: Vec4,
    /// rgb: what the colour's multiplied by in the lush and the dry patches. (`lush.w`: and where
    /// it's damp. `dry.w`: how much more of the open ground is bare.)
    lush: Vec4,
    dry: Vec4,
    /// rgb: linear colours.
    dirt: Vec4,
    road: Vec4,
    sand: Vec4,
    rock: [Vec4; 2],
    /// x: how much the drifting clouds' shadows darken the ground.
    clouds: Vec4,
}

impl MaterialExtension for GroundDetail {
    fn fragment_shader() -> ShaderRef {
        "embedded://client/ground.wesl".into()
    }
}

/// The terrain's material (it takes its colours from the mesh's vertex colours).
pub fn ground_material(images: &mut Assets<Image>) -> GroundMaterial {
    let look = crate::look::look();
    let linear = |c: Vec3| Color::srgb(c.x, c.y, c.z).to_linear().to_vec4();
    let (image, origin, size) = bake();
    ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: if crate::look::look().storm { 0.8 } else { 1.0 }, ..default() },
        extension: GroundDetail {
            settings: GroundSettings { area: Vec4::new(origin, origin, 1.0 / size, look.beach),
                lush: look.lush.extend(look.damp),
                dry: look.dry.extend(look.bare),
                dirt: linear(look.dirt),
                road: linear(look.road),
                sand: linear(look.sand),
                rock: look.rock.map(linear),
                clouds: Vec4::new(look.cloud_shadows, 0.0, 0.0, 0.0),
            },
            map: images.add(image),
            detail: images.add(detail()),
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

/// How far from its centre line a road's paint reaches, in half-widths of the road.
const ROAD_REACH: f32 = 1.35;

/// How far (m) the ground is worn round a block of this kind standing on it (0 = not at all).
fn worn_reach(b: &shared::level::Block, height: f32) -> f32 {
    match b.palette {
        shared::level::PALETTE_ROCK => 0.0,
        shared::level::PALETTE_TRUNK => 1.4,
        shared::level::PALETTE_SANDBAGS => 1.8,
        _ if height < 0.5 => 1.0,
        _ => 3.6,
    }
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
    // Bare earth: round the same blocks, the flags, and where vehicles stand and are repaired.
    let mut worn = vec![0f32; res * res];
    let index = |v: f32| (((v - g.origin) / texel).floor().max(0.0) as usize).min(res - 1);
    let mut wear = |lo: Vec2, hi: Vec2, reach: f32, most: f32| {
        for ix in index(lo.x - reach)..=index(hi.x + reach) {
            for iz in index(lo.y - reach)..=index(hi.y + reach) {
                let p = Vec2::new(at(ix), at(iz));
                let d = (lo - p).max(p - hi).max(Vec2::ZERO).length();
                let cell = &mut worn[iz * res + ix];
                *cell = cell.max(most * (1.0 - d / reach));
            }
        }
    };
    for p in shared::conquest::points() {
        let c = Vec2::new(p.pos.x, p.pos.z);
        wear(c, c, p.radius * 1.1, 1.0);
    }
    for v in &shared::map::map().vehicles {
        let c = Vec2::new(v.x, v.z);
        wear(c, c, 5.5, 0.9);
    }
    for s in shared::supply::supplies().iter().filter(|s| s.kind == shared::map::SupplyKind::Pad) {
        let c = Vec2::new(s.pos.x, s.pos.z);
        wear(c, c, shared::supply::PAD_RADIUS + 4.0, 1.0);
    }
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
        let around = worn_reach(&b, height);
        if around > 0.0 {
            wear(lo, hi, around, 0.85);
        }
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
            // How near the water's level: 1 at it (and under it), 0 `Look::beach` metres and more above.
            let wx = (((x - g.origin) / g.cell).round().max(0.0) as usize).min(g.n - 1);
            let wz = (((z - g.origin) / g.cell).round().max(0.0) as usize).min(g.n - 1);
            let level = g.water[wx * g.n + wz];
            let shore = if level.is_finite() {
                let above = g.height(x, z) - level;
                1.0 - (above / crate::look::look().beach).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let road = shared::map::map()
                .features
                .iter()
                .filter_map(|f| match f {
                    shared::map::Feature::Road { points, width } => {
                        Some(1.0 - shared::terrain::path_distance(points, x, z).0 / (width * 0.5 * ROAD_REACH))
                    }
                    _ => None,
                })
                .fold(0.0f32, f32::max);
            let open = 1.0 - occlusion[iz * res + ix];
            data.extend_from_slice(&[(open * 255.0) as u8, (shore * 255.0) as u8, (worn[iz * res + ix].clamp(0.0, 1.0) * 255.0) as u8, (road * 255.0) as u8]);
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

/// Texels across the grain texture.
const GRAIN: usize = 512;

/// The grain texture: see the top of the file. Each channel averages a half.
fn detail() -> Image {
    use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSamplerDescriptor};
    const N: i32 = GRAIN as i32;
    let hash = |x: i32, y: i32, seed: u32| {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B9) ^ (y as u32).wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 13;
        h = h.wrapping_mul(0x297A_2D39);
        h ^= h >> 16;
        (h & 0xFFFF) as f32 / 65535.0
    };
    // Smooth noise with `period` cells across the texture, so it repeats without a seam.
    let noise = |x: i32, y: i32, period: i32, seed: u32| {
        let at = |v: i32| v as f32 * period as f32 / N as f32;
        let (fx, fy) = (at(x), at(y));
        let (ix, iy) = (fx.floor() as i32, fy.floor() as i32);
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let (tx, ty) = (ease(fx.fract()), ease(fy.fract()));
        let h = |dx: i32, dy: i32| hash((ix + dx).rem_euclid(period), (iy + dy).rem_euclid(period), seed);
        h(0, 0).lerp(h(1, 0), tx).lerp(h(0, 1).lerp(h(1, 1), tx), ty)
    };
    let layers = |x: i32, y: i32, first: i32, count: i32, seed: u32| {
        let (mut sum, mut all) = (0.0, 0.0);
        for o in 0..count {
            let amp = 0.6f32.powi(o);
            sum += amp * noise(x, y, first << o, seed + o as u32);
            all += amp;
        }
        sum / all
    };
    let mut channels = [(); 4].map(|_| vec![0f32; GRAIN * GRAIN]);
    for y in 0..N {
        for x in 0..N {
            let i = (y * N + x) as usize;
            channels[0][i] = layers(x, y, 24, 3, 1) * 0.7;
            channels[1][i] = layers(x, y, 8, 6, 11);
            // Rock: creased (folded noise), with a finer grain.
            channels[2][i] = (layers(x, y, 5, 4, 21) * 2.0 - 1.0).abs().sqrt() * 0.7 + layers(x, y, 40, 3, 31) * 0.5;
            channels[3][i] = layers(x, y, 4, 5, 41);
        }
    }
    let r = |i: i32, k: i32| hash(i, k, 77);
    let index = |x: f32, y: f32| ((y.floor() as i32).rem_euclid(N) * N + (x.floor() as i32).rem_euclid(N)) as usize;
    // Grass: short strokes every which way, some light, some dark.
    for i in 0..9000 {
        let (mut x, mut y) = (r(i, 0) * N as f32, r(i, 1) * N as f32);
        let mut a = r(i, 2) * core::f32::consts::TAU;
        let (length, tone, bend) = (8.0 + r(i, 3) * 16.0, 0.1 + r(i, 4) * 0.8, (r(i, 5) - 0.5) * 0.08);
        for step in 0..length as i32 {
            let k = 0.6 * (1.0 - step as f32 / length);
            for (dx, dy) in [(0.0, 0.0), (1.0, 0.0)] {
                let cell = &mut channels[0][index(x + dx, y + dy)];
                *cell = cell.lerp(tone, k);
            }
            a += bend;
            x += a.cos();
            y += a.sin();
        }
    }
    // Earth: pebbles, lit from one side.
    for i in 0..420 {
        let (cx, cy) = (r(i, 10) * N as f32, r(i, 11) * N as f32);
        let radius = 1.5 + r(i, 12).powi(3) * 6.0;
        let tone = 0.55 + r(i, 13) * 0.3;
        let reach = radius.ceil() as i32 + 1;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (fx, fy) = (dx as f32, dy as f32);
                let d = (fx * fx + fy * fy).sqrt() / radius;
                if d < 1.0 {
                    channels[1][index(cx + fx, cy + fy)] = tone - 0.28 * (fx + fy) / radius * d;
                }
            }
        }
    }
    // Stretch each to average a half and use the range.
    for c in &mut channels {
        let mean = c.iter().sum::<f32>() / c.len() as f32;
        let spread = (c.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / c.len() as f32).sqrt().max(1e-3);
        c.iter_mut().for_each(|v| *v = (0.5 + (*v - mean) / spread * 0.18).clamp(0.0, 1.0));
    }
    // With its mipmaps, each the average of the last.
    let mut data = Vec::with_capacity(GRAIN * GRAIN * 4 * 4 / 3 + 4);
    let mut size = GRAIN;
    let mut levels = 0;
    loop {
        for i in 0..size * size {
            data.extend(channels.iter().map(|c| (c[i] * 255.0).round() as u8));
        }
        levels += 1;
        if size == 1 {
            break;
        }
        let half = size / 2;
        for c in &mut channels {
            *c = (0..half * half)
                .map(|i| {
                    let (x, y) = (i % half * 2, i / half * 2);
                    (c[y * size + x] + c[y * size + x + 1] + c[(y + 1) * size + x] + c[(y + 1) * size + x + 1]) / 4.0
                })
                .collect();
        }
        size = half;
    }
    let mut image = Image::new_uninit(
        Extent3d { width: GRAIN as u32, height: GRAIN as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = levels;
    image.data = Some(data);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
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

    #[test]
    fn roads_and_flags_are_worn() {
        let (image, origin, size) = bake();
        let res = image.width() as usize;
        let data = image.data.as_ref().unwrap();
        let at = |x: f32, z: f32, channel: usize| {
            let t = |v: f32| ((v - origin) / size * res as f32) as usize;
            data[(t(z) * res + t(x)) * 4 + channel]
        };
        let road = shared::map::map().features.iter().find_map(|f| match f {
            shared::map::Feature::Road { points, .. } => Some(points[1]),
            _ => None,
        });
        let [x, z] = road.expect("a road");
        assert!(at(x, z, 3) > 220, "no road at {x}, {z}");
        let flag = shared::conquest::points()[0].pos;
        assert!(at(flag.x, flag.z, 2) > 200, "no worn ground at the flag");
        // Most of the map is neither.
        let plain = data.chunks(4).filter(|t| t[2] == 0 && t[3] == 0).count();
        assert!(plain * 2 > res * res, "only {plain} of {} texels are plain ground", res * res);
    }

    #[test]
    fn the_grain_keeps_the_grounds_brightness() {
        let image = detail();
        let data = image.data.as_ref().unwrap();
        assert_eq!(image.texture_descriptor.mip_level_count, 10);
        assert_eq!(data.len(), (0..10).map(|l| (GRAIN >> l) * (GRAIN >> l) * 4).sum::<usize>());
        // The last level is the average of it all.
        for c in &data[data.len() - 4..] {
            assert!((118..=138).contains(c), "averages {c}");
        }
    }
}

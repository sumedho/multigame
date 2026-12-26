//! A thunderstorm (`Look::storm`): rain round the camera, and lightning out at sea with its thunder
//! following at the speed of sound. Cosmetic only.
//!
//! - **Rain** (`rain.wesl`): one mesh of streaks and splashes that the vertex shader wraps round the
//!   camera. It's kept out from under roofs by a picture of how high the ground, water and roofs
//!   are (`shelter`), which also puts the splashes where the drops land.
//! - **Lightning**: a jagged bolt well outside the map, a flash inside the clouds (`SkyMaterial::
//!   flash`) and a little on the ground. Two soft pulses, seconds apart from the next: never a
//!   strobe, and never enough to blind anyone.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat};
use bevy::shader::ShaderRef;
use core::f32::consts::TAU;

use crate::clouds::Facets;
use crate::look::look;
use crate::sky::{SkyMaterial, hash};
use crate::sound::{PlaySfx, Sfx};
use crate::story::Story;

pub struct StormPlugin;

impl Plugin for StormPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "rain.wesl");
        app.add_plugins(MaterialPlugin::<RainMaterial>::default());
        if look().storm {
            app.add_systems(Startup, (spawn_rain, spawn_bolts)).add_systems(Update, lightning);
        }
    }
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct RainMaterial {
    /// x: the map's half size (the picture covers it); y, z: the picture's lowest height and range.
    #[uniform(0)]
    settings: Vec4,
    #[texture(1, visibility(vertex))]
    shelter: Handle<Image>,
}

impl Material for RainMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://client/rain.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://client/rain.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

const DROPS: u32 = 2_400;
const SPLASHES: u32 = 420;
/// The heights the picture can hold (m).
const LOWEST: f32 = -20.0;
const RANGE: f32 = 80.0;

/// Where rain stops: the ground, the water or the highest roof, for every square metre of the map.
fn shelter_heights() -> (usize, Vec<f32>) {
    let half = shared::map::map().half_size;
    let n = (half * 2.0) as usize;
    let mut top: Vec<f32> = (0..n * n)
        .map(|i| {
            let (x, z) = ((i % n) as f32 + 0.5 - half, (i / n) as f32 + 0.5 - half);
            let ground = shared::terrain::height(x, z);
            shared::terrain::water_level(x, z).map_or(ground, |w| ground.max(w))
        })
        .collect();
    let cell = |v: f32| ((v + half).floor().max(0.0) as usize).min(n - 1);
    for b in shared::movement::level_blocks() {
        let (lo, hi) = (b.center - b.half_size, b.center + b.half_size);
        // Things too thin to shelter under (railings, trunks) don't count.
        if b.half_size.x.min(b.half_size.z) < 0.5 {
            continue;
        }
        for z in cell(lo.z)..=cell(hi.z - 0.01) {
            for x in cell(lo.x)..=cell(hi.x - 0.01) {
                let t = &mut top[z * n + x];
                *t = t.max(hi.y);
            }
        }
    }
    (n, top)
}

fn shelter() -> Image {
    let (n, heights) = shelter_heights();
    // 16 bits over two channels.
    let data = heights
        .iter()
        .flat_map(|h| {
            let v = (((h - LOWEST) / RANGE).clamp(0.0, 1.0) * 65_535.0) as u16;
            [(v >> 8) as u8, v as u8, 0, 255]
        })
        .collect();
    let size = Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 1 };
    Image::new(size, TextureDimension::D2, data, TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD)
}

/// A quad for each drop and splash. Where it is and what it looks like is up to the shader: the
/// position is its place in the box (0..1), the normal its own number and whether it's a splash,
/// and the UV which corner this is.
fn rain_mesh() -> Mesh {
    let (mut positions, mut normals, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for i in 0..DROPS + SPLASHES {
        let r = |k: u32| hash(i * 7 + k + 20_000);
        let first = positions.len() as u32;
        for corner in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
            positions.push([r(0), r(1), r(2)]);
            normals.push([r(3), if i < DROPS { 0.0 } else { 1.0 }, 0.0]);
            uvs.push(corner);
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices))
}

fn spawn_rain(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<RainMaterial>>, mut images: ResMut<Assets<Image>>) {
    let material = RainMaterial { settings: Vec4::new(shared::map::map().half_size, LOWEST, RANGE, 0.0), shelter: images.add(shelter()) };
    commands.spawn((
        Name::new("Rain"),
        Mesh3d(meshes.add(rain_mesh())),
        MeshMaterial3d(materials.add(material)),
        Transform::default(),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// One of the bolts, by number (hidden but for a moment).
#[derive(Component)]
struct Bolt(u32);

const BOLTS: u32 = 5;
/// How high the clouds are where it comes from (m).
const CLOUDS: f32 = 330.0;

/// A jagged ribbon from the clouds down to the sea at the origin, with a few branches, facing +z.
fn bolt(seed: u32) -> Mesh {
    let mut out = Facets::default();
    let mut k = seed * 1_000;
    let mut next = || {
        k += 1;
        hash(k) - 0.5
    };
    let mut strand = |from: Vec3, to: Vec3, wide: f32, steps: usize| -> Vec<Vec3> {
        let sway = from.distance(to) * 0.11;
        let path: Vec<Vec3> = (0..=steps)
            .map(|i| {
                let t = i as f32 / steps as f32;
                let loose = (t * (1.0 - t) * 4.0).sqrt();
                from.lerp(to, t) + Vec3::new(next(), next() * 0.4, next()) * sway * loose
            })
            .collect();
        for (i, w) in path.windows(2).enumerate() {
            let half = |i: usize| Vec3::X * wide * (1.0 - 0.6 * i as f32 / steps as f32);
            let (a, b) = (half(i), half(i + 1));
            let c = LinearRgba::rgb(15.0, 18.0, 28.0);
            out.tri([w[0] - a, w[0] + a, w[1] + b], c);
            out.tri([w[0] - a, w[1] + b, w[1] - b], c);
        }
        path
    };
    let trunk = strand(Vec3::new(40.0 * (hash(seed + 5) - 0.5), CLOUDS, 0.0), Vec3::ZERO, 1.5, 17);
    for i in 0..4u32 {
        let from = trunk[3 + i as usize * 3];
        let side = if (seed + i).is_multiple_of(2) { 1.0 } else { -1.0 };
        let long = 45.0 + 50.0 * hash(seed * 9 + i);
        strand(from, from + Vec3::new(side * long * 0.8, -long, 0.0), 0.6, 6);
    }
    out.mesh()
}

fn spawn_bolts(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let material = materials.add(crate::clouds::facet_material());
    for i in 0..BOLTS {
        commands.spawn((Name::new("Lightning"), Bolt(i), Mesh3d(meshes.add(bolt(i + 1))), MeshMaterial3d(material.clone()), Visibility::Hidden, NotShadowCaster, NotShadowReceiver));
    }
}

/// How bright a flash is `age` seconds in (0..1): a pulse and a weaker second one.
fn flash(age: f32) -> f32 {
    let pulse = |t: f32, fall: f32| if t < 0.0 { 0.0 } else { (t / 0.03).min(1.0) * (-t * fall).exp() };
    pulse(age, 8.0).max(0.7 * pulse(age - 0.24, 4.5))
}

struct Strike {
    age: f32,
    /// How long until the next one, from the start of this one.
    next: f32,
    at: Vec3,
    /// Lit up inside the clouds only, without a bolt.
    sheet: bool,
    count: u32,
}

impl Default for Strike {
    fn default() -> Self {
        Self { age: 100.0, next: 104.0, at: Vec3::ZERO, sheet: true, count: 0 }
    }
}

#[allow(clippy::too_many_arguments)]
fn lightning(
    time: Res<Time>,
    story: Res<Story>,
    mut strike: Local<Strike>,
    skies: Query<&MeshMaterial3d<SkyMaterial>>,
    mut sky_materials: ResMut<Assets<SkyMaterial>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut usual: Local<Option<f32>>,
    mut bolts: Query<(&Bolt, &mut Visibility, &mut Transform)>,
    mut out: MessageWriter<PlaySfx>,
) {
    let usual = *usual.get_or_insert(ambient.brightness);
    strike.age += time.delta_secs();
    if strike.age >= strike.next {
        let count = strike.count + 1;
        let r = |k: u32| hash(count * 17 + k + 4_000);
        // Out at sea all round, well clear of the land and this side of the mountains.
        let (a, d) = (r(0) * TAU, 370.0 + 70.0 * r(1));
        // (Never less than 9 s apart. In a round's last push, not much more, and hardly ever
        // without a bolt.)
        let (more, sheets) = if story.last_push { (3.0, 0.1) } else { (13.0, 0.35) };
        *strike = Strike { age: 0.0, next: 9.0 + more * r(2), at: Vec3::new(a.cos() * d, 0.0, a.sin() * d), sheet: r(3) < sheets, count };
        // (The mixer holds it back until the sound's had time to get here.)
        let volume = if strike.sheet { 0.45 } else { 1.0 } * (0.8 + 0.4 * r(4));
        out.write(PlaySfx::at(Sfx::Thunder, strike.at + Vec3::Y * 150.0).volume(volume).speed(0.85 + 0.25 * r(5)));
    }
    let bright = flash(strike.age) * if strike.sheet { 0.55 } else { 1.0 };
    // (Only touched while there's something to change: each change is an upload.)
    let level = if bright > 0.004 { bright } else { 0.0 };
    let brightness = usual + 900.0 * level;
    if ambient.brightness != brightness {
        ambient.brightness = brightness;
        for sky in &skies {
            if let Some(mut material) = sky_materials.get_mut(&sky.0) {
                material.flash(level, strike.at.xz().normalize_or_zero());
            }
        }
    }
    for (Bolt(i), mut visibility, mut t) in &mut bolts {
        let on = !strike.sheet && i % BOLTS == strike.count % BOLTS && (strike.age < 0.13 || (0.24..0.42).contains(&strike.age));
        let wanted = if on { Visibility::Inherited } else { Visibility::Hidden };
        if *visibility != wanted {
            *visibility = wanted;
            *t = Transform::from_translation(strike.at).looking_at(Vec3::ZERO, Vec3::Y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Safe for people sensitive to flashing: no more than two pulses to a strike, gone long before
    /// the next could start.
    #[test]
    fn a_flash_is_two_soft_pulses() {
        let levels: Vec<f32> = (0..3_000).map(|i| flash(i as f32 * 0.001)).collect();
        assert!(levels.iter().all(|l| (0.0..=1.0).contains(l)));
        let peaks = levels.windows(3).filter(|w| w[1] > w[0] && w[1] >= w[2]).count();
        assert!(peaks <= 2, "{peaks} pulses");
        assert!(flash(2.0) < 0.01);
    }

    #[test]
    fn roofs_keep_the_rain_off() {
        let (n, top) = shelter_heights();
        let half = shared::map::map().half_size;
        let at = |x: f32, z: f32| top[(z + half) as usize * n + (x + half) as usize];
        let mut covered = 0;
        for b in shared::movement::level_blocks().iter().filter(|b| b.half_size.x > 1.5 && b.half_size.z > 1.5) {
            assert!(at(b.center.x, b.center.z) >= b.top() - 0.01);
            covered += 1;
        }
        assert!(covered > 5);
        // Out in the open it lands on the ground.
        let t = shared::map::test_range();
        assert!((at(t.x, t.z) - t.y).abs() < 0.3);
        assert!(top.iter().all(|h| (LOWEST..LOWEST + RANGE).contains(h)), "too high or low for the picture");
    }
}

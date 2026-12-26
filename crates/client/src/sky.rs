//! The sky and the mountains round the map. Cosmetic only.
//!
//! - **Sky**: a custom material (`sky.wesl`) on the inside of a big sphere that rides along with
//!   the camera: a gradient, the sun (where the directional light comes from) with its glow and a
//!   warm haze on its side of the horizon, and drifting two-tone clouds. The fog's colour is the
//!   sky's horizon colour, so distant ground fades into it.
//! - **Mountains**: three rings of flat-shaded peaks beyond the edge of the map, so the edge reads
//!   as a valley floor among mountains rather than the end of the world. They're unlit (their
//!   facets are shaded here, from the sun's direction) and pre-hazed towards the horizon colour
//!   the further out they are; the nearest ring also takes the normal fog, like the terrain.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::player::FpsCamera;
use crate::look::look;

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "sky.wesl");
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default())
            .add_systems(Startup, spawn_mountains)
            .add_systems(Update, spawn_sky)
            .add_systems(PostUpdate, follow_camera.before(bevy::transform::TransformSystems::Propagate));
    }
}

/// Seen only through gaps low down.
const BELOW: Color = Color::srgb(0.58, 0.66, 0.70);
/// The sky sphere's radius: inside the camera's far plane (1000 m), beyond everything else.
const SKY_RADIUS: f32 = 950.0;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct SkyMaterial {
    #[uniform(0)]
    settings: SkySettings,
}

#[derive(ShaderType, Debug, Clone, Copy)]
struct SkySettings {
    zenith: Vec4,
    horizon: Vec4,
    ground: Vec4,
    sun_color: Vec4,
    sun_dir: Vec4,
    cloud_lit: Vec4,
    cloud_shade: Vec4,
    glow: Vec4,
    planet: Vec4,
    storm: Vec4,
}

impl SkyMaterial {
    /// Light the storm clouds from inside, `bright` (0..1), brightest towards `dir` (x, z).
    pub fn flash(&mut self, bright: f32, dir: Vec2) {
        self.settings.storm = Vec4::new(self.settings.storm.x, bright, dir.x, dir.y);
    }
}

impl Material for SkyMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://client/sky.wesl".into()
    }

    // Not in the depth prepass: the water reads that to see what's under it, and the sky isn't.
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

fn linear(c: Color) -> Vec4 {
    Vec4::from_array(LinearRgba::from(c).to_f32_array())
}

/// The sky's material settings.
fn sky_settings() -> SkySettings {
    let sun = look().sun.normalize();
    SkySettings {
        zenith: linear(look().zenith),
        horizon: linear(look().horizon),
        ground: linear(BELOW),
        // HDR, so the disc blooms; w: how strong the haze towards it is.
        sun_color: (look().disc_color * look().disc).extend(0.035),
        // The disc is about 1.3 degrees across.
        sun_dir: sun.extend(0.99975),
        // (Modelled clouds instead: a threshold the noise never reaches.)
        cloud_lit: linear(look().cloud[0]).with_w(if look().cumulus { 2.0 } else { look().clear }),
        cloud_shade: linear(look().cloud[1]).with_w(0.006),
        glow: look().glow,
        planet: look().planet.truncate().normalize_or_zero().extend(look().planet.w),
        storm: Vec4::new(look().storm as u8 as f32, 0.0, 0.0, 0.0),
    }
}

/// The sky sphere (kept round the camera by `follow_camera`), once the camera's there.
fn spawn_sky(
    camera: Query<Entity, Added<FpsCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
    mut commands: Commands,
) {
    for _ in &camera {
        // Seen from inside: turn the triangles round so their fronts face in.
        let mut mesh = Sphere::new(SKY_RADIUS).mesh().ico(4).expect("a valid icosphere");
        mesh.invert_winding().expect("a triangle list");
        commands.spawn((
            Name::new("Sky"),
            Sky,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(materials.add(SkyMaterial { settings: sky_settings() })),
            Transform::default(),
            NotShadowCaster,
            NotShadowReceiver,
            // (Its bounds move with it; never cull it.)
            bevy::camera::visibility::NoFrustumCulling,
        ));
    }
}

#[derive(Component)]
struct Sky;

fn follow_camera(camera: Query<&Transform, (With<FpsCamera>, Without<Sky>)>, mut sky: Query<&mut Transform, With<Sky>>) {
    let Ok(camera) = camera.single() else {
        return;
    };
    for mut t in &mut sky {
        t.translation = camera.translation;
    }
}

/// The horizon's colour in a direction (y is ignored): warmer towards the sun, as in `sky.wesl`.
pub fn horizon_towards(dir: Vec3) -> LinearRgba {
    let horizon = LinearRgba::from(look().horizon);
    let glow = look().glow;
    if glow.w == 0.0 {
        return horizon;
    }
    let mu = dir.with_y(0.0).normalize_or_zero().dot(look().sun.with_y(0.0).normalize());
    let t = glow.w * (0.5 + 0.5 * mu).powf(3.0);
    horizon.mix(&LinearRgba::rgb(glow.x, glow.y, glow.z), t)
}

/// Unlit scenery's own light: cool in the shade, warm in the sun.
pub fn baked_light(base: LinearRgba, normal: Vec3) -> LinearRgba {
    let sun = normal.dot(look().sun.normalize()).max(0.0);
    let sky = 0.5 + 0.5 * normal.y;
    let warm = LinearRgba::from(look().sun_color);
    let l = |shade: f32, warm: f32| shade * (0.5 + 0.5 * sky) + warm * sun * 1.5;
    LinearRgba::rgb(base.red * l(0.40, warm.red), base.green * l(0.38, warm.green), base.blue * l(0.58, warm.blue))
}

/// How much of a mountain's height is left in a direction: there's a gap where the landmark is.
fn gap(ring: usize, dir: Vec2) -> f32 {
    let (towards, wide, lows) = look().landmark.gap();
    let t = ((dir.angle_to(towards).abs() - wide) / 0.35).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    let low = lows[ring];
    low + (1.0 - low) * t
}

/// A ring of mountains.
struct Ring {
    /// Distance from the map's edge (the square) to the foot of the ring; `None` for a circle of
    /// `radius` instead.
    from_edge: Option<f32>,
    radius: f32,
    /// How deep the ring is (foot to crest).
    depth: f32,
    /// Crest heights: lowest, and how much higher the peaks get.
    base: f32,
    peaks: f32,
    /// How many segments round.
    segments: usize,
    /// How far towards the horizon colour (0 = not at all).
    haze: f32,
    /// Snow above this fraction of its highest possible peak.
    snow: f32,
    seed: u32,
}

const RINGS: [Ring; 3] = [
    Ring { from_edge: Some(4.0), radius: 0.0, depth: 150.0, base: 45.0, peaks: 70.0, segments: 180, haze: 0.0, snow: 2.0, seed: 1 },
    Ring { from_edge: None, radius: 470.0, depth: 150.0, base: 80.0, peaks: 130.0, segments: 140, haze: 0.6, snow: 0.7, seed: 2 },
    Ring { from_edge: None, radius: 650.0, depth: 170.0, base: 120.0, peaks: 190.0, segments: 120, haze: 0.78, snow: 0.58, seed: 3 },
];

fn spawn_mountains(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    // Colours come from the vertices; the nearest ring also takes the fog, the others are hazed.
    let material = |fog: bool| StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        fog_enabled: fog,
        cull_mode: None,
        ..default()
    };
    let near = materials.add(material(true));
    let far = materials.add(material(false));
    // On a map with a sea, the open ocean runs out from the edge instead of the nearest hills
    // (`water.rs`); the far ranges stay, across the water.
    let sea = shared::map::map().terrain.sea_level.is_some();
    for (i, ring) in RINGS.iter().enumerate() {
        // (Islands: only one ring of them.)
        if (sea && i == 0) || (look().islands && i != 2) {
            continue;
        }
        commands.spawn((
            Name::new(format!("Mountains {i}")),
            Mesh3d(meshes.add(ring_mesh(i, ring))),
            MeshMaterial3d(if i == 0 { near.clone() } else { far.clone() }),
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

pub fn hash(x: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth noise round a loop of `period` cells.
fn loop_noise(t: f32, period: u32, seed: u32) -> f32 {
    let i = t.floor() as i64;
    let f = t - t.floor();
    let at = |k: i64| hash((k.rem_euclid(period as i64) as u32).wrapping_add(seed.wrapping_mul(7919)));
    let u = f * f * (3.0 - 2.0 * f);
    at(i) * (1.0 - u) + at(i + 1) * u
}

/// Distance from the centre to the edge of the map (a square) along `dir`.
fn to_edge(dir: Vec2) -> f32 {
    shared::map::map().half_size / dir.x.abs().max(dir.y.abs())
}

fn srgb(c: Vec3) -> LinearRgba {
    Color::srgb(c.x, c.y, c.z).into()
}

fn ring_mesh(index: usize, ring: &Ring) -> Mesh {
    let n = ring.segments;
    let sun = look().sun.normalize();
    let craggy = look().craggy;
    let grass = srgb(look().mountains[0]);
    let rock = srgb(look().mountains[1]);
    let snow = LinearRgba::from(Color::srgb(0.93, 0.95, 0.98));
    // Rows from the foot up: (distance out from the foot, fraction of the crest's height).
    let rows: &[(f32, f32)] =
        if craggy { &[(0.0, -0.4), (0.22, 0.24), (0.45, 0.42), (0.72, 0.74), (1.0, 1.0)] } else { &[(0.0, -0.4), (0.45, 0.55), (1.0, 1.0)] };
    let mut grid: Vec<Vec<Vec3>> = Vec::with_capacity(n);
    for s in 0..n {
        let a = s as f32 / n as f32 * core::f32::consts::TAU;
        let dir = Vec2::new(a.cos(), a.sin());
        let foot = match ring.from_edge {
            Some(off) => to_edge(dir) + off,
            None => ring.radius,
        };
        // Peaks: big swells, then smaller ones, sharpened.
        let t = s as f32;
        let swell = loop_noise(t / n as f32 * 9.0, 9, ring.seed) * 0.6
            + loop_noise(t / n as f32 * 23.0, 23, ring.seed + 10) * 0.3
            + loop_noise(t / n as f32 * 57.0, 57, ring.seed + 20) * 0.1;
        // Islands: only the highest of it is above the sea, and the rest is well under it.
        let crest = if look().islands {
            let above = (swell - 0.56) * 260.0;
            if above < 0.0 { above * 6.0 - 15.0 } else { above }
        } else {
            ring.base + ring.peaks * swell.powf(1.6)
        };
        // Crags: neighbouring crests well apart, for a jagged skyline.
        let crag = if craggy { 0.78 + 0.5 * hash(s as u32 * 5 + ring.seed * 977) } else { 1.0 };
        let crest = crest * crag * gap(index, dir);
        let mut col = vec![Vec3::ZERO; rows.len()];
        for (r, &(out, up)) in rows.iter().enumerate() {
            // Jitter the inner rows, so the facets aren't regular.
            let j = if craggy && r > 0 && r + 1 < rows.len() {
                (hash(s as u32 * 7 + r as u32 * 131 + ring.seed * 101) - 0.5) * 0.36
            } else if r == 1 { (hash(s as u32 * 3 + ring.seed * 101) - 0.5) * 0.3 } else { 0.0 };
            let d = foot + ring.depth * (out + j * 0.5);
            // (An island's foot is well down on the sea bed, so its shore is a clean line.)
            let y = if look().islands && r == 0 { -40.0 } else { crest * (up + j * 0.4) };
            col[r] = Vec3::new(dir.x * d, y, dir.y * d);
        }
        grid.push(col);
    }
    let top = ring.base + ring.peaks;
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    let mut tri = |p: [Vec3; 3], capped: bool| {
        let mut normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        // Facing in, towards the map.
        let centre = (p[0] + p[1] + p[2]) / 3.0;
        if normal.dot(-centre.with_y(0.0)) < 0.0 {
            normal = -normal;
        }
        let light = 0.5 + 0.55 * normal.dot(sun).max(0.0);
        let height = centre.y / top;
        let steep = 1.0 - normal.y.abs();
        let base = if capped && steep < 0.8 {
            snow
        } else if height < 0.35 && steep < 0.6 {
            grass
        } else {
            rock
        };
        let lit =
            if craggy { baked_light(base, normal) } else { LinearRgba::rgb(base.red * light, base.green * light, base.blue * light) };
        let c = lit.mix(&horizon_towards(centre), ring.haze * look().haze);
        for v in p {
            positions.push(v.to_array());
            colors.push(c.to_f32_array());
        }
    };
    for s in 0..n {
        let (a, b) = (&grid[s], &grid[(s + 1) % n]);
        let last = rows.len() - 1;
        // Snow on the top row of a column whose crests are both high: whole quads, not teeth.
        let capped = a[last].y.min(b[last].y) > ring.snow * top;
        for r in 0..last {
            tri([a[r], b[r], a[r + 1]], capped && r + 1 == last);
            tri([b[r], b[r + 1], a[r + 1]], capped && r + 1 == last);
        }
    }
    let count = positions.len() as u32;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; count as usize])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32((0..count).collect()))
}

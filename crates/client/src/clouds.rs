//! Modelled clouds: heaps of flat-bottomed low-poly lumps, gold where the sun catches them and
//! violet underneath. Cosmetic only, and only on maps whose look asks for them (`Look::cumulus`).
//!
//! Their light is baked into the vertex colours (they're unlit), so they cost next to nothing. All
//! of them are one mesh, which sways slowly about the vertical (turning right round would put
//! their lit sides away from the sun) and mostly keeps up with the camera, so they stay inside
//! the sky's sphere.

use bevy::asset::RenderAssetUsages;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;

use crate::look::look;
use crate::player::FpsCamera;
use crate::sky::{hash, horizon_towards};

pub struct CloudsPlugin;

impl Plugin for CloudsPlugin {
    fn build(&self, app: &mut App) {
        if look().cumulus {
            app.add_systems(Startup, spawn).add_systems(Update, drift);
        }
    }
}

#[derive(Component)]
struct Clouds;

/// Triangles with a colour each, for scenery that carries its own light.
#[derive(Default)]
pub struct Facets {
    positions: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
}

impl Facets {
    pub fn tri(&mut self, p: [Vec3; 3], c: LinearRgba) {
        for v in p {
            self.positions.push(v.to_array());
            self.colors.push(c.to_f32_array());
        }
    }

    /// A triangle with a colour at each corner.
    pub fn shaded(&mut self, p: [Vec3; 3], c: [LinearRgba; 3]) {
        for (v, c) in p.into_iter().zip(c) {
            self.positions.push(v.to_array());
            self.colors.push(c.to_f32_array());
        }
    }

    pub fn mesh(self) -> Mesh {
        let n = self.positions.len();
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; n])
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
    }
}

/// The material for `Facets`: just the vertex colours, and no fog (it's baked in).
pub fn facet_material() -> StandardMaterial {
    StandardMaterial { base_color: Color::WHITE, unlit: true, fog_enabled: false, cull_mode: None, ..default() }
}

/// A lumpy ball's triangles: radius about 1, with its underside pressed flat at `floor`.
pub fn lump(detail: u32, seed: u32, floor: f32) -> Vec<[Vec3; 3]> {
    let ball = Sphere::new(1.0).mesh().ico(detail).expect("a valid icosphere");
    let at: Vec<Vec3> = ball.attribute(Mesh::ATTRIBUTE_POSITION).and_then(|a| a.as_float3()).expect("positions").iter().map(|p| Vec3::from(*p)).collect();
    // The same corner is several vertices, so its bump goes by where it is, not its number.
    let bump = |p: Vec3| {
        let q = (p * 50.0).round().as_ivec3();
        let key = (q.x as u32).wrapping_mul(73) ^ (q.y as u32).wrapping_mul(1_931) ^ (q.z as u32).wrapping_mul(17_389);
        let p = p * (0.86 + 0.28 * hash(key.wrapping_add(seed.wrapping_mul(7_717))));
        p.with_y(p.y.max(floor))
    };
    let indices: Vec<usize> = ball.indices().expect("indexed").iter().collect();
    indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| bump(at[i]))).collect()
}

/// One cloud's lumps, added to `out`: `size` is half its length (m).
fn cloud(out: &mut Facets, centre: Vec3, size: f32, seed: u32) {
    let sun = look().sun.normalize();
    let [lit, shade] = look().cloud.map(LinearRgba::from);
    let r = |k: u32| hash(seed.wrapping_mul(613).wrapping_add(k));
    let turn = Quat::from_rotation_y(r(0) * core::f32::consts::TAU);
    let count = 7 + (r(1) * 5.0) as u32;
    let haze = ((centre.xz().length() - 200.0) / 900.0).clamp(0.05, 0.55);
    let horizon = horizon_towards(centre);
    // Near the sun, light comes through them.
    let near_sun = centre.normalize().dot(sun).max(0.0).powi(6);
    let mut heap = Vec::new();
    for i in 0..count {
        // Biggest in the middle, tailing off along the length.
        let along = (i as f32 + 0.5) / count as f32 * 2.0 - 1.0;
        let k = 10 + i * 5;
        let big = size * (0.16 + 0.34 * (1.0 - along * along) * (0.6 + 0.6 * r(k)));
        let offset = turn * Vec3::new(along * size, 0.0, (r(k + 1) - 0.5) * size * 0.5);
        let scale = Vec3::new(big * 1.15, big * (0.75 + 0.35 * r(k + 2)), big);
        heap.push((offset, scale, -0.12));
        // The middle towers up: smaller heads on top.
        if along.abs() < 0.6 {
            let up = big * (0.55 + 0.35 * r(k + 3));
            heap.push((offset + turn * Vec3::new(big * (r(k + 4) - 0.5), up, big * (r(k + 1) - 0.5) * 0.6), Vec3::splat(big * (0.5 + 0.3 * r(k + 4))), -2.0));
        }
    }
    for (i, (offset, scale, floor)) in heap.into_iter().enumerate() {
        for t in lump(2, seed * 31 + i as u32, floor) {
            let p = t.map(|v| centre + offset + v * scale);
            let mut n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            if n.dot((p[0] + p[1] + p[2]) / 3.0 - centre - offset) < 0.0 {
                n = -n;
            }
            // Sun on one side, the sky on top, and darkest underneath.
            let light = (n.dot(sun) * 0.75 + n.y * 0.35 + 0.18 + 0.5 * near_sun).clamp(0.0, 1.0);
            let bright = 1.0 + 0.7 * near_sun;
            let c = shade.mix(&lit, light);
            let c = LinearRgba::rgb(c.red * bright, c.green * bright, c.blue * bright).mix(&horizon, haze);
            out.tri(p, c);
        }
    }
}

fn spawn(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut all = Facets::default();
    // Two decks: scattered ones overhead, and a bank of big ones low over the mountains. Spread
    // evenly round the sky (golden angle), then jittered.
    let ring = |i: u32, seed: u32, near: f32, far: f32| {
        let a = i as f32 * 2.399_963 + hash(seed) * 0.6;
        let d = near + (far - near) * hash(seed + 1);
        Vec2::new(a.cos(), a.sin()) * d
    };
    // Leave the planet, the landmark and the fleets in clear view.
    let covers = |at: Vec3, dir: Vec3, angle: f32| dir != Vec3::ZERO && at.normalize().dot(dir.normalize()) > angle.cos();
    let clear = |at: Vec3| !covers(at, look().planet.truncate(), 0.42) && !covers(at, look().landmark.at(), 0.38)
        && !look().fleets.iter().any(|s| covers(at, *s, 0.24));
    for i in 0..15 {
        let seed = 100 + i * 17;
        let p = ring(i, seed, 260.0, 560.0);
        let at = Vec3::new(p.x, 270.0 + 70.0 * hash(seed + 2), p.y);
        if clear(at) {
            cloud(&mut all, at, 38.0 + 40.0 * hash(seed + 3), seed);
        }
    }
    for i in 0..20 {
        let seed = 900 + i * 23;
        let p = ring(i, seed, 640.0, 760.0);
        let at = Vec3::new(p.x, 190.0 + 70.0 * hash(seed + 2), p.y);
        if clear(at) {
            cloud(&mut all, at, 65.0 + 50.0 * hash(seed + 3), seed);
        }
    }
    commands.spawn((
        Name::new("Clouds"),
        Clouds,
        Mesh3d(meshes.add(all.mesh())),
        MeshMaterial3d(materials.add(facet_material())),
        NotShadowCaster,
        NotShadowReceiver,
        bevy::camera::visibility::NoFrustumCulling,
    ));
}

fn drift(time: Res<Time>, camera: Query<&GlobalTransform, With<FpsCamera>>, mut clouds: Query<&mut Transform, With<Clouds>>) {
    let at = camera.single().map(|c| c.translation().with_y(0.0) * 0.7).unwrap_or_default();
    for mut t in &mut clouds {
        t.translation = at;
        t.rotation = Quat::from_rotation_y(0.2 * (time.elapsed_secs() * 0.004).sin());
    }
}

//! What's left of a vehicle that's blown up (cosmetic): charred pieces of it thrown through the
//! air trailing fire, then a low burning heap under a tall column of smoke you can see from across
//! the map. The heap's too low to hide behind, since shots go through it.
//!
//! The server only says that the vehicle's gone and that something exploded; the two come
//! separately and in either order, so they're matched up here (a vehicle also goes when the round
//! resets, without a bang).

use avian3d::prelude as av;
use bevy::prelude::*;
use shared::vehicle::Vehicle;

use crate::explosions::{Blasts, Burning};

pub struct HulksPlugin;

impl Plugin for HulksPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Gone>().add_systems(Startup, init_assets).add_systems(Update, (wreck_vehicles, tumble)).add_observer(note_gone);
    }
}

/// Vehicles that have just disappeared: what, where, how fast, and how long ago.
#[derive(Resource, Default)]
struct Gone(Vec<(Vehicle, Vec3, Vec3, f32)>);

/// How long to wait for the bang (s), and how far off it may be (m).
const MATCH_SECS: f32 = 0.6;
const MATCH_RANGE: f32 = 9.0;

#[derive(Resource)]
struct HulkAssets {
    chunks: [Handle<Mesh>; 3],
    heap: Handle<Mesh>,
    char: Handle<StandardMaterial>,
}

/// A piece of wreckage: flies, bounces once or twice, lies there, then sinks away.
#[derive(Component)]
struct Wreckage {
    vel: Vec3,
    spin: Vec3,
    age: f32,
    life: f32,
    /// Half its height when lying on the ground.
    lies: f32,
    landed: bool,
}

/// The heap keeps burning this long; the pieces lie about for as long, and then sink.
const BURN_SECS: f32 = 22.0;
/// How high the heap stands (m): below the waist.
const HEAP_HEIGHT: f32 = 0.8;

fn init_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(HulkAssets {
        chunks: [(Vec3::new(0.55, 0.14, 0.9), 3), (Vec3::new(0.35, 0.3, 0.45), 4), (Vec3::new(0.12, 0.12, 0.95), 5)]
            .map(|(half, seed)| meshes.add(crate::dressing::rock_mesh(half, seed))),
        heap: meshes.add(crate::dressing::rock_mesh(Vec3::new(1.0, HEAP_HEIGHT, 1.0), 11)),
        // (Over the mesh's stony vertex colours, which this multiplies down to soot.)
        char: materials.add(StandardMaterial { base_color: Color::srgb(0.30, 0.27, 0.27), metallic: 0.3, perceptual_roughness: 0.7, ..default() }),
    });
}

fn note_gone(trigger: On<Remove<Vehicle>>, vehicles: Query<(&Vehicle, &av::Position, Option<&av::LinearVelocity>)>, mut gone: ResMut<Gone>) {
    if let Ok((kind, at, vel)) = vehicles.get(trigger.entity) {
        gone.0.push((*kind, at.0, vel.map_or(Vec3::ZERO, |v| v.0.clamp_length_max(40.0)), 0.0));
    }
}

fn wreck_vehicles(time: Res<Time>, assets: Res<HulkAssets>, mut gone: ResMut<Gone>, blasts: Res<Blasts>, mut commands: Commands) {
    let dt = time.delta_secs();
    gone.0.retain_mut(|(kind, at, vel, age)| {
        *age += dt;
        if !blasts.0.iter().any(|b| b.0.distance(*at) < MATCH_RANGE) {
            return *age < MATCH_SECS;
        }
        let half = kind.spec().half;
        let r = |k: u32| crate::sky::hash((at.x * 17.0 + at.z * 5.0).abs() as u32 * 53 + k);
        let mut throw = |i: u32, mesh: &Handle<Mesh>, size: Vec3, vel: Vec3, lies: f32, (fire, flames): (f32, f32)| {
            commands.spawn((
                Wreckage { vel, spin: Vec3::new(r(i) - 0.5, r(i + 1) - 0.5, r(i + 2) - 0.5) * 14.0, age: 0.0, life: BURN_SECS + 3.0 * r(i + 3), lies, landed: false },
                Burning { left: fire, next: 0.0, size: flames },
                Mesh3d(mesh.clone()),
                MeshMaterial3d(assets.char.clone()),
                Transform::from_translation(*at).with_scale(size),
            ));
        };
        // The hull: falls where it was, and burns.
        throw(0, &assets.heap, Vec3::new(half.x * 0.9, 1.0, half.z * 0.75), *vel * 0.6 + Vec3::Y * 2.0, HEAP_HEIGHT * 0.5, (BURN_SECS, half.x.max(1.3)));
        for i in 0..7u32 {
            let k = 10 + i * 9;
            let a = (i as f32 + r(k + 4)) / 7.0 * core::f32::consts::TAU;
            let out = Vec3::new(a.cos(), 0.0, a.sin()) * (4.0 + 7.0 * r(k + 5)) + Vec3::Y * (7.0 + 8.0 * r(k + 6));
            let size = Vec3::splat(0.7 + 0.7 * r(k + 7));
            throw(k, &assets.chunks[i as usize % 3], size, *vel * 0.7 + out, 0.0, (if i < 4 { 2.5 + 2.0 * r(k + 8) } else { 0.0 }, 0.6));
        }
        false
    });
}

fn tumble(time: Res<Time>, mut pieces: Query<(Entity, &mut Wreckage, &mut Transform)>, mut commands: Commands) {
    let dt = time.delta_secs().min(0.05);
    for (e, mut w, mut t) in &mut pieces {
        w.age += dt;
        if w.age > w.life {
            commands.entity(e).despawn();
            continue;
        }
        if w.landed {
            // Sinks out of sight at the end.
            if w.age > w.life - 2.0 {
                t.translation.y -= 0.6 * dt;
            }
            continue;
        }
        w.vel.y -= 14.0 * dt;
        t.translation += w.vel * dt;
        let spin = w.spin * dt;
        t.rotate(Quat::from_scaled_axis(spin));
        let (x, z) = (t.translation.x, t.translation.z);
        let (ground, normal) = crate::effects::facet(x, z);
        // (Into the water: under it.)
        let floor = shared::terrain::water_level(x, z).map_or(ground + w.lies * 0.5, |level| level - 1.0);
        if t.translation.y <= floor && w.vel.y < 0.0 {
            t.translation.y = floor;
            if w.vel.y < -7.0 && w.lies < 0.3 {
                w.vel = Vec3::new(w.vel.x * 0.5, -w.vel.y * 0.3, w.vel.z * 0.5);
                w.spin *= 0.6;
            } else {
                // Comes to rest lying along the ground, however it was turned.
                w.landed = true;
                let yaw = t.rotation.to_euler(EulerRot::YXZ).0;
                t.rotation = Quat::from_rotation_arc(Vec3::Y, normal) * Quat::from_rotation_y(yaw);
            }
        }
    }
}

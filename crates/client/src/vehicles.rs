//! Client-side vehicles: the buggy's model, which timeline each vehicle is on, and explosions.
//!
//! Vehicles arrive interpolated (smooth, slightly in the past). The one you're *driving* is
//! switched to the predicted timeline, so it reacts to your input immediately, and back again when
//! you get out. Interpolated vehicles are kinematic bodies (moved by the snapshots); the predicted
//! one is dynamic and simulated locally with the same code as the server.

use crate::player::LocalPlayer;
use shared::protocol::Look;
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::frame_interpolation::FrameInterpolate;
use lightyear::prediction::switch::TimelineSwitch;
use lightyear::prelude::*;
use shared::protocol::Exploded;
use shared::vehicle::*;

/// Vehicle physics bodies and which timeline each vehicle is on. Runs headless too.
pub struct VehiclesPlugin;

impl Plugin for VehiclesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (timeline_policy, body_policy)).add_observer(add_vehicle_physics);
    }
}

/// Vehicle models and explosions. Windowed clients only.
pub struct VehicleViewPlugin;

impl Plugin for VehicleViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_assets)
            .add_systems(Update, (spawn_explosions, fade_explosions, aim_turrets))
            .add_observer(add_vehicle_model);
    }
}

/// A newly replicated vehicle needs a collider (so you collide with it, and the vehicle you're
/// driving can hit it) and a body: kinematic until we drive it.
fn add_vehicle_physics(trigger: On<Add<Vehicle>>, kinds: Query<&Vehicle>, mut commands: Commands) {
    let Ok(kind) = kinds.get(trigger.entity) else {
        return;
    };
    commands.entity(trigger.entity).insert((
        vehicle_physics(*kind),
        av::RigidBody::Kinematic,
        WantPredicted(false),
        Transform::default(),
    ));
}

/// The timeline we last asked for, so we only request a switch once per change.
#[derive(Component)]
struct WantPredicted(bool);

#[derive(Resource)]
struct VehicleAssets {
    explosion: Handle<Mesh>,
    fire: Handle<StandardMaterial>,
    core: Handle<StandardMaterial>,
    smoke: Handle<StandardMaterial>,
}

/// One part of an explosion effect: a glowing fireball (with a white-hot core), then a dark puff of
/// smoke that rises and lingers after it.
#[derive(Component)]
struct Explosion {
    age: f32,
    radius: f32,
    part: Part,
}

#[derive(Clone, Copy)]
enum Part {
    Fire,
    Core,
    Smoke,
}

impl Part {
    fn secs(self) -> f32 {
        match self {
            Part::Fire => 0.7,
            Part::Core => 0.35,
            Part::Smoke => 1.4,
        }
    }
}

fn init_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(VehicleAssets {
        // Low-poly on purpose: the facets suit the look.
        explosion: meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap()),
        // Not `unlit`: an unlit material ignores `emissive`, and the emissive is what blooms.
        fire: materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.5, 0.15),
            emissive: LinearRgba::rgb(18.0, 4.5, 0.5),
            ..default()
        }),
        core: materials.add(StandardMaterial {
            base_color: Color::WHITE,
            emissive: LinearRgba::rgb(60.0, 50.0, 30.0),
            ..default()
        }),
        smoke: materials.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.31, 0.30),
            perceptual_roughness: 1.0,
            ..default()
        }),
    });
}

/// A low-poly model for a newly replicated vehicle.
fn add_vehicle_model(
    trigger: On<Add<Vehicle>>,
    kinds: Query<&Vehicle>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Ok(kind) = kinds.get(trigger.entity) else {
        return;
    };
    let mut mat = |c: Color, glow: Option<LinearRgba>| {
        materials.add(StandardMaterial {
            base_color: c,
            emissive: glow.unwrap_or(LinearRgba::BLACK),
            perceptual_roughness: 0.6,
            metallic: 0.2,
            ..default()
        })
    };
    let dark = mat(Color::srgb(0.16, 0.17, 0.2), None);
    let glow = mat(Color::srgb(0.2, 0.9, 1.0), Some(LinearRgba::rgb(0.5, 4.0, 5.0)));
    let glass = mat(Color::srgb(0.25, 0.55, 0.7), Some(LinearRgba::rgb(0.1, 0.4, 0.6)));
    let h = kind.half();

    // (size, position, material) boxes making up the hull.
    let (paint, parts): (Handle<StandardMaterial>, Vec<(Vec3, Vec3, u8)>) = match kind {
        Vehicle::Buggy => (
            mat(Color::srgb(0.85, 0.5, 0.15), None),
            vec![
                // Main hull, and a raised nose.
                (Vec3::new(h.x * 2.0, h.y * 1.2, h.z * 2.0), Vec3::new(0.0, -0.15, 0.0), 0),
                (Vec3::new(h.x * 1.6, 0.35, 0.9), Vec3::new(0.0, 0.25, -h.z + 0.45), 0),
                // Driver's seat back and dash.
                (Vec3::new(0.7, 0.6, 0.15), Vec3::new(-0.45, 0.6, 0.1), 1),
                (Vec3::new(1.8, 0.2, 0.3), Vec3::new(0.0, 0.5, -0.75), 1),
                // Roll bar over the cockpit.
                (Vec3::new(0.12, 1.0, 0.12), Vec3::new(-1.0, 0.95, 0.35), 1),
                (Vec3::new(0.12, 1.0, 0.12), Vec3::new(1.0, 0.95, 0.35), 1),
                (Vec3::new(2.12, 0.12, 0.12), Vec3::new(0.0, 1.45, 0.35), 1),
                // Gunner's rail on the back deck.
                (Vec3::new(1.6, 0.1, 0.1), Vec3::new(0.0, 1.0, h.z - 0.2), 1),
                // Glowing strips down the sides.
                (Vec3::new(0.05, 0.1, h.z * 1.8), Vec3::new(-h.x - 0.01, 0.0, 0.0), 2),
                (Vec3::new(0.05, 0.1, h.z * 1.8), Vec3::new(h.x + 0.01, 0.0, 0.0), 2),
            ],
        ),
        Vehicle::Tank => (
            mat(Color::srgb(0.42, 0.50, 0.38), None),
            vec![
                // Hull: a wide lower deck and a sloped glacis at the front.
                (Vec3::new(h.x * 2.0, h.y * 1.4, h.z * 2.0), Vec3::new(0.0, -0.2, 0.0), 0),
                (Vec3::new(h.x * 1.8, 0.4, 1.0), Vec3::new(0.0, 0.35, -h.z + 0.6), 0),
                // Side skirts.
                (Vec3::new(0.25, 0.6, h.z * 2.05), Vec3::new(-h.x - 0.05, -0.35, 0.0), 1),
                (Vec3::new(0.25, 0.6, h.z * 2.05), Vec3::new(h.x + 0.05, -0.35, 0.0), 1),
                // The gunner's hatch.
                (Vec3::new(0.7, 0.15, 0.7), Vec3::new(0.8, h.y * 0.9, 1.2), 1),
                (Vec3::new(0.05, 0.12, h.z * 1.8), Vec3::new(-h.x - 0.2, -0.2, 0.0), 2),
                (Vec3::new(0.05, 0.12, h.z * 1.8), Vec3::new(h.x + 0.2, -0.2, 0.0), 2),
                // Engine deck at the back: a raised block with two glowing exhaust vents, so the
                // chase camera's view of the tank isn't a blank slab.
                (Vec3::new(h.x * 1.6, 0.3, 1.2), Vec3::new(0.0, h.y * 0.75, h.z - 0.7), 1),
                (Vec3::new(0.9, 0.25, 0.05), Vec3::new(-0.75, 0.1, h.z + 0.01), 2),
                (Vec3::new(0.9, 0.25, 0.05), Vec3::new(0.75, 0.1, h.z + 0.01), 2),
            ],
        ),
        Vehicle::Gunship => (
            mat(Color::srgb(0.55, 0.58, 0.62), None),
            vec![
                // Fuselage, tapering tail boom, cockpit glass.
                (Vec3::new(h.x * 0.9, h.y * 1.6, h.z * 1.4), Vec3::new(0.0, 0.0, -0.4), 0),
                (Vec3::new(0.6, 0.6, h.z * 1.2), Vec3::new(0.0, 0.2, h.z * 0.75), 0),
                (Vec3::new(1.3, 0.7, 1.2), Vec3::new(0.0, 0.25, -h.z + 0.7), 3),
                // Stub wings with engine pods.
                (Vec3::new(h.x * 2.0, 0.15, 1.1), Vec3::new(0.0, 0.1, 0.2), 0),
                (Vec3::new(0.7, 0.7, 1.6), Vec3::new(-h.x + 0.2, 0.1, 0.2), 1),
                (Vec3::new(0.7, 0.7, 1.6), Vec3::new(h.x - 0.2, 0.1, 0.2), 1),
                // Glowing thrusters under the pods.
                (Vec3::new(0.5, 0.06, 1.2), Vec3::new(-h.x + 0.2, -0.27, 0.2), 2),
                (Vec3::new(0.5, 0.06, 1.2), Vec3::new(h.x - 0.2, -0.27, 0.2), 2),
                // Tail fin and the nose gun.
                (Vec3::new(0.1, 1.0, 0.8), Vec3::new(0.0, 0.8, h.z * 1.2), 0),
                (Vec3::new(0.15, 0.15, 1.0), Vec3::new(0.0, -0.7, -h.z), 1),
            ],
        ),
    };
    let material = |i: u8| match i {
        0 => paint.clone(),
        1 => dark.clone(),
        2 => glow.clone(),
        _ => glass.clone(),
    };

    commands.entity(trigger.entity).insert(Visibility::default()).with_children(|v| {
        for (size, at, m) in parts {
            v.spawn((Mesh3d(meshes.add(Cuboid::from_size(size))), MeshMaterial3d(material(m)), Transform::from_translation(at)));
        }
        // Hover pads: dark housings with glowing undersides.
        for pad in kind.spec().pads {
            let r = if *kind == Vehicle::Tank { 0.55 } else { 0.38 };
            v.spawn((Mesh3d(meshes.add(Cylinder::new(r, 0.22))), MeshMaterial3d(dark.clone()), Transform::from_translation(*pad - Vec3::Y * 0.05)));
            v.spawn((
                Mesh3d(meshes.add(Cylinder::new(r * 0.8, 0.04))),
                MeshMaterial3d(glow.clone()),
                Transform::from_translation(*pad - Vec3::Y * 0.17),
            ));
        }
        // The tank's turret turns to where its driver is aiming.
        if let (Vehicle::Tank, Some(gun)) = (kind, kind.spec().gun) {
            v.spawn((Turret, Transform::from_translation(gun.pivot), Visibility::default())).with_children(|t| {
                // Turret body, an angled front, a commander's cupola and a team-neutral glow band.
                t.spawn((Mesh3d(meshes.add(Cuboid::new(2.4, 0.85, 2.6))), MeshMaterial3d(paint.clone()), Transform::from_xyz(0.0, -0.1, 0.35)));
                t.spawn((
                    Mesh3d(meshes.add(Cuboid::new(2.0, 0.6, 0.8))),
                    MeshMaterial3d(paint.clone()),
                    Transform::from_xyz(0.0, -0.15, -1.05).with_rotation(Quat::from_rotation_x(-0.45)),
                ));
                t.spawn((Mesh3d(meshes.add(Cylinder::new(0.35, 0.35))), MeshMaterial3d(dark.clone()), Transform::from_xyz(-0.55, 0.45, 0.8)));
                t.spawn((Mesh3d(meshes.add(Cuboid::new(2.42, 0.08, 2.0))), MeshMaterial3d(glow.clone()), Transform::from_xyz(0.0, 0.05, 0.6)));
                let along = Quat::from_rotation_x(core::f32::consts::FRAC_PI_2);
                t.spawn((Barrel, Transform::default(), Visibility::default())).with_children(|b| {
                    // Mantlet, barrel and muzzle brake.
                    b.spawn((Mesh3d(meshes.add(Cuboid::new(0.7, 0.5, 0.5))), MeshMaterial3d(dark.clone()), Transform::from_xyz(0.0, 0.0, -0.2)));
                    b.spawn((
                        Mesh3d(meshes.add(Cylinder::new(0.2, gun.barrel))),
                        MeshMaterial3d(dark.clone()),
                        Transform::from_xyz(0.0, 0.0, -gun.barrel / 2.0).with_rotation(along),
                    ));
                    b.spawn((
                        Mesh3d(meshes.add(Cuboid::new(0.55, 0.4, 0.6))),
                        MeshMaterial3d(dark.clone()),
                        Transform::from_xyz(0.0, 0.0, -gun.barrel + 0.25),
                    ));
                });
            });
        }
    });
}

#[derive(Component)]
struct Turret;
#[derive(Component)]
struct Barrel;

/// Point turrets where their driver is aiming: yours from your mouse, others' from their
/// (replicated) look direction.
fn aim_turrets(
    vehicles: Query<(Entity, &Vehicle, &av::Rotation, &Children)>,
    drivers: Query<(&Seated, &Look, Has<LocalPlayer>)>,
    local_look: Res<crate::player::LocalLook>,
    mut turrets: Query<(&mut Transform, &Children), (With<Turret>, Without<Barrel>)>,
    mut barrels: Query<&mut Transform, (With<Barrel>, Without<Turret>)>,
) {
    for (vehicle, kind, rot, children) in &vehicles {
        let Some(gun) = kind.spec().gun else {
            continue;
        };
        let Some(look) = drivers
            .iter()
            .find(|(s, ..)| s.vehicle == vehicle && s.seat == Seat::Driver)
            .map(|(_, look, mine)| if mine { local_look.0 } else { *look })
        else {
            continue;
        };
        let aim = shared::vehicle::gun_aim(&gun, &look);
        // Aim in the hull's frame: yaw for the turret, pitch for the barrel.
        let local = rot.0.inverse() * aim;
        let yaw = (-local.x).atan2(-local.z);
        let pitch = local.y.clamp(-1.0, 1.0).asin();
        for child in children.iter() {
            if let Ok((mut t, turret_children)) = turrets.get_mut(child) {
                t.rotation = Quat::from_rotation_y(yaw);
                for c in turret_children.iter() {
                    if let Ok(mut b) = barrels.get_mut(c) {
                        b.rotation = Quat::from_rotation_x(pitch);
                    }
                }
            }
        }
    }
}

/// Predict the vehicle we're driving; interpolate the rest.
fn timeline_policy(
    local: Query<Option<&Seated>, With<LocalPlayer>>,
    mut vehicles: Query<(Entity, &mut WantPredicted, Has<Predicted>, Has<Interpolated>), With<Vehicle>>,
    mut commands: Commands,
) {
    let driving = local
        .single()
        .ok()
        .flatten()
        .filter(|s| s.seat == Seat::Driver)
        .map(|s| s.vehicle);
    for (entity, mut want, predicted, interpolated) in &mut vehicles {
        let should = driving == Some(entity);
        if want.0 == should {
            continue;
        }
        if should && interpolated {
            info!("Driving {entity:?}: switching it to the predicted timeline");
            commands.entity(entity).insert((TimelineSwitch::to_predicted(), FrameInterpolate));
            want.0 = true;
        } else if !should && predicted {
            info!("Left {entity:?}: switching it back to interpolated");
            commands.entity(entity).insert(TimelineSwitch::to_interpolated()).remove::<FrameInterpolate>();
            want.0 = false;
        }
    }
}

/// The predicted vehicle is simulated here (dynamic); interpolated ones are posed by snapshots
/// (kinematic). Only touch the body type on a change: re-inserting it rebuilds the body.
fn body_policy(
    vehicles: Query<(Entity, &av::RigidBody, Has<Predicted>), With<Vehicle>>,
    mut commands: Commands,
) {
    for (entity, body, predicted) in &vehicles {
        let wanted = if predicted { av::RigidBody::Dynamic } else { av::RigidBody::Kinematic };
        if *body != wanted {
            commands.entity(entity).insert(wanted);
        }
    }
}

fn spawn_explosions(
    mut receivers: Query<&mut MessageReceiver<Exploded>, With<Client>>,
    assets: Res<VehicleAssets>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut commands: Commands,
) {
    for mut r in &mut receivers {
        for e in r.receive() {
            // Smaller blasts (grenades, mines) sound a little higher and lighter.
            sfx.write(
                crate::sound::PlaySfx::at(crate::sound::Sfx::Explosion, e.at)
                    .speed((7.0 / e.radius).clamp(0.85, 1.25))
                    .volume((e.radius / 6.0).clamp(0.7, 1.3)),
            );
            for (part, material) in
                [(Part::Smoke, &assets.smoke), (Part::Fire, &assets.fire), (Part::Core, &assets.core)]
            {
                commands.spawn((
                    Explosion { age: 0.0, radius: e.radius, part },
                    Mesh3d(assets.explosion.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::from_translation(e.at).with_scale(Vec3::ZERO),
                    bevy::light::NotShadowCaster,
                ));
            }
        }
    }
}

fn fade_explosions(time: Res<Time>, mut q: Query<(Entity, &mut Explosion, &mut Transform)>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (entity, mut e, mut t) in &mut q {
        e.age += dt;
        let k = e.age / e.part.secs();
        if k >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let size = match e.part {
            // A fast fireball that grows to about the blast radius, then collapses.
            Part::Fire => 0.7 * (k * 6.0).min(1.0) * (1.0 - k * k),
            Part::Core => 0.4 * (k * 8.0).min(1.0) * (1.0 - k),
            // Smoke billows out a little later and drifts upwards as it thins.
            Part::Smoke => {
                t.translation.y += dt * 2.5;
                0.55 * (k * 3.0).min(1.0) * (1.0 - k * k * k)
            }
        };
        t.scale = Vec3::splat(e.radius * size);
    }
}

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
            .add_systems(Update, (spawn_explosions, fade_explosions, aim_turrets, tint_vehicles))
            .add_observer(add_vehicle_model)
            .add_observer(find_gun_parts);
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

/// Give a vehicle its model (see `models.rs`).
fn add_vehicle_model(
    trigger: On<Add<Vehicle>>,
    kinds: Query<&Vehicle>,
    models: Res<crate::models::Models>,
    mut commands: Commands,
) {
    let Ok(kind) = kinds.get(trigger.entity) else {
        return;
    };
    let vehicle = trigger.entity;
    commands.entity(vehicle).insert(Visibility::default()).with_child((
        VehicleModel(vehicle),
        models.vehicle(*kind),
        crate::models::TeamTint(UNCREWED),
        Transform::default(),
    ));
}

/// The colour of an empty vehicle's light lines: a dim standby grey.
pub const UNCREWED: Color = Color::srgb(0.22, 0.25, 0.27);

/// A vehicle's light lines take the colour of the team crewing it, so you can tell whose it is
/// from a distance; they dim when it's empty.
fn tint_vehicles(
    mut models: Query<(&VehicleModel, &mut crate::models::TeamTint)>,
    crew: Query<(&Seated, &shared::conquest::Team)>,
) {
    for (VehicleModel(vehicle), mut tint) in &mut models {
        let color = crew.iter().find(|(s, _)| s.vehicle == *vehicle).map_or(UNCREWED, |(_, team)| team.color());
        tint.set_if_neq(crate::models::TeamTint(color));
    }
}

/// The root of a vehicle's model; holds the vehicle it belongs to.
#[derive(Component)]
struct VehicleModel(Entity);

/// The part of a gun mount that turns (yaw), and the part that pitches; both pivot on the gun's
/// pivot. They're named nodes in the model.
#[derive(Component)]
struct Turret(Entity);
#[derive(Component)]
struct Barrel;

fn find_gun_parts(
    ready: On<bevy::world_serialization::WorldInstanceReady>,
    models: Query<&VehicleModel>,
    children: Query<&Children>,
    names: Query<&Name>,
    mut commands: Commands,
) {
    let Ok(VehicleModel(vehicle)) = models.get(ready.entity) else {
        return;
    };
    if let Some(turret) = crate::models::find_named(ready.entity, "Turret", &children, &names) {
        commands.entity(turret).insert(Turret(*vehicle));
    }
    if let Some(barrel) = crate::models::find_named(ready.entity, "Barrel", &children, &names) {
        commands.entity(barrel).insert(Barrel);
    }
}

/// Point turrets where their driver is aiming: yours from your mouse, others' from their
/// (replicated) look direction.
fn aim_turrets(
    vehicles: Query<(&Vehicle, &av::Rotation, &shared::vehicle::VehicleWeapon)>,
    drivers: Query<(&Seated, &Look, Has<LocalPlayer>)>,
    local_look: Res<crate::player::LocalLook>,
    mut turrets: Query<(&Turret, &mut Transform, &Children), Without<Barrel>>,
    mut barrels: Query<&mut Transform, (With<Barrel>, Without<Turret>)>,
) {
    for (Turret(vehicle), mut turret, children) in &mut turrets {
        let Ok((kind, rot, weapon)) = vehicles.get(*vehicle) else {
            continue;
        };
        let spec = kind.spec();
        let crew = |seat: Seat| drivers.iter().find(|(s, ..)| s.vehicle == *vehicle && s.seat == seat);
        // The driver's gun is where the (replicated) turret has swung to; a mounted gun is where
        // whoever's at it is looking. Unmanned guns rest pointing forward.
        let aim = if let Some(gun) = spec.gun {
            crew(Seat::Driver).map(|_| shared::vehicle::gun_aim(&gun, &shared::vehicle::turret_look(weapon)))
        } else if let Some(gun) = spec.mount {
            crew(Seat::Weapons).map(|(_, look, mine)| shared::vehicle::gun_aim(&gun, if mine { &local_look.0 } else { look }))
        } else {
            None
        };
        let (yaw, pitch) = match aim {
            Some(aim) => {
                // Aim in the hull's frame: yaw for the turret, pitch for the barrel.
                let local = rot.0.inverse() * aim;
                ((-local.x).atan2(-local.z), local.y.clamp(-1.0, 1.0).asin())
            }
            None => (0.0, 0.0),
        };
        turret.rotation = Quat::from_rotation_y(yaw);
        for c in children.iter() {
            if let Ok(mut b) = barrels.get_mut(c) {
                b.rotation = Quat::from_rotation_x(pitch);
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
    camera: Query<&GlobalTransform, With<crate::player::FpsCamera>>,
    mut shake: Option<ResMut<crate::player::Shake>>,
    effects: Option<Res<crate::effects::EffectAssets>>,
    scorches: crate::effects::ScorchQuery,
    flashes: crate::effects::FlashQuery,
    mut commands: Commands,
) {
    let (mut scorch_count, mut flash_count) = (scorches.iter().count(), flashes.iter().count());
    for mut r in &mut receivers {
        for e in r.receive() {
            // A flash of light, and a scorch mark if it was on the ground.
            crate::effects::flash(
                &mut commands,
                e.at + Vec3::Y * 0.5,
                Color::srgb(1.0, 0.62, 0.3),
                e.radius * e.radius * 60_000.0,
                e.radius * 5.0,
                0.45,
                flash_count,
            );
            flash_count += 1;
            if let Some(effects) = &effects {
                crate::effects::scorch(&mut commands, effects, e.at, e.radius, scorch_count);
                scorch_count += 1;
            }
            // Close enough, it rattles the view.
            if let (Some(shake), Ok(eye)) = (&mut shake, camera.single()) {
                shake.blast(e.at, e.radius, eye.translation());
            }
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

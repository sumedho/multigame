//! Client-side vehicles: their models, and which timeline each vehicle is on.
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
use shared::vehicle::*;

/// Vehicle physics bodies and which timeline each vehicle is on. Runs headless too.
pub struct VehiclesPlugin;

impl Plugin for VehiclesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (timeline_policy, body_policy)).add_observer(add_vehicle_physics);
    }
}

/// Vehicle models. Windowed clients only.
pub struct VehicleViewPlugin;

impl Plugin for VehicleViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (aim_turrets, tint_vehicles, tilt_engines, show_missiles))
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
pub const UNCREWED: Color = crate::models::UNLIT;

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

/// One of the gunship's engine pods, which tilt: nozzle down to hover, back to go forward.
#[derive(Component)]
struct Engine {
    vehicle: Entity,
    /// How far it's turned down from level (radians).
    tilt: f32,
}

/// A missile on the gunship's racks: the one that goes when `left` remain.
#[derive(Component)]
struct RackedMissile {
    vehicle: Entity,
    left: u16,
}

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
    for part in children.iter_descendants(ready.entity) {
        let Ok(name) = names.get(part) else { continue };
        if matches!(name.as_str(), "EngineL" | "EngineR") {
            commands.entity(part).insert(Engine { vehicle: *vehicle, tilt: HOVER_TILT });
        } else if let Some(left) = name.as_str().strip_prefix("Missile").and_then(|n| n.parse().ok()) {
            commands.entity(part).insert(RackedMissile { vehicle: *vehicle, left });
        }
    }
}

/// The engines' tilt when hovering (just short of straight down), at speed, and backing up.
const HOVER_TILT: f32 = 1.45;
const CRUISE_TILT: f32 = 0.12;
const REVERSE_TILT: f32 = 1.85;
/// Forward speed (m/s) at which they're all the way back.
const CRUISE_SPEED: f32 = 22.0;

/// The engine tilt for going forward at this speed (negative: backwards).
fn engine_tilt(forward: f32) -> f32 {
    let t = (forward / CRUISE_SPEED).clamp(-1.0, 1.0);
    HOVER_TILT.lerp(if t >= 0.0 { CRUISE_TILT } else { REVERSE_TILT }, t.abs())
}

/// Turn the gunship's engines to suit how it's flying. Only for show: the flight model doesn't
/// know about them.
fn tilt_engines(
    vehicles: Query<(&av::Rotation, &av::LinearVelocity)>,
    mut engines: Query<(&mut Engine, &mut Transform)>,
    time: Res<Time>,
) {
    for (mut engine, mut transform) in &mut engines {
        let Ok((rot, vel)) = vehicles.get(engine.vehicle) else {
            continue;
        };
        let wanted = engine_tilt(vel.0.dot(rot.0 * Vec3::NEG_Z));
        engine.tilt = engine.tilt.lerp(wanted, 1.0 - (-4.0 * time.delta_secs()).exp());
        transform.rotation = Quat::from_rotation_x(engine.tilt);
    }
}

/// Only the missiles that are left hang on the racks.
fn show_missiles(racks: Query<&MissileRack>, mut missiles: Query<(&RackedMissile, &mut Visibility)>) {
    for (missile, mut visibility) in &mut missiles {
        let there = racks.get(missile.vehicle).is_ok_and(|rack| missile.left < rack.ammo);
        visibility.set_if_neq(if there { Visibility::Inherited } else { Visibility::Hidden });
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
        // A gun on a ring is carried round it.
        if let Some(gun) = spec.mount {
            turret.translation = gun.pivot_towards(turret.rotation * Vec3::NEG_Z);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_point_down_to_hover_and_back_at_speed() {
        // The nozzle is at the pod's +Z.
        let nozzle = |speed| Quat::from_rotation_x(engine_tilt(speed)) * Vec3::Z;
        assert!(nozzle(0.0).y < -0.95, "{}", nozzle(0.0));
        assert!(nozzle(30.0).z > 0.95, "{}", nozzle(30.0));
        assert!(nozzle(-10.0).z < 0.0, "backing up, it blows forward: {}", nozzle(-10.0));
    }
}

//! Combat visuals: plasma bolts, impacts, and the first-person gun with recoil and reload.
//!
//! None of this decides anything. The server owns hits and damage; these are cosmetic bolts that
//! fly the same ballistic path as the server's projectiles, so they look right.

use crate::player::{FpsCamera, LocalPlayer};
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::*;
use shared::protocol::*;
use shared::vehicle::{Seated, Vehicle, vehicle_hit};
use shared::classes::{GrenadeMarker, ChargeMarker};
use shared::weapon::{self, ShotKind, WeaponKind};

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Recoil>()
            .add_systems(Startup, init_assets)
            .add_systems(
                Update,
                (
                    (spawn_local_tracers, spawn_remote_tracers),
                    fly_tracers,
                    fade_impacts,
                    swap_viewmodel_gun,
                    animate_viewmodel,
                    place_props,
                )
                    .chain(),
            )
            .add_observer(attach_viewmodel)
            .add_observer(grenade_model)
            .add_observer(charge_model);
    }
}

/// A shot this client fired, recorded by prediction for the visuals to pick up.
pub struct LocalShot {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub kind: ShotKind,
}

#[derive(Resource, Default)]
pub struct PendingLocalShots(pub Vec<LocalShot>);

/// 1 right after a shot, decaying to 0.
#[derive(Resource, Default)]
struct Recoil(f32);

#[derive(Resource)]
struct CombatAssets {
    bolt: Handle<Mesh>,
    friendly_bolt: Handle<StandardMaterial>,
    enemy_bolt: Handle<StandardMaterial>,
    marksman_bolt: Handle<StandardMaterial>,
    heavy_bolt: Handle<StandardMaterial>,
    grenade: Handle<Mesh>,
    grenade_material: Handle<StandardMaterial>,
    charge: Handle<Mesh>,
    charge_materials: [Handle<StandardMaterial>; 2],
    impact: Handle<Mesh>,
    impact_material: Handle<StandardMaterial>,
}

/// How long a bolt takes to converge from the barrel onto its true path (which starts at the eye).
const CONVERGE_SECS: f32 = 0.08;
const IMPACT_SECS: f32 = 0.25;

#[derive(Component)]
struct Tracer {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    /// Visual offset from the true path at age 0, shrinking to zero over `CONVERGE_SECS`.
    offset: Vec3,
    /// Bolts don't stop on the player who fired them.
    shooter: Option<PeerId>,
    kind: ShotKind,
}

/// How each shot looks: (width, length) of the bolt.
fn bolt_size(kind: ShotKind) -> (f32, f32) {
    match kind {
        ShotKind::Rifle => (1.0, 1.0),
        ShotKind::Carbine => (0.75, 0.7),
        ShotKind::Marksman => (0.8, 2.5),
        ShotKind::Shell => (4.0, 0.6),
        ShotKind::Autocannon => (1.8, 1.0),
    }
}

#[derive(Component)]
struct Impact {
    age: f32,
}

#[derive(Component)]
struct Viewmodel;

#[derive(Component)]
struct MuzzleFlash;

fn init_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let glow = |c: LinearRgba| StandardMaterial {
        base_color: Color::from(c),
        emissive: c * 12.0,
        unlit: true,
        ..default()
    };
    commands.insert_resource(CombatAssets {
        bolt: meshes.add(Cuboid::new(0.07, 0.07, BOLT_LENGTH)),
        // Your shots are cyan, everyone else's are orange, so incoming fire is easy to read.
        friendly_bolt: materials.add(glow(LinearRgba::rgb(0.2, 0.9, 1.0))),
        enemy_bolt: materials.add(glow(LinearRgba::rgb(1.0, 0.45, 0.1))),
        marksman_bolt: materials.add(glow(LinearRgba::rgb(0.9, 0.95, 1.0))),
        heavy_bolt: materials.add(glow(LinearRgba::rgb(1.0, 0.75, 0.2))),
        grenade: meshes.add(Sphere::new(0.12).mesh().ico(1).unwrap()),
        grenade_material: materials.add(StandardMaterial {
            base_color: Color::srgb(0.15, 0.15, 0.15),
            emissive: LinearRgba::rgb(3.0, 0.4, 0.1),
            ..default()
        }),
        charge: meshes.add(Cuboid::new(0.32, 0.2, 0.32)),
        charge_materials: [
            materials.add(StandardMaterial { base_color: shared::conquest::Team::Cobalt.color(), emissive: LinearRgba::rgb(0.2, 0.5, 2.0), ..default() }),
            materials.add(StandardMaterial { base_color: shared::conquest::Team::Ember.color(), emissive: LinearRgba::rgb(2.0, 0.6, 0.1), ..default() }),
        ],
        impact: meshes.add(Sphere::new(0.18).mesh().ico(1).unwrap()),
        impact_material: materials.add(glow(LinearRgba::rgb(1.0, 0.85, 0.5))),
    });
}

fn spawn_tracer(
    commands: &mut Commands,
    assets: &CombatAssets,
    origin: Vec3,
    velocity: Vec3,
    offset: Vec3,
    shooter: Option<PeerId>,
    friendly: bool,
    kind: ShotKind,
) {
    let material = match kind {
        ShotKind::Marksman => &assets.marksman_bolt,
        ShotKind::Shell | ShotKind::Autocannon => &assets.heavy_bolt,
        _ if friendly => &assets.friendly_bolt,
        _ => &assets.enemy_bolt,
    };
    commands.spawn((
        Tracer { pos: origin, vel: velocity, age: 0.0, offset, shooter, kind },
        Mesh3d(assets.bolt.clone()),
        MeshMaterial3d(material.clone()),
        bolt_transform(origin + offset, velocity, 0.0, kind),
    ));
}

const BOLT_LENGTH: f32 = 1.4;

/// Orient the bolt along its velocity, with its head at `pos`. `travelled` limits the trail, so a
/// freshly fired bolt doesn't stick out backwards through the gun.
fn bolt_transform(pos: Vec3, vel: Vec3, travelled: f32, kind: ShotKind) -> Transform {
    let (width, length) = bolt_size(kind);
    let dir = vel.normalize_or(Vec3::NEG_Z);
    let up = if dir.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
    let len = travelled.clamp(0.05, BOLT_LENGTH * length);
    Transform::from_translation(pos - dir * len * 0.5)
        .looking_to(dir, up)
        .with_scale(Vec3::new(width, width, len / BOLT_LENGTH))
}

fn spawn_local_tracers(
    mut shots: ResMut<PendingLocalShots>,
    camera: Single<&GlobalTransform, With<FpsCamera>>,
    local: Query<&PlayerId, With<LocalPlayer>>,
    assets: Res<CombatAssets>,
    mut recoil: ResMut<Recoil>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut commands: Commands,
) {
    let me = local.single().ok().map(|id| id.0);
    for shot in shots.0.drain(..) {
        sfx.write(crate::sound::PlaySfx::local(crate::sound::Sfx::shot(shot.kind)).volume(0.45));
        // The true path starts at the eye; draw it starting at the gun barrel instead. (Vehicle
        // guns' shots already start at their barrel.)
        let offset = match shot.kind {
            ShotKind::Shell | ShotKind::Autocannon => Vec3::ZERO,
            ShotKind::Rifle => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Rifle)),
            ShotKind::Carbine => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Carbine)),
            ShotKind::Marksman => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Marksman)),
        };
        spawn_tracer(&mut commands, &assets, shot.origin, shot.velocity, offset, me, true, shot.kind);
        recoil.0 = 1.0;
    }
}

fn spawn_remote_tracers(
    mut receivers: Query<&mut MessageReceiver<ShotFired>, With<Client>>,
    assets: Res<CombatAssets>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut commands: Commands,
) {
    for mut receiver in &mut receivers {
        for shot in receiver.receive() {
            sfx.write(crate::sound::PlaySfx::at(crate::sound::Sfx::shot(shot.kind), shot.origin));
            // Start at roughly where their gun would be (right of and below the eye).
            let dir = shot.velocity.normalize_or(Vec3::NEG_Z);
            let right = dir.cross(Vec3::Y).normalize_or(Vec3::X);
            let offset = right * 0.3 - Vec3::Y * 0.35;
            spawn_tracer(&mut commands, &assets, shot.origin, shot.velocity, offset, Some(shot.shooter), false, shot.kind);
        }
    }
}

fn fly_tracers(
    time: Res<Time>,
    mut tracers: Query<(Entity, &mut Tracer, &mut Transform)>,
    players: Query<(&PlayerId, &Position, &Health), Or<(With<Interpolated>, With<LocalPlayer>)>>,
    vehicles: Query<(&Vehicle, &av::Position, &av::Rotation)>,
    rubble: Query<&shared::level::Rubble>,
    assets: Res<CombatAssets>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    for (entity, mut tracer, mut transform) in &mut tracers {
        let t = &mut *tracer;
        let spec = t.kind.spec();
        let (a, b) = weapon::step_projectile(&mut t.pos, &mut t.vel, spec.gravity, dt);
        t.age += dt;

        // Stop at walls, and at any player body other than the shooter's.
        let mut hit = weapon::level_hit(a, b, rubble);
        for (id, pos, health) in &players {
            if Some(id.0) == t.shooter || !health.is_alive() {
                continue;
            }
            if let Some((th, _)) = weapon::player_hit(a, b, pos.0) {
                hit = Some(hit.map_or(th, |w| w.min(th)));
            }
        }

        // Vehicles too, except right at the start, so a gunner's bolts don't stop on their own buggy.
        if t.age > 0.05 {
            for (kind, vpos, vrot) in &vehicles {
                if let Some(th) = vehicle_hit(*kind, a, b, vpos.0, vrot.0) {
                    hit = Some(hit.map_or(th, |w| w.min(th)));
                }
            }
        }

        if let Some(frac) = hit {
            commands.entity(entity).despawn();
            commands.spawn((
                Impact { age: 0.0 },
                Mesh3d(assets.impact.clone()),
                MeshMaterial3d(assets.impact_material.clone()),
                Transform::from_translation(a.lerp(b, frac)),
            ));
            continue;
        }
        if t.age > spec.lifetime_ticks as f32 / shared::FIXED_TIMESTEP_HZ as f32 {
            commands.entity(entity).despawn();
            continue;
        }
        let converge = (1.0 - t.age / CONVERGE_SECS).max(0.0);
        *transform = bolt_transform(t.pos + t.offset * converge, t.vel, t.age * t.vel.length(), t.kind);
    }
}

fn fade_impacts(time: Res<Time>, mut impacts: Query<(Entity, &mut Impact, &mut Transform)>, mut commands: Commands) {
    for (entity, mut impact, mut transform) in &mut impacts {
        impact.age += time.delta_secs();
        let k = impact.age / IMPACT_SECS;
        if k >= 1.0 {
            commands.entity(entity).despawn();
        } else {
            // Pop out quickly, then shrink away.
            transform.scale = Vec3::splat((k * 8.0).min(1.0) * (1.0 - k) * 1.6);
        }
    }
}

/// The gun in your hands (the models from `models.rs`), parented to the camera. The model is
/// swapped by `swap_viewmodel_gun` when your weapon changes.
fn attach_viewmodel(
    trigger: On<Add<FpsCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let flash = materials.add(StandardMaterial {
        base_color: Color::srgb(0.6, 1.0, 1.0),
        emissive: LinearRgba::rgb(4.0, 14.0, 16.0),
        unlit: true,
        ..default()
    });
    commands.entity(trigger.entity).with_children(|cam| {
        cam.spawn((Viewmodel, Transform::from_translation(VIEWMODEL_REST), Visibility::default()))
            .with_children(|gun| {
                gun.spawn((
                    MuzzleFlash,
                    Mesh3d(meshes.add(Cuboid::new(0.08, 0.08, 0.08))),
                    MeshMaterial3d(flash),
                    Transform::from_translation(crate::models::muzzle(WeaponKind::Rifle))
                        .with_rotation(Quat::from_rotation_z(0.785)),
                    Visibility::Hidden,
                ));
            });
    });
}

/// The gun model currently in the viewmodel.
#[derive(Component)]
struct ViewmodelGun(WeaponKind);

fn swap_viewmodel_gun(
    local: Query<&Weapon, With<LocalPlayer>>,
    viewmodel: Single<Entity, With<Viewmodel>>,
    current: Query<(Entity, &ViewmodelGun)>,
    mut flash: Single<&mut Transform, With<MuzzleFlash>>,
    models: Res<crate::models::Models>,
    mut commands: Commands,
) {
    let kind = local.single().map_or(WeaponKind::Rifle, |w| w.kind);
    if current.iter().any(|(_, g)| g.0 == kind) {
        return;
    }
    for (e, _) in &current {
        commands.entity(e).despawn();
    }
    commands.spawn((ViewmodelGun(kind), models.weapon(kind), Transform::default(), ChildOf(*viewmodel)));
    flash.translation = crate::models::muzzle(kind);
}

const VIEWMODEL_REST: Vec3 = Vec3::new(0.2, -0.2, -0.4);

fn animate_viewmodel(
    time: Res<Time>,
    mut recoil: ResMut<Recoil>,
    aim: Res<crate::player::Aim>,
    local: Query<(&Weapon, &Health, Option<&Seated>, &Position), With<LocalPlayer>>,
    mut gun: Single<(&mut Transform, &mut Visibility), (With<Viewmodel>, Without<MuzzleFlash>)>,
    mut flash: Single<&mut Visibility, With<MuzzleFlash>>,
) {
    let (weapon, alive) = match local.single() {
        // Drivers have their hands on the controls; swimmers can't shoot either.
        Ok((w, h, seated, pos)) => {
            (*w, h.is_alive() && seated.is_none_or(|s| s.seat.can_shoot()) && !shared::terrain::is_swimming(pos.0))
        }
        Err(_) => (Weapon::default(), false),
    };
    let (transform, visibility) = &mut *gun;
    // Looking through a scope, you see the scope view instead of the gun.
    let scoped = crate::models::has_scope(weapon.kind) && aim.0 > 0.85;
    **visibility = if alive && !scoped { Visibility::Inherited } else { Visibility::Hidden };

    let r = recoil.0;
    **flash = if r > 0.75 { Visibility::Inherited } else { Visibility::Hidden };
    recoil.0 = (r - time.delta_secs() * 9.0).max(0.0);

    // Reload: dip the gun down and tilt it, then bring it back up.
    let dip = if weapon.is_reloading() {
        let progress = 1.0 - weapon.reload as f32 / weapon.kind.spec().reload_ticks as f32;
        (progress * core::f32::consts::PI).sin()
    } else {
        0.0
    };
    // Aiming: bring the sight line up to the eye. Recoil kicks less when shouldered.
    let a = aim.eased();
    let rest = VIEWMODEL_REST.lerp(-crate::models::sight_eye(weapon.kind), a);
    let kick = 1.0 - 0.6 * a;
    transform.translation = rest + Vec3::new(0.0, -0.18 * dip, 0.06 * r * kick);
    transform.rotation = Quat::from_euler(EulerRot::XYZ, 0.1 * r * kick - 0.7 * dip, 0.0, 0.4 * dip);
}

/// Headless clients: read and discard the purely cosmetic messages so they don't pile up.
pub fn drain_cosmetic_messages(
    mut shots: Query<&mut MessageReceiver<ShotFired>>,
    mut hits: Query<&mut MessageReceiver<HitConfirmed>>,
    mut damaged: Query<&mut MessageReceiver<Damaged>>,
    mut feed: Query<&mut MessageReceiver<KillFeed>>,
    mut exploded: Query<&mut MessageReceiver<Exploded>>,
) {
    shots.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    hits.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    damaged.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    feed.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    exploded.iter_mut().for_each(|mut r| r.receive().for_each(drop));
}

fn grenade_model(trigger: On<Add<GrenadeMarker>>, assets: Res<CombatAssets>, mut commands: Commands) {
    commands.entity(trigger.entity).insert((
        Mesh3d(assets.grenade.clone()),
        MeshMaterial3d(assets.grenade_material.clone()),
        Transform::default(),
        Visibility::default(),
    ));
}

fn charge_model(trigger: On<Add<ChargeMarker>>, charges: Query<&ChargeMarker>, assets: Res<CombatAssets>, mut commands: Commands) {
    let Ok(charge) = charges.get(trigger.entity) else {
        return;
    };
    commands.entity(trigger.entity).insert((
        Mesh3d(assets.charge.clone()),
        MeshMaterial3d(assets.charge_materials[charge.0.index()].clone()),
        Transform::default(),
        Visibility::default(),
    ));
}

/// Grenades and charges are drawn where the server says they are.
fn place_props(mut q: Query<(&Position, &mut Transform), Or<(With<GrenadeMarker>, With<ChargeMarker>)>>) {
    for (pos, mut t) in &mut q {
        t.translation = pos.0 + Vec3::Y * 0.06;
    }
}

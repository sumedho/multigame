//! Combat visuals: plasma bolts, impacts, and the first-person gun with recoil and reload.
//!
//! None of this decides anything. The server owns hits and damage; these are cosmetic bolts that
//! fly the same ballistic path as the server's projectiles, so they look right.

use crate::models::{Models, Prop, TeamTint};
use crate::player::{FpsCamera, LocalPlayer};
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::*;
use shared::conquest::Team;
use shared::protocol::*;
use shared::vehicle::{Seated, Vehicle, vehicle_hit};
use shared::classes::{GrenadeMarker, ChargeMarker};
use shared::weapon::{self, ShotKind, WeaponKind};

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Recoil>()
            // (Before the camera: attaching the gun to it uses them, and `Startup` has no order.)
            .add_systems(PreStartup, init_assets)
            .add_systems(
                Update,
                (
                    (spawn_local_tracers, spawn_remote_tracers),
                    light_bolts,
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
            .add_observer(charge_model)
            .add_observer(rocket_model)
            .add_systems(Update, (fly_rockets, fade_smoke, drop_flare_effects, fly_flares));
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
    /// Small arms, by the shooter's team.
    bolts: [Handle<StandardMaterial>; 2],
    /// The Wasp's and gunship's guns: the same, brighter.
    heavy_bolts: [Handle<StandardMaterial>; 2],
    /// Your muzzle flash, by your team.
    muzzle: [Handle<StandardMaterial>; 2],
    marksman_bolt: Handle<StandardMaterial>,
    shell_bolt: Handle<StandardMaterial>,
    impact: Handle<Mesh>,
    impact_material: Handle<StandardMaterial>,
    rocket_flame: Handle<Mesh>,
    smoke: Handle<Mesh>,
    smoke_material: Handle<StandardMaterial>,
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
    team: Team,
    kind: ShotKind,
    /// Seconds until the next puff of smoke (tank shells trail smoke).
    smoke_in: f32,
    /// It has already been heard going past.
    whizzed: bool,
}

/// Someone else's round passing within this of your head makes a sound.
const WHIZZ_RANGE: f32 = 2.5;

/// How each shot looks: (width, length) of the bolt.
fn bolt_size(kind: ShotKind) -> (f32, f32) {
    match kind {
        ShotKind::Rifle => (1.0, 1.0),
        ShotKind::Carbine => (0.75, 0.7),
        // Short little darts: lots of them, not much each.
        ShotKind::Smg => (0.6, 0.55),
        ShotKind::Marksman => (0.8, 2.5),
        // A big glowing slug you can follow across the map (with a smoke trail).
        ShotKind::Shell => (7.0, 1.6),
        ShotKind::Autocannon => (1.8, 1.0),
        // Rockets are drawn as models (see `rocket_model`), never as bolts.
        ShotKind::Rocket | ShotKind::Missile | ShotKind::WingMissile => (3.0, 0.5),
        // Fat and long, so the Wasp's stream reads at a distance and at speed.
        ShotKind::Pulse => (2.6, 3.5),
        // Drawn as a grenade (see `spawn_tracer`), not a bolt.
        ShotKind::Grenade => (1.0, 0.0),
        ShotKind::Coax | ShotKind::Mounted => (0.9, 1.3),
    }
}

#[derive(Component)]
struct Impact {
    age: f32,
    /// How big the flash gets.
    size: f32,
}

#[derive(Component)]
struct Viewmodel;

#[derive(Component)]
struct MuzzleFlash;

/// A point light at the muzzle, lit for a moment with each shot.
#[derive(Component)]
struct MuzzleLight;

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
        // In the shooter's team's colour, so you can see who's firing on whom.
        bolts: [LinearRgba::rgb(0.1, 0.5, 1.0), LinearRgba::rgb(1.0, 0.36, 0.06)].map(|c| materials.add(glow(c))),
        // Brighter than any other bolt, so they bloom.
        heavy_bolts: [LinearRgba::rgb(0.3, 1.2, 2.6), LinearRgba::rgb(2.6, 0.75, 0.08)].map(|c| materials.add(glow(c))),
        muzzle: [LinearRgba::rgb(4.0, 14.0, 16.0), LinearRgba::rgb(16.0, 7.0, 2.0)].map(|c| {
            materials.add(StandardMaterial { base_color: c.into(), emissive: c, unlit: true, ..default() })
        }),
        marksman_bolt: materials.add(glow(LinearRgba::rgb(0.9, 0.95, 1.0))),
        // White-hot with a red-orange edge to the glow: the tank's shell.
        shell_bolt: materials.add(glow(LinearRgba::rgb(3.0, 1.2, 0.35))),
        impact: meshes.add(Sphere::new(0.18).mesh().ico(1).unwrap()),
        impact_material: materials.add(glow(LinearRgba::rgb(1.0, 0.85, 0.5))),
        rocket_flame: meshes.add(Sphere::new(0.16).mesh().ico(1).unwrap()),
        smoke: meshes.add(Sphere::new(0.5).mesh().ico(1).unwrap()),
        smoke_material: materials.add(StandardMaterial {
            base_color: Color::srgba(0.86, 0.86, 0.84, 0.55),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        }),
    });
}

fn spawn_tracer(
    commands: &mut Commands,
    assets: &CombatAssets,
    models: &Models,
    origin: Vec3,
    velocity: Vec3,
    offset: Vec3,
    shooter: Option<PeerId>,
    team: Team,
    kind: ShotKind,
) {
    let material = match kind {
        ShotKind::Marksman => &assets.marksman_bolt,
        ShotKind::Shell => &assets.shell_bolt,
        ShotKind::Autocannon | ShotKind::Pulse => &assets.heavy_bolts[team.index()],
        _ => &assets.bolts[team.index()],
    };
    let tracer = Tracer { pos: origin, vel: velocity, age: 0.0, offset, shooter, team, kind, smoke_in: 0.0, whizzed: false };
    if kind == ShotKind::Grenade {
        // A glowing grenade you can follow round its arc (with a thin smoke trail).
        commands.spawn((
            tracer,
            models.prop(Prop::Grenade),
            Visibility::default(),
            Transform::from_translation(origin + offset).with_scale(Vec3::splat(0.6)),
        ));
        return;
    }
    commands.spawn((
        tracer,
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
    local: Query<(&PlayerId, &Team), With<LocalPlayer>>,
    assets: Res<CombatAssets>,
    models: Res<Models>,
    mut recoil: ResMut<Recoil>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut shake: Option<ResMut<crate::player::Shake>>,
    mut commands: Commands,
) {
    let (me, team) = local.single().map_or((None, Team::Cobalt), |(id, team)| (Some(id.0), *team));
    for shot in shots.0.drain(..) {
        sfx.write(crate::sound::PlaySfx::local(crate::sound::Sfx::shot(shot.kind)).volume(0.8));
        recoil.0 = 1.0;
        // The big guns kick.
        if let Some(shake) = &mut shake {
            match shot.kind {
                ShotKind::Shell => shake.add(0.6),
                ShotKind::Grenade | ShotKind::Rocket | ShotKind::Missile => shake.add(0.3),
                _ => {}
            }
        }
        // A rocket is replicated from the server (it's steered), and drawn from that.
        if matches!(shot.kind, ShotKind::Rocket | ShotKind::Missile | ShotKind::WingMissile) {
            continue;
        }
        // The true path starts at the eye; draw it starting at the gun barrel instead. (Vehicle
        // guns' shots already start at their barrel.)
        let offset = match shot.kind {
            ShotKind::Shell | ShotKind::Autocannon | ShotKind::Coax | ShotKind::Mounted => Vec3::ZERO,
            ShotKind::Rifle => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Rifle)),
            ShotKind::Carbine => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Carbine)),
            ShotKind::Marksman => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Marksman)),
            ShotKind::Smg => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::Smg)),
            ShotKind::Grenade => camera.rotation() * (VIEWMODEL_REST + crate::models::muzzle(WeaponKind::GrenadeLauncher)),
            ShotKind::Rocket | ShotKind::Missile | ShotKind::WingMissile | ShotKind::Pulse => Vec3::ZERO,
        };
        spawn_tracer(&mut commands, &assets, &models, shot.origin, shot.velocity, offset, me, team, shot.kind);
    }
}

fn spawn_remote_tracers(
    mut receivers: Query<&mut MessageReceiver<ShotFired>, With<Client>>,
    assets: Res<CombatAssets>,
    models: Res<Models>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut recent: ResMut<crate::hud::pings::RecentShots>,
    flashes: crate::effects::FlashQuery,
    players: Query<(&PlayerId, &Team)>,
    mut commands: Commands,
) {
    let mut flash_count = flashes.iter().count();
    for mut receiver in &mut receivers {
        for shot in receiver.receive() {
            // The big guns light up their surroundings for a moment.
            if matches!(shot.kind, ShotKind::Shell | ShotKind::Autocannon | ShotKind::Pulse) {
                let strength = if shot.kind == ShotKind::Shell { 400_000.0 } else { 120_000.0 };
                crate::effects::flash(&mut commands, shot.origin, Color::srgb(1.0, 0.7, 0.35), strength, 14.0, 0.08, flash_count);
                flash_count += 1;
            }
            sfx.write(crate::sound::PlaySfx::at(crate::sound::Sfx::shot(shot.kind), shot.origin).volume(0.8));
            // For the minimap: whoever fires gives themselves away for a moment.
            recent.0.retain(|s| s.0 != shot.shooter);
            recent.0.push((shot.shooter, shot.origin, 0.0));
            if matches!(shot.kind, ShotKind::Rocket | ShotKind::Missile | ShotKind::WingMissile) {
                continue;
            }
            // (Not here yet, or just left: most likely an enemy, but it hardly matters.)
            let team = players.iter().find(|(id, _)| id.0 == shot.shooter).map_or(Team::Ember, |(_, t)| *t);
            // Start at roughly where their gun would be (right of and below the eye).
            let dir = shot.velocity.normalize_or(Vec3::NEG_Z);
            let right = dir.cross(Vec3::Y).normalize_or(Vec3::X);
            let offset = right * 0.3 - Vec3::Y * 0.35;
            spawn_tracer(&mut commands, &assets, &models, shot.origin, shot.velocity, offset, Some(shot.shooter), team, shot.kind);
        }
    }
}

/// How far off (m) rounds can be heard hitting things.
const IMPACT_EARSHOT: f32 = 60.0;

/// Bolts that light up what they pass: at most this many at once, the nearest to you first come.
const MAX_BOLT_LIGHTS: usize = 6;
const BOLT_LIGHT_RANGE: f32 = 55.0;

#[derive(Component)]
struct BoltLight;

fn light_bolts(
    fresh: Query<(Entity, &Tracer), Added<Tracer>>,
    lit: Query<(), With<BoltLight>>,
    camera: Query<&GlobalTransform, With<FpsCamera>>,
    settings: Res<crate::settings::Settings>,
    mut commands: Commands,
) {
    let Ok(eye) = camera.single().map(|c| c.translation()) else {
        return;
    };
    if !settings.graphics().bloom() {
        return;
    }
    let mut count = lit.iter().count();
    for (entity, t) in &fresh {
        if count >= MAX_BOLT_LIGHTS {
            return;
        }
        if t.pos.distance(eye) > BOLT_LIGHT_RANGE || t.kind == ShotKind::Grenade {
            continue;
        }
        count += 1;
        let heavy = matches!(t.kind, ShotKind::Shell | ShotKind::Autocannon | ShotKind::Pulse);
        let color = if t.kind == ShotKind::Shell { Color::srgb(1.0, 0.6, 0.3) } else { t.team.color() };
        commands.entity(entity).with_child((
            BoltLight,
            PointLight { color, intensity: if heavy { 220_000.0 } else { 70_000.0 }, range: if heavy { 12.0 } else { 7.0 }, shadow_maps_enabled: false, ..default() },
            Transform::default(),
        ));
    }
}

fn fly_tracers(
    time: Res<Time>,
    mut tracers: Query<(Entity, &mut Tracer, &mut Transform)>,
    players: Query<(&PlayerId, &Position, &Health, &shared::conquest::Team, Option<&Seated>), Or<(With<Interpolated>, With<LocalPlayer>)>>,
    vehicles: Query<(&Vehicle, &av::Position, &av::Rotation)>,
    rubble: Query<&shared::level::Rubble>,
    assets: Res<CombatAssets>,
    camera: Query<&GlobalTransform, With<FpsCamera>>,
    local: Query<&PlayerId, With<LocalPlayer>>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    (puffs, fades): (Option<Res<crate::explosions::PuffAssets>>, Option<Res<crate::effects::FadeAssets>>),
    mut sparked: Local<u32>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    let ear = camera.single().ok().map(|c| c.translation());
    let me = local.single().ok().map(|id| id.0);
    for (entity, mut tracer, mut transform) in &mut tracers {
        let t = &mut *tracer;
        let spec = t.kind.spec();
        let (a, b) = weapon::step_projectile(&mut t.pos, &mut t.vel, spec.gravity, dt);
        t.age += dt;
        // Someone else's round going past your head: you hear it (once), louder the nearer.
        if let Some(ear) = ear.filter(|_| !t.whizzed && t.shooter != me && t.shooter.is_some()) {
            let along = (b - a).length_squared().max(1e-6);
            let f = (ear - a).dot(b - a) / along;
            if (0.0..=1.0).contains(&f) {
                let miss = a.lerp(b, f).distance(ear);
                if miss < WHIZZ_RANGE {
                    t.whizzed = true;
                    sfx.write(crate::sound::PlaySfx::at(crate::sound::Sfx::Whizz, a.lerp(b, f)));
                }
            }
        }
        // Tank shells leave a trail of smoke, so you can follow the arc; launched grenades a thin
        // one.
        if matches!(t.kind, ShotKind::Shell | ShotKind::Grenade) {
            let grenade = t.kind == ShotKind::Grenade;
            t.smoke_in -= dt;
            // (A grenade's starts once it's clear of the shooter's face.)
            if t.smoke_in <= 0.0 && t.age > if grenade { 0.15 } else { 0.03 } {
                // Close together, so it reads as one streak (the shell covers ~1 m between puffs).
                t.smoke_in = if grenade { 0.03 } else { 0.011 };
                commands.spawn((
                    Smoke { age: 0.0, size: if grenade { 0.8 } else { 2.0 } },
                    Mesh3d(assets.smoke.clone()),
                    MeshMaterial3d(assets.smoke_material.clone()),
                    bevy::light::NotShadowCaster,
                    Transform::from_translation(b - t.vel.normalize_or_zero() * 0.8).with_scale(Vec3::splat(0.3)),
                ));
            }
        }

        // Stop at walls, and at the bodies of the shooter's enemies (shots pass through teammates,
        // as on the server).
        let side = players.iter().find(|q| Some(q.0.0) == t.shooter).map(|q| *q.3);
        let mut hit = weapon::level_hit(a, b, rubble);
        // Whoever it hits: where they stand, their team, and whether they're sitting.
        let mut struck = None;
        let mut armour = false;
        for (id, pos, health, team, seated) in &players {
            if Some(id.0) == t.shooter || !health.is_alive() || Some(*team) == side {
                continue;
            }
            // (Sitting in a vehicle: from the hips up, as on the server.)
            let sitting = seated.is_some_and(|s| vehicles.get(s.vehicle).is_ok_and(|v| v.0.seat_sits(s.seat)));
            if let Some((th, _)) = weapon::player_hit_in(a, b, pos.0, sitting)
                && hit.is_none_or(|w| th < w)
            {
                hit = Some(th);
                struck = Some((id.0, pos.0, *team, sitting));
                armour = false;
            }
        }

        // Vehicles too, except right at the start, so a gunner's bolts don't stop on their own buggy.
        if t.age > 0.05 {
            for (kind, vpos, vrot) in &vehicles {
                if let Some(th) = vehicle_hit(*kind, a, b, vpos.0, vrot.0)
                    && hit.is_none_or(|w| th < w)
                {
                    hit = Some(th);
                    struck = None;
                    armour = true;
                }
            }
        }

        if let Some(frac) = hit {
            commands.entity(entity).despawn();
            // The Wasp's explosive rounds pop with a bigger, orange flash (they get no explosion
            // effect of their own), so the rider can see where the stream is landing.
            let at = a.lerp(b, frac);
            // (Things that explode make their own noise.)
            if struck.is_none() && spec.splash_radius <= 0.0 && ear.is_some_and(|e| e.distance(at) < IMPACT_EARSHOT) {
                sfx.write(crate::sound::PlaySfx::at(if armour { crate::sound::Sfx::Clang } else { crate::sound::Sfx::Impact }, at));
            }
            match (struck, &fades, &puffs) {
                // (Not your own: it would fill the view.)
                (Some((id, feet, team, sitting)), Some(fades), _) => {
                    if Some(id) != me {
                        crate::effects::shield_flash(&mut commands, fades, feet, team, sitting);
                    }
                }
                // Sparks, near enough to see.
                (None, _, Some(puffs)) if ear.is_some_and(|e| e.distance(at) < 70.0) => {
                    *sparked = sparked.wrapping_add(1);
                    crate::explosions::sparks(&mut commands, puffs, at, -t.vel.normalize_or_zero(), 4, *sparked);
                }
                _ => {}
            }
            let (size, material) = if t.kind == ShotKind::Pulse { (3.5, &assets.heavy_bolts[t.team.index()]) } else { (1.0, &assets.impact_material) };
            commands.spawn((
                Impact { age: 0.0, size },
                Mesh3d(assets.impact.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(at),
                bevy::light::NotShadowCaster,
            ));
            continue;
        }
        if t.age > spec.lifetime_ticks as f32 / shared::FIXED_TIMESTEP_HZ as f32 {
            commands.entity(entity).despawn();
            continue;
        }
        let converge = (1.0 - t.age / CONVERGE_SECS).max(0.0);
        if t.kind == ShotKind::Grenade {
            transform.translation = t.pos + t.offset * converge;
            transform.rotate_local_x(9.0 * dt); // tumbling
            continue;
        }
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
            transform.scale = Vec3::splat((k * 8.0).min(1.0) * (1.0 - k) * 1.6 * impact.size);
        }
    }
}

/// The gun in your hands (the models from `models.rs`), parented to the camera. The model is
/// swapped by `swap_viewmodel_gun` when your weapon changes.
fn attach_viewmodel(
    trigger: On<Add<FpsCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    assets: Res<CombatAssets>,
    mut commands: Commands,
) {
    let flash = assets.muzzle[0].clone();
    commands.entity(trigger.entity).with_children(|cam| {
        cam.spawn((Viewmodel, Transform::from_translation(VIEWMODEL_REST), Visibility::default()))
            .with_children(|gun| {
                // Lights your hands and what's right in front of you as you fire.
                gun.spawn((
                    MuzzleLight,
                    PointLight { color: Color::srgb(0.5, 0.95, 1.0), intensity: 0.0, range: 9.0, shadow_maps_enabled: false, ..default() },
                    Transform::from_xyz(0.0, 0.05, -0.7),
                ));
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

/// The gun model currently in the viewmodel (your hands on it are beside it: a model of
/// their own, so their team colour is found by itself).
#[derive(Component)]
struct ViewmodelGun(WeaponKind);

/// Your hands on it.
#[derive(Component)]
struct ViewmodelHands;

fn swap_viewmodel_gun(
    local: Query<(&Weapon, &PlayerColor), With<LocalPlayer>>,
    viewmodel: Single<Entity, With<Viewmodel>>,
    mut hands: Query<(Entity, &mut TeamTint), With<ViewmodelHands>>,
    current: Query<(Entity, &ViewmodelGun)>,
    mut flash: Single<&mut Transform, With<MuzzleFlash>>,
    models: Res<Models>,
    mut commands: Commands,
) {
    let (kind, tint) = local.single().map_or((WeaponKind::Rifle, TeamTint(Color::WHITE)), |(w, c)| (w.kind, TeamTint(c.0)));
    for (_, mut worn) in &mut hands {
        worn.set_if_neq(tint);
    }
    if current.iter().any(|(_, g)| g.0 == kind) {
        return;
    }
    for e in current.iter().map(|(e, _)| e).chain(hands.iter().map(|(e, _)| e)) {
        commands.entity(e).despawn();
    }
    commands.spawn((ViewmodelGun(kind), models.weapon(kind), Transform::default(), ChildOf(*viewmodel)));
    commands.spawn((ViewmodelHands, models.hands(kind), tint, Transform::default(), ChildOf(*viewmodel)));
    flash.translation = crate::models::muzzle(kind);
}

const VIEWMODEL_REST: Vec3 = Vec3::new(0.2, -0.2, -0.4);

fn animate_viewmodel(
    time: Res<Time>,
    mut recoil: ResMut<Recoil>,
    aim: Res<crate::player::Aim>,
    story: Res<crate::story::Story>,
    local: Query<(&Weapon, &Health, Option<&Seated>, &Position, &Team), With<LocalPlayer>>,
    mut gun: Single<(&mut Transform, &mut Visibility), (With<Viewmodel>, Without<MuzzleFlash>)>,
    mut flash: Single<(&mut Visibility, &mut MeshMaterial3d<StandardMaterial>), With<MuzzleFlash>>,
    assets: Res<CombatAssets>,
    mut light: Single<&mut PointLight, With<MuzzleLight>>,
) {
    let (weapon, alive, team) = match local.single() {
        // Drivers have their hands on the controls; swimmers can't shoot either.
        Ok((w, h, seated, pos, team)) => {
            (*w, h.is_alive() && !story.watching() && seated.is_none_or(|s| s.seat.can_shoot()) && !shared::terrain::is_swimming(pos.0), *team)
        }
        Err(_) => (Weapon::default(), false, Team::Cobalt),
    };
    let (transform, visibility) = &mut *gun;
    // Looking through a scope, you see the scope view instead of the gun.
    let scoped = crate::models::has_scope(weapon.kind) && aim.0 > 0.85;
    **visibility = if alive && !scoped { Visibility::Inherited } else { Visibility::Hidden };

    let r = recoil.0;
    *flash.0 = if r > 0.75 { Visibility::Inherited } else { Visibility::Hidden };
    let paint = &assets.muzzle[team.index()];
    if flash.1.0 != *paint {
        flash.1.0 = paint.clone();
    }
    light.color = if team == Team::Cobalt { Color::srgb(0.5, 0.95, 1.0) } else { Color::srgb(1.0, 0.7, 0.4) };
    light.intensity = if alive && !scoped { 10_000.0 * ((r - 0.5) * 2.0).max(0.0) } else { 0.0 };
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
    // The launcher's long tube would swing into your face if tilted like a rifle, so it's mostly
    // lowered instead.
    let (drop, tilt, roll) = match weapon.kind {
        WeaponKind::Launcher => (0.4, 0.15, 0.15),
        WeaponKind::GrenadeLauncher => (0.22, 0.5, 0.3),
        _ => (0.18, 0.7, 0.4),
    };
    transform.translation = rest + Vec3::new(0.0, -drop * dip, 0.06 * r * kick);
    transform.rotation = Quat::from_euler(EulerRot::XYZ, 0.1 * r * kick - tilt * dip, 0.0, roll * dip);
}

/// Headless clients: read and discard the purely cosmetic messages so they don't pile up.
pub fn drain_cosmetic_messages(
    mut shots: Query<&mut MessageReceiver<ShotFired>>,
    mut hits: Query<&mut MessageReceiver<HitConfirmed>>,
    mut damaged: Query<&mut MessageReceiver<Damaged>>,
    mut feed: Query<&mut MessageReceiver<KillFeed>>,
    mut exploded: Query<&mut MessageReceiver<Exploded>>,
    mut pings: Query<&mut MessageReceiver<PingPlaced>>,
    mut scores: Query<&mut MessageReceiver<ScoreAwarded>>,
) {
    scores.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    pings.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    shots.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    hits.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    damaged.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    feed.iter_mut().for_each(|mut r| r.receive().for_each(drop));
    exploded.iter_mut().for_each(|mut r| r.receive().for_each(drop));
}

fn grenade_model(trigger: On<Add<GrenadeMarker>>, models: Res<Models>, mut commands: Commands) {
    commands.entity(trigger.entity).insert((
        models.prop(Prop::Grenade),
        Transform::default(),
        Visibility::default(),
    ));
}

fn charge_model(trigger: On<Add<ChargeMarker>>, charges: Query<&ChargeMarker>, models: Res<Models>, mut commands: Commands) {
    let Ok(charge) = charges.get(trigger.entity) else {
        return;
    };
    commands.entity(trigger.entity).insert((
        models.prop(Prop::Charge),
        TeamTint(charge.0.color()),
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

/// A rocket in flight: where it was last frame (to point it along its path), and the time to the
/// next smoke puff.
#[derive(Component)]
struct RocketView {
    last: Option<Vec3>,
    smoke_in: f32,
}

/// A puff of the smoke trail.
#[derive(Component)]
struct Smoke {
    age: f32,
    /// Scale (your own rocket's trail is thinner).
    size: f32,
}

const SMOKE_SECS: f32 = 1.1;

fn rocket_model(trigger: On<Add<RocketMarker>>, assets: Res<CombatAssets>, models: Res<Models>, mut commands: Commands) {
    commands
        .entity(trigger.entity)
        .insert((RocketView { last: None, smoke_in: 0.0 }, Transform::default(), Visibility::default()))
        .with_children(|r| {
            // The body lies along -Z (the way it flies), with a glowing exhaust at the back.
            r.spawn((models.prop(Prop::Rocket), Transform::default()));
            r.spawn((
                Mesh3d(assets.rocket_flame.clone()),
                MeshMaterial3d(assets.heavy_bolts[1].clone()),
                bevy::light::NotShadowCaster,
                Transform::from_xyz(0.0, 0.0, 0.5).with_scale(Vec3::new(1.2, 1.2, 2.6)),
            ));
        });
}

/// Rockets are drawn where the server says, pointing the way they're moving, trailing smoke.
fn fly_rockets(
    time: Res<Time>,
    mut rockets: Query<(Entity, &Position, &mut RocketView, &mut Transform), Without<FpsCamera>>,
    camera: Query<&GlobalTransform, With<FpsCamera>>,
    markers: Query<&RocketMarker>,
    local: Query<&PlayerId, With<LocalPlayer>>,
    assets: Res<CombatAssets>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let eye = camera.single().map_or(Vec3::splat(f32::MAX), |c| c.translation());
    let me = local.single().ok().map(|id| id.0);
    for (entity, pos, mut view, mut tf) in &mut rockets {
        // Your own rocket's trail is lighter and starts further out, so it doesn't hide what
        // you're steering at.
        let mine = markers.get(entity).is_ok_and(|m| Some(m.0) == me);
        let (clear, size) = if mine { (25.0, 0.5) } else { (6.0, 1.0) };
        let dir = view.last.and_then(|l| (pos.0 - l).try_normalize());
        tf.translation = pos.0;
        if let Some(dir) = dir {
            let up = if dir.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
            tf.look_to(dir, up);
        }
        view.last = Some(pos.0);
        view.smoke_in -= dt;
        // (Not right in front of your face as you fire.)
        if view.smoke_in <= 0.0 && dir.is_some() && pos.0.distance(eye) > clear {
            view.smoke_in = 0.03;
            commands.spawn((
                Smoke { age: 0.0, size },
                Mesh3d(assets.smoke.clone()),
                MeshMaterial3d(assets.smoke_material.clone()),
                bevy::light::NotShadowCaster,
                Transform::from_translation(pos.0 + tf.back() * 0.6).with_scale(Vec3::splat(0.2 * size)),
            ));
        }
    }
}

/// Smoke puffs swell, drift up a little, and shrink away.
fn fade_smoke(time: Res<Time>, mut puffs: Query<(Entity, &mut Smoke, &mut Transform)>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (e, mut smoke, mut tf) in &mut puffs {
        smoke.age += dt;
        if smoke.age >= SMOKE_SECS {
            commands.entity(e).despawn();
            continue;
        }
        let t = smoke.age / SMOKE_SECS;
        tf.scale = Vec3::splat(smoke.size * (0.2 + 0.45 * t.sqrt() * (1.0 - t * t)));
        tf.translation.y += 0.25 * dt;
    }
}

/// A burning flare: a white-hot speck falling away from an aircraft.
#[derive(Component)]
struct Flare {
    vel: Vec3,
    age: f32,
}

const FLARE_SECS: f32 = 2.6;

/// When an aircraft drops flares (its `Flares` start burning), throw a fan of them out behind and
/// below it, with a pop.
fn drop_flare_effects(
    aircraft: Query<(Entity, &avian3d::prelude::Position, &avian3d::prelude::Rotation, &avian3d::prelude::LinearVelocity, &shared::lockon::Flares), Changed<shared::lockon::Flares>>,
    mut burning: Local<bevy::platform::collections::HashMap<Entity, u16>>,
    assets: Res<CombatAssets>,
    mut sfx: MessageWriter<crate::sound::PlaySfx>,
    mut commands: Commands,
) {
    for (e, pos, rot, vel, flares) in &aircraft {
        let was = burning.insert(e, flares.burning).unwrap_or(0);
        if flares.burning <= was {
            continue;
        }
        sfx.write(crate::sound::PlaySfx::at(crate::sound::Sfx::Flares, pos.0));
        let back = rot.0 * Vec3::Z;
        let right = rot.0 * Vec3::X;
        for i in 0..10 {
            let side = (i as f32 - 4.5) / 4.5;
            let out = back * 6.0 + right * side * 9.0 - Vec3::Y * (2.0 + (i % 3) as f32 * 2.0);
            commands.spawn((
                Flare { vel: vel.0 * 0.6 + out, age: -(i as f32) * 0.06 },
                Mesh3d(assets.impact.clone()),
                MeshMaterial3d(assets.shell_bolt.clone()),
                bevy::light::NotShadowCaster,
                Transform::from_translation(pos.0).with_scale(Vec3::ZERO),
            ));
        }
    }
}

fn fly_flares(time: Res<Time>, mut flares: Query<(Entity, &mut Flare, &mut Transform)>, assets: Res<CombatAssets>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (e, mut f, mut tf) in &mut flares {
        f.age += dt;
        if f.age < 0.0 {
            continue; // Not dropped yet (they go one after another).
        }
        if f.age > FLARE_SECS {
            commands.entity(e).despawn();
            continue;
        }
        f.vel.y -= 6.0 * dt;
        f.vel *= 1.0 - 0.8 * dt;
        tf.translation += f.vel * dt;
        // Big and bright, guttering out.
        let k = f.age / FLARE_SECS;
        tf.scale = Vec3::splat(4.0 * (1.0 - k * k) * (1.0 + 0.25 * (f.age * 40.0).sin()));
        // A wisp of smoke behind each.
        if ((f.age * 30.0) as u32).is_multiple_of(3) {
            commands.spawn((
                Smoke { age: 0.0, size: 0.6 },
                Mesh3d(assets.smoke.clone()),
                MeshMaterial3d(assets.smoke_material.clone()),
                bevy::light::NotShadowCaster,
                Transform::from_translation(tf.translation).with_scale(Vec3::splat(0.2)),
            ));
        }
    }
}

//! Local player (first-person camera, input, prediction) and remote players (interpolated bodies).

use crate::combat::{LocalShot, PendingLocalShots};
use avian3d::prelude as av;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use lightyear::core::timeline::Rollback;
use lightyear::frame_interpolation::{FrameInterpolate, FrameInterpolationPlugin, FrameInterpolationSystems};
use lightyear::prelude::client::input::InputSystems;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use shared::level::yaw_towards_center;
use shared::movement::{EYE_HEIGHT, PLAYER_HALF_EXTENTS, step_player};
use shared::protocol::*;
use shared::vehicle::{Seat, Seated, Vehicle, seat_eye, seat_feet, vehicle_obstacles, yaw_of};
use shared::weapon;

pub struct PlayerPlugin;

/// The local player's input and prediction. Runs headless too.
impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        // LightyearAvianPlugin may already have added it.
        if !app.is_plugin_added::<FrameInterpolationPlugin>() {
            app.add_plugins(FrameInterpolationPlugin);
        }
        app.init_resource::<LocalLook>()
            .init_resource::<PendingLocalShots>()
            .add_systems(Update, (face_center_on_respawn, face_forward_on_enter))
            .add_systems(FixedPreUpdate, buffer_input.in_set(InputSystems::WriteClientInputs).in_set(InputSet))
            .add_systems(FixedUpdate, (predict_local_player, predict_vehicle_gun))
            // Shots nobody drew (e.g. headless) shouldn't pile up.
            .add_systems(Last, |mut shots: ResMut<PendingLocalShots>| shots.0.clear())
            .add_observer(on_local_player);
    }
}

/// Camera, mouse look and player bodies. Windowed clients only.
pub struct PlayerViewPlugin;

impl Plugin for PlayerViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera)
            .add_systems(Update, (grab_cursor, mouse_look, zoom).run_if(in_state(crate::GameState::Playing)))
            .add_systems(
                PostUpdate,
                (follow_local_player, place_remote_players)
                    .after(FrameInterpolationSystems::Interpolate)
                    .before(TransformSystems::Propagate),
            )
            .add_observer(on_remote_player);
    }
}

/// Where keyboard and mouse input is written; test scripts run after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct InputSet;

/// Marks the player entity this client controls.
#[derive(Component)]
pub struct LocalPlayer;

#[derive(Component)]
pub struct FpsCamera;

/// Look direction straight from the mouse. The camera uses this every frame for zero-latency
/// aim, and each tick it's copied into the input sent to the server.
#[derive(Resource, Default)]
pub struct LocalLook(pub Look);

const MOUSE_SENSITIVITY: f32 = 0.0022;

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        FpsCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: 80f32.to_radians(), near: 0.05, ..default() }),
        Transform::from_xyz(0.0, 30.0, 70.0).looking_at(Vec3::ZERO, Vec3::Y),
        crate::world::fog(),
        // Makes plasma bolts, impacts and visors glow.
        Bloom::NATURAL,
    ));
}

pub fn is_mouse_captured(cursor: &CursorOptions) -> bool {
    cursor.grab_mode != CursorGrabMode::None
}

/// The server spawned our player: start sending inputs for it and follow it with the camera.
fn on_local_player(
    trigger: On<Add<Controlled>>,
    players: Query<(), (With<PlayerId>, Without<InputMarker<PlayerInput>>)>,
    looks: Query<&Look>,
    mut local_look: ResMut<LocalLook>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    if !players.contains(entity) {
        return;
    }
    if let Ok(look) = looks.get(entity) {
        // Start facing wherever the server spawned us facing.
        local_look.0 = *look;
    }
    commands
        .entity(entity)
        .insert((LocalPlayer, InputMarker::<PlayerInput>::default(), FrameInterpolate));
    info!("Spawned local player {entity:?}");
}

/// Another player appeared: give them a blocky body.
fn on_remote_player(
    trigger: On<Add<Interpolated>>,
    players: Query<&PlayerColor, With<PlayerId>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Ok(color) = players.get(trigger.entity) else {
        return;
    };
    let body = materials.add(StandardMaterial { base_color: color.0, perceptual_roughness: 0.8, ..default() });
    let dark = materials.add(StandardMaterial { base_color: Color::srgb(0.12, 0.13, 0.15), ..default() });
    let pack = materials.add(StandardMaterial {
        base_color: color.0,
        emissive: LinearRgba::from(color.0) * 4.0,
        ..default()
    });
    let visor = materials.add(StandardMaterial {
        base_color: Color::srgb(0.1, 0.9, 1.0),
        emissive: LinearRgba::rgb(0.2, 2.0, 2.4),
        ..default()
    });
    let size = PLAYER_HALF_EXTENTS * 2.0;
    commands.entity(trigger.entity).insert((Transform::default(), Visibility::default())).with_children(|p| {
        // Torso and legs.
        p.spawn((
            Mesh3d(meshes.add(Cuboid::new(size.x, size.y * 0.75, size.z * 0.7))),
            MeshMaterial3d(body.clone()),
            Transform::from_xyz(0.0, size.y * 0.375, 0.0),
        ));
        // Head with a glowing visor on the front (-Z), so you can see which way they face.
        p.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.5, 0.42, 0.5))),
            MeshMaterial3d(body),
            Transform::from_xyz(0.0, size.y * 0.75 + 0.21, 0.0),
        ))
        .with_child((
            Mesh3d(meshes.add(Cuboid::new(0.42, 0.12, 0.05))),
            MeshMaterial3d(visor),
            Transform::from_xyz(0.0, 0.03, -0.26),
        ));
        // A backpack glowing in the team colour, so you can tell sides apart from behind too.
        p.spawn((
            Mesh3d(meshes.add(Cuboid::new(size.x * 0.6, size.y * 0.3, 0.18))),
            MeshMaterial3d(pack),
            Transform::from_xyz(0.0, size.y * 0.55, size.z * 0.35 + 0.09),
        ));
        // A rifle held at the hip, pointing forward.
        p.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.1, 0.12, 0.7))),
            MeshMaterial3d(dark),
            Transform::from_xyz(0.32, size.y * 0.55, -0.3),
        ));
    });
}

fn grab_cursor(
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    if mouse.just_pressed(MouseButton::Left) {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
    if keys.just_pressed(KeyCode::Escape) {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

fn mouse_look(
    motion: Res<AccumulatedMouseMotion>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    settings: Res<crate::settings::Settings>,
    mut look: ResMut<LocalLook>,
) {
    if !is_mouse_captured(&cursor) {
        return;
    }
    let d = motion.delta * MOUSE_SENSITIVITY * settings.sensitivity;
    look.0.yaw = (look.0.yaw - d.x).rem_euclid(core::f32::consts::TAU);
    look.0.pitch = (look.0.pitch - d.y).clamp(-1.54, 1.54);
}

/// Sample the keyboard and mouse once per tick into the input buffer lightyear sends to the server.
fn buffer_input(
    mut query: Query<&mut ActionState<PlayerInput>, With<InputMarker<PlayerInput>>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    look: Res<LocalLook>,
    spawn_choice: Res<crate::conquest::SpawnChoice>,
    class_choice: Res<crate::conquest::ClassChoice>,
) {
    let Ok(mut action) = query.single_mut() else {
        return;
    };
    let spawn_at = spawn_choice.0;
    let class_choice = class_choice.0.map_or(0, |c| c.choice());
    // While the mouse isn't captured (e.g. after pressing Esc) the game ignores input, so clicking
    // to recapture doesn't also fire a shot.
    if !is_mouse_captured(&cursor) {
        action.0 = PlayerInput { look: look.0, spawn_at, class_choice, ..default() };
        return;
    }
    let axis = |pos: KeyCode, neg: KeyCode| keys.pressed(pos) as i8 - keys.pressed(neg) as i8;
    action.0 = PlayerInput {
        forward: axis(KeyCode::KeyW, KeyCode::KeyS),
        strafe: axis(KeyCode::KeyD, KeyCode::KeyA),
        jump: keys.pressed(KeyCode::Space),
        sprint: keys.pressed(KeyCode::ShiftLeft),
        fire: mouse.pressed(MouseButton::Left),
        reload: keys.pressed(KeyCode::KeyR),
        interact: keys.pressed(KeyCode::KeyE),
        gadget: keys.pressed(KeyCode::KeyG),
        spawn_at,
        class_choice,
        look: look.0,
    };
}

type LocalSim<'a> = (
    &'a mut Position,
    &'a mut Velocity,
    &'a mut Look,
    &'a mut Weapon,
    &'a mut shared::classes::Gadget,
    &'a shared::classes::Class,
    &'a Health,
    Option<&'a Seated>,
    &'a ActionState<PlayerInput>,
);

type VehicleState<'a> = (
    &'a Vehicle,
    &'a av::Position,
    &'a av::Rotation,
    &'a av::LinearVelocity,
    &'a av::AngularVelocity,
    Has<Predicted>,
);

/// Client-side prediction: run the same movement and weapon code as the server, straight away.
/// Lightyear rolls back and replays these ticks if the server disagrees.
fn predict_local_player(
    mut query: Query<LocalSim, With<Predicted>>,
    vehicles: Query<VehicleState>,
    matches: Query<&shared::conquest::MatchState>,
    rollback: Option<Res<Rollback>>,
    mut shots: ResMut<PendingLocalShots>,
) {
    let obstacles = vehicle_obstacles(vehicles.iter().map(|(k, p, r, v, w, _)| (k, p, r, v, w)));
    // Frozen between rounds, like on the server.
    let live = matches.iter().next().is_none_or(|m| m.live());
    for (mut pos, mut vel, mut look, mut weapon, mut gadget, class, health, seated, input) in &mut query {
        let alive = health.is_alive() && live;
        match seated {
            None => {
                let jetpack = (*class == shared::classes::Class::Recon).then_some(&mut *gadget);
                step_player(&mut pos, &mut vel, &mut look, &input.0, alive, &obstacles, jetpack)
            }
            Some(seated) => {
                // Seated: the vehicle carries us. If we're driving it, it's predicted, so pose
                // ourselves at the seat exactly like the server does. As a passenger it's
                // interpolated, so leave our position to the server.
                if let Ok((kind, vpos, vrot, vvel, _, true)) = vehicles.get(seated.vehicle) {
                    pos.0 = seat_feet(*kind, vpos.0, vrot.0, seated.seat);
                    vel.0 = vvel.0;
                }
                look.yaw = input.0.look.yaw;
                look.pitch = input.0.look.pitch;
            }
        }
        let can_shoot = alive && seated.is_none_or(|s| s.seat.can_shoot());
        let fired = weapon::step_weapon(&mut weapon, &input.0, can_shoot);
        // During a rollback we're replaying ticks whose shots were already drawn.
        if fired && rollback.is_none() {
            let kind = weapon.kind.spec().shot;
            let (origin, velocity) = weapon::shot_from(pos.0, &look, kind);
            shots.0.push(LocalShot { origin, velocity, kind });
        }
    }
}

/// Distance of the chase camera behind the vehicle you're driving.
fn chase_distance(kind: Vehicle) -> f32 {
    match kind {
        Vehicle::Buggy => 8.0,
        Vehicle::Tank => 11.0,
        Vehicle::Gunship => 15.0,
    }
}

fn follow_local_player(
    player: Single<(&Position, &Health, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<(&Vehicle, &av::Position, &av::Rotation)>,
    mut camera: Single<&mut Transform, With<FpsCamera>>,
    look: Res<LocalLook>,
) {
    let (pos, health, seated) = *player;
    let seat = seated.and_then(|s| vehicles.get(s.vehicle).ok().map(|(k, p, r)| (*k, s.seat, p.0, r.0)));
    match seat {
        // Driving: third-person chase camera orbiting the vehicle with the mouse. The camera
        // looks along your aim, so the crosshair in the middle of the screen is roughly where
        // the vehicle's gun points.
        Some((kind, Seat::Driver, vpos, _)) => {
            let max_pitch = if kind.is_aircraft() { 0.6 } else { 0.3 };
            let orbit = Quat::from_euler(EulerRot::YXZ, look.0.yaw, look.0.pitch.clamp(-0.9, max_pitch), 0.0);
            let target = vpos + Vec3::Y * (kind.half().y + 1.0);
            let eye = target + orbit * Vec3::new(0.0, 0.0, chase_distance(kind)) + Vec3::Y * 1.0;
            let floor = shared::terrain::height_at(eye) + 0.5;
            **camera = Transform::from_translation(eye.with_y(eye.y.max(floor))).looking_to(orbit * Vec3::NEG_Z, Vec3::Y);
        }
        // Gunner: first person from the seat on the (smoothly drawn) vehicle.
        Some((kind, seat, vpos, vrot)) => {
            camera.translation = seat_eye(kind, vpos, vrot, seat);
            camera.rotation = Quat::from_euler(EulerRot::YXZ, look.0.yaw, look.0.pitch, 0.0);
        }
        None => {
            // When dead, slump to the floor.
            let eye = if health.is_alive() { EYE_HEIGHT } else { 0.4 };
            camera.translation = pos.0 + Vec3::Y * eye;
            let roll = if health.is_alive() { 0.0 } else { 0.35 };
            camera.rotation = Quat::from_euler(EulerRot::YXZ, look.0.yaw, look.0.pitch, roll);
        }
    }
}

/// When getting into a vehicle, face the way it's pointing.
fn face_forward_on_enter(
    player: Query<&Seated, (With<LocalPlayer>, Added<Seated>)>,
    vehicles: Query<&av::Rotation, With<Vehicle>>,
    mut look: ResMut<LocalLook>,
) {
    if let Ok(seated) = player.single()
        && let Ok(rot) = vehicles.get(seated.vehicle)
    {
        look.0 = Look { yaw: yaw_of(rot.0), pitch: -0.15 };
    }
}

/// After respawning, turn to face the middle of the arena like the server does.
fn face_center_on_respawn(
    player: Query<(&Position, &Health), (With<LocalPlayer>, Changed<Health>)>,
    mut was_alive: Local<bool>,
    mut look: ResMut<LocalLook>,
) {
    let Ok((pos, health)) = player.single() else {
        return;
    };
    let alive = health.is_alive();
    if alive && !*was_alive {
        look.0 = Look { yaw: yaw_towards_center(pos.0), pitch: 0.0 };
    }
    *was_alive = alive;
}

type RemoteBody<'a> = (&'a Position, &'a Look, &'a Health, Option<&'a Seated>, &'a mut Transform, &'a mut Visibility);

fn place_remote_players(
    mut query: Query<RemoteBody, With<Interpolated>>,
    vehicles: Query<(&Vehicle, &av::Position, &av::Rotation)>,
) {
    for (pos, look, health, seated, mut transform, mut visibility) in &mut query {
        // Seated players are drawn on the vehicle as we see it, which may be on a different
        // timeline from them (e.g. when we're driving and they're our gunner).
        let seat = seated.and_then(|s| vehicles.get(s.vehicle).ok().map(|(k, p, r)| (*k, s.seat, p.0, r.0)));
        transform.translation = match seat {
            Some((kind, seat, vpos, vrot)) => seat_feet(kind, vpos, vrot, seat),
            None => pos.0,
        };
        transform.rotation = Quat::from_rotation_y(look.yaw);
        *visibility = if health.is_alive() { Visibility::Inherited } else { Visibility::Hidden };
    }
}

/// Hold right mouse to zoom with the marksman rifle.
fn zoom(
    mouse: Res<ButtonInput<MouseButton>>,
    local: Query<(&Weapon, &Health, Option<&Seated>), With<LocalPlayer>>,
    mut projection: Single<&mut Projection, With<FpsCamera>>,
    time: Res<Time>,
) {
    let scoped = local.single().is_ok_and(|(w, h, s)| {
        w.kind == shared::weapon::WeaponKind::Marksman && h.is_alive() && s.is_none() && mouse.pressed(MouseButton::Right)
    });
    if let Projection::Perspective(p) = &mut **projection {
        let target = if scoped { 25f32 } else { 80f32 }.to_radians();
        p.fov += (target - p.fov) * (time.delta_secs() * 14.0).min(1.0);
    }
}

/// Driving a vehicle with a gun: fire it on our predicted copy straight away and draw the shot.
fn predict_vehicle_gun(
    driver: Query<(&Seated, &ActionState<PlayerInput>, &Health), (With<LocalPlayer>, With<Predicted>)>,
    mut vehicles: Query<(&Vehicle, &av::Position, &av::Rotation, &mut shared::vehicle::VehicleWeapon), With<Predicted>>,
    rollback: Option<Res<Rollback>>,
    mut shots: ResMut<PendingLocalShots>,
) {
    let Ok((seated, input, health)) = driver.single() else {
        return;
    };
    if seated.seat != Seat::Driver {
        return;
    }
    let Ok((kind, pos, rot, mut weapon)) = vehicles.get_mut(seated.vehicle) else {
        return;
    };
    let fired = shared::vehicle::step_vehicle_gun(*kind, &mut weapon, input.0.fire && health.is_alive());
    if fired
        && rollback.is_none()
        && let Some((kind, origin, velocity)) = shared::vehicle::vehicle_shot(*kind, pos.0, rot.0, &input.0.look)
    {
        shots.0.push(LocalShot { origin, velocity, kind });
    }
}

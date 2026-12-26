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
use shared::movement::{EYE_HEIGHT, step_player};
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
            .init_resource::<WantedSlot>()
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
            .init_resource::<Aim>()
            .init_resource::<GunSight>()
            .init_resource::<Shake>()
            .add_systems(PostUpdate, shake_camera.after(CameraPlacement).after(crate::story::AfterCameraPlacement).before(TransformSystems::Propagate))
            .add_systems(
                Update,
                (grab_cursor, aim_down_sights, mouse_look, pick_weapon).chain().run_if(in_state(crate::GameState::Playing)),
            )
            .add_systems(
                PostUpdate,
                (follow_local_player.in_set(CameraPlacement), place_remote_players)
                    .after(FrameInterpolationSystems::Interpolate)
                    .before(TransformSystems::Propagate),
            );
    }
}

/// Where the camera is put each frame (after which a benchmark can move it).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraPlacement;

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

/// Which weapon you want out: 1 = primary, 2 = secondary (the engineer's launcher). Sent with
/// every input; back to 1 when you die.
#[derive(Resource)]
pub struct WantedSlot(pub u8);

impl Default for WantedSlot {
    fn default() -> Self {
        Self(1)
    }
}

/// 1 / 2 pick a weapon, the mouse wheel flips between them. (While dead, the number keys pick a
/// spawn point instead: see `conquest::pick_spawn`.)
fn pick_weapon(
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    local: Query<(&Health, &Loadout), With<LocalPlayer>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    mut wanted: ResMut<WantedSlot>,
) {
    let Ok((health, loadout)) = local.single() else {
        return;
    };
    if !health.is_alive() || loadout.holstered.is_none() {
        wanted.0 = 1;
        return;
    }
    if !is_mouse_captured(&cursor) {
        return;
    }
    if keys.just_pressed(KeyCode::Digit1) {
        wanted.0 = 1;
    } else if keys.just_pressed(KeyCode::Digit2) {
        wanted.0 = 2;
    } else if scroll.delta.y != 0.0 {
        wanted.0 = if wanted.0 == 1 { 2 } else { 1 };
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        FpsCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: 80f32.to_radians(), near: 0.05, ..default() }),
        Transform::from_xyz(0.0, 30.0, 70.0).looking_at(Vec3::ZERO, Vec3::Y),
        crate::world::fog(),
        // Makes plasma bolts, impacts and visors glow.
        Bloom::NATURAL,
        // The water shader reads it to see how much water is in front of what's under it, and
        // the decals (effects.rs) to lie on the ground.
        bevy::core_pipeline::prepass::DepthPrepass,
        // Decals can't have MSAA; anti-aliasing is SMAA (world.rs, `apply_graphics`).
        Msaa::Off,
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
    projection: Single<&Projection, With<FpsCamera>>,
    mut look: ResMut<LocalLook>,
) {
    // Slower when zoomed in, so the view moves the same on screen.
    let zoom = match *projection {
        Projection::Perspective(p) => p.fov / HIP_FOV.to_radians(),
        _ => 1.0,
    };
    if !is_mouse_captured(&cursor) {
        return;
    }
    let d = motion.delta * MOUSE_SENSITIVITY * settings.sensitivity * zoom;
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
    slot: Res<WantedSlot>,
) {
    let Ok(mut action) = query.single_mut() else {
        return;
    };
    let spawn_at = spawn_choice.0;
    let class_choice = class_choice.0.map_or(0, |c| c.choice());
    // While the mouse isn't captured (e.g. after pressing Esc) the game ignores input, so clicking
    // to recapture doesn't also fire a shot.
    if !is_mouse_captured(&cursor) {
        action.0 = PlayerInput { look: look.0, spawn_at, class_choice, slot: slot.0, ..default() };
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
        detonate: keys.pressed(KeyCode::KeyF),
        spawn_at,
        class_choice,
        slot: slot.0,
        flares: keys.pressed(KeyCode::KeyX),
        switch_seat: keys.pressed(KeyCode::KeyC),
        look: look.0,
    };
}

type LocalSim<'a> = (
    &'a mut Position,
    &'a mut Velocity,
    &'a mut Look,
    &'a mut Weapon,
    &'a mut Loadout,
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
    rubble: Query<&shared::level::Rubble>,
    rollback: Option<Res<Rollback>>,
    mut shots: ResMut<PendingLocalShots>,
) {
    let rubble = rubble.iter().next().unwrap_or(&shared::level::NO_RUBBLE);
    let obstacles = vehicle_obstacles(vehicles.iter().map(|(k, p, r, v, w, _)| (k, p, r, v, w)));
    // Frozen between rounds, like on the server.
    let live = matches.iter().next().is_none_or(|m| m.live());
    for (mut pos, mut vel, mut look, mut weapon, mut loadout, mut gadget, class, health, seated, input) in &mut query {
        let alive = health.is_alive() && live;
        match seated {
            None => {
                let jetpack = (*class == shared::classes::Class::Recon).then_some(&mut *gadget);
                step_player(&mut pos, &mut vel, &mut look, &input.0, alive, &obstacles, jetpack, rubble)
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
        // (Same rule as the server: not while swimming.)
        let can_shoot = alive && seated.is_none_or(|s| s.seat.can_shoot()) && !shared::terrain::is_swimming(pos.0);
        weapon::step_loadout(&mut weapon, &mut loadout, &input.0, alive);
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
        Vehicle::Bike => 6.5,
    }
}

fn follow_local_player(
    player: Single<(&Position, &Health, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<(&Vehicle, &av::Position, &av::Rotation)>,
    mut camera: Single<&mut Transform, With<FpsCamera>>,
    look: Res<LocalLook>,
    aim: Res<Aim>,
    sight: Res<GunSight>,
) {
    let (pos, health, seated) = *player;
    let seat = seated.and_then(|s| vehicles.get(s.vehicle).ok().map(|(k, p, r)| (*k, s.seat, p.0, r.0)));
    match seat {
        // Driving: third-person chase camera orbiting the vehicle with the mouse. The camera
        // looks along your aim, so the crosshair in the middle of the screen is roughly where
        // the vehicle's gun points.
        Some((kind, Seat::Driver, vpos, vrot)) => {
            let max_pitch = if kind.is_aircraft() { 0.6 } else { 0.3 };
            let orbit = Quat::from_euler(EulerRot::YXZ, look.0.yaw, look.0.pitch.clamp(-0.9, max_pitch), 0.0);
            let target = vpos + Vec3::Y * (kind.half().y + 1.0);
            let eye = target + orbit * Vec3::new(0.0, 0.0, chase_distance(kind)) + Vec3::Y * 1.0;
            let floor = shared::terrain::height_at(eye) + 0.5;
            let mut eye = eye.with_y(eye.y.max(floor));
            // The gunship's sight: slide forward to the sensor just above the chin gun.
            if sight.0
                && aim.0 > 0.0
                && let Some((_, muzzle, _)) = shared::vehicle::vehicle_shot(kind, vpos, vrot, &look.0)
            {
                let sensor = muzzle + Vec3::Y * 0.35 + orbit * Vec3::NEG_Z * 0.3;
                eye = eye.lerp(sensor, aim.eased());
            }
            **camera = Transform::from_translation(eye).looking_to(orbit * Vec3::NEG_Z, Vec3::Y);
        }
        // The gunship's gunner looks through the sensor on its nose.
        Some((Vehicle::Gunship, Seat::Weapons, vpos, vrot)) => {
            camera.translation = shared::vehicle::weapons_eye(vpos, vrot);
            camera.rotation = Quat::from_euler(EulerRot::YXZ, look.0.yaw, look.0.pitch, 0.0);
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

/// Camera shake: how shaken the view is right now (0..=1), added to by blasts nearby, being
/// hit, and firing something heavy; it dies away in about half a second. The shake is its
/// square, so small knocks barely register and big ones kick.
#[derive(Resource, Default)]
pub struct Shake(f32);

impl Shake {
    pub fn add(&mut self, amount: f32) {
        self.0 = (self.0 + amount).min(1.0);
    }

    /// A blast of this radius at `at`, felt at `eye`: full strength next to it, nothing at six
    /// times its radius.
    pub fn blast(&mut self, at: Vec3, radius: f32, eye: Vec3) {
        let near = 1.0 - at.distance(eye) / (radius * 6.0);
        if near > 0.0 {
            self.add((radius / 6.0).clamp(0.4, 1.2) * near);
        }
    }
}

/// The most the view turns (radians), and how fast the shake dies away (per second).
const SHAKE_ANGLE: f32 = 0.03;
const SHAKE_DECAY: f32 = 2.2;

/// Jolt the camera (after it's been placed for the frame, so it doesn't accumulate).
fn shake_camera(
    time: Res<Time>,
    settings: Res<crate::settings::Settings>,
    mut shake: ResMut<Shake>,
    mut camera: Single<&mut Transform, With<FpsCamera>>,
) {
    shake.0 = (shake.0 - SHAKE_DECAY * time.delta_secs()).max(0.0);
    if shake.0 <= 0.0 || !settings.shake {
        return;
    }
    let (t, amount) = (time.elapsed_secs(), shake.0 * shake.0 * SHAKE_ANGLE);
    // Three out-of-step wobbles: it never repeats in the half second it lasts.
    let jolt = Quat::from_euler(EulerRot::YXZ, (t * 71.0).sin() * amount, (t * 83.0 + 1.3).sin() * amount, (t * 59.0 + 2.1).sin() * amount * 0.6);
    camera.rotation *= jolt;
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

/// (And your own body, which shows when you're driving: see `soldier.rs`.)
fn place_remote_players(
    mut query: Query<RemoteBody, Or<(With<Interpolated>, With<LocalPlayer>)>>,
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
        // Someone sitting goes with the seat, however the vehicle banks (`soldier.rs` turns their
        // upper body to look); anyone else faces where they look.
        transform.rotation = match seat {
            Some((kind, seat, _, vrot)) if kind.seat_sits(seat) => vrot,
            // At a ring-mounted gun: standing on the deck as it tilts, squarely behind the gun.
            Some((kind, Seat::Weapons, _, vrot)) if let Some(gun) = kind.spec().mount => {
                let aim = vrot.inverse() * shared::vehicle::gun_aim(&gun, look);
                vrot * Quat::from_rotation_y((-aim.x).atan2(-aim.z))
            }
            _ => Quat::from_rotation_y(look.yaw),
        };
        // (The dead are hidden by `soldier.rs`, which leaves their body behind as a corpse.)
        let _ = health;
        visibility.set_if_neq(Visibility::Inherited);
    }
}

/// How far the gun is raised to your eye: 0 at the hip, 1 looking down the sights. Hold right
/// mouse. Purely visual (zoom, viewmodel, HUD); shots go where you look either way.
#[derive(Resource, Default)]
pub struct Aim(pub f32);

impl Aim {
    /// Eased, for blending positions and zoom.
    pub fn eased(&self) -> f32 {
        self.0 * self.0 * (3.0 - 2.0 * self.0)
    }
}

/// Flying the gunship, right mouse looks through its nose sensor instead: the camera moves from
/// the chase view to the chin gun, zoomed in, with a gunsight drawn over it (`hud::gunsight`).
/// True while you're flying one or in its gunner's seat (whether or not you're zoomed: that's
/// [`Aim`]).
#[derive(Resource, Default, PartialEq)]
pub struct GunSight(pub bool);

/// Test scripts hold "right mouse" with this (they can't press buttons).
#[derive(Resource, Default)]
pub struct ScriptAim(pub bool);

/// The gunship sight's field of view: twice the magnification of the normal view (80 degrees).
const GUNSIGHT_FOV: f32 = 45.6;

/// The tank's gun sight: about 3x (for long shots with the cannon).
const TANK_SIGHT_FOV: f32 = 30.0;

const HIP_FOV: f32 = 80.0;
/// Seconds to raise the gun (or lower it).
const AIM_SECS: f32 = 0.13;

pub fn aim_down_sights(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    local: Query<(&Weapon, &Health, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<&Vehicle>,
    mut aim: ResMut<Aim>,
    mut sight: ResMut<GunSight>,
    script: Option<Res<ScriptAim>>,
    mut projection: Single<&mut Projection, With<FpsCamera>>,
    time: Res<Time>,
) {
    let driving = |kind: Vehicle| {
        local.single().ok().and_then(|(_, _, s)| s).is_some_and(|s| s.seat == Seat::Driver && vehicles.get(s.vehicle).is_ok_and(|k| *k == kind))
    };
    // (The gunship's gunner has the same sight as its pilot, and is always looking through it.)
    let flying_gunship =
        driving(Vehicle::Gunship)
            || local.single().ok().and_then(|(_, _, s)| s).is_some_and(|s| {
                s.seat == Seat::Weapons && vehicles.get(s.vehicle).is_ok_and(|k| *k == Vehicle::Gunship)
            });
    let tank_sight = driving(Vehicle::Tank);
    sight.set_if_neq(GunSight(flying_gunship));
    let (kind, can_aim) = match local.single() {
        Ok((w, h, seated)) => (
            w.kind,
            h.is_alive()
                && (flying_gunship
                    || tank_sight
                    // (The launcher reloads while you're still steering its rocket, so it stays aimed.)
                    || ((!w.is_reloading() || w.kind == shared::weapon::WeaponKind::Launcher)
                        && seated.is_none_or(|s| s.seat.can_shoot()))),
        ),
        Err(_) => (shared::weapon::WeaponKind::Rifle, false),
    };
    let held = (is_mouse_captured(&cursor) && mouse.pressed(MouseButton::Right)) || script.is_some_and(|s| s.0);
    let wanted = can_aim && held;
    let step = time.delta_secs() / AIM_SECS;
    aim.0 = (aim.0 + if wanted { step } else { -step }).clamp(0.0, 1.0);
    if let Projection::Perspective(p) = &mut **projection {
        let zoomed = if flying_gunship {
            GUNSIGHT_FOV
        } else if tank_sight {
            TANK_SIGHT_FOV
        } else {
            crate::models::aim_fov(kind)
        };
        let fov = HIP_FOV + (zoomed - HIP_FOV) * aim.eased();
        p.fov = fov.to_radians();
    }
}

/// Driving a vehicle with a gun: fire it on our predicted copy straight away and draw the shot.
fn predict_vehicle_gun(
    driver: Query<(&Seated, &ActionState<PlayerInput>, &Health), (With<LocalPlayer>, With<Predicted>)>,
    mut vehicles: Query<(&Vehicle, &av::Position, &av::Rotation, &mut shared::vehicle::VehicleWeapon), With<Predicted>>,
    matches: Query<&shared::conquest::MatchState>,
    rollback: Option<Res<Rollback>>,
    timeline: Res<LocalTimeline>,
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
    // (As on the server: the gun swings round towards the view, and fires where it's pointing.)
    shared::vehicle::step_turret(*kind, &mut weapon, &input.0.look);
    // Nobody fires between rounds.
    let live = matches.iter().next().is_none_or(|m| m.live());
    let fire = input.0.fire && health.is_alive() && live;
    let fired = shared::vehicle::step_vehicle_gun(*kind, &mut weapon, fire, input.0.slot);
    if fired
        && rollback.is_none()
        && let Some(gun) = shared::vehicle::active_gun(*kind, &weapon)
    {
        let aim = shared::vehicle::turret_look(&weapon);
        let (kind, origin, velocity) = shared::vehicle::gun_shot_on(&gun, pos.0, rot.0, &aim, timeline.tick().0);
        shots.0.push(LocalShot { origin, velocity, kind });
    }
}

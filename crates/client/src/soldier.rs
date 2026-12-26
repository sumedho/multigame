//! Players' bodies (everyone else's, and your own when you see yourself driving): the soldier model (art/soldier.py), animated from what we know about
//! them (no extra network data): how they're moving, where they're looking, whether they're in a
//! vehicle, and whether they're alive.
//!
//! On top of the clip that's playing, the legs turn towards the direction of travel (hips yaw) and
//! the upper body turns back to face the aim and tilts with it (spine), so strafing and looking up
//! or down read correctly from any side.

use crate::model_material::ModelMaterial;
use crate::models::{Models, TeamTint, find_named};
use crate::player::LocalPlayer;
use bevy::platform::collections::HashMap;
use bevy::animation::RepeatAnimation;
use bevy::app::AnimationSystems;
use bevy::gltf::Gltf;
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use core::time::Duration;
use lightyear::prelude::*;
use shared::classes::Class;
use shared::protocol::{Health, Look, PlayerColor, PlayerId, Position, Weapon};
use shared::vehicle::{Seat, Seated, Vehicle};
use shared::weapon::WeaponKind;

pub struct SoldierPlugin;

impl Plugin for SoldierPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<KillShots>()
            .add_observer(add_body)
            .add_observer(add_own_body)
            .add_observer(on_body_ready)
            .add_systems(Update, (build_animation_graph, (change_class, choose_animations, swap_weapons, follow_team_colour).chain(), age_corpses, warm_corpse_pipelines))
            .add_systems(
                PostUpdate,
                pose_bones.after(AnimationSystems).before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Anim {
    Idle,
    Run,
    Sprint,
    Jump,
    Sit,
    Ride,
    /// The same two, with the hands on the controls: the buggy's driver, the Wasp's rider.
    Drive,
    Pilot,
    /// Standing at the buggy's deck gun, hands on its grips.
    Gunner,
    /// Falling onto the back...
    Death,
    /// ...and face down.
    Facedown,
}

impl Anim {
    const ALL: [Anim; 11] = [
        Anim::Idle,
        Anim::Run,
        Anim::Sprint,
        Anim::Jump,
        Anim::Sit,
        Anim::Ride,
        Anim::Drive,
        Anim::Pilot,
        Anim::Gunner,
        Anim::Death,
        Anim::Facedown,
    ];

    /// Hands on something other than their own weapon, which is stowed.
    fn hands_full(self) -> bool {
        matches!(self, Anim::Drive | Anim::Pilot | Anim::Gunner)
    }

    fn seated(self) -> bool {
        matches!(self, Anim::Sit | Anim::Ride | Anim::Drive | Anim::Pilot)
    }

    fn clip_name(self) -> &'static str {
        match self {
            Anim::Idle => "idle",
            Anim::Run => "run",
            Anim::Sprint => "sprint",
            Anim::Jump => "jump",
            Anim::Sit => "sit",
            Anim::Ride => "ride",
            Anim::Drive => "drive",
            Anim::Pilot => "pilot",
            Anim::Gunner => "gunner",
            Anim::Death => "death",
            Anim::Facedown => "facedown",
        }
    }
}

#[derive(Resource)]
struct SoldierAnimations {
    graph: Handle<AnimationGraph>,
    nodes: Vec<(Anim, AnimationNodeIndex)>,
}

impl SoldierAnimations {
    fn node(&self, anim: Anim) -> AnimationNodeIndex {
        self.nodes.iter().find(|(a, _)| *a == anim).unwrap().1
    }
}

fn build_animation_graph(
    existing: Option<Res<SoldierAnimations>>,
    models: Res<Models>,
    gltfs: Res<Assets<Gltf>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut commands: Commands,
) {
    if existing.is_some() {
        return;
    }
    let Some(gltf) = gltfs.get(&models.soldier_gltf) else {
        return;
    };
    let mut graph = AnimationGraph::new();
    let mut nodes = Vec::new();
    for anim in Anim::ALL {
        let Some(clip) = gltf.named_animations.get(anim.clip_name()) else {
            error!("soldier.glb has no '{}' animation", anim.clip_name());
            continue;
        };
        nodes.push((anim, graph.add_clip(clip.clone(), 1.0, graph.root)));
    }
    commands.insert_resource(SoldierAnimations { graph: graphs.add(graph), nodes });
}

/// On a remote player: their body's parts and animation state.
#[derive(Component)]
pub struct Rig {
    body: Entity,
    /// The class whose model the body is.
    class: Class,
    animator: Option<Entity>,
    hips: Option<Entity>,
    spine: Option<Entity>,
    socket: Option<Entity>,
    /// Axes in the hips' and spine's own frames: "up" for yaw, "right" for pitch.
    hips_up: Vec3,
    spine_up: Vec3,
    spine_right: Vec3,
    /// Undoes the weapon socket's rest rotation, so the gun points the way the body faces.
    socket_fix: Quat,
    current: Option<Anim>,
    /// The first clip it played, started before it had `AnimationTransitions`: they don't know
    /// about it, so it has to be stopped by hand at the first change (or it keeps playing at full
    /// weight under everything after it: every pose half-blended with standing).
    untracked: Option<Anim>,
    weapon: Option<(WeaponKind, Entity)>,
    /// Smoothed velocity (from interpolated positions), legs' yaw relative to the aim.
    last_pos: Option<Vec3>,
    velocity: Vec3,
    leg_yaw: f32,
    /// How far the upper body is turned from the way the body faces (someone sitting down).
    twist: f32,
    pitch: f32,
    alive: bool,
}

impl Rig {
    fn new(body: Entity, class: Class) -> Self {
        Rig {
            body,
            class,
            animator: None,
            hips: None,
            spine: None,
            socket: None,
            hips_up: Vec3::Y,
            spine_up: Vec3::Y,
            spine_right: Vec3::X,
            socket_fix: Quat::IDENTITY,
            current: None,
            untracked: None,
            weapon: None,
            last_pos: None,
            velocity: Vec3::ZERO,
            leg_yaw: 0.0,
            twist: 0.0,
            pitch: 0.0,
            alive: true,
        }
    }
}

#[derive(Component)]
struct Body(Entity);

/// Where the shot that killed each player came from (from the kill feed, which arrives a little
/// before we see them die), until their body falls.
#[derive(Resource, Default)]
pub struct KillShots(HashMap<PeerId, (Vec3, f32)>);

impl KillShots {
    pub fn note(&mut self, victim: PeerId, from: Vec3, now: f32) {
        self.0.retain(|_, (_, at)| now - *at < 3.0);
        self.0.insert(victim, (from, now));
    }

    fn take(&mut self, victim: PeerId, now: f32) -> Option<Vec3> {
        self.0.remove(&victim).filter(|(_, at)| now - *at < 3.0).map(|(from, _)| from)
    }
}

/// A dead player's body, left where they fell: it stays down for `CORPSE_LIES_SECS`, then fades
/// away over `CORPSE_FADE_SECS`. (The player gets a fresh body for their next life.)
#[derive(Component)]
struct Corpse {
    age: f32,
    /// It twists as it falls, to land pointing away from the shot: how far it has left to turn
    /// (radians about the vertical), and how fast.
    turn_left: f32,
    turn_rate: f32,
    /// Its own see-through copies of its materials, once it's fading, with the glow each had.
    fading: Option<(Vec<(Handle<ModelMaterial>, LinearRgba)>, Vec<(Handle<StandardMaterial>, LinearRgba)>)>,
}

const CORPSE_LIES_SECS: f32 = 10.0;
const CORPSE_FADE_SECS: f32 = 2.5;
/// The twist is over by the time the body's halfway down.
const CORPSE_TURN_SECS: f32 = 0.35;

/// How a body falls when hit from `towards_shooter` (from the body, need not be normalised)
/// while facing `facing`: the clip, and how far to turn it (radians about the vertical, positive
/// anticlockwise from above) so it falls straight away from the shot. Hit from the front it goes
/// over backwards, turning to face the shooter; hit from behind it goes down on its face, turning
/// its back to them. Never more than a quarter turn. No direction (a fall, drowning): backwards.
fn fall(facing: Vec3, towards_shooter: Option<Vec3>) -> (Anim, f32) {
    let Some(d) = towards_shooter.map(|d| d.with_y(0.0)).filter(|d| d.length() > 0.3) else {
        return (Anim::Death, 0.0);
    };
    let angle = facing.cross(d).y.atan2(facing.dot(d));
    if angle.abs() <= core::f32::consts::FRAC_PI_2 {
        (Anim::Death, angle)
    } else {
        (Anim::Facedown, angle - angle.signum() * core::f32::consts::PI)
    }
}

/// Another player appeared: give them a body.
fn add_body(
    trigger: On<Add<Interpolated>>,
    players: Query<(&PlayerColor, Option<&Class>), With<PlayerId>>,
    models: Res<Models>,
    mut commands: Commands,
) {
    let player = trigger.entity;
    let Ok((color, class)) = players.get(player) else {
        return;
    };
    let class = class.copied().unwrap_or_default();
    let body = commands
        .spawn((
            Body(player),
            models.soldier(class),
            TeamTint(color.0),
            Transform::default(),
            ChildOf(player),
        ))
        .id();
    commands.entity(player).insert((
        Transform::default(),
        Visibility::default(),
        Rig::new(body, class),
    ));
}

/// Your own body: only ever seen in the seat of something you're driving with the camera behind it
/// (`own_body_shows`); on foot and in the other seats you look out of its eyes.
fn add_own_body(
    trigger: On<Add<LocalPlayer>>,
    players: Query<(&PlayerColor, Option<&Class>)>,
    models: Res<Models>,
    mut commands: Commands,
) {
    let player = trigger.entity;
    let Ok((color, class)) = players.get(player) else {
        return;
    };
    let class = class.copied().unwrap_or_default();
    let body = commands
        .spawn((Body(player), models.soldier(class), TeamTint(color.0), Transform::default(), Visibility::Hidden, ChildOf(player)))
        .id();
    commands.entity(player).insert((Transform::default(), Visibility::default(), Rig::new(body, class)));
}

/// Whether you can see yourself in this seat.
fn own_body_shows(seat: Option<(Vehicle, Seat)>) -> bool {
    matches!(seat, Some((Vehicle::Buggy | Vehicle::Bike | Vehicle::Gunship, Seat::Driver)))
}

/// How far someone sitting is turned to look about: the driver only a little (their hands are on
/// the controls), a passenger as far as they need to aim, near enough.
fn seated_twist(body: Quat, look_yaw: f32, driving: bool) -> f32 {
    let off = look_yaw - shared::vehicle::yaw_of(body);
    let off = off.sin().atan2(off.cos());
    let most = if driving { 0.5 } else { 2.2 };
    off.clamp(-most, most)
}

/// Someone changed class (between lives): give them that class's body.
fn change_class(
    mut players: Query<(Entity, &mut Rig, &Class, &PlayerColor), Changed<Class>>,
    models: Res<Models>,
    mut commands: Commands,
) {
    for (player, mut rig, class, color) in &mut players {
        if rig.class == *class {
            continue;
        }
        commands.entity(rig.body).despawn();
        // Hidden until `choose_animations` has posed it (or for as long as they're dead).
        let body = commands
            .spawn((Body(player), models.soldier(*class), TeamTint(color.0), Transform::default(), Visibility::Hidden, ChildOf(player)))
            .id();
        *rig = Rig { alive: rig.alive, last_pos: rig.last_pos, velocity: rig.velocity, ..Rig::new(body, *class) };
    }
}

/// The body's model has spawned: find its animation player and bones.
fn on_body_ready(
    ready: On<WorldInstanceReady>,
    bodies: Query<&Body>,
    mut rigs: Query<&mut Rig>,
    children: Query<&Children>,
    names: Query<&Name>,
    parents: Query<&ChildOf>,
    transforms: Query<&Transform>,
    players: Query<(), With<AnimationPlayer>>,
) {
    let Ok(Body(player)) = bodies.get(ready.entity) else {
        return;
    };
    let Ok(mut rig) = rigs.get_mut(*player) else {
        return;
    };
    let body = ready.entity;
    rig.animator = children.iter_descendants(body).find(|e| players.contains(*e));
    rig.hips = find_named(body, "hips", &children, &names);
    rig.spine = find_named(body, "spine", &children, &names);
    rig.socket = find_named(body, "WeaponSocket", &children, &names);
    // The bones' own frames depend on how they were rigged; work out which way is up (and right)
    // in each, from the chain of rest rotations up to the body.
    let rest = |mut e: Entity| {
        let mut rot = Quat::IDENTITY;
        while e != body {
            rot = transforms.get(e).map_or(Quat::IDENTITY, |t| t.rotation) * rot;
            let Ok(parent) = parents.get(e) else { break };
            e = parent.parent();
        }
        rot
    };
    if let Some(hips) = rig.hips {
        rig.hips_up = rest(hips).inverse() * Vec3::Y;
    }
    if let Some(socket) = rig.socket {
        rig.socket_fix = rest(socket).inverse();
    }
    if let Some(spine) = rig.spine {
        let r = rest(spine).inverse();
        rig.spine_up = r * Vec3::Y;
        rig.spine_right = r * Vec3::X;
    }
}

/// Pick each body's animation from how its player is moving.
fn choose_animations(
    time: Res<Time>,
    anims: Option<Res<SoldierAnimations>>,
    mut rigs: Query<(Entity, &mut Rig, &Position, &Look, &Health, Option<&Seated>, &PlayerId, &PlayerColor, &Transform, Has<LocalPlayer>)>,
    vehicles: Query<&Vehicle>,
    mut animators: Query<(&mut AnimationPlayer, Option<&mut AnimationTransitions>)>,
    mut bodies: Query<&mut Visibility, With<Body>>,
    mut kills: ResMut<KillShots>,
    models: Res<Models>,
    mut commands: Commands,
) {
    let Some(anims) = anims else {
        return;
    };
    let dt = time.delta_secs().max(1e-4);
    for (player_entity, mut rig, pos, look, health, seated, id, color, placed, own) in &mut rigs {
        let Some(animator) = rig.animator else {
            continue;
        };
        // Velocity from the (interpolated) position, smoothed a little.
        let v = rig.last_pos.map_or(Vec3::ZERO, |last| (pos.0 - last) / dt);
        rig.last_pos = Some(pos.0);
        let k = (dt * 12.0).min(1.0);
        rig.velocity = rig.velocity.lerp(v, k);
        let was_alive = rig.alive;
        rig.alive = health.is_alive();
        // The dead: someone who has just died on their feet, in the open, falls and leaves their
        // body behind (below). Otherwise there's nothing to see until they respawn.
        let mut falls = None;
        if !rig.alive {
            let shown = bodies.get(rig.body).is_ok_and(|v| *v != Visibility::Hidden);
            let on_foot = seated.is_none() && rig.current.is_some_and(|a| !a.seated());
            // (Your own you only see then: the camera stands back from it. See `story.rs`.)
            if was_alive && (shown || own) && on_foot {
                let facing = Vec3::new(-look.yaw.sin(), 0.0, -look.yaw.cos());
                falls = Some(fall(facing, kills.take(id.0, time.elapsed_secs()).map(|from| from - pos.0)));
            } else {
                if let Ok(mut vis) = bodies.get_mut(rig.body) {
                    vis.set_if_neq(Visibility::Hidden);
                }
                continue;
            }
        }

        let flat = rig.velocity.with_y(0.0);
        let speed = flat.length();
        // Which way the legs face, relative to the aim. Backpedalling: the legs face away from the
        // movement and the run plays backwards.
        let forward = Vec3::new(-look.yaw.sin(), 0.0, -look.yaw.cos());
        let mut backwards = false;
        let mut leg_target = 0.0;
        if speed > 0.8 && seated.is_none() {
            let angle = forward.cross(flat).y.atan2(forward.dot(flat));
            if angle.abs() > 1.95 {
                backwards = true;
                leg_target = angle - angle.signum() * core::f32::consts::PI;
            } else {
                leg_target = angle.clamp(-1.2, 1.2);
            }
        }
        rig.leg_yaw += (leg_target - rig.leg_yaw) * (dt * 10.0).min(1.0);
        rig.pitch = look.pitch;

        let seat = seated.and_then(|s| vehicles.get(s.vehicle).ok().map(|k| (*k, s.seat)));
        // Hidden inside the tank.
        if let Ok(mut vis) = bodies.get_mut(rig.body) {
            let inside = matches!(seat, Some((Vehicle::Tank, Seat::Driver)));
            vis.set_if_neq(if inside || (own && !own_body_shows(seat)) { Visibility::Hidden } else { Visibility::Inherited });
        }
        // Sitting, the body goes with the seat and only the upper body turns to look.
        let sits = seat.is_some_and(|(kind, seat)| kind.seat_sits(seat));
        let driving = matches!(seat, Some((_, Seat::Driver)));
        rig.twist = if sits { seated_twist(placed.rotation, look.yaw, driving) } else { 0.0 };
        if sits && driving {
            rig.pitch = look.pitch.clamp(-0.25, 0.25);
        }
        if matches!(seat, Some((Vehicle::Buggy, Seat::Weapons))) {
            // Upright at the gun: its grips don't tilt with it.
            rig.pitch = 0.0;
        }
        let (anim, rate) = if let Some((clip, _)) = falls {
            (clip, 1.0)
        } else if let Some((kind, seat)) = seat {
            match (kind, seat) {
                // Down in the Wasp's hull, legs out under the deck.
                (Vehicle::Bike, Seat::Driver) => (Anim::Pilot, 1.0),
                (Vehicle::Bike, _) => (Anim::Ride, 1.0),
                (Vehicle::Buggy, Seat::Weapons) => (Anim::Gunner, 1.0),
                (Vehicle::Buggy, Seat::Driver) | (Vehicle::Gunship, _) => (Anim::Drive, 1.0),
                _ if kind.seat_sits(seat) => (Anim::Sit, 1.0),
                _ => (Anim::Idle, 1.0),
            }
        } else if rig.velocity.y.abs() > 2.5 {
            (Anim::Jump, 1.0)
        } else if speed > 7.5 {
            (Anim::Sprint, speed / 9.5)
        } else if speed > 0.8 {
            (Anim::Run, (speed / 6.0).max(0.5))
        } else {
            (Anim::Idle, 1.0)
        };
        let Ok((mut player, transitions)) = animators.get_mut(animator) else {
            continue;
        };
        if rig.current != Some(anim) {
            let node = anims.node(anim);
            let fade = if falls.is_some() { 0.1 } else { 0.18 };
            let active = match transitions {
                Some(mut t) => {
                    if let Some(first) = rig.untracked.take() {
                        player.stop(anims.node(first));
                    }
                    t.play(&mut player, node, Duration::from_secs_f32(fade))
                }
                None => {
                    rig.untracked = Some(anim);
                    commands
                        .entity(animator)
                        .insert((AnimationGraphHandle(anims.graph.clone()), AnimationTransitions::new()));
                    player.play(node)
                }
            };
            if falls.is_some() {
                active.set_repeat(RepeatAnimation::Never);
            } else {
                active.repeat();
            }
            rig.current = Some(anim);
        }
        if let Some(active) = player.animation_mut(anims.node(anim)) {
            active.set_speed(playback_speed(anim, rate, backwards));
        }
        if let Some((_, turn)) = falls {
            // The body stays behind as a corpse, falling where it stood; the player gets a new
            // one (hidden until they respawn).
            let corpse = rig.body;
            commands.entity(corpse).remove::<(Body, ChildOf)>().insert((
                Corpse { age: 0.0, turn_left: turn, turn_rate: turn.abs() / CORPSE_TURN_SECS, fading: None },
                *placed,
                Visibility::Inherited,
            ));
            if let Some((_, gun)) = rig.weapon {
                commands.entity(gun).insert(Visibility::Hidden);
            }
            let body = commands
                .spawn((
                    Body(player_entity),
                    models.soldier(rig.class),
                    TeamTint(color.0),
                    Transform::default(),
                    Visibility::Hidden,
                    ChildOf(player_entity),
                ))
                .id();
            *rig = Rig { alive: false, ..Rig::new(body, rig.class) };
        }
    }
}

/// A fading corpse is drawn with see-through materials, whose GPU pipelines would otherwise be
/// compiled the first time one fades (a 150 ms hitch mid-fight: see `warmup.rs`). So fade one
/// at startup: a speck of a soldier in front of the camera, through the very same code.
fn warm_corpse_pipelines(
    camera: Query<Entity, With<crate::player::FpsCamera>>,
    models: Res<Models>,
    mut done: Local<bool>,
    mut commands: Commands,
) {
    let Ok(camera) = camera.single() else {
        return;
    };
    if core::mem::replace(&mut *done, true) {
        return;
    }
    commands.spawn((
        // (A second to load, then the fade.)
        Corpse { age: CORPSE_LIES_SECS - 1.0, turn_left: 0.0, turn_rate: 0.0, fading: None },
        models.soldier(Class::Assault),
        TeamTint(Color::WHITE),
        Transform::from_xyz(0.0, 0.0, -0.5).with_scale(Vec3::splat(0.0005)),
        ChildOf(camera),
    ));
}

/// Corpses twist as they fall, lie a while, fade and go.
fn age_corpses(
    time: Res<Time>,
    mut corpses: Query<(Entity, &mut Corpse, &mut Transform)>,
    children: Query<&Children>,
    mut model_parts: Query<&mut MeshMaterial3d<ModelMaterial>>,
    mut plain_parts: Query<&mut MeshMaterial3d<StandardMaterial>>,
    mut model_materials: ResMut<Assets<ModelMaterial>>,
    mut plain_materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut corpse, mut transform) in &mut corpses {
        corpse.age += dt;
        let step = corpse.turn_left.signum() * (corpse.turn_rate * dt).min(corpse.turn_left.abs());
        if step != 0.0 {
            transform.rotate_y(step);
            corpse.turn_left -= step;
        }
        if corpse.age < CORPSE_LIES_SECS {
            continue;
        }
        if corpse.age >= CORPSE_LIES_SECS + CORPSE_FADE_SECS {
            commands.entity(entity).despawn();
            continue;
        }
        // Fading: on see-through copies of its materials (the originals are shared with the
        // living), one per material it uses.
        if corpse.fading.is_none() {
            let (mut models, mut plains) = (HashMap::new(), HashMap::new());
            for part in children.iter_descendants(entity) {
                commands.entity(part).insert(bevy::light::NotShadowCaster);
                if let Ok(mut material) = model_parts.get_mut(part) {
                    let source = material.0.id();
                    if !models.contains_key(&source) {
                        let Some(mut copy) = model_materials.get(source).cloned() else {
                            continue;
                        };
                        copy.base.alpha_mode = AlphaMode::Blend;
                        let glow = copy.base.emissive;
                        models.insert(source, (model_materials.add(copy), glow));
                    }
                    material.0 = models[&source].0.clone();
                } else if let Ok(mut material) = plain_parts.get_mut(part) {
                    let source = material.0.id();
                    if !plains.contains_key(&source) {
                        let Some(mut copy) = plain_materials.get(source).cloned() else {
                            continue;
                        };
                        copy.alpha_mode = AlphaMode::Blend;
                        let glow = copy.emissive;
                        plains.insert(source, (plain_materials.add(copy), glow));
                    }
                    material.0 = plains[&source].0.clone();
                }
            }
            corpse.fading = Some((models.into_values().collect(), plains.into_values().collect()));
        }
        let left = 1.0 - (corpse.age - CORPSE_LIES_SECS) / CORPSE_FADE_SECS;
        let Some((models, plains)) = &corpse.fading else {
            continue;
        };
        for (handle, glow) in models {
            if let Some(mut material) = model_materials.get_mut(handle) {
                material.base.base_color.set_alpha(left);
                material.base.emissive = *glow * left;
            }
        }
        for (handle, glow) in plains {
            if let Some(mut material) = plain_materials.get_mut(handle) {
                material.base_color.set_alpha(left);
                material.emissive = *glow * left;
            }
        }
    }
}

/// How fast a clip plays. Only the run plays backwards (backpedalling): someone killed while
/// backing away had their death clip run backwards too, so it ended at once on its first frame
/// and the body stood there until it respawned.
fn playback_speed(anim: Anim, rate: f32, backwards: bool) -> f32 {
    if backwards && matches!(anim, Anim::Run | Anim::Sprint) { -rate } else { rate }
}

/// Turn the legs towards the direction of travel and the upper body back to the aim. Every clip
/// keys every bone, so this adjusts the freshly animated pose each frame (it doesn't accumulate).
fn pose_bones(rigs: Query<&Rig>, mut transforms: Query<&mut Transform>) {
    for rig in &rigs {
        if !rig.alive || rig.current.is_none() {
            continue;
        }
        if let Some(Ok(mut hips)) = rig.hips.map(|h| transforms.get_mut(h)) {
            hips.rotation *= Quat::from_axis_angle(rig.hips_up, rig.leg_yaw);
        }
        if let Some(Ok(mut spine)) = rig.spine.map(|s| transforms.get_mut(s)) {
            spine.rotation *= Quat::from_axis_angle(rig.spine_up, rig.twist - rig.leg_yaw)
                * Quat::from_axis_angle(rig.spine_right, rig.pitch * 0.8);
        }
    }
}

/// Put the right gun in each soldier's hands (it changes with class). The dead drop theirs, and
/// whoever's driving or at a vehicle's gun has it stowed.
fn swap_weapons(
    mut rigs: Query<(&mut Rig, &Weapon)>,
    models: Res<Models>,
    mut visibility: Query<&mut Visibility>,
    mut commands: Commands,
) {
    for (mut rig, weapon) in &mut rigs {
        let Some(socket) = rig.socket else {
            continue;
        };
        if let Some(Ok(mut vis)) = rig.weapon.map(|(_, gun)| visibility.get_mut(gun)) {
            let held = rig.alive && !rig.current.is_some_and(Anim::hands_full);
            vis.set_if_neq(if held { Visibility::Inherited } else { Visibility::Hidden });
        }
        if rig.weapon.is_some_and(|(kind, _)| kind == weapon.kind) {
            continue;
        }
        if let Some((_, old)) = rig.weapon.take() {
            commands.entity(old).despawn();
        }
        let gun = commands
            .spawn((
                models.weapon(weapon.kind),
                Transform::from_rotation(rig.socket_fix),
                Visibility::Inherited,
                ChildOf(socket),
            ))
            .id();
        rig.weapon = Some((weapon.kind, gun));
    }
}

fn follow_team_colour(players: Query<(&Rig, &PlayerColor), Changed<PlayerColor>>, mut tints: Query<&mut TeamTint>) {
    for (rig, color) in &players {
        if let Ok(mut tint) = tints.get_mut(rig.body) {
            tint.set_if_neq(TeamTint(color.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_plays_backwards() {
        assert_eq!(playback_speed(Anim::Run, 1.5, true), -1.5);
        assert_eq!(playback_speed(Anim::Sprint, 1.0, true), -1.0);
        assert_eq!(playback_speed(Anim::Run, 1.5, false), 1.5);
        // Killed while backpedalling: the fall still plays forwards.
        for anim in [Anim::Death, Anim::Facedown, Anim::Idle, Anim::Jump, Anim::Sit, Anim::Ride] {
            assert_eq!(playback_speed(anim, 1.0, true), 1.0, "{anim:?}");
        }
    }

    #[test]
    fn you_see_yourself_only_from_behind_the_wheel() {
        assert!(own_body_shows(Some((Vehicle::Buggy, Seat::Driver))));
        assert!(own_body_shows(Some((Vehicle::Bike, Seat::Driver))));
        assert!(own_body_shows(Some((Vehicle::Gunship, Seat::Driver))));
        for hidden in [None, Some((Vehicle::Gunship, Seat::Weapons)), Some((Vehicle::Bike, Seat::Gunner)), Some((Vehicle::Buggy, Seat::Weapons)), Some((Vehicle::Tank, Seat::Driver))] {
            assert!(!own_body_shows(hidden), "{hidden:?}");
        }
    }

    #[test]
    fn sitting_people_turn_to_look() {
        use core::f32::consts::PI;
        let body = Quat::from_rotation_y(3.0);
        assert!((seated_twist(body, 3.3, true) - 0.3).abs() < 1e-3);
        // The short way round, past half a turn.
        assert!((seated_twist(body, 3.4 - 2.0 * PI, true) - 0.4).abs() < 1e-3);
        assert_eq!(seated_twist(body, 1.0, true), -0.5);
        assert!((seated_twist(body, 1.0, false) + 2.0).abs() < 1e-3);
    }

    #[test]
    fn bodies_fall_away_from_the_shot() {
        use core::f32::consts::FRAC_PI_2;
        let facing = Vec3::NEG_Z;
        // Which way the body's back points once it's turned (it falls onto its back, or forwards
        // onto its face: either way, along this line).
        let falls_towards = |clip: Anim, turn: f32| {
            let back = Quat::from_rotation_y(turn) * -facing;
            if clip == Anim::Facedown { -back } else { back }
        };
        for (shooter, clip) in [
            (Vec3::new(0.0, 0.0, -20.0), Anim::Death),    // dead ahead
            (Vec3::new(12.0, 3.0, -15.0), Anim::Death),   // ahead and to the right, uphill
            (Vec3::new(-20.0, 0.0, -1.0), Anim::Death),   // from the left, just ahead
            (Vec3::new(0.0, 0.0, 20.0), Anim::Facedown),  // in the back
            (Vec3::new(-9.0, -2.0, 14.0), Anim::Facedown),
        ] {
            let (got, turn) = fall(facing, Some(shooter));
            assert_eq!(got, clip, "{shooter}");
            assert!(turn.abs() <= FRAC_PI_2 + 1e-4, "{shooter}: a turn of {turn}");
            let away = -shooter.with_y(0.0).normalize();
            assert!(falls_towards(got, turn).dot(away) > 0.999, "{shooter}: falls {} not {away}", falls_towards(got, turn));
        }
        // Nothing to fall away from: straight over backwards.
        assert_eq!(fall(facing, None), (Anim::Death, 0.0));
        assert_eq!(fall(facing, Some(Vec3::Y * 5.0)), (Anim::Death, 0.0));
    }
}

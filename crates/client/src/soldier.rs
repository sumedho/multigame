//! Other players' bodies: the soldier model (art/soldier.py), animated from what we know about
//! them (no extra network data): how they're moving, where they're looking, whether they're in a
//! vehicle, and whether they're alive.
//!
//! On top of the clip that's playing, the legs turn towards the direction of travel (hips yaw) and
//! the upper body turns back to face the aim and tilts with it (spine), so strafing and looking up
//! or down read correctly from any side.

use crate::models::{Models, TeamTint, find_named};
use bevy::animation::RepeatAnimation;
use bevy::app::AnimationSystems;
use bevy::gltf::Gltf;
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use core::time::Duration;
use lightyear::prelude::*;
use shared::protocol::{Health, Look, PlayerColor, PlayerId, Position, Weapon};
use shared::vehicle::{Seat, Seated, Vehicle};
use shared::weapon::WeaponKind;

pub struct SoldierPlugin;

impl Plugin for SoldierPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(add_body)
            .add_observer(on_body_ready)
            .add_systems(Update, (build_animation_graph, (choose_animations, swap_weapons, follow_team_colour)))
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
    Death,
}

impl Anim {
    const ALL: [Anim; 6] = [Anim::Idle, Anim::Run, Anim::Sprint, Anim::Jump, Anim::Sit, Anim::Death];

    fn clip_name(self) -> &'static str {
        match self {
            Anim::Idle => "idle",
            Anim::Run => "run",
            Anim::Sprint => "sprint",
            Anim::Jump => "jump",
            Anim::Sit => "sit",
            Anim::Death => "death",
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
    weapon: Option<(WeaponKind, Entity)>,
    /// Smoothed velocity (from interpolated positions), legs' yaw relative to the aim.
    last_pos: Option<Vec3>,
    velocity: Vec3,
    leg_yaw: f32,
    pitch: f32,
    alive: bool,
}

#[derive(Component)]
struct Body(Entity);

/// Another player appeared: give them a body.
fn add_body(
    trigger: On<Add<Interpolated>>,
    players: Query<&PlayerColor, With<PlayerId>>,
    models: Res<Models>,
    mut commands: Commands,
) {
    let player = trigger.entity;
    let Ok(color) = players.get(player) else {
        return;
    };
    let body = commands
        .spawn((
            Body(player),
            bevy::world_serialization::WorldAssetRoot(models.soldier.clone()),
            TeamTint(color.0),
            Transform::default(),
            ChildOf(player),
        ))
        .id();
    commands.entity(player).insert((
        Transform::default(),
        Visibility::default(),
        Rig {
            body,
            animator: None,
            hips: None,
            spine: None,
            socket: None,
            hips_up: Vec3::Y,
            spine_up: Vec3::Y,
            spine_right: Vec3::X,
            socket_fix: Quat::IDENTITY,
            current: None,
            weapon: None,
            last_pos: None,
            velocity: Vec3::ZERO,
            leg_yaw: 0.0,
            pitch: 0.0,
            alive: true,
        },
    ));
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
    mut rigs: Query<(&mut Rig, &Position, &Look, &Health, Option<&Seated>), With<Interpolated>>,
    vehicles: Query<&Vehicle>,
    mut animators: Query<(&mut AnimationPlayer, Option<&mut AnimationTransitions>)>,
    mut bodies: Query<&mut Visibility, With<Body>>,
    mut commands: Commands,
) {
    let Some(anims) = anims else {
        return;
    };
    let dt = time.delta_secs().max(1e-4);
    for (mut rig, pos, look, health, seated) in &mut rigs {
        let Some(animator) = rig.animator else {
            continue;
        };
        // Velocity from the (interpolated) position, smoothed a little.
        let v = rig.last_pos.map_or(Vec3::ZERO, |last| (pos.0 - last) / dt);
        rig.last_pos = Some(pos.0);
        let k = (dt * 12.0).min(1.0);
        rig.velocity = rig.velocity.lerp(v, k);
        rig.alive = health.is_alive();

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
            vis.set_if_neq(if seat == Some((Vehicle::Tank, Seat::Driver)) { Visibility::Hidden } else { Visibility::Inherited });
        }
        let (anim, rate) = if !health.is_alive() {
            (Anim::Death, 1.0)
        } else if let Some((kind, seat)) = seat {
            match (kind, seat) {
                (Vehicle::Buggy | Vehicle::Gunship | Vehicle::Bike, Seat::Driver) => (Anim::Sit, 1.0),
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
            let fade = if anim == Anim::Death { 0.1 } else { 0.18 };
            let active = match transitions {
                Some(mut t) => t.play(&mut player, node, Duration::from_secs_f32(fade)),
                None => {
                    commands
                        .entity(animator)
                        .insert((AnimationGraphHandle(anims.graph.clone()), AnimationTransitions::new()));
                    player.play(node)
                }
            };
            if anim == Anim::Death {
                active.set_repeat(RepeatAnimation::Never);
            } else {
                active.repeat();
            }
            rig.current = Some(anim);
        }
        if let Some(active) = player.animation_mut(anims.node(anim)) {
            active.set_speed(if backwards { -rate } else { rate });
        }
    }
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
            spine.rotation *= Quat::from_axis_angle(rig.spine_up, -rig.leg_yaw)
                * Quat::from_axis_angle(rig.spine_right, rig.pitch * 0.8);
        }
    }
}

/// Put the right gun in each soldier's hands (it changes with class). The dead drop theirs.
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
            vis.set_if_neq(if rig.alive { Visibility::Inherited } else { Visibility::Hidden });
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

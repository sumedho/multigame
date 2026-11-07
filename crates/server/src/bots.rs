//! Training bots, for testing on your own: `cargo run -p server -- --bots 4`.
//! `--bots-shoot` makes them shoot back; `--bots-move strafe` gives a shooting range (they stand
//! still and strafe steadily side to side, reversing every 3 seconds).
//!
//! Bots are ordinary players whose `ActionState<PlayerInput>` is written by this module instead of
//! arriving over the network, so they go through exactly the same movement, weapon and damage
//! code as everyone else.
//!
//! [`ScriptedInput`] overrides a bot's brain with fixed input, for tests and the dev API.

use crate::events::{EventLog, GameEvent, peer_name};
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use shared::conquest::{ControlPoint, POINT_COUNT, PointState, Team, home_point, in_zone, points, spawn_spot};
use shared::level::yaw_towards_center;
use shared::protocol::*;
use shared::weapon::{PROJECTILE_SPEED, look_direction};

pub struct BotsPlugin;

impl Plugin for BotsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BotSettings>()
            .init_resource::<BotCounter>()
            .add_systems(Startup, spawn_initial_bots)
            .add_systems(
                FixedUpdate,
                (bot_think, apply_scripted_input).chain().before(crate::combat::CombatSystems),
            );
    }
}

#[derive(Resource, Clone, Debug, Default)]
pub struct BotSettings {
    /// How many bots to spawn at startup.
    pub count: usize,
    pub shoot: bool,
    /// Shooting-range mode: strafe side to side instead of wandering.
    pub strafe_only: bool,
}

/// Next bot number, so every bot gets a unique `PeerId::Local`.
#[derive(Resource, Default)]
struct BotCounter(u32);

#[derive(Component)]
pub struct Bot {
    index: u32,
    ticks: u32,
    wander_yaw: f32,
    /// For noticing it's stuck against something.
    last_pos: Vec3,
    /// Ticks of "get unstuck" (sidestep and jump) left.
    recover: u32,
}

/// Fixed input for a server-driven player (a bot, or a player in a simulation test), replacing its
/// AI. `ticks: None` holds it until removed.
#[derive(Component, Clone, Debug)]
pub struct ScriptedInput {
    pub input: PlayerInput,
    pub ticks: Option<u32>,
}

/// Spawn one bot on the smaller team, at `spawn` or (by default) its team's base. Returns its entity.
pub fn spawn_bot(world: &mut World, spawn: Option<Vec3>) -> Entity {
    let index = {
        let mut counter = world.resource_mut::<BotCounter>();
        counter.0 += 1;
        counter.0 - 1
    };
    let peer = PeerId::Local(1000 + index as u64);
    let team = crate::conquest::pick_team(world);
    let spawn = spawn.unwrap_or_else(|| spawn_spot(&points()[home_point(team)], index as u64));
    let entity = world
        .spawn((
            crate::player_bundle(peer, spawn, team),
            Bot { index, ticks: 0, wander_yaw: yaw_towards_center(spawn), last_pos: spawn, recover: 0 },
            ActionState::<PlayerInput>::default(),
            Replicate::to_clients(NetworkTarget::All),
            InterpolationTarget::to_clients(NetworkTarget::All),
        ))
        .insert((Name::new(format!("Bot {index}")), PlayerName(crate::names::bot_name(index))))
        .id();
    let tick = world.resource::<LocalTimeline>().tick();
    world
        .resource_mut::<EventLog>()
        .push(tick, GameEvent::BotSpawned { peer: peer_name(peer), entity: entity.to_bits(), team });
    entity
}

fn spawn_initial_bots(world: &mut World) {
    let settings = world.resource::<BotSettings>().clone();
    for _ in 0..settings.count {
        spawn_bot(world, None);
    }
    if settings.count > 0 {
        info!(
            "Spawned {} training bot(s){}",
            settings.count,
            if settings.shoot { " (shooting back)" } else { "" }
        );
    }
}

fn apply_scripted_input(
    mut q: Query<(Entity, &mut ScriptedInput, &mut ActionState<PlayerInput>)>,
    mut commands: Commands,
) {
    for (entity, mut script, mut action) in &mut q {
        action.0 = script.input.clone();
        if let Some(t) = &mut script.ticks {
            *t = t.saturating_sub(1);
            if *t == 0 {
                commands.entity(entity).remove::<ScriptedInput>();
            }
        }
    }
}

fn hash(x: u32) -> u32 {
    let mut x = x.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^ (x >> 13)
}

/// Players a bot might shoot at.
type Targets<'a> = (Entity, &'a Position, &'a Velocity, &'a Health, &'a Team);

/// Conquest AI: head for the nearest point our team doesn't hold (or a contested one of ours),
/// milling about inside its zone once there; shoot visible enemies if allowed.
fn bot_think(
    settings: Res<BotSettings>,
    mut bots: Query<
        (Entity, &mut Bot, &Position, &Health, &Weapon, &Team, &mut ActionState<PlayerInput>),
        Without<ScriptedInput>,
    >,
    targets: Query<Targets>,
    cps: Query<(&ControlPoint, &PointState)>,
) {
    let mut owner = [None; POINT_COUNT];
    let mut contested = [false; POINT_COUNT];
    for (cp, state) in &cps {
        owner[cp.0 as usize] = state.owner;
        contested[cp.0 as usize] = state.contested;
    }
    let defs = points();

    for (me, mut bot, pos, health, weapon, team, mut action) in &mut bots {
        bot.ticks += 1;
        let r = hash(bot.ticks / 90 + bot.index * 7919);
        if settings.strafe_only {
            action.0 = PlayerInput {
                strafe: if (bot.ticks / 192) % 2 == 0 { 1 } else { -1 },
                look: Look { yaw: yaw_towards_center(pos.0), pitch: 0.0 },
                ..default()
            };
            continue;
        }

        // Objective: nearest point we don't hold (never the enemy base), else one of ours under
        // attack, else our nearest point.
        let dist = |i: usize| (defs[i].pos - pos.0).with_y(0.0).length() + (bot.index as usize % 3) as f32 * 4.0;
        let nearest = |want: &dyn Fn(usize) -> bool| (0..POINT_COUNT).filter(|&i| want(i)).min_by(|&a, &b| dist(a).total_cmp(&dist(b)));
        let objective = nearest(&|i| owner[i] != Some(*team) && defs[i].home != Some(team.other()))
            .or_else(|| nearest(&|i| owner[i] == Some(*team) && contested[i]))
            .or_else(|| nearest(&|i| owner[i] == Some(*team)))
            .unwrap_or(home_point(*team));
        let goal = defs[objective];

        // Unstick: if we haven't moved in half a second, sidestep and jump for a bit.
        if bot.ticks.is_multiple_of(32) {
            if pos.0.distance(bot.last_pos) < 0.5 && bot.recover == 0 {
                bot.recover = 48;
            }
            bot.last_pos = pos.0;
        }
        let recovering = bot.recover > 0;
        bot.recover = bot.recover.saturating_sub(1);

        let mut input = if in_zone(&goal, pos.0) {
            // Mill about inside the zone.
            if bot.ticks.is_multiple_of(90) {
                bot.wander_yaw = (r % 628) as f32 / 100.0;
            }
            let back_in = (goal.pos - pos.0).with_y(0.0).length() > goal.radius * 0.6;
            let yaw = if back_in { yaw_towards(pos.0, goal.pos) } else { bot.wander_yaw };
            PlayerInput { forward: 1, look: Look { yaw, pitch: 0.0 }, ..default() }
        } else {
            PlayerInput {
                forward: 1,
                sprint: true,
                // Weave a little, so they're not trivially easy to hit.
                strafe: if (bot.ticks / 40 + bot.index) % 2 == 0 { 1 } else { -1 },
                jump: r.is_multiple_of(7) && bot.ticks % 90 < 10,
                look: Look { yaw: yaw_towards(pos.0, goal.pos), pitch: 0.0 },
                ..default()
            }
        };
        if recovering {
            input.strafe = 1;
            input.jump = true;
        }

        // A mix of classes across the bots.
        input.class_choice = shared::classes::Class::ALL[bot.index as usize % 4].choice();

        // Respawn near the objective: the nearest point we hold to it.
        input.spawn_at = (0..POINT_COUNT)
            .filter(|&i| owner[i] == Some(*team))
            .min_by(|&a, &b| defs[a].pos.distance(goal.pos).total_cmp(&defs[b].pos.distance(goal.pos)))
            .map_or(0, |i| i as u8 + 1);

        if settings.shoot && health.is_alive() {
            let eye = pos.0 + Vec3::Y * shared::movement::EYE_HEIGHT;
            let target = targets
                .iter()
                .filter(|(e, _, _, h, t)| *e != me && h.is_alive() && *t != team)
                .map(|(_, p, v, ..)| (p.0 + Vec3::Y * 1.1, v.0))
                .filter(|(p, _)| p.distance(eye) < 40.0 && shared::weapon::level_hit(eye, *p).is_none())
                .min_by(|a, b| a.0.distance(eye).total_cmp(&b.0.distance(eye)));
            if let Some((aim, vel)) = target {
                // Lead the target, with a wobble so they miss sometimes.
                let lead = aim + vel * (aim.distance(eye) / PROJECTILE_SPEED);
                let wobble = ((bot.ticks as f32 * 0.21 + bot.index as f32).sin()) * 0.05;
                let d = (lead - eye).normalize_or(Vec3::NEG_Z);
                input.look = Look { yaw: (-d.x).atan2(-d.z) + wobble, pitch: d.y.asin() + wobble * 0.5 };
                debug_assert!(look_direction(&input.look).is_finite());
                input.forward = 0;
                input.sprint = false;
                // Fire in bursts.
                input.fire = (bot.ticks / 24) % 3 != 0;
                input.reload = weapon.ammo == 0;
            }
        }
        action.0 = input;
    }
}

fn yaw_towards(from: Vec3, to: Vec3) -> f32 {
    let d = to - from;
    (-d.x).atan2(-d.z)
}

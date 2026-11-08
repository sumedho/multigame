//! Training bots, for testing on your own: `cargo run -p server -- --bots 4`.
//! `--bots-shoot` makes them shoot back; `--bots-move strafe` gives a shooting range (they stand
//! still and strafe steadily side to side, reversing every 3 seconds).
//!
//! Bots are ordinary players whose `ActionState<PlayerInput>` is written by this module instead of
//! arriving over the network, so they go through exactly the same movement, weapon, vehicle and
//! damage code as everyone else.
//!
//! The brain, each tick:
//! - **Objective** by role (rotating every 45 s): assault the nearest point we don't hold, flank to
//!   the second-nearest, or defend a point under attack (else the frontline).
//! - **Fighting** like a person: only enemies in front of it (or close enough to hear), a moment to
//!   react before firing, aim that turns at a limited rate, leading each gun's own projectile, and
//!   strafing / closing distance while shooting.
//! - **Gadgets**: grenades at mid range, medics heal, engineers repair and plant mines, recon
//!   jetpack out of trouble.
//! - **Vehicles**: some bots that spawn near a free vehicle drive it: ground vehicles to the
//!   objective (the buggy's driver hops out to capture; the tank stays and shells), the gunship
//!   circles the objective at altitude strafing enemies.
//!
//! [`ScriptedInput`] overrides a bot's brain with fixed input, for tests and the dev API.

use crate::events::{EventLog, GameEvent, peer_name};
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use shared::classes::{Class, Gadget, SUPPORT_RANGE};
use shared::conquest::{ControlPoint, POINT_COUNT, PointState, Team, home_point, in_zone, points, spawn_spot};
use shared::level::yaw_towards_center;
use shared::movement::EYE_HEIGHT;
use shared::protocol::*;
use shared::vehicle::{ENTER_RANGE, Seat, Seated, Vehicle, VehicleHealth, yaw_of};
use shared::weapon::{ShotKind, level_hit, look_direction};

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// The nearest point we don't hold.
    Assault,
    /// The second-nearest one, to spread the attack.
    Flank,
    /// A point of ours under attack, else the one nearest the enemy.
    Defend,
}

/// Roles handed out across bots and lives: half assault, a quarter each flank and defend.
const ROLES: [Role; 4] = [Role::Assault, Role::Flank, Role::Assault, Role::Defend];

/// How often roles rotate (all together, so each team keeps the same mix). Not per life:
/// defenders rarely die, so tying roles to deaths ends with everyone defending.
const ROLE_TICKS: u32 = 64 * 45;

/// A bot's role in a given period. Bots join the teams alternately, so teammates are every other
/// index: halve it so each team gets the full spread of roles.
fn role_for(index: u32, period: u32) -> Role {
    ROLES[((index / 2) + period) as usize % ROLES.len()]
}

#[derive(Component)]
pub struct Bot {
    /// Whether it's fighting someone right now (for the dev API).
    pub engaged: bool,
    index: u32,
    ticks: u32,
    lives: u32,
    was_alive: bool,
    pub role: Role,
    /// The control point it's heading for (index into `points()`).
    pub goal: usize,
    /// The role it chose `goal` for, and whether it was alive (a respawn re-picks).
    goal_role: Option<Role>,
    alive_goal: bool,
    wander_yaw: f32,
    /// For noticing it's stuck against something.
    last_pos: Vec3,
    /// Ticks of "get unstuck" (sidestep and jump) left.
    recover: u32,
    /// Where it's actually looking: turned towards where it wants to look at a limited rate.
    aim: Look,
    target: Option<Entity>,
    /// Ticks the current target has been in view; it fires once this passes its reaction time.
    seen: u32,
    /// A vehicle it's walking to, to drive.
    pub ride: Option<Entity>,
    /// Ticks until it may press interact / its gadget again.
    interact_wait: u32,
    gadget_wait: u32,
    /// On foot: distance to the objective at the last progress check, and ticks of detouring left
    /// (heading off at an angle to get round whatever's in the way).
    last_goal_dist: f32,
    detour: u32,
    detours: u32,
    /// Driving: ticks without getting anywhere, ticks of reversing left, and how often it's stalled.
    stalled: u32,
    reversing: u32,
    stalls: u32,
}

impl Bot {
    fn new(index: u32, spawn: Vec3) -> Self {
        let yaw = yaw_towards_center(spawn);
        Self {
            engaged: false,
            index,
            ticks: 0,
            lives: 0,
            // So the first tick counts as the start of a life (picking a role and maybe a vehicle).
            was_alive: false,
            role: role_for(index, 0),
            goal: 0,
            goal_role: None,
            alive_goal: false,
            wander_yaw: yaw,
            last_pos: spawn,
            recover: 0,
            aim: Look { yaw, pitch: 0.0 },
            target: None,
            seen: 0,
            ride: None,
            interact_wait: 0,
            gadget_wait: 0,
            last_goal_dist: f32::MAX,
            detour: 0,
            detours: 0,
            stalled: 0,
            reversing: 0,
            stalls: 0,
        }
    }

    fn reaction_ticks(&self) -> u32 {
        REACTION_TICKS + (self.index % 3) * 5
    }
}

/// How long a bot takes to start shooting at someone it's just seen (~0.3-0.45 s).
const REACTION_TICKS: u32 = 20;
/// Half the field of view: 75 degrees either side of where it's looking.
const FOV_COS: f32 = 0.26;
/// Enemies this close are noticed whichever way the bot faces.
const HEARING: f32 = 8.0;
/// Turn rates, in radians per tick: on foot when fighting / walking, and in vehicles.
const TURN_FIGHT: f32 = 0.09;
const TURN_WALK: f32 = 0.16;
const TURN_VEHICLE: f32 = 0.05;
/// Gunship cruising height above the ground.
const GUNSHIP_ALTITUDE: f32 = 26.0;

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
            Bot::new(index, spawn),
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

// ---------------------------------------------------------------------------------------------
// What the bots know about the world this tick
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct PlayerInfo {
    entity: Entity,
    team: Team,
    /// Centre of the body (where to aim).
    body: Vec3,
    vel: Vec3,
    alive: bool,
    hp: u16,
}

#[derive(Clone, Copy)]
struct VehicleInfo {
    entity: Entity,
    kind: Vehicle,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    hull: u16,
    driver: bool,
    /// The team of whoever is aboard, if anyone.
    crew: Option<Team>,
}

struct Situation<'a> {
    players: &'a [PlayerInfo],
    vehicles: &'a [VehicleInfo],
    owner: [Option<Team>; POINT_COUNT],
    attacked: [bool; POINT_COUNT],
}

type BotQuery<'a> = (
    Entity,
    &'a mut Bot,
    &'a Position,
    &'a Health,
    &'a Weapon,
    &'a Team,
    &'a Class,
    &'a Gadget,
    Option<&'a Seated>,
    &'a mut ActionState<PlayerInput>,
);

fn bot_think(
    settings: Res<BotSettings>,
    mut bots: Query<BotQuery, Without<ScriptedInput>>,
    players: Query<(Entity, &Position, &Velocity, &Health, &Team, Option<&Seated>)>,
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation, &av::LinearVelocity, &VehicleHealth)>,
    cps: Query<(&ControlPoint, &PointState)>,
) {
    let seats: Vec<(Entity, Seat, Team)> =
        players.iter().filter_map(|(_, _, _, _, t, s)| s.map(|s| (s.vehicle, s.seat, *t))).collect();
    let vehicle_list: Vec<VehicleInfo> = vehicles
        .iter()
        .map(|(entity, kind, pos, rot, vel, hull)| VehicleInfo {
            entity,
            kind: *kind,
            pos: pos.0,
            rot: rot.0,
            vel: vel.0,
            hull: hull.0,
            driver: seats.iter().any(|s| s.0 == entity && s.1 == Seat::Driver),
            crew: seats.iter().find(|s| s.0 == entity).map(|s| s.2),
        })
        .collect();
    let player_list: Vec<PlayerInfo> = players
        .iter()
        .map(|(entity, pos, vel, health, team, seated)| {
            // Someone in a vehicle moves with it.
            let vel = seated
                .and_then(|s| vehicle_list.iter().find(|v| v.entity == s.vehicle))
                .map_or(vel.0, |v| v.vel);
            PlayerInfo { entity, team: *team, body: pos.0 + Vec3::Y * 1.1, vel, alive: health.is_alive(), hp: health.hp }
        })
        .collect();
    let mut owner = [None; POINT_COUNT];
    let mut attacked = [false; POINT_COUNT];
    for (cp, state) in &cps {
        owner[cp.0 as usize] = state.owner;
        attacked[cp.0 as usize] = state.attacked;
    }
    let world = Situation { players: &player_list, vehicles: &vehicle_list, owner, attacked };

    // Vehicles already spoken for by a bot walking to them.
    let mut claimed: Vec<Entity> = bots.iter().filter_map(|q| q.1.ride).collect();

    for (me, mut bot, pos, health, weapon, team, class, gadget, seated, mut action) in &mut bots {
        bot.ticks += 1;
        bot.interact_wait = bot.interact_wait.saturating_sub(1);
        bot.gadget_wait = bot.gadget_wait.saturating_sub(1);
        if settings.strafe_only {
            action.0 = PlayerInput {
                strafe: if (bot.ticks / 192) % 2 == 0 { 1 } else { -1 },
                look: Look { yaw: yaw_towards_center(pos.0), pitch: 0.0 },
                ..default()
            };
            continue;
        }

        // A new life: a new role, and maybe a vehicle to drive.
        let alive = health.is_alive();
        if alive && !bot.was_alive {
            bot.lives += 1;
            bot.ride = None;
            bot.target = None;
            bot.stalls = 0;
            bot.aim = Look { yaw: yaw_towards_center(pos.0), pitch: 0.0 };
            if bot.role != Role::Defend && (bot.index + bot.lives).is_multiple_of(3) {
                bot.ride = pick_vehicle(pos.0, *team, &world, &claimed);
                claimed.extend(bot.ride);
            }
        }
        bot.was_alive = alive;
        bot.role = role_for(bot.index, bot.ticks / ROLE_TICKS);

        // Stick with an objective until it's done (or the role changes): re-picking every tick
        // makes bots dither between two points that are about as far away as each other.
        let role_changed = bot.goal_role != Some(bot.role);
        let goal_index = if role_changed || !bot.alive_goal || !still_wanted(bot.role, *team, bot.goal, &world) {
            objective(bot.role, *team, pos.0, bot.index, &world)
        } else {
            bot.goal
        };
        bot.goal = goal_index;
        bot.goal_role = Some(bot.role);
        bot.alive_goal = alive;
        let goal = points()[goal_index];
        let mut input = match seated {
            Some(s) => match world.vehicles.iter().find(|v| v.entity == s.vehicle) {
                Some(v) if s.seat == Seat::Driver => drive(&mut bot, me, *team, v, &goal, &settings, &world),
                Some(v) => ride_along(&mut bot, me, *team, v, weapon, &settings, &world),
                None => PlayerInput::default(),
            },
            None => on_foot(&mut bot, me, pos.0, health, weapon, *team, *class, gadget, &goal, &settings, &world),
        };

        // A mix of classes across the bots.
        input.class_choice = Class::ALL[bot.index as usize % 4].choice();
        // Respawn near the objective: the nearest point we can spawn at.
        input.spawn_at = (0..POINT_COUNT)
            .filter(|&i| world.owner[i] == Some(*team) && (!world.attacked[i] || points()[i].home.is_some()))
            .min_by(|&a, &b| points()[a].pos.distance(goal.pos).total_cmp(&points()[b].pos.distance(goal.pos)))
            .map_or(0, |i| i as u8 + 1);
        action.0 = input;
    }
}

/// Which point a bot is heading for.
fn objective(role: Role, team: Team, pos: Vec3, index: u32, world: &Situation) -> usize {
    let defs = points();
    let dist = |i: usize| (defs[i].pos - pos).with_y(0.0).length() + (index % 3) as f32 * 4.0;
    let mut targets: Vec<usize> = (0..POINT_COUNT)
        .filter(|&i| world.owner[i] != Some(team) && defs[i].home != Some(team.other()))
        .collect();
    targets.sort_by(|&a, &b| dist(a).total_cmp(&dist(b)));
    let under_attack = (0..POINT_COUNT)
        .filter(|&i| world.owner[i] == Some(team) && world.attacked[i] && defs[i].home.is_none())
        .min_by(|&a, &b| dist(a).total_cmp(&dist(b)));
    let enemy_base = defs[home_point(team.other())].pos;
    let frontline = (0..POINT_COUNT)
        .filter(|&i| world.owner[i] == Some(team) && defs[i].home.is_none())
        .min_by(|&a, &b| defs[a].pos.distance(enemy_base).total_cmp(&defs[b].pos.distance(enemy_base)));
    let home = home_point(team);
    match role {
        Role::Assault => targets.first().copied().or(under_attack).or(frontline).unwrap_or(home),
        Role::Flank => {
            // The second-nearest; if the next ones are about as far (a symmetric map), spread the
            // flankers between them.
            let rest = targets.get(1..).unwrap_or(&[]);
            // Flankers go where the enemy isn't.
            let enemies_near = |i: usize| {
                world.players.iter().filter(|p| p.alive && p.team != team && p.body.distance(defs[i].pos) < 40.0).count()
            };
            let pick = match rest {
                [a, b, ..] if (dist(*a) - dist(*b)).abs() < 25.0 => {
                    let (ea, eb) = (enemies_near(*a), enemies_near(*b));
                    Some(if ea != eb {
                        if ea < eb { *a } else { *b }
                    } else if (index / 2 + team.index() as u32).is_multiple_of(2) {
                        *a
                    } else {
                        *b
                    })
                }
                [a, ..] => Some(*a),
                [] => None,
            };
            pick.or(targets.first().copied()).or(under_attack).or(frontline).unwrap_or(home)
        }
        Role::Defend => under_attack.or(frontline).or(targets.first().copied()).unwrap_or(home),
    }
}

/// Where to head next on the way to `goal`: straight there, unless that walks past (within 35 m of)
/// a point the enemy holds, in which case round it via a spot well off to one side (beyond the
/// range its defenders would see you at).
fn route(pos: Vec3, goal: Vec3, team: Team, side: f32, world: &Situation) -> Vec3 {
    // A walled compound round the objective: go in through a gate.
    if let Some(gate) = compound_gate(pos, goal) {
        return gate;
    }
    let flat = |v: Vec3| v.with_y(0.0);
    let (a, b) = (flat(pos), flat(goal));
    let line = b - a;
    let len = line.length();
    if len < 30.0 {
        return goal;
    }
    let dir = line / len;
    let blocker = points().into_iter().enumerate().find(|(i, p)| {
        let c = flat(p.pos);
        let along = (c - a).dot(dir);
        world.owner[*i] == Some(team.other())
            && (c - b).length() > 20.0
            && along > 15.0
            && along < len - 15.0
            && (c - (a + dir * along)).length() < 35.0
    });
    match blocker {
        Some((_, p)) => {
            let perp = Vec3::new(-dir.z, 0.0, dir.x) * side;
            let via = flat(p.pos) + perp * 85.0;
            via.with_y(shared::terrain::height(via.x, via.z))
        }
        None => goal,
    }
}

/// If `goal` is inside a compound and we're outside it: the spot to head for to get in, just
/// outside the gate that's quickest (a gate's in the middle of each side), or the gate itself once
/// we're lined up with it.
fn compound_gate(pos: Vec3, goal: Vec3) -> Option<Vec3> {
    let c = shared::map::map().structures.iter().find(|s| {
        s.kind == "compound" && (goal.x - s.x).abs() < s.w / 2.0 && (goal.z - s.z).abs() < s.d / 2.0
    })?;
    let (hw, hd) = (c.w / 2.0, c.d / 2.0);
    if (pos.x - c.x).abs() < hw && (pos.z - c.z).abs() < hd {
        return None; // Inside already.
    }
    let centre = Vec3::new(c.x, goal.y, c.z);
    let gates = [Vec3::new(-hw, 0.0, 0.0), Vec3::new(hw, 0.0, 0.0), Vec3::new(0.0, 0.0, -hd), Vec3::new(0.0, 0.0, hd)];
    let outward = |g: Vec3| g.normalize_or_zero();
    let (gate, out) = gates
        .iter()
        .map(|&g| (centre + g, outward(g)))
        .min_by(|a, b| {
            let cost = |(g, _): &(Vec3, Vec3)| (*g - pos).with_y(0.0).length() + (*g - goal).with_y(0.0).length();
            cost(a).total_cmp(&cost(b))
        })?;
    let approach = gate + out * 4.0;
    // Lined up in front of the gate: walk straight through it.
    if (pos - approach).with_y(0.0).length() < 2.5 || (pos - gate).with_y(0.0).length() < 4.0 {
        return Some(goal);
    }
    Some(approach.with_y(shared::terrain::height(approach.x, approach.z)))
}

/// Whether a bot's objective still needs doing: a point to take that we don't hold yet (attackers),
/// or one of ours (defenders).
fn still_wanted(role: Role, team: Team, goal: usize, world: &Situation) -> bool {
    let p = points()[goal];
    match role {
        Role::Assault | Role::Flank => world.owner[goal] != Some(team) && p.home != Some(team.other()),
        Role::Defend => world.owner[goal] == Some(team) && p.home.is_none(),
    }
}

/// A free vehicle near a freshly spawned bot, for it to drive.
fn pick_vehicle(pos: Vec3, team: Team, world: &Situation, claimed: &[Entity]) -> Option<Entity> {
    world
        .vehicles
        .iter()
        .filter(|v| {
            !v.driver
                && v.crew.is_none_or(|t| t == team)
                && v.hull > v.kind.max_health() / 2
                && !claimed.contains(&v.entity)
                && (v.pos - pos).with_y(0.0).length() < 40.0
        })
        .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
        .map(|v| v.entity)
}

// ---------------------------------------------------------------------------------------------
// Seeing and aiming
// ---------------------------------------------------------------------------------------------

struct Sighting {
    entity: Entity,
    at: Vec3,
    vel: Vec3,
    dist: f32,
}

/// The enemy to engage: someone in view (or close enough to hear) and in the clear. Sticks with
/// its current target while it can.
fn spot_enemy(bot: &Bot, me: Entity, team: Team, eye: Vec3, range: f32, world: &Situation) -> Option<Sighting> {
    let facing = look_direction(&bot.aim);
    let visible = |p: &PlayerInfo| {
        let to = p.body - eye;
        let dist = to.length();
        p.entity != me
            && p.alive
            && p.team != team
            && dist < range
            && (dist < HEARING || facing.dot(to / dist.max(1e-3)) > FOV_COS)
            && level_hit(eye, p.body).is_none()
    };
    let sighting = |p: &PlayerInfo| Sighting { entity: p.entity, at: p.body, vel: p.vel, dist: p.body.distance(eye) };
    if let Some(current) = bot.target.and_then(|t| world.players.iter().find(|p| p.entity == t)).filter(|p| visible(p)) {
        return Some(sighting(current));
    }
    world
        .players
        .iter()
        .filter(|p| visible(p))
        .min_by(|a, b| a.body.distance(eye).total_cmp(&b.body.distance(eye)))
        .map(sighting)
}

/// Remember who it's looking at, and for how long.
fn track(bot: &mut Bot, sighting: Option<&Sighting>) {
    bot.engaged = sighting.is_some();
    match sighting {
        Some(s) if bot.target == Some(s.entity) => bot.seen += 1,
        Some(s) => {
            bot.target = Some(s.entity);
            bot.seen = 0;
        }
        None => {
            bot.target = None;
            bot.seen = 0;
        }
    }
}

/// Forward / strafe keys that move towards `to` while looking along `yaw`.
fn move_towards(yaw: f32, from: Vec3, to: Vec3) -> (i8, i8) {
    let dir = (to - from).with_y(0.0).normalize_or_zero();
    // Into the look's frame: forward is -Z, right is +X.
    let local = Quat::from_rotation_y(-yaw) * dir;
    let key = |v: f32| if v > 0.38 { 1 } else if v < -0.38 { -1 } else { 0 };
    (key(-local.z), key(local.x))
}

fn look_at(from: Vec3, to: Vec3) -> Look {
    let d = (to - from).normalize_or(Vec3::NEG_Z);
    Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.clamp(-1.0, 1.0).asin() }
}

/// Where to aim to hit a moving target with a shot of this kind: ahead of it, and above it for drop.
fn lead(from: Vec3, target: Vec3, vel: Vec3, shot: ShotKind) -> Vec3 {
    let spec = shot.spec();
    let t = from.distance(target) / spec.speed;
    target + vel * t + Vec3::Y * 0.5 * spec.gravity * t * t
}

fn wrap(a: f32) -> f32 {
    (a + core::f32::consts::PI).rem_euclid(core::f32::consts::TAU) - core::f32::consts::PI
}

/// Turn `current` towards `wanted` by at most `rate` radians.
fn turn_towards(current: Look, wanted: Look, rate: f32) -> Look {
    let dy = wrap(wanted.yaw - current.yaw).clamp(-rate, rate);
    let dp = (wanted.pitch - current.pitch).clamp(-rate, rate);
    Look { yaw: wrap(current.yaw + dy), pitch: current.pitch + dp }
}

fn aim_error(a: Look, b: Look) -> f32 {
    look_direction(&a).angle_between(look_direction(&b))
}

/// A little unsteadiness, so bots miss sometimes.
fn wobble(bot: &Bot, amount: f32) -> Look {
    let t = bot.ticks as f32 * 0.21 + bot.index as f32;
    Look { yaw: t.sin() * amount, pitch: (t * 1.3).cos() * amount * 0.5 }
}

// ---------------------------------------------------------------------------------------------
// On foot
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn on_foot(
    bot: &mut Bot,
    me: Entity,
    pos: Vec3,
    health: &Health,
    weapon: &Weapon,
    team: Team,
    class: Class,
    gadget: &Gadget,
    goal: &shared::conquest::PointDef,
    settings: &BotSettings,
    world: &Situation,
) -> PlayerInput {
    let mut input = PlayerInput::default();
    if !health.is_alive() {
        return input;
    }
    let eye = pos + Vec3::Y * EYE_HEIGHT;

    // Unstick: if we haven't moved in half a second, sidestep and jump for a bit.
    if bot.ticks.is_multiple_of(32) {
        if pos.distance(bot.last_pos) < 0.5 && bot.recover == 0 {
            bot.recover = 48;
        }
        bot.last_pos = pos;
    }
    let recovering = bot.recover > 0;
    bot.recover = bot.recover.saturating_sub(1);

    let enemy = if settings.shoot { spot_enemy(bot, me, team, eye, 45.0, world) } else { None };
    track(bot, enemy.as_ref());

    // Heading for a vehicle to drive?
    if let Some(ride) = bot.ride {
        match world.vehicles.iter().find(|v| v.entity == ride && !v.driver && v.crew.is_none_or(|t| t == team)) {
            Some(v) if enemy.is_none() => {
                let reach = ENTER_RANGE + v.kind.half().x.max(v.kind.half().z) * 0.6 - 0.6;
                let to = (v.pos - pos).with_y(0.0);
                if to.length() < reach {
                    if bot.interact_wait == 0 {
                        input.interact = true;
                        bot.interact_wait = 64;
                    }
                } else {
                    input.forward = 1;
                    input.sprint = to.length() > 8.0;
                }
                bot.aim = turn_towards(bot.aim, look_at(eye, v.pos.with_y(eye.y)), TURN_WALK);
                input.look = bot.aim;
                if recovering {
                    input.strafe = 1;
                    input.jump = true;
                }
                return input;
            }
            Some(_) => {}
            None => bot.ride = None,
        }
    }

    let in_goal = in_zone(goal, pos);
    let side = if bot.index.is_multiple_of(4) { 1.0 } else { -1.0 };
    let next = route(pos, goal.pos, team, side, world);

    if let Some(enemy) = &enemy {
        // Fight: aim (turning at a human-ish rate), keep moving, fire once it's had time to react.
        let shot = weapon.kind.spec().shot;
        let w = wobble(bot, 0.03);
        let wanted = look_at(eye, lead(eye, enemy.at, enemy.vel, shot));
        let wanted = Look { yaw: wanted.yaw + w.yaw, pitch: wanted.pitch + w.pitch };
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT);
        input.look = bot.aim;
        if bot.role == Role::Flank && !in_goal {
            // Flankers don't stop to trade shots: keep heading for the objective, firing on the move.
            (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, next);
        } else {
            let period = 40 + bot.index % 20;
            input.strafe = if (bot.ticks / period).is_multiple_of(2) { 1 } else { -1 };
            input.forward = if enemy.dist > 28.0 { 1 } else if enemy.dist < 9.0 { -1 } else { 0 };
        }
        let ready = bot.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06;
        // Lob a grenade at someone at mid range now and then.
        let throw = class == Class::Assault
            && ready
            && gadget.charges > 0
            && bot.gadget_wait == 0
            && (12.0..26.0).contains(&enemy.dist)
            && hash(bot.ticks / 64 + bot.index).is_multiple_of(4);
        if throw {
            input.look.pitch += 0.12 + enemy.dist * 0.008;
            input.gadget = true;
            bot.gadget_wait = 400;
        } else {
            // Fire in bursts.
            input.fire = ready && !(bot.ticks / 24).is_multiple_of(4);
            input.reload = weapon.ammo == 0;
        }
        return input;
    }

    // Move: towards the objective (round enemy points on the way), milling about inside its zone
    // once there.
    let r = hash(bot.ticks / 90 + bot.index * 7919);
    // Not getting closer to where it's heading (walking into a wall, say)? Head off at an angle
    // for a bit, alternating sides each time, to get round it.
    let to_goal = (goal.pos - pos).with_y(0.0).length();
    let to_next = (next - pos).with_y(0.0).length();
    if bot.ticks.is_multiple_of(64) {
        if !in_goal && bot.detour == 0 && to_next > bot.last_goal_dist - 2.0 {
            bot.detour = 80;
            bot.detours += 1;
        }
        bot.last_goal_dist = to_next;
    }
    let detour = if bot.detour > 0 {
        bot.detour -= 1;
        if bot.detours.is_multiple_of(2) { 1.3 } else { -1.3 }
    } else {
        0.0
    };
    let wanted_yaw = if in_goal {
        if bot.ticks.is_multiple_of(90) {
            bot.wander_yaw = (r % 628) as f32 / 100.0;
        }
        let back_in = to_goal > goal.radius * 0.6;
        if back_in { look_at(pos, goal.pos).yaw } else { bot.wander_yaw }
    } else {
        look_at(pos, next).yaw + detour
    };
    bot.aim = turn_towards(bot.aim, Look { yaw: wanted_yaw, pitch: 0.0 }, TURN_WALK);
    input.look = bot.aim;
    input.forward = 1;
    if !in_goal {
        input.sprint = true;
        // Weave a little, so they're not trivially easy to hit (not while detouring).
        if detour == 0.0 {
            input.strafe = if (bot.ticks / 40 + bot.index).is_multiple_of(2) { 1 } else { -1 };
        }
        input.jump = r.is_multiple_of(7) && bot.ticks % 90 < 10;
    }
    input.reload = weapon.ammo < weapon.kind.spec().magazine / 3;

    // Class gadgets, when nothing's shooting at us.
    let hurt_friend = world
        .players
        .iter()
        .any(|p| p.entity != me && p.alive && p.team == team && p.hp < 70 && p.body.distance(pos + Vec3::Y) < SUPPORT_RANGE);
    match class {
        Class::Medic if health.hp < 75 || hurt_friend => input.gadget = true,
        Class::Engineer => {
            let damaged = world.vehicles.iter().find(|v| {
                v.hull < v.kind.max_health() && v.crew.is_none_or(|t| t == team) && (v.pos - pos).with_y(0.0).length() < 4.5
            });
            if damaged.is_some() {
                input.gadget = true;
                input.forward = 0;
                input.strafe = 0;
            } else if gadget.charges > 0 && bot.gadget_wait == 0 && !in_goal {
                // Mines on the way in, where enemy vehicles will come.
                let to_goal = (goal.pos - pos).with_y(0.0).length();
                if (25.0..60.0).contains(&to_goal) && r.is_multiple_of(5) {
                    input.gadget = true;
                    bot.gadget_wait = 900;
                }
            }
        }
        Class::Recon if recovering => input.gadget = true,
        _ => {}
    }
    if recovering {
        input.strafe = 1;
        input.jump = true;
    }
    input
}

// ---------------------------------------------------------------------------------------------
// In vehicles
// ---------------------------------------------------------------------------------------------

/// Driving (or flying) a vehicle towards the objective, shooting with its gun if it has one.
fn drive(
    bot: &mut Bot,
    me: Entity,
    team: Team,
    v: &VehicleInfo,
    goal: &shared::conquest::PointDef,
    settings: &BotSettings,
    world: &Situation,
) -> PlayerInput {
    let mut input = PlayerInput::default();
    let spec = v.kind.spec();
    bot.ride = None;
    // Bail out of a wreck, or out of a buggy at the objective (to capture on foot).
    let flat_to_goal = (goal.pos - v.pos).with_y(0.0);
    let arrived = flat_to_goal.length() < goal.radius + 2.0;
    let leave = v.hull < spec.max_health / 4 || (v.kind == Vehicle::Buggy && arrived) || bot.stalls >= 3;
    if leave {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }

    // The gun: from its pivot, at enemies in view.
    let gun = spec.gun;
    let pivot = gun.map_or(v.pos + Vec3::Y * 2.0, |g| v.pos + v.rot * g.pivot);
    let range = match v.kind {
        Vehicle::Gunship => 100.0,
        _ => 80.0,
    };
    let enemy = match gun {
        Some(_) if settings.shoot => spot_enemy(bot, me, team, pivot, range, world),
        _ => None,
    };
    track(bot, enemy.as_ref());
    if let (Some(enemy), Some(g)) = (&enemy, gun) {
        let w = wobble(bot, 0.04);
        let wanted = look_at(pivot, lead(pivot, enemy.at, enemy.vel, g.shot));
        let wanted = Look { yaw: wanted.yaw + w.yaw, pitch: wanted.pitch + w.pitch };
        bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
        // Bursts, and only when close enough to have a chance.
        input.fire = bot.seen > bot.reaction_ticks()
            && aim_error(bot.aim, wanted) < 0.05
            && enemy.dist < 80.0
            && !(bot.ticks / 40).is_multiple_of(3);
    }

    match v.kind {
        Vehicle::Gunship => {
            // Climb to cruising height, then circle the objective; face whoever we're shooting.
            let ground = shared::terrain::height_at(v.pos);
            let wanted_alt = ground.max(goal.pos.y) + GUNSHIP_ALTITUDE;
            input.jump = v.pos.y < wanted_alt - 2.0;
            input.sprint = v.pos.y > wanted_alt + 4.0;
            let around = if flat_to_goal.length() > 60.0 {
                goal.pos
            } else {
                let rel = v.pos - goal.pos;
                let angle = rel.z.atan2(rel.x) + if bot.index.is_multiple_of(2) { 0.6 } else { -0.6 };
                goal.pos + Vec3::new(angle.cos(), 0.0, angle.sin()) * 40.0
            };
            if let Some(enemy) = &enemy {
                input.forward = if (enemy.at - v.pos).with_y(0.0).length() > 45.0 { 1 } else { 0 };
                input.strafe = 1;
            } else {
                let wanted = Look { yaw: look_at(v.pos, around).yaw, pitch: -0.15 };
                bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
                // Only climb straight up until clear of the ground.
                input.forward = if v.pos.y > ground + 8.0 { 1 } else { 0 };
            }
            input.look = bot.aim;
        }
        Vehicle::Buggy | Vehicle::Tank => {
            // Steer the hull towards the objective; stop there (or to shoot) with the tank.
            let heading = yaw_of(v.rot);
            let err = wrap(look_at(v.pos, goal.pos).yaw - heading);
            let speed = v.vel.with_y(0.0).length();
            let hold = v.kind == Vehicle::Tank && (arrived || enemy.as_ref().is_some_and(|e| e.dist < 50.0));
            if bot.reversing > 0 {
                bot.reversing -= 1;
                input.forward = -1;
                input.strafe = if bot.index.is_multiple_of(2) { 1 } else { -1 };
            } else if !hold {
                input.strafe = if err > 0.12 {
                    -1
                } else if err < -0.12 {
                    1
                } else {
                    0
                };
                input.forward = if err.abs() > 1.3 { 0 } else { 1 };
                input.sprint = err.abs() < 0.3 && flat_to_goal.length() > 40.0;
                // Stuck against something: back up and try another angle.
                bot.stalled = if speed < 1.0 { bot.stalled + 1 } else { 0 };
                if bot.stalled > 90 {
                    bot.stalled = 0;
                    bot.stalls += 1;
                    bot.reversing = 80;
                }
            }
            if enemy.is_none() {
                // Turret (if any) looks where we're going.
                let wanted = Look { yaw: look_at(v.pos, goal.pos).yaw, pitch: 0.0 };
                bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
            }
            input.look = bot.aim;
        }
    }
    input
}

/// In a passenger seat: shoot from it, and get out if nobody's driving.
fn ride_along(
    bot: &mut Bot,
    me: Entity,
    team: Team,
    v: &VehicleInfo,
    weapon: &Weapon,
    settings: &BotSettings,
    world: &Situation,
) -> PlayerInput {
    let mut input = PlayerInput::default();
    if !v.driver {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }
    let eye = v.pos + Vec3::Y * 1.5;
    let enemy = if settings.shoot { spot_enemy(bot, me, team, eye, 45.0, world) } else { None };
    track(bot, enemy.as_ref());
    if let Some(enemy) = &enemy {
        let wanted = look_at(eye, lead(eye, enemy.at, enemy.vel, weapon.kind.spec().shot));
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT);
        input.fire = bot.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06;
        input.reload = weapon.ammo == 0;
    }
    input.look = bot.aim;
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_team_gets_a_spread_of_roles() {
        // Teams alternate by index: 0, 2, 4, 6 on one side.
        for period in 0..4 {
            let team: Vec<Role> = (0..8).step_by(2).map(|i| role_for(i, period)).collect();
            assert_eq!(team.iter().filter(|r| **r == Role::Assault).count(), 2, "{team:?}");
            assert!(team.contains(&Role::Flank) && team.contains(&Role::Defend), "{team:?}");
        }
    }

    #[test]
    fn flank_routes_go_round_enemy_points() {
        // Ember at D heading for B, with Cobalt holding C in between.
        let owner = [Some(Team::Cobalt), Some(Team::Cobalt), Some(Team::Cobalt), Some(Team::Ember), Some(Team::Ember)];
        let world = Situation { players: &[], vehicles: &[], owner, attacked: [false; POINT_COUNT] };
        let (b, c, d) = (points()[1].pos, points()[2].pos, points()[3].pos);
        let next = route(d, b, Team::Ember, 1.0, &world);
        assert!(next.with_y(0.0).distance(c.with_y(0.0)) > 70.0, "should detour round C, got {next}");
    }

    #[test]
    fn moving_sideways_while_looking_ahead() {
        // Looking along -Z (yaw 0), going to +X is a strafe right; to -Z is forward.
        assert_eq!(move_towards(0.0, Vec3::ZERO, Vec3::X), (0, 1));
        assert_eq!(move_towards(0.0, Vec3::ZERO, Vec3::NEG_Z), (1, 0));
        // Looking along -X (yaw +90 degrees), going to +X is backwards.
        assert_eq!(move_towards(core::f32::consts::FRAC_PI_2, Vec3::ZERO, Vec3::X), (-1, 0));
    }

    #[test]
    fn turning_is_limited_and_wraps() {
        let a = Look { yaw: 3.0, pitch: 0.0 };
        let b = Look { yaw: -3.0, pitch: 0.5 };
        let t = turn_towards(a, b, 0.1);
        // The short way round (through pi), by at most the rate.
        assert!((wrap(t.yaw - 3.0) - 0.1).abs() < 1e-4, "{t:?}");
        assert!((t.pitch - 0.1).abs() < 1e-4);
    }

    #[test]
    fn leading_allows_for_motion_and_drop() {
        let from = Vec3::ZERO;
        let target = Vec3::new(0.0, 0.0, -90.0);
        let aim = lead(from, target, Vec3::new(5.0, 0.0, 0.0), ShotKind::Shell);
        // A shell at 90 m/s takes a second: 5 m ahead, and ~4.5 m up for its drop.
        assert!((aim.x - 5.0).abs() < 0.01 && (aim.y - 4.5).abs() < 0.01, "{aim}");
    }
}

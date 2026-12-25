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
//! - **Gadgets**: grenades at mid range, medics heal, engineers repair, plant charges and set them off, recon
//!   jetpack out of trouble.
//! - **Vehicles**: some bots that spawn near a free vehicle drive it: ground vehicles to the
//!   objective (the buggy's driver hops out to capture; the tank stays and shells), the gunship
//!   circles the objective at altitude strafing enemies (easing off before the gun overheats).
//! - **Resupplying**: low on ammo, a bot heads for the nearest crate its team holds (or a dropped
//!   pouch nearby) and stays until it's full; badly hurt, for a health pack. A tank out of shells
//!   goes back to a pad.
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
use shared::map::SupplyKind;
use shared::supply::{AmmoPouch, SupplyState, supplies};
use shared::vehicle::{ENTER_RANGE, Seat, Seated, Vehicle, VehicleHealth, VehicleWeapon, yaw_of};
use shared::level::{NO_RUBBLE, Rubble};
use shared::weapon::{ShotKind, level_hit, look_direction};

/// A bot spots an enemy for its team at most this often (8 s).
const SPOT_TICKS: u32 = 8 * 64;

pub struct BotsPlugin;

impl Plugin for BotsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BotSettings>()
            .init_resource::<Orders>()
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
    /// Bots are deterministic, so two matches with the same settings play out the same. A
    /// different seed changes their timing (see [`Bot::new`]), and so how the match goes.
    pub seed: u32,
    /// How good they are, 1 (recruit) to 5 (veteran); 0 means the default, 3. See [`Skill`].
    pub skill: u8,
}

/// What a bot's skill level changes (Unreal Tournament's tiers, in five steps): how quickly it
/// reacts, how steady its aim is, how fast it turns onto a target, how well it leads one, how
/// wide it looks, and which tactics it uses at all.
#[derive(Clone, Copy, Debug)]
pub struct Skill {
    /// Multiplies the reaction time.
    pub reaction: f32,
    /// Multiplies the aim wobble (and the misses and flinches).
    pub wobble: f32,
    /// Multiplies the turn rate in a fight.
    pub turn: f32,
    /// How much of a target's movement it allows for (1: all).
    pub lead: f32,
    /// Cosine of half its field of view.
    pub fov_cos: f32,
    /// Uses cover, posts, grenades (2+); covered flanking routes and the grenade launcher (3+).
    pub level: u8,
}

impl Skill {
    pub fn level(level: u8) -> Skill {
        let l = if level == 0 { 3 } else { level.clamp(1, 5) };
        let pick = |v: [f32; 5]| v[l as usize - 1];
        Skill {
            reaction: pick([2.0, 1.5, 1.0, 0.75, 0.5]),
            wobble: pick([1.7, 1.3, 1.0, 0.75, 0.5]),
            turn: pick([0.6, 0.8, 1.0, 1.2, 1.45]),
            lead: pick([0.4, 0.7, 0.9, 1.0, 1.0]),
            fov_cos: pick([0.55, 0.4, FOV_COS, 0.15, 0.05]),
            level: l,
        }
    }
}

/// Orders from human players' pings ("attack B", "defend C"): bots of their team nearby follow
/// them for a while. (Bots don't order each other about: theirs are only callouts.)
#[derive(Resource, Default)]
pub struct Orders(pub Vec<Order>);

pub struct Order {
    pub team: Team,
    pub point: usize,
    pub defend: bool,
    pub at: Vec3,
    /// Bot ticks left.
    pub ttl: u32,
}

/// How long a pinged order holds, and how near a bot must be to take it up.
pub const ORDER_TICKS: u32 = 64 * 30;
const ORDER_RANGE: f32 = 120.0;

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

/// A bot's class: a mix across each team (halving the index, as for roles; without that, one team
/// got only assault and medics and the other only engineers and recon).
fn class_for(index: u32) -> Class {
    Class::ALL[(index / 2) as usize % Class::ALL.len()]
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
    /// ...or (a gunship) to take the gunner's seat of.
    gunner_ride: bool,
    /// Ticks it has been driving this life (a pilot waits a moment for its gunner).
    drive_ticks: u32,
    /// In the gunner's seat: ticks left of holding the trigger to steer a missile in.
    missile_hold: u32,
    /// At a parked buggy's gun with nobody driving: ticks since it last had someone to shoot at.
    gun_idle: u32,
    /// Off to resupply (ammo, or the tank's shells): keeps at it until full.
    pub resupplying: bool,
    /// Holding the trigger to steer a rocket in.
    target_rocket: bool,
    /// When it may next spot an enemy for its team (bot ticks).
    next_spot: u32,
    /// Ticks until it may press interact / its gadget again.
    interact_wait: u32,
    gadget_wait: u32,
    /// On foot: distance to the objective at the last progress check, and ticks of detouring left
    /// (heading off at an angle to get round whatever's in the way).
    last_goal_dist: f32,
    detour: u32,
    detours: u32,
    /// The closest it's got to where it's heading, and how many detours since (boxed in: in a
    /// building with the way out behind it, say).
    best_goal_dist: f32,
    blocked: u32,
    /// On foot, going somewhere that isn't a control point (a post, a crate): the path there
    /// (places, and whether each needs a jump), where it leads, and ticks since it was worked out.
    path: Vec<(Vec3, bool)>,
    path_to: Option<Vec3>,
    path_age: u32,
    /// In a fight: the cover it's moving to fight from, ticks it's been there, and ticks before it
    /// looks for cover again (it doesn't sit tight forever: it moves up or out after a few
    /// seconds, so fights keep moving).
    cover_spot: Option<Vec3>,
    cover_held: u32,
    cover_wait: u32,
    /// Health last tick (to flinch when hit), and ticks of flinching left.
    last_hp: u16,
    flinch: u32,
    /// How good it is (1..=5, see `Skill`).
    skill: u8,
    /// Driving: the heading it's steering for (towards the objective, or round what's in the way),
    /// worked out every few ticks.
    steer_yaw: f32,
    /// Driving: ticks without getting anywhere, ticks of reversing left, and how often it's stalled.
    stalled: u32,
    reversing: u32,
    stalls: u32,
    /// Driving: the nearest it's got to the objective, and ticks since it last got 3 m nearer
    /// (wedged in a corner, a hover bike bobbing about never reads as stopped).
    drive_best: f32,
    drive_since: u32,
    drive_goal: Vec3,
    /// Has a full lock on an aircraft (with the launcher), so firing sends a homing missile.
    locked: bool,
}

impl Bot {
    /// Has an enemy in its sights.
    pub fn fighting(&self) -> bool {
        self.target.is_some()
    }

    /// `seed` offsets the bot's clock (the same for every bot in a match, so teammates still share
    /// a role period): its timing-based choices, aim wobble and bursts then all differ.
    fn new(index: u32, spawn: Vec3, seed: u32) -> Self {
        let yaw = yaw_towards_center(spawn);
        Self {
            engaged: false,
            index,
            ticks: if seed == 0 { 0 } else { hash(seed) % (ROLE_TICKS * ROLES.len() as u32) },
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
            gunner_ride: false,
            drive_ticks: 0,
            missile_hold: 0,
            gun_idle: 0,
            resupplying: false,
            target_rocket: false,
            next_spot: 0,
            interact_wait: 0,
            gadget_wait: 0,
            last_goal_dist: f32::MAX,
            detour: 0,
            detours: 0,
            best_goal_dist: f32::MAX,
            blocked: 0,
            path: Vec::new(),
            path_to: None,
            path_age: 0,
            cover_spot: None,
            cover_held: 0,
            cover_wait: 0,
            last_hp: 100,
            flinch: 0,
            skill: 3,
            steer_yaw: yaw,
            stalled: 0,
            reversing: 0,
            stalls: 0,
            drive_best: f32::INFINITY,
            drive_since: 0,
            drive_goal: Vec3::ZERO,
            locked: false,
        }
    }

    fn reaction_ticks(&self) -> u32 {
        ((REACTION_TICKS + (self.mate() % 3) * 5) as f32 * self.skills().reaction) as u32
    }

    fn skills(&self) -> Skill {
        Skill::level(self.skill)
    }

    /// Its place in its team. Bots alternate teams by index, so the two with the same `mate` are
    /// mirror images of each other: anything about how a bot plays (which way it goes round, which
    /// way it dodges, where it starts) should come from this, not the index, or one team plays
    /// differently from the other.
    fn mate(&self) -> u32 {
        self.index / 2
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
/// A gunship lower than this (its centre, over the ground) is on the ground: it can be boarded.
const GUNSHIP_BOARD_HEIGHT: f32 = 3.0;
/// How long (ticks) a bot pilot waits on the ground for a gunner who's on the way.
const GUNNER_WAIT_TICKS: u32 = 64 * 8;
/// How far a bot gunner sends missiles at vehicles, and at people on foot.
const MISSILE_RANGE: f32 = 170.0;
const MISSILE_RANGE_INFANTRY: f32 = 110.0;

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
    // (`index / 2`, as `Bot::mate`: the two teams' bots start in mirrored spots.)
    let spawn = spawn.unwrap_or_else(|| spawn_spot(&points()[home_point(team)], (index / 2) as u64));
    let entity = world
        .spawn((
            crate::player_bundle(peer, spawn, team),
            Bot::new(index, spawn, world.get_resource::<BotSettings>().map_or(0, |s| s.seed)),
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
    /// The vehicle they're in.
    vehicle: Option<Entity>,
    peer: PeerId,
}

#[derive(Clone, Copy)]
struct VehicleInfo {
    entity: Entity,
    kind: Vehicle,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    hull: u16,
    gun: VehicleWeapon,
    driver: bool,
    /// The team of whoever is aboard, if anyone.
    crew: Option<Team>,
    /// Its gunner's seat (the gunship's) is free, and the missiles on its racks.
    gunner_wanted: bool,
    missiles: u16,
}

struct Situation<'a> {
    players: &'a [PlayerInfo],
    vehicles: &'a [VehicleInfo],
    owner: [Option<Team>; POINT_COUNT],
    attacked: [bool; POINT_COUNT],
    rubble: &'a Rubble,
    fields: &'a shared::nav::FieldSet,
    /// Planted charges: (owner, where).
    charges: &'a [(Entity, Vec3)],
    /// Which health packs are taken, and where dropped ammo pouches are.
    supply: SupplyState,
    pouches: &'a [Vec3],
    /// Homing missiles in flight: (where, the vehicle they're after).
    missiles: &'a [(Vec3, Entity)],
    /// Gunships a bot is on its way to, to be the gunner of.
    gunner_claims: &'a [Entity],
}

type BotQuery<'a> = (
    Entity,
    &'a mut Bot,
    &'a Position,
    &'a Health,
    &'a Weapon,
    &'a Loadout,
    &'a Team,
    &'a Class,
    &'a Gadget,
    Option<&'a Seated>,
    &'a mut ActionState<PlayerInput>,
    &'a shared::lockon::LockOn,
);

fn bot_think(
    settings: Res<BotSettings>,
    mut bots: Query<BotQuery, Without<ScriptedInput>>,
    players: Query<(Entity, &Position, &Velocity, &Health, &Team, Option<&Seated>, &PlayerId)>,
    vehicles: Query<(
        Entity,
        &Vehicle,
        &av::Position,
        &av::Rotation,
        &av::LinearVelocity,
        &VehicleHealth,
        &VehicleWeapon,
        Option<&shared::vehicle::MissileRack>,
    )>,
    cps: Query<(&ControlPoint, &PointState)>,
    rubble: Query<&Rubble>,
    charges: Query<(&crate::gadgets::Charge, &Position)>,
    mut pings: ResMut<crate::pings::PingQueue>,
    supply: Query<&SupplyState>,
    pouches: Query<&Position, With<AmmoPouch>>,
    projectiles: Query<&crate::combat::Projectile>,
    mut fields_cache: Local<FieldsCache>,
    mut orders: ResMut<Orders>,
) {
    let missile_list: Vec<(Vec3, Entity)> = projectiles.iter().filter_map(|p| p.homing.map(|t| (p.pos, t))).collect();
    let pouch_list: Vec<Vec3> = pouches.iter().map(|p| p.0).collect();
    let supply = supply.iter().next().copied().unwrap_or_default();
    let charge_list: Vec<(Entity, Vec3)> = charges.iter().map(|(c, p)| (c.owner, p.0)).collect();
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    let fields = fields_cache.get(rubble);
    for o in &mut orders.0 {
        o.ttl = o.ttl.saturating_sub(1);
    }
    orders.0.retain(|o| o.ttl > 0);
    let seats: Vec<(Entity, Seat, Team)> =
        players.iter().filter_map(|(_, _, _, _, t, s, _)| s.map(|s| (s.vehicle, s.seat, *t))).collect();
    let vehicle_list: Vec<VehicleInfo> = vehicles
        .iter()
        .map(|(entity, kind, pos, rot, vel, hull, gun, rack)| VehicleInfo {
            entity,
            kind: *kind,
            pos: pos.0,
            rot: rot.0,
            vel: vel.0,
            hull: hull.0,
            gun: *gun,
            driver: seats.iter().any(|s| s.0 == entity && s.1 == Seat::Driver),
            crew: seats.iter().find(|s| s.0 == entity).map(|s| s.2),
            gunner_wanted: kind.has_seat(Seat::Weapons) && !seats.iter().any(|s| s.0 == entity && s.1 == Seat::Weapons),
            missiles: rack.map_or(0, |r| r.ammo),
        })
        .collect();
    let player_list: Vec<PlayerInfo> = players
        .iter()
        .map(|(entity, pos, vel, health, team, seated, id)| {
            // Someone in a vehicle moves with it.
            let vel = seated
                .and_then(|s| vehicle_list.iter().find(|v| v.entity == s.vehicle))
                .map_or(vel.0, |v| v.vel);
            PlayerInfo {
                entity,
                team: *team,
                body: pos.0 + Vec3::Y * 1.1,
                vel,
                alive: health.is_alive(),
                hp: health.hp,
                vehicle: seated.map(|s| s.vehicle),
                peer: id.0,
            }
        })
        .collect();
    let mut owner = [None; POINT_COUNT];
    let mut attacked = [false; POINT_COUNT];
    for (cp, state) in &cps {
        owner[cp.0 as usize] = state.owner;
        attacked[cp.0 as usize] = state.attacked;
    }
    let gunner_claims: Vec<Entity> = bots.iter().filter(|q| q.1.gunner_ride).filter_map(|q| q.1.ride).collect();
    let world = Situation {
        gunner_claims: &gunner_claims,
        players: &player_list,
        vehicles: &vehicle_list,
        owner,
        attacked,
        rubble,
        fields,
        charges: &charge_list,
        supply,
        pouches: &pouch_list,
        missiles: &missile_list,
    };

    // Vehicles already spoken for by a bot walking to them.
    let mut claimed: Vec<Entity> = bots.iter().filter(|q| !q.1.gunner_ride).filter_map(|q| q.1.ride).collect();

    for (me, mut bot, pos, health, weapon, loadout, team, class, gadget, seated, mut action, lock) in &mut bots {
        bot.ticks += 1;
        bot.skill = if settings.skill == 0 { 3 } else { settings.skill };
        // Hit: a flinch, spoiling its aim for a moment.
        if health.hp < bot.last_hp && health.is_alive() {
            bot.flinch = 12;
        }
        bot.last_hp = health.hp;
        bot.flinch = bot.flinch.saturating_sub(1);
        bot.locked = lock.locked();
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
            bot.gunner_ride = false;
            bot.drive_ticks = 0;
            bot.missile_hold = 0;
            bot.resupplying = false;
            bot.target = None;
            bot.stalls = 0;
            bot.drive_best = f32::INFINITY;
            bot.aim =Look { yaw: yaw_towards_center(pos.0), pitch: 0.0 };
            if bot.role != Role::Defend && (bot.mate() + bot.lives).is_multiple_of(3) {
                bot.ride = pick_vehicle(pos.0, *team, &world, &claimed);
                claimed.extend(bot.ride);
            } else if bot.role != Role::Defend && (bot.mate() + bot.lives) % 3 == 1 {
                // ...or a gunship about to leave that wants a gunner.
                bot.ride = pick_gunship_seat(pos.0, *team, &world, &claimed);
                bot.gunner_ride = bot.ride.is_some();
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
        // A human teammate's order nearby: attackers take "attack" orders, defenders "defend".
        let ordered = orders
            .0
            .iter()
            .filter(|o| o.team == *team && o.at.distance(pos.0) < ORDER_RANGE && o.defend == (bot.role == Role::Defend))
            .filter(|o| o.defend || world.owner[o.point] != Some(*team))
            .max_by_key(|o| o.ttl)
            .map(|o| o.point);
        let goal_index = ordered.unwrap_or(goal_index);
        // A new objective: now and then, say so (a ping the team sees: "attack B").
        // (Not when it's just spawned, or fighting: spotting enemies matters more, and pings are
        // rate-limited.)
        if alive
            && bot.alive_goal
            && bot.target.is_none()
            && goal_index != bot.goal
            && ordered.is_none()
            && hash(bot.index * 13 + bot.lives + goal_index as u32).is_multiple_of(4)
        {
            let defend = world.owner[goal_index] == Some(*team);
            let kind = if defend { PingKind::Defend(goal_index as u8) } else { PingKind::Attack(goal_index as u8) };
            pings.0.push(crate::pings::QueuedPing { from: me, kind, at: points()[goal_index].pos, target: None });
        }
        bot.goal = goal_index;
        bot.goal_role = Some(bot.role);
        bot.alive_goal = alive;
        let goal = points()[goal_index];
        let target_before = bot.target;
        let mut input = match seated {
            Some(s) => match world.vehicles.iter().find(|v| v.entity == s.vehicle) {
                Some(v) if s.seat == Seat::Driver => {
                    bot.drive_ticks += 1;
                    // Out of shells: back to a pad first.
                    let pad = rearm_errand(&mut bot, *team, v, &world).map(errand_spot);
                    drive(&mut bot, me, *team, v, pad.as_ref().unwrap_or(&goal), &settings, &world)
                }
                Some(v) if s.seat == Seat::Weapons && v.kind == Vehicle::Gunship => {
                    man_missiles(&mut bot, me, *team, v, &settings, &world)
                }
                Some(v) if s.seat == Seat::Weapons => man_gun(&mut bot, me, *team, v, &settings, &world),
                Some(v) => ride_along(&mut bot, me, *team, v, weapon, &settings, &world),
                None => PlayerInput::default(),
            },
            None => {
                // Low on ammo or badly hurt: off to resupply first.
                let errand = supply_errand(&mut bot, pos.0, health, weapon, *team, *class, &world).map(errand_spot);
                let to = errand.as_ref().unwrap_or(&goal);
                on_foot(&mut bot, me, pos.0, health, weapon, loadout, *team, *class, gadget, to, &settings, &world)
            }
        };

        // Spot a new enemy for the team (now and then, like a person would).
        if bot.target != target_before
            && bot.ticks >= bot.next_spot
            && let Some(enemy) = bot.target.and_then(|t| world.players.iter().find(|p| p.entity == t))
        {
            bot.next_spot = bot.ticks + SPOT_TICKS;
            let kind = match enemy.vehicle.and_then(|v| world.vehicles.iter().find(|i| i.entity == v)) {
                Some(v) => PingKind::Vehicle(v.kind),
                None => PingKind::Enemy,
            };
            pings.0.push(crate::pings::QueuedPing { from: me, kind, at: enemy.body, target: Some(enemy.peer) });
        }

        // Set our charges off when the enemy is on top of one and we're clear of it.
        input.detonate = alive && bot.ticks.is_multiple_of(2) && should_detonate(me, pos.0, *team, &world);

        // A mix of classes across the bots.
        input.class_choice = class_for(bot.index).choice();
        // Respawn near the objective: the nearest point we can spawn at (of two as near, the one
        // nearer home: see `home_bias`).
        let near_goal = |i: usize| points()[i].pos.distance(goal.pos) + home_bias(i, *team);
        input.spawn_at = (0..POINT_COUNT)
            .filter(|&i| world.owner[i] == Some(*team) && (!world.attacked[i] || points()[i].home.is_some()))
            .min_by(|&a, &b| near_goal(a).total_cmp(&near_goal(b)))
            .map_or(0, |i| i as u8 + 1);
        action.0 = input;
    }
}

/// A little extra distance on points further from `team`'s base, so that of two points about as
/// far away, a bot picks the one nearer home. On a point-symmetric map a bot at the middle point
/// is exactly as far from both side points; picking the first in the list sent both teams to B,
/// so the B side saw twice the fighting of the D side. This way each team favours its own side.
fn home_bias(i: usize, team: Team) -> f32 {
    points()[i].pos.distance(points()[home_point(team)].pos) * 0.05
}

/// Which point a bot is heading for.
fn objective(role: Role, team: Team, pos: Vec3, index: u32, world: &Situation) -> usize {
    let defs = points();
    let dist = |i: usize| (defs[i].pos - pos).with_y(0.0).length() + (index % 3) as f32 * 4.0 + home_bias(i, team);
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
                    } else if (index / 2).is_multiple_of(2) {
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

/// Where a bot on foot is heading.
#[derive(Clone, Copy)]
enum Dest {
    /// A control point, by the plain way or the covered one (out of sight of it).
    Point(usize, bool),
    /// Anywhere else (a post, a crate, a pad).
    Spot(Vec3),
}

/// The next place to head for on the way to `dest`, and whether to jump to get there: along the
/// flow field to a control point, or along a path searched out to a spot (kept, and searched
/// again now and then or if it's lost). Straight there if it's off the grid.
fn next_step(bot: &mut Bot, pos: Vec3, dest: Dest, world: &Situation) -> (Vec3, bool) {
    let nav = shared::nav::nav();
    match dest {
        Dest::Point(i, covered) => {
            let field = if covered { &world.fields.covered[i] } else { &world.fields.direct[i] };
            nav.waypoint(field, pos, 4).unwrap_or((points()[i].pos, false))
        }
        Dest::Spot(to) => {
            bot.path_age += 1;
            let stale = bot.path_to.is_none_or(|t| t.distance(to) > 1.5) || bot.path_age > 160 || bot.path.is_empty();
            if stale {
                bot.path_to = Some(to);
                bot.path_age = 0;
                bot.path = match (nav.node_at(pos), nav.node_at(to)) {
                    (Some(a), Some(b)) => nav.path(a, b, 30_000).map_or_else(Vec::new, |p| {
                        p.windows(2).map(|w| (nav.nodes[w[1] as usize].pos, nav.is_jump(w[0], w[1]))).collect()
                    }),
                    _ => Vec::new(),
                };
            }
            // Drop the places already reached.
            while bot.path.first().is_some_and(|(p, _)| (p - pos).xz().length() < 0.9 && (p.y - pos.y).abs() < 1.0) {
                bot.path.remove(0);
            }
            // Aim a couple of places ahead, but not past a jump (go to the foot of it, then jump)
            // or a doorway (aim for it exactly, not cutting the corner).
            let narrow = |at: Vec3| nav.node_at(at).is_some_and(|n| nav.nodes[n as usize].narrow);
            match (0..bot.path.len().min(3)).find(|&k| bot.path[k].1 || narrow(bot.path[k].0)) {
                Some(k) if bot.path[k].1 && k > 0 => (bot.path[k - 1].0, false),
                Some(k) => bot.path[k],
                // (The furthest of those the straight way to is clear: no cutting corners.)
                None => (0..bot.path.len().min(3))
                    .rev()
                    .find(|&k| k == 0 || shared::nav::walk_clear(pos, bot.path[k].0))
                    .map_or((to, false), |k| bot.path[k]),
            }
        }
    }
}

/// Somewhere close by to fight `enemy` from (Killzone-style: candidates scored as a weighted sum):
/// cover from them that still lets us see them (+20), a good range for the weapon (+10), and not
/// far to get to. `None` if nothing nearby beats staying put.
fn pick_cover(pos: Vec3, enemy_eye: Vec3, ideal_range: f32) -> Option<Vec3> {
    let nav = shared::nav::nav();
    let mut spots = shared::nav::cover().near(pos, 10.0);
    spots.sort_by(|a, b| nav.nodes[*a as usize].pos.distance(pos).total_cmp(&nav.nodes[*b as usize].pos.distance(pos)));
    spots
        .into_iter()
        .take(20)
        .filter_map(|i| {
            let spot = nav.nodes[i as usize].pos;
            if (spot.y - pos.y).abs() > 1.5 || !shared::nav::covered_from(spot, enemy_eye) {
                return None;
            }
            let range = spot.distance(enemy_eye);
            let score = 20.0 + if (range - ideal_range).abs() < ideal_range * 0.4 { 10.0 } else { 0.0 } - spot.distance(pos);
            Some((score, spot))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, spot)| spot)
}

/// How far off a bot on foot notices people, by its class's main weapon: a marksman watches the
/// distance, a medic with a carbine doesn't pick fights it can't win. (It was 45 m for everyone,
/// so every fight was at 10-40 m whatever the ground, and bot matches said nothing about a map's
/// long sightlines.)
pub fn sight_range(kind: shared::weapon::WeaponKind) -> f32 {
    use shared::weapon::WeaponKind as W;
    match kind {
        W::Marksman => 120.0,
        W::Rifle => 80.0,
        W::Carbine => 60.0,
        _ => 45.0,
    }
}

/// The range a weapon is best at, for picking where to fight from.
fn ideal_range(kind: shared::weapon::WeaponKind) -> f32 {
    use shared::weapon::WeaponKind as W;
    match kind {
        W::Smg => 12.0,
        W::Marksman => 45.0,
        W::GrenadeLauncher | W::Launcher => 35.0,
        _ => 22.0,
    }
}

/// Can you walk here (not deep water, or there's a bridge over it that's still standing)?
fn nav_walkable(x: f32, z: f32, rubble: &Rubble) -> bool {
    let g = shared::terrain::grid();
    let Some(level) = g.water_level(x, z) else {
        return true;
    };
    if g.water_depth(x, z) <= shared::terrain::SWIM_DEPTH {
        return true;
    }
    shared::movement::solid_blocks(rubble).any(|b| {
        let a = b.aabb();
        b.palette == shared::level::PALETTE_FLOOR
            && x > a.min.x
            && x < a.max.x
            && z > a.min.z
            && z < a.max.z
            && a.max.y >= level
            && a.max.y < level + 3.0
    })
}

/// How long after a bridge deck goes the bots' new routes come into use. Working them out takes
/// a few hundred ms (many ticks), so it's done on another thread; they're picked up at a fixed
/// tick, not whenever they happen to be ready, so seeded matches (the balance tool) still replay
/// exactly.
const REROUTE_TICKS: u32 = 128;

/// The flow fields to the control points, rebuilt when a bridge deck is destroyed (or comes back
/// for a new round): places on it are gone, and the way round goes another way.
#[derive(Default)]
struct FieldsCache {
    /// The decks missing from `fields`.
    decks_gone: Vec<usize>,
    /// `None`: the intact level's.
    fields: Option<shared::nav::FieldSet>,
    pending: Option<PendingFields>,
}

struct PendingFields {
    decks_gone: Vec<usize>,
    ticks_left: u32,
    built: std::thread::JoinHandle<shared::nav::FieldSet>,
}

impl FieldsCache {
    /// The fields to use this tick. Call it once a tick.
    fn get(&mut self, rubble: &Rubble) -> &shared::nav::FieldSet {
        let gone: Vec<usize> = shared::movement::level_blocks()
            .iter()
            .enumerate()
            .filter(|(i, b)| b.palette == shared::level::PALETTE_FLOOR && rubble.is_destroyed(*i))
            .map(|(i, _)| i)
            .collect();
        if gone.is_empty() {
            // Intact (perhaps a new round, making anything still being worked out useless).
            *self = Self::default();
            return shared::nav::fields();
        }
        if let Some(mut p) = self.pending.take() {
            p.ticks_left -= 1;
            if p.ticks_left == 0 {
                // (Only waits if the machine is so slow that it isn't done yet.)
                self.fields = Some(p.built.join().expect("working out the bots' routes panicked"));
                self.decks_gone = p.decks_gone;
            } else {
                self.pending = Some(p);
            }
        }
        // (More decks lost meanwhile are picked up by another go after this one.)
        if self.pending.is_none() && gone != self.decks_gone {
            let rubble = rubble.clone();
            self.pending = Some(PendingFields {
                decks_gone: gone,
                ticks_left: REROUTE_TICKS,
                built: std::thread::spawn(move || shared::nav::FieldSet::build(&rubble)),
            });
        }
        self.fields.as_ref().unwrap_or_else(|| shared::nav::fields())
    }
}

/// Is an enemy (on foot or in a vehicle) right by one of `me`'s charges, with `me` well away?
fn should_detonate(me: Entity, pos: Vec3, team: Team, world: &Situation) -> bool {
    world.charges.iter().filter(|(owner, _)| *owner == me).any(|(_, at)| {
        let clear = at.distance(pos) > 8.0;
        let infantry = world.players.iter().any(|p| p.alive && p.team != team && p.body.distance(*at) < 3.0);
        let vehicle = world.vehicles.iter().any(|v| v.crew.is_some_and(|t| t != team) && v.pos.distance(*at) < v.kind.half().max_element() + 1.5);
        clear && (infantry || vehicle)
    })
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

/// A spot to head for that isn't a control point (a crate, health pack or pad), as a tiny zone so
/// the usual "go to the objective" code takes the bot there.
fn errand_spot(at: Vec3) -> shared::conquest::PointDef {
    shared::conquest::PointDef { name: '+', pos: at, radius: 1.0, height: 2.5, home: None, flag_height: 0.0 }
}

/// Where to go to resupply, if the bot needs to: low on ammo, the nearest crate its team holds
/// (or a pouch close by), staying until full; badly hurt, the nearest health pack. Bots don't
/// manage stairs on purpose, so only supplies on the ground.
fn supply_errand(bot: &mut Bot, pos: Vec3, health: &Health, weapon: &Weapon, team: Team, class: Class, world: &Situation) -> Option<Vec3> {
    if !health.is_alive() {
        bot.resupplying = false;
        return None;
    }
    let want_ammo = if bot.resupplying { !weapon.is_full() } else { weapon.magazines_left() < 1.5 };
    // Medics heal themselves.
    let want_health = class != Class::Medic && health.hp < 45;
    let mut best: Option<(f32, Vec3)> = None;
    let mut consider = |at: Vec3, reach: f32| {
        let d = (at - pos).with_y(0.0).length();
        if d < reach && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, at));
        }
    };
    for (i, s) in supplies().iter().enumerate() {
        if s.pos.y > shared::terrain::height(s.pos.x, s.pos.z) + 1.0 {
            continue;
        }
        match s.kind {
            SupplyKind::Ammo if want_ammo && world.owner[s.point] == Some(team) => consider(s.pos, 90.0),
            kind if kind.is_medkit() && want_health && !world.supply.is_taken(i) => consider(s.pos, 50.0),
            _ => {}
        }
    }
    if want_ammo {
        for p in world.pouches {
            consider(*p, 30.0);
        }
    }
    bot.resupplying = want_ammo && best.is_some();
    best.map(|(_, at)| at)
}

/// A tank out of shells drives back to the nearest pad its team holds, and waits there until
/// it's full again.
fn rearm_errand(bot: &mut Bot, team: Team, v: &VehicleInfo, world: &Situation) -> Option<Vec3> {
    let gun = v.kind.spec().gun.filter(|g| g.magazine > 0)?;
    bot.resupplying = if bot.resupplying { v.gun.ammo < gun.magazine } else { v.gun.ammo == 0 };
    if !bot.resupplying {
        return None;
    }
    let pad = supplies()
        .iter()
        .filter(|s| s.kind == SupplyKind::Pad && world.owner[s.point] == Some(team))
        .min_by(|a, b| a.pos.distance(v.pos).total_cmp(&b.pos.distance(v.pos)));
    bot.resupplying = pad.is_some();
    pad.map(|s| s.pos)
}

/// A free vehicle near a freshly spawned bot, for it to drive: the best one about, not just the
/// nearest (the Wasps park nearest the spawn, and the tank never got taken while one was left).
fn pick_vehicle(pos: Vec3, team: Team, world: &Situation, claimed: &[Entity]) -> Option<Entity> {
    // How many metres further it's worth walking for each.
    let worth = |kind: Vehicle| match kind {
        Vehicle::Tank => 30.0,
        Vehicle::Gunship => 20.0,
        Vehicle::Buggy => 8.0,
        Vehicle::Bike => 0.0,
    };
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
        .min_by(|a, b| (a.pos.distance(pos) - worth(a.kind)).total_cmp(&(b.pos.distance(pos) - worth(b.kind))))
        .map(|v| v.entity)
}

/// A friendly gunship or buggy on the ground nearby with a driver (aboard, or a bot on its way)
/// and nobody at its weapon, or on the way to it.
fn pick_gunship_seat(pos: Vec3, team: Team, world: &Situation, claimed: &[Entity]) -> Option<Entity> {
    world
        .vehicles
        .iter()
        .filter(|v| {
            v.gunner_wanted
                && !world.gunner_claims.contains(&v.entity)
                && (claimed.contains(&v.entity) || (v.driver && v.crew == Some(team)))
                && v.crew.is_none_or(|t| t == team)
                && v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT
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
    /// The vehicle they're in, if any.
    vehicle: Option<Entity>,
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
            && (dist < HEARING || facing.dot(to / dist.max(1e-3)) > bot.skills().fov_cos)
            && level_hit(eye, p.body, world.rubble).is_none()
    };
    let sighting = |p: &PlayerInfo| Sighting { entity: p.entity, at: p.body, vel: p.vel, dist: p.body.distance(eye), vehicle: p.vehicle };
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

/// The nearest enemy pilot of a lockable aircraft within missile range, in plain view.
fn spot_aircraft(me: Entity, team: Team, eye: Vec3, world: &Situation) -> Option<Sighting> {
    world
        .players
        .iter()
        .filter(|p| p.entity != me && p.alive && p.team != team)
        .filter_map(|p| {
            let v = world.vehicles.iter().find(|v| Some(v.entity) == p.vehicle && v.driver)?;
            let dist = v.pos.distance(eye);
            (shared::lockon::lockable(v.kind, v.pos) && dist < 150.0 && level_hit(eye, v.pos, world.rubble).is_none())
                .then_some(Sighting { entity: p.entity, at: v.pos, vel: v.vel, dist, vehicle: p.vehicle })
        })
        .min_by(|a, b| a.dist.total_cmp(&b.dist))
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

/// Where to aim the grenade launcher to land on `target` (moving at `vel`): at where it'll be when
/// the grenade gets there, raised by the arc's angle (the flatter arc; the highest if it's out of
/// reach).
fn lob(from: Vec3, target: Vec3, vel: Vec3) -> Look {
    use shared::weapon::{GRENADE_GRAVITY, GRENADE_SPEED, lob_angle};
    let mut at = target;
    for _ in 0..3 {
        let range = (at - from).with_y(0.0).length();
        let angle = lob_angle(range, GRENADE_SPEED, GRENADE_GRAVITY).unwrap_or(core::f32::consts::FRAC_PI_4);
        let t = range / (GRENADE_SPEED * angle.cos()).max(1.0);
        at = target + vel.with_y(0.0) * t;
    }
    let range = (at - from).with_y(0.0).length();
    let angle = lob_angle(range, GRENADE_SPEED, GRENADE_GRAVITY).unwrap_or(core::f32::consts::FRAC_PI_4);
    let flat = look_at(from, at);
    Look { yaw: flat.yaw, pitch: flat.pitch + angle }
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
    loadout: &Loadout,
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

    // In the water: forget the fight and get out.
    let swimming = shared::terrain::is_swimming(pos);
    // Out of ammo: no point picking a fight (it's off to resupply).
    let enemy = if settings.shoot && !swimming && !weapon.is_dry() { spot_enemy(bot, me, team, eye, sight_range(class.weapon()), world) } else { None };
    // Engineers with rockets left go after enemy aircraft (heard from far off, wherever they're
    // looking), unless someone's right on top of them.
    let has_rockets = class == Class::Engineer && loadout.secondary(weapon).is_some_and(|l| !l.is_dry());
    let enemy = if settings.shoot && !swimming && has_rockets && enemy.as_ref().is_none_or(|e| e.dist > 15.0 && e.vehicle.is_none()) {
        spot_aircraft(me, team, eye, world).or(enemy)
    } else {
        enemy
    };
    track(bot, enemy.as_ref());

    // Heading for a vehicle to drive?
    if let Some(ride) = bot.ride {
        // (To drive it; or, a gunship still on the ground, to be its gunner.)
        let wanted = |v: &VehicleInfo| {
            if bot.gunner_ride {
                v.gunner_wanted && v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT
            } else {
                !v.driver
            }
        };
        match world.vehicles.iter().find(|v| v.entity == ride && wanted(v) && v.crew.is_none_or(|t| t == team)) {
            Some(v) if enemy.is_none() => {
                let reach = ENTER_RANGE + v.kind.half().x.max(v.kind.half().z) * 0.6 - 0.6;
                let to = (v.pos - pos).with_y(0.0);
                if to.length() < reach {
                    if bot.interact_wait == 0 {
                        input.interact = true;
                        bot.interact_wait = 64;
                    }
                    bot.aim = turn_towards(bot.aim, look_at(eye, v.pos.with_y(eye.y)), TURN_WALK);
                } else if to.length() > 60.0 {
                    // Wandered off (or never parked near): not worth the walk.
                    bot.ride = None;
                } else {
                    // The way there, not a straight line (one left across the river had bots
                    // hopping against a bridge's railing).
                    let (next, jump) = next_step(bot, pos, Dest::Spot(v.pos), world);
                    input.forward = 1;
                    input.sprint = to.length() > 8.0;
                    input.jump = jump;
                    bot.aim = turn_towards(bot.aim, look_at(eye, next.with_y(eye.y)), TURN_WALK);
                    if recovering {
                        input.strafe = 1;
                        input.jump = true;
                    }
                }
                if bot.ride.is_some() {
                    input.look = bot.aim;
                    return input;
                }
            }
            Some(_) => {}
            None => {
                bot.ride = None;
                bot.gunner_ride = false;
            }
        }
    }

    let in_goal = in_zone(goal, pos);
    let skill = bot.skills();
    // Where to: a control point (flankers by the covered way, out of its defenders' sight), a
    // defensive post by a quiet point we hold (half the defenders), or a spot on an errand.
    let point = points().iter().position(|p| p.pos == goal.pos);
    let post = point
        .filter(|&i| skill.level >= 2 && bot.role == Role::Defend && bot.mate().is_multiple_of(2) && world.owner[i] == Some(team) && !world.attacked[i])
        .and_then(|i| {
            let posts = shared::nav::posts(i, team);
            (!posts.is_empty()).then(|| posts[(bot.mate() as usize / 2) % posts.len()])
        });
    let dest = match (post, point) {
        (Some(at), _) => Dest::Spot(at),
        (None, Some(i)) => Dest::Point(i, skill.level >= 3 && bot.role == Role::Flank),
        (None, None) => Dest::Spot(goal.pos),
    };
    let (next, nav_jump) = next_step(bot, pos, dest, world);
    // (No weaving where it'd take you off a ledge or into the water.)
    let careful = nav_jump || shared::terrain::water_level(pos.x, pos.z).is_some() || (next.y - pos.y).abs() > 0.3;

    // Engineers take on vehicles with the launcher (while it has rockets), everything else with
    // the carbine.
    let rocket_at = enemy
        .as_ref()
        .and_then(|e| e.vehicle)
        .and_then(|v| world.vehicles.iter().find(|i| i.entity == v))
        .filter(|_| loadout.secondary(weapon).is_some_and(|l| !l.is_dry()))
        .map(|v| v.pos);
    // Recon: the SMG for anyone close, the marksman rifle further out (switching takes a moment, so
    // with a gap between the two).
    let smg = class == Class::Recon && loadout.secondary(weapon).is_some_and(|l| !l.is_dry());
    let close = enemy.as_ref().map(|e| e.dist);
    let smg_range = close.is_some_and(|d| d < 20.0 || (d < 26.0 && loadout.secondary_active));
    // Assault: the grenade launcher at mid range, now and then (it has grenades). Not too often:
    // the rifle's the better bet for a bot.
    let lobbing = class == Class::Assault
        && skill.level >= 3
        && loadout.secondary(weapon).is_some_and(|l| !l.is_dry())
        && close.is_some_and(|d| (20.0..70.0).contains(&d))
        && (bot.ticks / 192 + bot.mate()).is_multiple_of(3);
    input.slot = if rocket_at.is_some() || (smg && smg_range) || lobbing { 2 } else { 1 };
    if enemy.is_none() {
        bot.target_rocket = false;
    }

    if let Some(enemy) = &enemy {
        // Fight: aim (turning at a human-ish rate), keep moving, fire once it's had time to react.
        let shot = weapon.kind.spec().shot;
        let w = wobble(bot, 0.03 * skill.wobble);
        // A rocket is steered onto the vehicle itself, so aim at its middle (no lead needed).
        let aim_point = match rocket_at {
            Some(at) if weapon.kind == shared::weapon::WeaponKind::Launcher => at,
            _ => lead(eye, enemy.at, enemy.vel * skill.lead, shot),
        };
        let wanted = if weapon.kind == shared::weapon::WeaponKind::GrenadeLauncher {
            lob(eye, enemy.at, enemy.vel * skill.lead)
        } else {
            look_at(eye, aim_point)
        };
        // Human mistakes: the first shots after it reacts go a little wide (closing in over half a
        // second), and being hit throws its aim off for a moment.
        let settling = bot.seen.saturating_sub(bot.reaction_ticks()) < 32;
        let opening = if settling {
            let k = 1.0 - bot.seen.saturating_sub(bot.reaction_ticks()) as f32 / 32.0;
            0.05 * k * skill.wobble * if bot.mate().is_multiple_of(2) { 1.0 } else { -1.0 }
        } else {
            0.0
        };
        let flinch = if bot.flinch > 0 { 0.05 * skill.wobble * (bot.ticks as f32 * 1.7).sin() } else { 0.0 };
        let wanted = Look { yaw: wanted.yaw + w.yaw + opening + flinch, pitch: wanted.pitch + w.pitch + flinch * 0.6 };
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * skill.turn);
        input.look = bot.aim;
        // Somewhere to fight from: cover that still sees them (looked for every second or so).
        bot.cover_wait = bot.cover_wait.saturating_sub(1);
        if skill.level >= 2 && bot.cover_wait == 0 && bot.cover_spot.is_none() && (bot.ticks + bot.index).is_multiple_of(64) {
            bot.cover_spot = pick_cover(pos, enemy.at + Vec3::Y * 0.5, ideal_range(weapon.kind));
            bot.cover_held = 0;
        }
        if bot.cover_spot.is_some_and(|s| (s - pos).xz().length() <= 0.7) {
            bot.cover_held += 1;
            if bot.cover_held > 192 {
                bot.cover_spot = None;
                bot.cover_wait = 160;
            }
        }
        if bot.role == Role::Flank && !in_goal {
            // Flankers don't stop to trade shots: keep heading for the objective, firing on the move.
            (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, next);
        } else if let Some(spot) = bot.cover_spot.filter(|s| (*s - pos).xz().length() > 0.7) {
            (input.forward, input.strafe) = move_towards(bot.aim.yaw, pos, spot);
        } else if bot.cover_spot.is_some() {
            // In cover: hold still and shoot over it.
            (input.forward, input.strafe) = (0, 0);
        } else {
            let period = 40 + bot.mate() % 20;
            input.strafe = if (bot.ticks / period).is_multiple_of(2) { 1 } else { -1 };
            // Close to the weapon's range (a marksman hangs back).
            input.forward = if enemy.dist > (ideal_range(weapon.kind) * 1.3).max(28.0) { 1 } else if enemy.dist < 9.0 { -1 } else { 0 };
        }
        // Don't back or sidestep into deep water mid-fight.
        let step = Quat::from_rotation_y(bot.aim.yaw) * Vec3::new(input.strafe as f32, 0.0, -(input.forward as f32));
        if step != Vec3::ZERO && !nav_walkable(pos.x + step.x * 3.0, pos.z + step.z * 3.0, world.rubble) {
            input.strafe = -input.strafe;
            input.forward = 0;
        }
        let ready = bot.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06;
        // Lob a grenade at someone at mid range now and then.
        let throw = class == Class::Assault
            && skill.level >= 2
            && ready
            && gadget.charges > 0
            && bot.gadget_wait == 0
            && (12.0..26.0).contains(&enemy.dist)
            && hash(bot.ticks / 64 + bot.index).is_multiple_of(4);
        if throw {
            input.look.pitch += 0.12 + enemy.dist * 0.008;
            input.gadget = true;
            bot.gadget_wait = 400;
        } else if weapon.kind == shared::weapon::WeaponKind::Launcher {
            let aircraft = enemy
                .vehicle
                .and_then(|v| world.vehicles.iter().find(|i| i.entity == v))
                .is_some_and(|v| shared::lockon::lockable(v.kind, v.pos));
            if aircraft {
                // Hold it on the aircraft until the lock's full, then fire a homing missile.
                input.fire = ready && bot.locked;
                bot.target_rocket = false;
            } else {
                // Hold the trigger, steering the rocket all the way in.
                input.fire = ready || bot.target_rocket;
                bot.target_rocket = input.fire;
            }
            input.reload = weapon.ammo == 0;
        } else if weapon.kind == shared::weapon::WeaponKind::GrenadeLauncher {
            input.fire = ready;
            input.reload = weapon.ammo == 0;
        } else {
            // Fire in bursts.
            input.fire = ready && !(bot.ticks / 24).is_multiple_of(4);
            input.reload = weapon.ammo == 0;
        }
        return input;
    }

    bot.cover_spot = None;
    // Move: towards the objective (round enemy points on the way), milling about inside its zone
    // once there.
    let r = hash(bot.ticks / 90 + bot.index * 7919);
    // Not getting closer to where it's heading (walking into a wall, say)? Head off at an angle
    // for a bit, alternating sides each time, to get round it.
    let to_goal = (goal.pos - pos).with_y(0.0).length();
    let to_next = (next - pos).with_y(0.0).length();
    // At its post: stay put, watching the way the enemy will come.
    if let Some(post) = post
        && (post - pos).with_y(0.0).length() < 1.5
    {
        let enemy_home = points()[home_point(team.other())].pos;
        bot.aim = turn_towards(bot.aim, Look { yaw: look_at(pos, enemy_home).yaw, pitch: 0.0 }, TURN_WALK);
        input.look = bot.aim;
        input.reload = weapon.ammo < weapon.kind.spec().magazine;
        return input;
    }
    if bot.ticks.is_multiple_of(64) {
        // (A big jump further away is a new place to head for.)
        if in_goal || to_next < bot.best_goal_dist - 2.0 || to_next > bot.best_goal_dist + 40.0 {
            bot.best_goal_dist = to_next;
            bot.blocked = 0;
        }
        if !in_goal && bot.detour == 0 && to_next > bot.last_goal_dist - 2.0 {
            bot.detour = 80;
            bot.detours += 1;
            bot.blocked += 1;
        }
        bot.last_goal_dist = to_next;
    }
    let detour = if bot.detour > 0 && !careful {
        bot.detour -= 1;
        let side = if bot.detours.is_multiple_of(2) { 1.0 } else { -1.0 };
        // Boxed in (detours aren't getting it any closer): back out the way it came, then off to
        // the side, to get round whatever it's in.
        let angle = if bot.blocked >= 3 { if bot.detour > 40 { 2.9 } else { 1.5 } } else { 1.3 };
        side * angle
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
        if detour == 0.0 && !careful {
            input.strafe = if (bot.ticks / 40 + bot.mate()).is_multiple_of(2) { 1 } else { -1 };
        }
        input.jump = (r.is_multiple_of(7) && bot.ticks % 90 < 10 && !careful) || nav_jump;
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
                // Charges on the way in, where enemy vehicles will come (set off by `should_detonate`).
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

/// How many seconds until a Wasp flying as it is hits something (blocks or ground) along its path
/// over the next second, if it will. Checked from its belly and its middle, since it skims at
/// railing height.
fn wasp_obstacle_in(v: &VehicleInfo, rubble: &Rubble) -> Option<f32> {
    const AHEAD_SECS: f32 = 1.0;
    let travel = v.vel * AHEAD_SECS;
    if travel.length() < 3.0 {
        return None;
    }
    [-0.6, 0.0]
        .into_iter()
        .filter_map(|dy| {
            let from = v.pos + Vec3::Y * dy;
            shared::weapon::level_hit(from, from + travel, rubble)
        })
        .fold(None, |best: Option<f32>, t| Some(best.map_or(t, |b| b.min(t))))
        .map(|t| t * AHEAD_SECS)
}

/// Where the segment `a -> b` first hits a block (not the ground: hover vehicles ride over hills),
/// as a fraction of the way along it.
fn block_hit(a: Vec3, b: Vec3, rubble: &Rubble) -> Option<f32> {
    shared::movement::solid_blocks(rubble).filter_map(|bl| bl.aabb().segment_hit(a, b)).fold(None, |best: Option<f32>, t| Some(best.map_or(t, |x| x.min(t))))
}

/// The heading for a vehicle to steer to get to `target`: straight there if the way ahead is clear
/// of blocks for `ahead` metres (checked down its middle and both sides, at `heights` above its
/// centre), otherwise the nearest heading either side that is (trying its `side` first).
fn steer_clear(v: &VehicleInfo, target: Vec3, ahead: f32, heights: &[f32], side: f32, rubble: &Rubble) -> f32 {
    let want = look_at(v.pos, target).yaw;
    let reach = (target - v.pos).with_y(0.0).length().min(ahead);
    let half = v.kind.half().x;
    let clear = |yaw: f32| {
        let dir = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        let right = Vec3::new(-dir.z, 0.0, dir.x);
        heights.iter().all(|h| {
            [-half, 0.0, half].iter().all(|o| {
                let from = v.pos + Vec3::Y * *h + right * *o;
                block_hit(from, from + dir * reach, rubble).is_none()
            })
        })
    };
    for k in [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0, -4.0] {
        let yaw = want + k * side * 0.35;
        if clear(yaw) {
            return yaw;
        }
    }
    want
}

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
    // A missile closing in: flares. (Not every pilot reacts in time: some lives, never.)
    if v.kind.is_aircraft() {
        let incoming = world.missiles.iter().any(|(at, t)| *t == v.entity && at.distance(v.pos) < 90.0);
        input.flares = incoming && !hash(bot.index * 31 + bot.lives).is_multiple_of(4);
    }
    // Bail out of a wreck, or out of a buggy at the objective (to capture on foot).
    let flat_to_goal = (goal.pos - v.pos).with_y(0.0);
    let point = points().iter().position(|p| p.pos == goal.pos);
    // There: in the zone, or on the open ground round it, as near as it can drive (driving on
    // into a walled compound, or up a steep bank, gets it wedged). A buggy drops its driver off
    // there; a tank parks there once it's run into something, and covers the point.
    let near_point = flat_to_goal.length() < goal.radius + 25.0
        && point.is_some_and(|i| shared::nav::vehicle_nav().at_point(i, v.pos));
    let arrived = flat_to_goal.length() < goal.radius + 2.0
        || (near_point && (v.kind == Vehicle::Buggy || (v.kind == Vehicle::Tank && bot.stalls > 0)));
    // Getting anywhere? Not 3 m nearer in 4 s (and not there, nor stopped to fight) is a stall.
    if bot.drive_goal != goal.pos || flat_to_goal.length() < bot.drive_best - 3.0 {
        // A new objective: a fresh start at getting there.
        if bot.drive_goal != goal.pos {
            bot.stalls = 0;
        }
        bot.drive_goal = goal.pos;
        bot.drive_best = flat_to_goal.length();
        bot.drive_since = 0;
    } else {
        bot.drive_since += 1;
    }
    let no_progress = !arrived && bot.drive_since > 256;
    if no_progress {
        bot.drive_since = 0;
        bot.drive_best = flat_to_goal.length();
    }
    // (A tank's worth sticking with: it takes more getting stuck to give up on one.)
    let give_up = if v.kind == Vehicle::Tank { 6 } else { 3 };
    let leave = v.hull < spec.max_health / 4 || (v.kind == Vehicle::Buggy && arrived) || bot.stalls >= give_up;
    let side = if bot.mate().is_multiple_of(2) { 1.0 } else { -1.0 };
    // Every eighth of a second: the way to the objective (the vehicle flow field, round
    // buildings and walls), and a heading that's clear of anything right in front.
    if bot.ticks.is_multiple_of(8) {
        let route = point
            .and_then(|i| shared::nav::vehicle_nav().towards(i, v.pos))
            .filter(|_| flat_to_goal.length() > goal.radius + 20.0)
            .unwrap_or(goal.pos);
        bot.steer_yaw = match v.kind {
            Vehicle::Buggy | Vehicle::Tank => steer_clear(v, route, 18.0, &[0.0], side, world.rubble),
            Vehicle::Bike => steer_clear(v, route, (v.vel.length() * 1.2).max(12.0), &[-0.6, 0.0], side, world.rubble),
            Vehicle::Gunship => look_at(v.pos, goal.pos).yaw,
        };
    }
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
    // Tanks: the machine gun for people on foot, the cannon for vehicles (and anyone far off).
    if spec.coax.is_some() {
        let infantry = enemy.as_ref().is_some_and(|e| e.vehicle.is_none() && e.dist < 60.0);
        input.slot = if infantry { 2 } else { 1 };
    }
    let gun = if input.slot == 2 { spec.coax } else { gun };
    if let (Some(enemy), Some(g)) = (&enemy, gun) {
        let w = wobble(bot, 0.04 * bot.skills().wobble);
        let wanted = look_at(pivot, lead(pivot, enemy.at, enemy.vel * bot.skills().lead, g.shot));
        let wanted = Look { yaw: wanted.yaw + w.yaw, pitch: wanted.pitch + w.pitch };
        bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
        // Bursts, and only when close enough to have a chance.
        // (And only once the gun itself has come round: a turret trails the view, and the Wasp's
        // gun points where its nose does.)
        let pointing = if g.fixed {
            shared::vehicle::within_cone(v.rot * Vec3::NEG_Z, look_direction(&wanted), g.gimbal)
        } else {
            look_direction(&shared::vehicle::turret_look(&v.gun))
        };
        input.fire = bot.seen > bot.reaction_ticks()
            && aim_error(bot.aim, wanted) < 0.05
            && pointing.angle_between(look_direction(&wanted)) < 0.07
            && enemy.dist < 80.0
            && !(bot.ticks / 40).is_multiple_of(3)
            // Let an overheating gun cool off a bit rather than lock up.
            && v.gun.heat < shared::vehicle::HEAT_MAX * 3 / 4;
    }

    match v.kind {
        Vehicle::Bike => {
            // Low and fast to the objective (boosting on the long straights), then hover there to
            // capture it from the saddle. The gun is fixed, so fighting means pointing the bike
            // at the enemy, keeping moving.
            let speed = v.vel.with_y(0.0).length();
            if enemy.is_some() {
                input.forward = 1;
                // A dodge now and then.
                input.strafe = if (bot.ticks / 50 + bot.mate()).is_multiple_of(5) { if bot.mate().is_multiple_of(2) { 1 } else { -1 } } else { 0 };
            } else {
                let ground = shared::terrain::height_at(v.pos);
                // Keep low: nose down a touch when above skimming height, up a touch below it.
                let pitch = if v.pos.y > ground + 4.0 { -0.12 } else { 0.04 };
                let wanted = Look { yaw: bot.steer_yaw, pitch };
                bot.aim = turn_towards(bot.aim, wanted, TURN_VEHICLE);
                let heading_error = wrap(wanted.yaw - yaw_of(v.rot)).abs();
                if arrived {
                    input.forward = if speed > 4.0 { -1 } else { 0 };
                } else {
                    input.forward = 1;
                    input.jump = flat_to_goal.length() > 70.0 && heading_error < 0.25;
                }
                // Stuck against something: give up on the bike.
                bot.stalled = if speed < 1.0 && !arrived { bot.stalled + 1 } else { 0 };
                if bot.stalled > 120 {
                    bot.stalled = 0;
                    bot.stalls += 3;
                }
            }
            if no_progress && enemy.is_none() {
                bot.stalls += 3;
            }
            // Something in the way (a wall, a bridge's railing, rising ground) within about a
            // second: pull up over it, no boosting, and brake hard if it's too close to clear.
            // (It skims at the height of railings and low walls, and flies too fast to turn.)
            if let Some(secs) = wasp_obstacle_in(v, world.rubble) {
                bot.aim.pitch = bot.aim.pitch.max(0.55);
                input.jump = false;
                if secs < 0.3 {
                    input.forward = -1;
                }
            }
            input.look = bot.aim;
        }
        // A gunner's on the way: give them a moment to climb in.
        Vehicle::Gunship | Vehicle::Buggy
            if v.gunner_wanted && world.gunner_claims.contains(&v.entity) && bot.drive_ticks < GUNNER_WAIT_TICKS && enemy.is_none() =>
        {
            input.look = bot.aim;
        }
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
                let angle = rel.z.atan2(rel.x) + if bot.mate().is_multiple_of(2) { 0.6 } else { -0.6 };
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
            let err = wrap(bot.steer_yaw - heading);
            let speed = v.vel.with_y(0.0).length();
            let hold = v.kind == Vehicle::Tank && (arrived || enemy.as_ref().is_some_and(|e| e.dist < 50.0));
            if bot.reversing > 0 {
                bot.reversing -= 1;
                input.forward = -1;
                input.strafe = if bot.mate().is_multiple_of(2) { 1 } else { -1 };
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
                if bot.stalled > 90 || (no_progress && !hold) {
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

/// In the gunship's front seat: send missiles at enemy vehicles (and, with plenty left, at people
/// on foot), one at a time, holding the trigger to steer each one in.
fn man_missiles(bot: &mut Bot, me: Entity, team: Team, v: &VehicleInfo, settings: &BotSettings, world: &Situation) -> PlayerInput {
    let mut input = PlayerInput::default();
    bot.ride = None;
    bot.gunner_ride = false;
    let low = v.pos.y - shared::terrain::height_at(v.pos) < GUNSHIP_BOARD_HEIGHT;
    // Nobody flying it (and it's on the ground): get out.
    if !v.driver && low {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }
    let eye = shared::vehicle::weapons_eye(v.pos, v.rot);
    let clear = |at: Vec3| level_hit(eye, at, world.rubble).is_none();
    // A crewed ground vehicle first: that's what the missiles are for.
    let vehicle = world
        .vehicles
        .iter()
        .filter(|t| !t.kind.is_aircraft() && t.crew.is_some_and(|c| c != team))
        .filter(|t| t.pos.distance(eye) < MISSILE_RANGE && clear(t.pos + Vec3::Y * 0.5))
        .min_by(|a, b| a.pos.distance(eye).total_cmp(&b.pos.distance(eye)))
        .map(|t| (t.pos, t.pos.distance(eye)));
    let target = if !settings.shoot {
        None
    } else if vehicle.is_some() {
        bot.seen += 1;
        vehicle
    } else {
        let enemy = spot_enemy(bot, me, team, eye, MISSILE_RANGE_INFANTRY, world).filter(|e| e.vehicle.is_none() && v.missiles > 2);
        track(bot, enemy.as_ref());
        // (At their feet: it's the blast that gets them.)
        enemy.map(|e| (e.at - Vec3::Y * 0.8, e.dist))
    };
    if let Some((at, dist)) = target {
        let wanted = look_at(eye, at);
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * bot.skills().turn);
        let on_target = aim_error(bot.aim, wanted) < 0.08;
        if bot.missile_hold == 0 && bot.gadget_wait == 0 && on_target && v.missiles > 0 && bot.seen > bot.reaction_ticks() && !low {
            // Long enough for it to get there, and a little more.
            let speed = ShotKind::WingMissile.spec().speed;
            bot.missile_hold = ((dist / speed * 64.0) as u32 + 24).min(6 * 64);
        }
    } else if bot.missile_hold == 0 {
        // Nothing to shoot: look where we're going.
        let ahead = Look { yaw: yaw_of(v.rot), pitch: -0.2 };
        bot.aim = turn_towards(bot.aim, ahead, TURN_VEHICLE);
        bot.seen = 0;
    }
    if bot.missile_hold > 0 {
        bot.missile_hold -= 1;
        input.fire = bot.missile_hold > 0;
        if bot.missile_hold == 0 {
            // A breath before the next one.
            bot.gadget_wait = 96;
        }
    }
    input.look = bot.aim;
    input
}

/// At a mounted gun (the buggy's): fire it at enemies in view, in bursts. Once the driver's got
/// out (at the objective), it stays on the gun while there's anyone to shoot at, then follows.
fn man_gun(bot: &mut Bot, me: Entity, team: Team, v: &VehicleInfo, settings: &BotSettings, world: &Situation) -> PlayerInput {
    let mut input = PlayerInput::default();
    bot.ride = None;
    bot.gunner_ride = false;
    let Some(gun) = v.kind.spec().mount else {
        return input;
    };
    let pivot = v.pos + v.rot * gun.pivot;
    let enemy = if settings.shoot { spot_enemy(bot, me, team, pivot, 70.0, world) } else { None };
    track(bot, enemy.as_ref());
    bot.gun_idle = if v.driver || enemy.is_some() { 0 } else { bot.gun_idle + 1 };
    if bot.gun_idle > 64 * 4 {
        if bot.interact_wait == 0 {
            input.interact = true;
            bot.interact_wait = 64;
        }
        return input;
    }
    match &enemy {
        Some(enemy) => {
            let w = wobble(bot, 0.04 * bot.skills().wobble);
            let wanted = look_at(pivot, lead(pivot, enemy.at, enemy.vel * bot.skills().lead, gun.shot));
            let wanted = Look { yaw: wanted.yaw + w.yaw, pitch: wanted.pitch + w.pitch };
            bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * bot.skills().turn);
            input.fire = bot.seen > bot.reaction_ticks() && aim_error(bot.aim, wanted) < 0.06 && !(bot.ticks / 40).is_multiple_of(3);
        }
        None => {
            // Nothing to shoot: watch the way we're going.
            bot.aim = turn_towards(bot.aim, Look { yaw: yaw_of(v.rot), pitch: 0.0 }, TURN_VEHICLE);
        }
    }
    input.look = bot.aim;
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
        let wanted = look_at(eye, lead(eye, enemy.at, enemy.vel * bot.skills().lead, weapon.kind.spec().shot));
        bot.aim = turn_towards(bot.aim, wanted, TURN_FIGHT * bot.skills().turn);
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
    fn routes_change_a_fixed_time_after_a_bridge_deck_goes() {
        let decks: Vec<usize> = shared::movement::level_blocks()
            .iter()
            .enumerate()
            .filter(|(_, b)| b.palette == shared::level::PALETTE_FLOOR && shared::terrain::water_level(b.center.x, b.center.z).is_some())
            .map(|(i, _)| i)
            .collect();
        let (first, second) = decks.split_at(decks.len() / 2);
        let nav = shared::nav::nav();
        // Whether the fields still lead over any of these decks.
        let uses = |f: &shared::nav::FieldSet, decks: &[usize]| {
            nav.nodes.iter().zip(&f.direct[2].dist).any(|(n, d)| decks.contains(&(n.block as usize)) && d.is_finite())
        };
        let mut cache = FieldsCache::default();
        let mut rubble = NO_RUBBLE.clone();
        assert!(uses(cache.get(&rubble), first) && uses(cache.get(&rubble), second));
        first.iter().for_each(|i| rubble.destroy(*i));
        for _ in 0..REROUTE_TICKS {
            assert!(uses(cache.get(&rubble), first), "too soon");
        }
        // The rest go just before the first lot's routes are ready: another go, after this one.
        second.iter().for_each(|i| rubble.destroy(*i));
        let f = cache.get(&rubble);
        assert!(!uses(f, first) && uses(f, second));
        for _ in 0..REROUTE_TICKS {
            cache.get(&rubble);
        }
        assert!(!uses(cache.get(&rubble), second));
        // A new round: straight back to the intact level's.
        assert!(uses(cache.get(&NO_RUBBLE), first));
    }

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
    fn wasp_bots_see_walls_coming() {
        // A tall block, approached head-on at riding height.
        let block = shared::movement::level_blocks().iter().find(|b| b.half_size.y > 1.2 && b.half_size.x > 1.0).unwrap();
        let ground = shared::terrain::height_at(block.center);
        let at = Vec3::new(block.center.x - block.half_size.x - 20.0, ground + 1.5, block.center.z);
        let wasp = |vel: Vec3| VehicleInfo {
            entity: Entity::PLACEHOLDER,
            kind: Vehicle::Bike,
            pos: at,
            rot: Quat::IDENTITY,
            vel,
            hull: 1,
            gun: VehicleWeapon::default(),
            driver: true,
            crew: None,
            gunner_wanted: false,
            missiles: 0,
        };
        // 40 m/s at it: it (or something just in front of it) is at most half a second away.
        let secs = wasp_obstacle_in(&wasp(Vec3::X * 40.0), &NO_RUBBLE).expect("should see the block");
        assert!(secs <= 0.55, "{secs}");
        // Flying away from it, or hovering: nothing.
        assert!(wasp_obstacle_in(&wasp(Vec3::NEG_X * 0.5), &NO_RUBBLE).is_none());
    }

    #[test]
    fn each_team_gets_every_class() {
        // Teams alternate by index: evens on one side, odds on the other.
        for first in [0, 1] {
            let team: Vec<Class> = (first..first + 8).step_by(2).map(class_for).collect();
            for class in Class::ALL {
                assert!(team.contains(&class), "{class:?} missing from {team:?}");
            }
        }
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
        // A shell at 130 m/s takes 0.69 s: 3.46 m ahead, and ~4.5 m up for its drop.
        let t = 90.0 / ShotKind::Shell.spec().speed;
        assert!((aim.x - 5.0 * t).abs() < 0.01 && (aim.y - 4.5).abs() < 0.02, "{aim}");
    }
}

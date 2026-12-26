//! Training bots, for testing on your own: `cargo run -p server -- --bots 4`.
//! `--bots-shoot` makes them shoot back; `--bots-move strafe` gives a shooting range (they stand
//! still and strafe steadily side to side, reversing every 3 seconds).
//!
//! Bots are ordinary players whose `ActionState<PlayerInput>` is written by this module instead of
//! arriving over the network, so they go through exactly the same movement, weapon, vehicle and
//! damage code as everyone else.
//!
//! The brain, each tick:
//! - **Squads** (`squad`): threes with a shared role (rotating every 45 s) and objective: assault
//!   the nearest point we don't hold, flank to the second-nearest, or defend a point under attack
//!   (else the frontline). One or two follow each person instead, and do what they ping.
//! - **Fighting** like a person: only enemies in front of it (or close enough to hear), a moment to
//!   react before firing, aim that turns at a limited rate, leading each gun's own projectile, and
//!   strafing / closing distance while shooting.
//! - **Out of sight** (`aware`): it remembers where it last saw someone, watches the spot, throws a
//!   grenade or goes to look, then gives up; turns to whoever hits it; glances towards gunfire;
//!   and falls back out of sight when badly hurt, outnumbered or out of bullets. Only a couple at
//!   a time shoot straight at one human.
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

mod aim;
mod aware;
mod foot;
mod goals;
mod route;
mod squad;
mod vehicles;
mod world;

pub use aware::{Hit, Hits, MAX_ON_HUMAN};
pub use foot::sight_range;
pub use squad::MAX_ESCORTS;

use aim::*;
use aware::*;
use foot::{Soldier, on_foot, should_detonate};
use goals::*;
use route::*;
use squad::*;
use vehicles::*;
use world::*;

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
            .init_resource::<Hits>()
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

/// Orders from human players' pings: the bots following them do as they say, and "attack B" or
/// "defend C" goes for squads nearby too, for a while. (Bots don't order each other about: theirs
/// are only callouts.)
#[derive(Resource, Default)]
pub struct Orders(pub Vec<Order>);

pub struct Order {
    pub by: Entity,
    pub team: Team,
    pub ask: Ask,
    pub at: Vec3,
    /// Bot ticks left.
    pub ttl: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// Take or hold this point (index into `points()`).
    Attack(usize),
    Defend(usize),
    /// Go there (only those following them).
    Go,
    /// Look out for this enemy, there (likewise).
    Enemy(PeerId),
}

impl Order {
    /// Something to go and do, not just to know about.
    fn is_task(&self) -> bool {
        !matches!(self.ask, Ask::Enemy(_))
    }
}

impl Orders {
    /// What a person's ping asks of the bots. (A new task replaces their last.)
    pub fn ping(&mut self, by: Entity, team: Team, kind: PingKind, at: Vec3, target: Option<PeerId>) {
        let (ask, ttl) = match (kind, target) {
            (PingKind::Attack(i), _) => (Ask::Attack(i as usize), ORDER_TICKS),
            (PingKind::Defend(i), _) => (Ask::Defend(i as usize), ORDER_TICKS),
            (PingKind::Here, _) => (Ask::Go, ORDER_TICKS / 2),
            (PingKind::Enemy, Some(t)) => (Ask::Enemy(t), 2),
            _ => return,
        };
        let order = Order { by, team, ask, at, ttl };
        self.0.retain(|o| o.by != by || o.is_task() != order.is_task());
        self.0.push(order);
    }
}

/// How long a pinged order holds, and how near a squad must be to take it up.
const ORDER_TICKS: u32 = 64 * 30;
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

/// Roles handed out across a team's squads and over time: half assault, a quarter each flank and defend.
const ROLES: [Role; 4] = [Role::Assault, Role::Flank, Role::Assault, Role::Defend];

/// How often roles rotate (all together, so each team keeps the same mix). Not per life:
/// defenders rarely die, so tying roles to deaths ends with everyone defending.
const ROLE_TICKS: u32 = 64 * 45;

/// A squad's role in a given period (the same for both teams' first squad, and so on).
fn role_for(squad: u32, period: u32) -> Role {
    ROLES[(squad + period) as usize % ROLES.len()]
}

/// Right-handed (1) or left-handed (-1): multiplies every sidestep, weave and way round something.
/// On a map that's one half in a mirror, the teams' bots have to be mirror images too: when all of
/// them went right first, one team on Atoll sidestepped out of its base and the other into it, and
/// Ember was 10 m ahead after 20 s and won two thirds of the matches.
fn hand_for(team: Team) -> i8 {
    if team == Team::Ember && shared::map::map().terrain.symmetry == shared::map::Symmetry::MirrorX { -1 } else { 1 }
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
    /// Which way it goes first when it could go either: see `hand_for`.
    hand: i8,
    ticks: u32,
    lives: u32,
    was_alive: bool,
    pub role: Role,
    /// The control point it's heading for (index into `points()`).
    pub goal: usize,
    /// The person it's following (kept when it dies: it comes back to them).
    pub following: Option<Entity>,
    /// Where it's actually looking: turned towards where it wants to look at a limited rate.
    aim: Look,
    /// A vehicle it's walking to, to drive.
    pub ride: Option<Entity>,
    /// ...or (a gunship) to take the gunner's seat of.
    gunner_ride: bool,
    /// Off to resupply (ammo, or the tank's shells): keeps at it until full.
    pub resupplying: bool,
    /// When it may next spot an enemy for its team (bot ticks).
    next_spot: u32,
    /// Ticks until it may press interact / its gadget again.
    interact_wait: u32,
    gadget_wait: u32,
    /// How good it is (1..=5, see `Skill`).
    skill: u8,
    combat: Combat,
    aware: Awareness,
    walk: Walk,
    route: Route,
    cover: Cover,
    squad: Mate,
    driving: Driving,
    gunner: Gunner,
}

/// Who it's fighting.
#[derive(Default)]
struct Combat {
    target: Option<Entity>,
    /// Ticks the current target has been in view; it fires once this passes its reaction time.
    seen: u32,
    /// Holding the trigger to steer a rocket in.
    steering_rocket: bool,
    /// Has a full lock on an aircraft (with the launcher), so firing sends a homing missile.
    locked: bool,
    /// Health last tick (to flinch when hit), and ticks of flinching left.
    last_hp: u16,
    flinch: u32,
    /// The human it's one of the few allowed to shoot straight at, or it's after one and isn't
    /// (see `share_out_humans`).
    straight: Option<Entity>,
    wide: bool,
}

/// Getting about on foot, and noticing when that isn't working.
struct Walk {
    wander_yaw: f32,
    /// For noticing it's stuck against something.
    last_pos: Vec3,
    /// Ticks of "get unstuck" (sidestep and jump) left.
    recover: u32,
    /// How far it had left to go (along its route, and to where) at the last progress check, and ticks of detouring left (heading
    /// off at an angle to get round whatever's in the way).
    last_dist: f32,
    towards: Vec3,
    detour: u32,
    detours: u32,
    /// The least it's had left to go, and how many detours since (boxed in: in a
    /// building with the way out behind it, say).
    best_dist: f32,
    blocked: u32,
}

impl Walk {
    fn new(at: Vec3, yaw: f32) -> Self {
        Self { wander_yaw: yaw, last_pos: at, recover: 0, last_dist: f32::MAX, towards: Vec3::INFINITY, detour: 0, detours: 0, best_dist: f32::MAX, blocked: 0 }
    }
}

/// On foot, going somewhere that isn't a control point (a post, a crate): the path there.
#[derive(Default)]
struct Route {
    /// Places, and whether each needs a jump.
    path: Vec<(Vec3, bool)>,
    to: Option<Vec3>,
    /// Ticks since it was worked out.
    age: u32,
    /// There was no way there.
    failed: bool,
}

/// In a fight: the cover it's moving to fight from, ticks it's been there, and ticks before it
/// looks for cover again (it doesn't sit tight forever: it moves up or out after a few seconds, so
/// fights keep moving).
#[derive(Default)]
struct Cover {
    spot: Option<Vec3>,
    held: u32,
    wait: u32,
}

/// At the wheel (or stick).
struct Driving {
    /// Ticks it has been driving this life (a pilot waits a moment for its gunner).
    ticks: u32,
    /// The heading it's steering for (towards the objective, or round what's in the way), worked
    /// out every few ticks.
    steer_yaw: f32,
    /// Ticks without getting anywhere, ticks of reversing left, and how often it's stalled.
    stalled: u32,
    reversing: u32,
    stalls: u32,
    /// The nearest it's got to the objective, and ticks since it last got 3 m nearer (wedged in a
    /// corner, a hover bike bobbing about never reads as stopped).
    best: f32,
    since: u32,
    goal: Vec3,
}

impl Driving {
    fn new(yaw: f32) -> Self {
        Self { ticks: 0, steer_yaw: yaw, stalled: 0, reversing: 0, stalls: 0, best: f32::INFINITY, since: 0, goal: Vec3::ZERO }
    }
}

/// At a vehicle's gun or missiles.
#[derive(Default)]
struct Gunner {
    /// Ticks left of holding the trigger to steer a missile in.
    missile_hold: u32,
    /// At a parked buggy's gun with nobody driving: ticks since it last had someone to shoot at.
    idle: u32,
}

impl Bot {
    /// Has an enemy in its sights.
    pub fn fighting(&self) -> bool {
        self.combat.target.is_some()
    }

    /// `seed` offsets the bot's clock (the same for every bot in a match, so teammates still share
    /// a role period): its timing-based choices, aim wobble and bursts then all differ.
    fn new(index: u32, spawn: Vec3, seed: u32) -> Self {
        let yaw = yaw_towards_center(spawn);
        Self {
            engaged: false,
            index,
            hand: 1,
            ticks: if seed == 0 { 0 } else { hash(seed) % (ROLE_TICKS * ROLES.len() as u32) },
            lives: 0,
            // So the first tick counts as the start of a life (picking a role and maybe a vehicle).
            was_alive: false,
            role: Role::Assault,
            goal: 0,
            following: None,
            aim: Look { yaw, pitch: 0.0 },
            ride: None,
            gunner_ride: false,
            resupplying: false,
            next_spot: 0,
            interact_wait: 0,
            gadget_wait: 0,
            skill: 3,
            combat: Combat { last_hp: 100, ..default() },
            aware: Awareness::default(),
            walk: Walk::new(spawn, yaw),
            route: Route::default(),
            cover: Cover::default(),
            squad: Mate::default(),
            driving: Driving::new(yaw),
            gunner: Gunner::default(),
        }
    }

    /// Just (re)spawned at `at`: nothing it was in the middle of last life carries over.
    fn new_life(&mut self, at: Vec3, hp: u16, locked: bool) {
        let yaw = yaw_towards_center(at);
        self.lives += 1;
        self.aim = Look { yaw, pitch: 0.0 };
        self.ride = None;
        self.gunner_ride = false;
        self.resupplying = false;
        self.combat = Combat { last_hp: hp, locked, ..default() };
        self.aware = Awareness::default();
        self.walk = Walk::new(at, yaw);
        self.route = Route::default();
        self.cover = Cover::default();
        self.squad = self.squad.next_life();
        self.driving = Driving::new(yaw);
        self.gunner = Gunner::default();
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

    /// Which of its team's squads it's in.
    fn squad(&self) -> u32 {
        self.squad.number
    }
}

/// How long a bot takes to start shooting at someone it's just seen (~0.3-0.45 s).
const REACTION_TICKS: u32 = 20;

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
    players: Query<(Entity, &Position, &Velocity, &Health, &Team, Option<&Seated>, &PlayerId, &Look, &Weapon)>,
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
    projectiles: Query<Ref<crate::combat::Projectile>>,
    mut hits: ResMut<Hits>,
    mut fields_cache: Local<FieldsCache>,
    mut orders: ResMut<Orders>,
    mut leads: Local<Vec<Lead>>,
    mut plans: Local<Vec<Plan>>,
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
        players.iter().filter_map(|(_, _, _, _, t, s, ..)| s.map(|s| (s.vehicle, s.seat, *t))).collect();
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
            free_seats: [Seat::Gunner, Seat::Weapons]
                .into_iter()
                .filter(|s| kind.has_seat(*s) && !seats.iter().any(|t| t.0 == entity && t.1 == *s))
                .count(),
        })
        .collect();
    let player_list: Vec<PlayerInfo> = players
        .iter()
        .map(|(entity, pos, vel, health, team, seated, id, look, weapon)| {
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
                human: !matches!(id.0, PeerId::Local(_)),
                look: *look,
                short: weapon.magazines_left() < 2.5 && !weapon.is_full(),
            }
        })
        .collect();
    let hits = std::mem::take(&mut hits.0);
    // Shots fired since last tick, heard from where their shooters are.
    let mut noises: Vec<(Team, Vec3)> = Vec::new();
    for p in projectiles.iter().filter(|p| p.is_added()) {
        if let Some(s) = player_list.iter().find(|s| s.entity == p.shooter)
            && !noises.contains(&(s.team, s.body))
        {
            noises.push((s.team, s.body));
        }
    }
    let mut owner = [None; POINT_COUNT];
    let mut attacked = [false; POINT_COUNT];
    for (cp, state) in &cps {
        owner[cp.0 as usize] = state.owner;
        attacked[cp.0 as usize] = state.attacked;
    }
    // Who's following whom, and what each squad's up to.
    watch_leads(&mut leads, &player_list);
    let seat_of = |s: Option<&Seated>| s.map(|s| s.vehicle);
    assign_escorts(bots.iter_mut().map(|q| (q.1, *q.6, *q.7, q.2.0, q.3.is_alive(), seat_of(q.9))), &leads, &orders.0, &owner, &attacked);
    join_squads(bots.iter_mut().map(|q| (q.1, *q.6)));
    let members: Vec<Member> = bots.iter().map(|q| Member::new(q.0, q.1, *q.6, q.2.0, q.3.is_alive(), q.9.is_none())).collect();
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
        hits: &hits,
        noises: &noises,
        leads: &leads,
        members: &members,
        orders: &orders.0,
    };
    // (Bots' clocks all run together.)
    let period = bots.iter().next().map_or(0, |q| (q.1.ticks + 1) / ROLE_TICKS);
    make_plans(&mut plans, period, &orders.0, &world);
    share_out_humans(bots.iter_mut().map(|q| q.1), &player_list);

    // Vehicles already spoken for by a bot walking to them.
    let mut claimed: Vec<Entity> = bots.iter().filter(|q| !q.1.gunner_ride).filter_map(|q| q.1.ride).collect();

    for (me, mut bot, pos, health, weapon, loadout, team, class, gadget, seated, mut action, lock) in &mut bots {
        bot.ticks += 1;
        bot.hand = hand_for(*team);
        bot.skill = if settings.skill == 0 { 3 } else { settings.skill };
        // Hit: a flinch, spoiling its aim for a moment.
        if health.hp < bot.combat.last_hp && health.is_alive() {
            bot.combat.flinch = 12;
        }
        bot.combat.last_hp = health.hp;
        bot.combat.flinch = bot.combat.flinch.saturating_sub(1);
        bot.combat.locked = lock.locked();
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
            bot.new_life(pos.0, health.hp, lock.locked());
        }
        // Where it's going: with the person it follows, else with its squad.
        let plan = plans.iter().find(|p| (p.team, p.squad) == (*team, bot.squad()));
        let escort = escort_goal(&mut bot, pos.0, *team, *class, &world);
        let goal = match (escort, plan) {
            (Some((goal, role)), _) => {
                bot.role = role;
                goal
            }
            (None, Some(p)) => {
                bot.role = p.role;
                Goal::Point(p.goal)
            }
            // (Everyone else in its squad is following someone, and whoever it followed is dead.)
            (None, None) => {
                bot.role = Role::Assault;
                Goal::Point(if still_wanted(bot.role, *team, bot.goal, &world) { bot.goal } else { objective(bot.role, *team, pos.0, bot.squad(), &world) })
            }
        };
        bot.goal = goal.point().unwrap_or(bot.goal);
        if bot.following.is_some() {
            if alive && seated.is_none() && bot.ride.is_none() && (bot.ticks + bot.mate()).is_multiple_of(16) {
                bot.ride = ride_with(&bot, pos.0, &world);
                bot.gunner_ride = bot.ride.is_some();
            }
        } else if alive && !bot.was_alive {
            if bot.role != Role::Defend && (bot.mate() + bot.lives).is_multiple_of(3) {
                bot.ride = pick_vehicle(pos.0, *team, &world, &claimed);
                claimed.extend(bot.ride);
            } else if bot.role != Role::Defend && (bot.mate() + bot.lives) % 3 == 1 {
                // ...or a gunship or buggy about to leave that wants a gunner.
                bot.ride = pick_gunner_seat(pos.0, *team, &world, &claimed, 40.0, &[Vehicle::Gunship, Vehicle::Buggy]);
                bot.gunner_ride = bot.ride.is_some();
            }
        } else if alive
            && seated.is_none()
            && bot.ride.is_none()
            && bot.role != Role::Defend
            && bot.combat.target.is_none()
            && (bot.ticks + bot.index).is_multiple_of(32)
        {
            // A buggy going spare a gunner close by: hop on.
            bot.ride = pick_gunner_seat(pos.0, *team, &world, &claimed, 20.0, &[Vehicle::Buggy]);
            bot.gunner_ride = bot.ride.is_some();
        }
        bot.was_alive = alive;

        // A new objective: now and then, say so (a ping the team sees: "attack B").
        // (Not when it's just spawned, or fighting: spotting enemies matters more, and pings are
        // rate-limited.)
        if let Some(p) = plan.filter(|p| p.news && !p.ordered && p.leader == Some(me))
            && bot.combat.target.is_none()
            && hash(bot.index * 13 + bot.lives + p.goal as u32).is_multiple_of(4)
        {
            let goal_index = p.goal;
            let defend = world.owner[goal_index] == Some(*team);
            let kind = if defend { PingKind::Defend(goal_index as u8) } else { PingKind::Attack(goal_index as u8) };
            pings.0.push(crate::pings::QueuedPing { from: me, kind, at: points()[goal_index].pos, target: None });
        }
        let target_before = bot.combat.target;
        let mut input = match seated {
            Some(s) => match world.vehicles.iter().find(|v| v.entity == s.vehicle) {
                Some(v) if s.seat == Seat::Driver => {
                    bot.driving.ticks += 1;
                    // Out of shells: back to a pad first.
                    let pad = rearm_errand(&mut bot, *team, v, &world).map(Goal::Errand);
                    drive(&mut bot, me, *team, v, pad.unwrap_or(goal), &settings, &world)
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
                let errand = supply_errand(&mut bot, pos.0, health, weapon, *team, *class, &world).map(Goal::Errand);
                let who = Soldier {
                    me,
                    pos: pos.0,
                    eye: pos.0 + Vec3::Y * EYE_HEIGHT,
                    health,
                    weapon,
                    loadout,
                    team: *team,
                    class: *class,
                    gadget,
                    settings: &settings,
                    world: &world,
                };
                on_foot(&mut bot, &who, errand.unwrap_or(goal))
            }
        };

        // Spot a new enemy for the team (now and then, like a person would).
        if bot.combat.target != target_before
            && bot.ticks >= bot.next_spot
            && let Some(enemy) = bot.combat.target.and_then(|t| world.players.iter().find(|p| p.entity == t))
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
        // Respawn near the objective (or whoever it follows): the nearest point we can spawn at (of two as near, the one
        // nearer home: see `home_bias`).
        let headed = bot.squad.lead.map_or(goal.pos(), |(at, _)| at);
        let near_goal = |i: usize| points()[i].pos.distance(headed) + home_bias(i, *team);
        input.spawn_at = (0..POINT_COUNT)
            .filter(|&i| world.owner[i] == Some(*team) && (!world.attacked[i] || points()[i].home.is_some()))
            .min_by(|&a, &b| near_goal(a).total_cmp(&near_goal(b)))
            .map_or(0, |i| i as u8 + 1);
        action.0 = input;
    }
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
    fn errands_on_a_flag_are_still_errands() {
        // (Maps put crates and health packs right on their flags.)
        let i = (0..POINT_COUNT).find(|&i| points()[i].home.is_none()).unwrap();
        let at = points()[i].pos;
        let (point, errand) = (Goal::Point(i), Goal::Errand(at));
        assert_eq!((point.pos(), point.point()), (at, Some(i)));
        assert_eq!((errand.pos(), errand.point()), (at, None));
        // Close enough for the point, not for the crate.
        let near = at + Vec3::X * 2.0;
        assert!(point.reached(near) && !errand.reached(near) && errand.reached(at));
    }

    #[test]
    fn a_new_life_starts_afresh() {
        let mut bot = Bot::new(0, Vec3::ZERO, 0);
        bot.cover.spot = Some(Vec3::ONE);
        bot.route.path.push((Vec3::ONE, false));
        (bot.walk.blocked, bot.driving.reversing, bot.driving.stalls) = (5, 40, 2);
        bot.combat.target = Some(Entity::PLACEHOLDER);
        bot.aware.attacker = Some((Entity::PLACEHOLDER, 9));
        bot.new_life(Vec3::X * 50.0, 100, false);
        assert!(bot.cover.spot.is_none() && bot.route.path.is_empty() && !bot.fighting() && bot.aware.attacker.is_none());
        assert_eq!((bot.walk.blocked, bot.driving.reversing, bot.driving.stalls, bot.lives), (0, 0, 0, 1));
        assert_eq!(bot.walk.last_pos, Vec3::X * 50.0);
    }

    #[test]
    fn each_team_gets_a_spread_of_roles() {
        // Eight a side is three squads: never all doing the same, and never nobody attacking.
        for period in 0..4 {
            let team: Vec<Role> = (0..3).map(|s| role_for(s, period)).collect();
            assert!(team.contains(&Role::Assault) && (team.contains(&Role::Flank) || team.contains(&Role::Defend)), "{team:?}");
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
            free_seats: 0,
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

//! Server-side combat: player simulation, projectiles, lag-compensated hits, damage, kills and
//! respawns.
//!
//! ## Lag compensation
//! A client sees other players `delay` ticks in the past (interpolation), but its own player and
//! shots run on the present (predicted) timeline. Each input message carries that delay. When a
//! projectile is tested against a target on server tick `T`, we test against where the target was
//! at `T - delay`, which is where the shooter saw it. So a shot that looks like a hit on the
//! shooter's screen is a hit on the server.

use avian3d::prelude as av;
use avian3d::prelude::WriteRigidBodyForces;
use crate::events::{EventLog, GameEvent, peer_name, v3};
use bevy::prelude::*;
use lightyear::interpolation::prelude::InterpolationDelay;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::server::*;
use lightyear::prelude::*;
use shared::conquest::{ControlPoint, MatchState, PointState, Team};
use shared::level::{NO_RUBBLE, Rubble, yaw_towards_center};
use shared::movement::step_player;
use shared::protocol::*;
use shared::vehicle::{MissileRack, Seat, Seated, Vehicle, VehicleHealth, vehicle_hit, vehicle_obstacles};
use shared::classes::{Class, Gadget};
use shared::lockon::{LOCK_GRACE, LOCK_RANGE, LOCK_TICKS, LockOn, MISSILE_SEEKER_CONE, MISSILE_TURN_RATE, MissileMarker, lock_cone, lockable};
use shared::weapon::{self, RESPAWN_TICKS, ShotKind};
use std::collections::VecDeque;

pub struct CombatPlugin;

/// All of the per-tick combat simulation, in order.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CombatSystems;

/// Damage is queued by projectiles, roadkills and explosions, then applied in one place.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResolveDamage;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DamageQueue>().init_resource::<Explosions>().init_resource::<BlockHealth>().add_systems(
            FixedUpdate,
            (
                (update_locks, simulate_players, fire_missiles, drown, record_history, guide_rockets, step_projectiles)
                    .chain()
                    .in_set(CombatSystems),
                (resolve_explosions, resolve_damage).chain().in_set(ResolveDamage),
                respawn_players,
                wear_off_spawn_shields,
            )
                .chain(),
        );
    }
}

/// Out of your depth, your breath runs down; at zero you drown. It refills once you're out.
fn drown(
    mut players: Query<(Entity, &Position, &Health, &mut Breath, Option<&Seated>)>,
    mut damage: ResMut<DamageQueue>,
) {
    for (player, pos, health, mut breath, seated) in &mut players {
        if !health.is_alive() {
            breath.set_if_neq(Breath::default());
            continue;
        }
        if seated.is_none() && shared::terrain::is_swimming(pos.0) {
            breath.0 = breath.0.saturating_sub(1);
            if breath.0 == 0 {
                damage.0.push(Damage {
                    attacker: player,
                    target: DamageTarget::Player(player),
                    amount: u16::MAX,
                    cause: KillCause::Drowned,
                    from: pos.0,
                    shot: None,
                });
            }
        } else if breath.0 < BREATH_TICKS {
            breath.0 = (breath.0 + 4).min(BREATH_TICKS);
        }
    }
}

/// Just respawned: no damage from others for a moment, so you can't be killed the instant you
/// appear. Ends early when you fire a shot (just holding the trigger with nothing to fire doesn't
/// count).
#[derive(Component, Debug)]
pub struct SpawnShield(pub u16);

/// Two seconds.
pub const SPAWN_SHIELD_TICKS: u16 = 128;

fn wear_off_spawn_shields(mut players: Query<(Entity, &mut SpawnShield)>, mut commands: Commands) {
    for (player, mut shield) in &mut players {
        shield.0 = shield.0.saturating_sub(1);
        if shield.0 == 0 {
            commands.entity(player).remove::<SpawnShield>();
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DamageTarget {
    Player(Entity),
    Vehicle(Entity),
}

#[derive(Clone, Copy, Debug)]
pub struct Damage {
    /// The player who caused it (gets the kill credit and the hit marker).
    pub attacker: Entity,
    pub target: DamageTarget,
    pub amount: u16,
    pub cause: KillCause,
    /// Where it came from, for the victim's damage-direction indicator.
    pub from: Vec3,
    /// The shot that did it (a direct hit or its blast), if it was one: which weapon, for the
    /// event log.
    pub shot: Option<ShotKind>,
}

#[derive(Resource, Default)]
pub struct DamageQueue(pub Vec<Damage>);

/// How far back lag compensation can rewind: half a second. That has to cover how far in the
/// past a client draws other players (the interpolation delay) plus its round trip to the server
/// and back, so it's enough for a ping of 300 ms or so. Clients with a worse connection than that
/// have to lead their targets a little; this stops a very laggy client from hitting people who
/// have long since reached cover.
const HISTORY_TICKS: usize = 32;

/// Recent positions of a player, newest last, for lag compensation.
#[derive(Component, Default)]
pub struct PositionHistory(VecDeque<(Tick, Vec3)>);

impl PositionHistory {
    /// Where the player was at `now - delay`, interpolated between ticks the same way the client
    /// renders it.
    fn rewind(&self, delay: &InterpolationDelay, now: Tick, current: Vec3) -> Vec3 {
        let (tick, frac) = delay.tick_and_overstep(now);
        let at = |t: Tick| self.0.iter().rev().find(|(ht, _)| *ht == t).map(|(_, p)| *p);
        match (at(tick), at(tick + 1)) {
            (Some(a), Some(b)) => a.lerp(b, frac),
            (Some(p), None) | (None, Some(p)) => p,
            // Further back than we keep: use the oldest position we have.
            (None, None) => self.0.front().map_or(current, |(_, p)| *p),
        }
    }
}

/// Recent poses of a vehicle, newest last, for lag compensation (like [`PositionHistory`]).
#[derive(Component, Default)]
pub struct PoseHistory(VecDeque<(Tick, Vec3, Quat)>);

impl PoseHistory {
    fn rewind(&self, delay: &InterpolationDelay, now: Tick, current: (Vec3, Quat)) -> (Vec3, Quat) {
        let (tick, frac) = delay.tick_and_overstep(now);
        let at = |t: Tick| self.0.iter().rev().find(|(ht, ..)| *ht == t).map(|(_, p, r)| (*p, *r));
        match (at(tick), at(tick + 1)) {
            (Some(a), Some(b)) => (a.0.lerp(b.0, frac), a.1.slerp(b.1, frac)),
            (Some(p), None) | (None, Some(p)) => p,
            (None, None) => self.0.front().map_or(current, |(_, p, r)| (*p, *r)),
        }
    }
}

/// A projectile in flight. Only the server has these; clients draw their own cosmetic copies.
#[derive(Component)]
pub struct Projectile {
    pub shooter: Entity,
    /// The vehicle the shooter was riding, which the shot shouldn't hit.
    pub shooter_vehicle: Option<Entity>,
    /// Shots pass through the shooter's teammates.
    pub team: Team,
    pub kind: ShotKind,
    pub pos: Vec3,
    pub vel: Vec3,
    pub ticks_left: u16,
    /// The shooter's interpolation delay when they fired.
    pub delay: InterpolationDelay,
    /// A rocket still following its shooter's aim (they're holding the trigger with the launcher
    /// out). Once they let go, it flies straight on.
    pub guided: bool,
    /// A homing missile's target (an aircraft it was locked onto), until it loses it.
    pub homing: Option<Entity>,
}

/// The kill cause for a direct hit or explosion from a shot.
pub fn shot_cause(kind: ShotKind, headshot: bool) -> KillCause {
    match kind {
        ShotKind::Shell => KillCause::Shell,
        ShotKind::Autocannon => KillCause::Autocannon,
        ShotKind::Rocket | ShotKind::Missile | ShotKind::WingMissile => KillCause::Rocket,
        ShotKind::Grenade => KillCause::Grenade,
        ShotKind::Pulse => KillCause::Pulse,
        _ if headshot => KillCause::Headshot,
        _ => KillCause::Plasma,
    }
}

/// An explosion to apply this tick: falloff damage to everyone and everything in range (with a
/// clear line from the blast), plus the visual effect for clients.
#[derive(Clone, Copy, Debug)]
pub struct Explosion {
    pub at: Vec3,
    pub radius: f32,
    pub player_damage: u16,
    pub vehicle_damage: u16,
    pub attacker: Entity,
    pub cause: KillCause,
    /// Already took a direct hit from this shot.
    pub exclude: Option<Entity>,
    /// How hard it shoves people (m/s at the centre, falling off to 0 at the radius); vehicles
    /// get an impulse to match.
    pub push: f32,
    /// Damage to destructible blocks at the centre (with the same falloff).
    pub wreck: u16,
    /// The shot that went off, if it was one (for the event log).
    pub shot: Option<ShotKind>,
}

/// What's left of each destructible block's toughness this round.
#[derive(Resource)]
pub struct BlockHealth(pub Vec<u16>);

impl Default for BlockHealth {
    fn default() -> Self {
        Self(shared::movement::level_blocks().iter().map(|b| b.toughness).collect())
    }
}

/// A vehicle's share of a blast's push: an impulse of this many kg times the push speed, so a
/// buggy (~600 kg) gets thrown about, a tank (~5 t) barely rocks and a gunship is knocked off line.
const VEHICLE_PUSH_MASS: f32 = 400.0;
/// Blasts throw people up as well as away.
const PUSH_LIFT: f32 = 0.6;
/// Blasts smaller than this (radius, m) get no explosion effect on clients.
const SMALLEST_SHOWN_BLAST: f32 = 2.0;

#[derive(Resource, Default)]
pub struct Explosions(pub Vec<Explosion>);

/// Components every player gets when they connect.
pub fn new_player_bundle() -> impl Bundle {
    let class = Class::default();
    (
        class,
        Weapon::new(class.weapon()),
        Loadout::for_class(class),
        Gadget::for_class(class),
        Health::full(),
        Score::default(),
        Breath::default(),
        PositionHistory::default(),
        LockOn::default(),
    )
}

type PlayerSim<'a> = (
    Entity,
    &'a PlayerId,
    Option<&'a ControlledBy>,
    &'a mut Position,
    &'a mut Velocity,
    &'a mut Look,
    &'a mut Weapon,
    &'a mut Loadout,
    &'a mut Gadget,
    &'a Class,
    &'a Health,
    &'a Team,
    Option<&'a Seated>,
    &'a ActionState<PlayerInput>,
);

type VehicleMotion<'a> = (&'a Vehicle, &'a av::Position, &'a av::Rotation, &'a av::LinearVelocity, &'a av::AngularVelocity);

fn simulate_players(
    mut players: Query<PlayerSim>,
    rubble: Query<&Rubble>,
    vehicles: Query<VehicleMotion, With<Vehicle>>,
    links: Query<&InterpolationDelay, With<ClientOf>>,
    matches: Query<&MatchState>,
    mut locks: Query<&mut LockOn>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
    mut commands: Commands,
) {
    let obstacles = vehicle_obstacles(vehicles.iter());
    // Between rounds everyone is frozen (they can still look around).
    let live = matches.iter().next().is_none_or(|m| m.live());
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    for (entity, id, controlled_by, mut pos, mut vel, mut look, mut weapon, mut loadout, mut gadget, class, health, team, seated, input) in
        &mut players
    {
        let alive = health.is_alive() && live;
        if seated.is_none() {
            let jetpack = (*class == Class::Recon).then_some(&mut *gadget);
            step_player(&mut pos, &mut vel, &mut look, &input.0, alive, &obstacles, jetpack, rubble);
        } else {
            // Seated players are posed by the vehicle (see vehicles.rs); they can still look around.
            look.yaw = input.0.look.yaw;
            look.pitch = input.0.look.pitch;
        }
        // No shooting while swimming.
        let can_shoot = alive && seated.is_none_or(|s| s.seat.can_shoot()) && !shared::terrain::is_swimming(pos.0);
        weapon::step_loadout(&mut weapon, &mut loadout, &input.0, alive);
        if !weapon::step_weapon(&mut weapon, &input.0, can_shoot) {
            continue;
        }
        // Shooting gives up your spawn protection.
        commands.entity(entity).remove::<SpawnShield>();
        // The launcher with a full lock on an aircraft fires a homing missile instead.
        let homing = locks
            .get(entity)
            .ok()
            .filter(|l| weapon.kind == weapon::WeaponKind::Launcher && l.locked())
            .and_then(|l| l.target);
        let kind = if homing.is_some() { ShotKind::Missile } else { weapon.kind.spec().shot };
        let (origin, velocity) = weapon::shot_from(pos.0, &look, kind);
        let mut shot = commands.spawn(Projectile {
            shooter: entity,
            shooter_vehicle: seated.map(|s| s.vehicle),
            team: *team,
            kind,
            pos: origin,
            vel: velocity,
            ticks_left: kind.spec().lifetime_ticks,
            // Bots have no connection, and see the world as it is now.
            delay: controlled_by
                .and_then(|c| links.get(c.owner).ok())
                .copied()
                .unwrap_or_default(),
            guided: kind == ShotKind::Rocket,
            homing,
        });
        if let Some(target) = homing {
            shot.insert(MissileMarker { target });
            if let Ok(mut lock) = locks.get_mut(entity) {
                *lock = LockOn::default();
            }
            log.push(timeline.tick(), GameEvent::MissileFired { peer: peer_name(id.0), target: target.to_bits() });
        }
        if matches!(kind, ShotKind::Rocket | ShotKind::Missile) {
            // Rockets are steered, so clients can't extrapolate them like other shots: they're
            // replicated, and drawn where the server says.
            shot.insert((
                Name::new("Rocket"),
                RocketMarker(id.0),
                Position(origin),
                Replicate::to_clients(NetworkTarget::All),
                InterpolationTarget::to_clients(NetworkTarget::All),
            ));
        }
        // The shooter already drew their own shot when they predicted it.
        let msg = ShotFired { shooter: id.0, kind, origin, velocity };
        if let Err(e) =
            sender.send::<_, UnreliableChannel>(&msg, &server, &NetworkTarget::AllExceptSingle(id.0))
        {
            warn!("Failed to send ShotFired: {e:?}");
        }
    }
}

fn record_history(
    timeline: Res<LocalTimeline>,
    mut players: Query<(&Position, &mut PositionHistory)>,
    mut vehicles: Query<(&av::Position, &av::Rotation, &mut PoseHistory)>,
) {
    let tick = timeline.tick();
    for (pos, rot, mut history) in &mut vehicles {
        history.0.push_back((tick, pos.0, rot.0));
        while history.0.len() > HISTORY_TICKS {
            history.0.pop_front();
        }
    }
    for (pos, mut history) in &mut players {
        history.0.push_back((tick, pos.0));
        while history.0.len() > HISTORY_TICKS {
            history.0.pop_front();
        }
    }
}

type LockSeeker<'a> = (&'a Position, &'a Look, &'a Weapon, &'a Health, &'a Team, Option<&'a Seated>, &'a mut LockOn);

/// Build up (or lose) each launcher-carrying player's lock on an enemy aircraft: see
/// `shared::lockon`. A target has to be crewed by the enemy, lockable (the gunship, or a Wasp flying
/// high), in range, near the crosshair, in plain view and not burning flares.
fn update_locks(
    mut players: Query<LockSeeker>,
    vehicles: Query<(Entity, &Vehicle, &av::Position, Option<&shared::lockon::Flares>)>,
    rubble: Query<&Rubble>,
) {
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    let crews: Vec<(Entity, Team)> = players.iter().filter_map(|q| q.5.map(|s| (s.vehicle, *q.4))).collect();
    let flaring = |f: Option<&shared::lockon::Flares>| f.is_some_and(|f| f.burning > 0);
    for (pos, look, weapon, health, team, seated, mut lock) in &mut players {
        let able = health.is_alive() && seated.is_none() && weapon.kind == weapon::WeaponKind::Launcher;
        let eye = pos.0 + Vec3::Y * shared::movement::EYE_HEIGHT;
        let dir = weapon::look_direction(look);
        let candidate = vehicles
            .iter()
            .filter(|_| able)
            .filter_map(|(v, kind, vpos, flares)| {
                let enemy_aboard = crews.iter().any(|(cv, t)| *cv == v && t != team);
                if !enemy_aboard || !lockable(*kind, vpos.0) || flaring(flares) {
                    return None;
                }
                let to = vpos.0 - eye;
                let d = to.length();
                let off = dir.angle_between(to / d.max(0.01));
                (d < LOCK_RANGE && d > 5.0 && off < lock_cone(d) && weapon::level_hit(eye, vpos.0, rubble).is_none())
                    .then_some((v, off))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|c| c.0);
        // The current target, if it's still there and not hiding in flares.
        let target_ok = lock.target.and_then(|t| vehicles.get(t).ok()).is_some_and(|(.., f)| !flaring(f));
        let mut next = *lock;
        match candidate {
            Some(c) if next.target == Some(c) => {
                next.progress = (next.progress + 1).min(LOCK_TICKS);
                next.grace = LOCK_GRACE;
            }
            Some(c) => next = LockOn { target: Some(c), progress: 1, grace: LOCK_GRACE },
            // Briefly off the crosshair or behind something: hold on to it a moment.
            None if able && target_ok && next.grace > 0 => next.grace -= 1,
            None => next = LockOn::default(),
        }
        lock.set_if_neq(next);
    }
}

type Target<'a> = (Entity, &'a Position, &'a PositionHistory, &'a Health, &'a Team, Option<&'a Seated>);

type MissileCrew<'a> =
    (Entity, &'a PlayerId, &'a Team, &'a Seated, &'a ActionState<PlayerInput>, Option<&'a ControlledBy>, &'a Health);

/// The gunship's gunner (in its [`Seat::Weapons`]) sends a missile off the racks with each pull
/// of the trigger, and steers it by keeping the trigger held (see `guide_rockets`). With nobody
/// in that seat the racks stay full: the pilot only has the cannon.
fn fire_missiles(
    mut racks: Query<(Entity, &av::Position, &av::Rotation, &mut MissileRack)>,
    gunners: Query<MissileCrew>,
    links: Query<&InterpolationDelay, With<ClientOf>>,
    matches: Query<&MatchState>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
    mut commands: Commands,
) {
    let live = matches.iter().next().is_none_or(|m| m.live());
    for (vehicle, vpos, vrot, mut rack) in &mut racks {
        let gunner = gunners.iter().find(|g| g.3.vehicle == vehicle && g.3.seat == Seat::Weapons && g.6.is_alive());
        let mut next = *rack;
        let fired = next.step(live && gunner.is_some_and(|g| g.4.0.fire));
        if next != *rack {
            *rack = next;
        }
        let Some((shooter, id, team, _, input, controlled_by, _)) = gunner.filter(|_| fired) else {
            continue;
        };
        let kind = ShotKind::WingMissile;
        let (origin, velocity) = shared::vehicle::missile_shot(vpos.0, vrot.0, &input.0.look, next.ammo);
        commands.spawn((
            Projectile {
                shooter,
                shooter_vehicle: Some(vehicle),
                team: *team,
                kind,
                pos: origin,
                vel: velocity,
                ticks_left: kind.spec().lifetime_ticks,
                delay: controlled_by.and_then(|c| links.get(c.owner).ok()).copied().unwrap_or_default(),
                guided: true,
                homing: None,
            },
            // Steered, so replicated and drawn where the server says (like the engineer's rocket).
            Name::new("Rocket"),
            RocketMarker(id.0),
            Position(origin),
            Replicate::to_clients(NetworkTarget::All),
            InterpolationTarget::to_clients(NetworkTarget::All),
        ));
        // Nobody predicts these, so everyone (the gunner too) hears it from this.
        let msg = ShotFired { shooter: id.0, kind, origin, velocity };
        if let Err(e) = sender.send::<_, UnreliableChannel>(&msg, &server, &NetworkTarget::All) {
            warn!("Failed to send ShotFired: {e:?}");
        }
    }
}

/// Guided rockets turn towards whatever their shooter is aiming at, while the shooter holds the
/// trigger: the engineer with the launcher out (alive, on foot), or the gunship's gunner in their
/// seat, looking through the nose sight. Letting go ends the guidance for good.
fn guide_rockets(
    mut rockets: Query<(Entity, &mut Projectile)>,
    shooters: Query<(&Position, &Weapon, &Health, &ActionState<PlayerInput>, Option<&Seated>)>,
    targets: Query<(&av::Position, &av::LinearVelocity, Option<&shared::lockon::Flares>)>,
    poses: Query<(&av::Position, &av::Rotation), With<Vehicle>>,
    rubble: Query<&Rubble>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    for (entity, mut p) in &mut rockets {
        // Homing missiles chase their aircraft (leading it), until flares or a hard turn shake them.
        if let Some(target) = p.homing {
            let lost = match targets.get(target) {
                Ok((_, _, Some(f))) if f.burning > 0 => Some(true),
                Ok((tpos, tvel, _)) => {
                    let speed = p.vel.length().max(1.0);
                    let aim = tpos.0 + tvel.0 * (tpos.0.distance(p.pos) / speed);
                    let off = p.vel.angle_between(aim - p.pos);
                    if off > MISSILE_SEEKER_CONE {
                        Some(false)
                    } else {
                        let at = p.pos;
                        weapon::steer_towards(at, &mut p.vel, aim, MISSILE_TURN_RATE);
                        None
                    }
                }
                Err(_) => Some(false),
            };
            if let Some(flares) = lost {
                p.homing = None;
                commands.entity(entity).remove::<MissileMarker>();
                log.push(timeline.tick(), GameEvent::MissileLost { target: target.to_bits(), flares });
            }
            continue;
        }
        if !p.guided {
            continue;
        }
        // Where the shooter is looking from, if they're still guiding it.
        let guiding = shooters.get(p.shooter).ok().filter(|(_, _, h, input, _)| h.is_alive() && input.0.fire).and_then(
            |(pos, w, _, input, seated)| {
                let eye = match (p.kind, seated) {
                    (ShotKind::WingMissile, Some(s)) if s.seat == Seat::Weapons && Some(s.vehicle) == p.shooter_vehicle => {
                        poses.get(s.vehicle).ok().map(|(vpos, vrot)| shared::vehicle::weapons_eye(vpos.0, vrot.0))?
                    }
                    (ShotKind::Rocket, None) if w.kind == weapon::WeaponKind::Launcher => {
                        pos.0 + Vec3::Y * shared::movement::EYE_HEIGHT
                    }
                    _ => return None,
                };
                Some((eye, input))
            },
        );
        let Some((eye, input)) = guiding else {
            p.guided = false;
            continue;
        };
        // Where the crosshair is: the first thing along the aim, or far out along it.
        let far = eye + weapon::look_direction(&input.0.look) * weapon::ROCKET_GUIDE_RANGE;
        let target = weapon::level_hit(eye, far, rubble).map_or(far, |t| eye.lerp(far, t));
        let at = p.pos;
        weapon::steer_rocket(at, &mut p.vel, target);
    }
}

fn step_projectiles(
    timeline: Res<LocalTimeline>,
    mut projectiles: Query<(Entity, &mut Projectile, Option<&mut Position>)>,
    players: Query<Target, Without<Projectile>>,
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation, &PoseHistory)>,
    mut damage: ResMut<DamageQueue>,
    mut explosions: ResMut<Explosions>,
    rubble: Query<&Rubble>,
    mut commands: Commands,
) {
    let now = timeline.tick();
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    for (entity, mut p, shown_at) in &mut projectiles {
        let p = &mut *p;
        let spec = p.kind.spec();
        // Guided rockets and homing missiles fly level; once let go they drop a little.
        let gravity = if p.guided || p.homing.is_some() { 0.0 } else { spec.gravity };
        let (a, b) = weapon::step_projectile(&mut p.pos, &mut p.vel, gravity, shared::movement::DT);
        if let Some(mut shown) = shown_at {
            shown.0 = p.pos;
        }
        // Closest thing along this tick's path: (fraction, what).
        let mut best: Option<(f32, Option<(DamageTarget, KillCause)>)> =
            weapon::level_hit(a, b, rubble).map(|t| (t, None));
        let mut consider = |t: f32, what: Option<(DamageTarget, KillCause)>| {
            if best.is_none_or(|(bt, _)| t < bt) {
                best = Some((t, what));
            }
        };

        // Players, at their rewound positions (where the shooter saw them).
        for (target, pos, history, health, team, seated) in &players {
            let same_vehicle = p.shooter_vehicle.is_some() && seated.map(|s| s.vehicle) == p.shooter_vehicle;
            if target == p.shooter || !health.is_alive() || same_vehicle || *team == p.team {
                continue;
            }
            let feet = history.rewind(&p.delay, now, pos.0);
            // (Sitting in a vehicle: from the hips up.)
            let sitting = seated.is_some_and(|s| vehicles.get(s.vehicle).is_ok_and(|v| v.1.seat_sits(s.seat)));
            if let Some((t, head)) = weapon::player_hit_in(a, b, feet, sitting) {
                let cause = if head { KillCause::Headshot } else { KillCause::Plasma };
                consider(t, Some((DamageTarget::Player(target), cause)));
            }
        }
        // Vehicles, also at their rewound poses. (And how much more the hit does for where it
        // lands: the tank's rear and top.)
        let mut armor: Vec<(Entity, f32)> = Vec::new();
        for (vehicle, kind, pos, rot, history) in &vehicles {
            if Some(vehicle) == p.shooter_vehicle {
                continue;
            }
            let (pos, rot) = history.rewind(&p.delay, now, (pos.0, rot.0));
            if let Some(t) = vehicle_hit(*kind, a, b, pos, rot) {
                armor.push((vehicle, shared::vehicle::armor_factor(*kind, pos, rot, a.lerp(b, t), b - a)));
                consider(t, Some((DamageTarget::Vehicle(vehicle), KillCause::Plasma)));
            }
        }

        match best {
            Some((t, hit)) => {
                let mut direct = None;
                let flown = spec.speed * shared::movement::DT * ((spec.lifetime_ticks - p.ticks_left) as f32 + t);
                // A grenade that hasn't flown far enough to arm doesn't go off.
                let armed = flown >= spec.arm_distance;
                if let Some((target, cause)) = hit {
                    let amount = match (target, cause) {
                        _ if !armed => weapon::DUD_DAMAGE,
                        (DamageTarget::Vehicle(v), _) => {
                            let factor = armor.iter().find(|(e, _)| *e == v).map_or(1.0, |(_, f)| *f);
                            (spec.vehicle_damage as f32 * factor).round() as u16
                        }
                        (_, KillCause::Headshot) => spec.head_damage,
                        _ => spec.body_damage,
                    };
                    // Weaker the further it's flown (the SMG).
                    let amount = spec.damage_at(amount, flown);
                    let cause = shot_cause(p.kind, cause == KillCause::Headshot);
                    damage.0.push(Damage { attacker: p.shooter, target, amount, cause, from: a, shot: Some(p.kind) });
                    direct = Some(match target {
                        DamageTarget::Player(e) | DamageTarget::Vehicle(e) => e,
                    });
                }
                if spec.splash_radius > 0.0 && armed {
                    explosions.0.push(Explosion {
                        // Just short of the surface, so the blast isn't inside a wall.
                        at: a.lerp(b, t) - (b - a).normalize_or_zero() * 0.2,
                        radius: spec.splash_radius,
                        player_damage: spec.splash_damage,
                        vehicle_damage: spec.splash_damage,
                        attacker: p.shooter,
                        cause: shot_cause(p.kind, false),
                        exclude: direct,
                        push: spec.push,
                        wreck: spec.wreck,
                        shot: Some(p.kind),
                    });
                }
                commands.entity(entity).despawn();
            }
            None if p.ticks_left == 0 => commands.entity(entity).despawn(),
            None => p.ticks_left -= 1,
        }
    }
}

/// Turn queued explosions into damage (with falloff, and only with a clear line from the blast),
/// shove people and vehicles away, wreck blocks, and tell clients to draw them.
fn resolve_explosions(
    mut explosions: ResMut<Explosions>,
    mut players: Query<(Entity, &Position, &mut Velocity, &Health, Option<&Seated>)>,
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation)>,
    mut forces: Query<av::Forces, With<Vehicle>>,
    mut rubble: Query<&mut Rubble>,
    mut block_health: ResMut<BlockHealth>,
    mut damage: ResMut<DamageQueue>,
    players_ids: Query<&PlayerId>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
) {
    let mut rubble = rubble.single_mut().ok();
    for x in explosions.0.drain(..) {
        let standing = rubble.as_deref().cloned().unwrap_or_default();
        let clear = |to: Vec3| weapon::level_hit(x.at, to, &standing).is_none();
        let falloff = |d: f32| (1.0 - d / x.radius).max(0.0);
        for (e, pos, mut vel, health, seated) in &mut players {
            // Seated players are shielded by their vehicle (it takes the hit instead).
            if !health.is_alive() || seated.is_some() {
                continue;
            }
            let chest = pos.0 + Vec3::Y * 1.0;
            let d = chest.distance(x.at);
            if d >= x.radius || !clear(chest) {
                continue;
            }
            if Some(e) != x.exclude {
                let amount = weapon::splash_at(x.radius, x.player_damage, d);
                if amount > 0 {
                    damage.0.push(Damage { attacker: x.attacker, target: DamageTarget::Player(e), amount, cause: x.cause, from: x.at, shot: x.shot });
                }
            }
            let away = (chest - x.at).normalize_or(Vec3::Y);
            vel.0 += (away + Vec3::Y * PUSH_LIFT).normalize() * x.push * falloff(d);
        }
        for (v, kind, vpos, vrot) in &vehicles {
            // Distance to the nearest point of the vehicle's box.
            let local = vrot.0.inverse() * (x.at - vpos.0);
            let half = kind.half();
            let nearest = vpos.0 + vrot.0 * local.clamp(-half, half);
            let d = nearest.distance(x.at);
            if d >= x.radius {
                continue;
            }
            if Some(v) != x.exclude {
                let amount = weapon::splash_at(x.radius, x.vehicle_damage, d);
                if amount > 0 {
                    damage.0.push(Damage { attacker: x.attacker, target: DamageTarget::Vehicle(v), amount, cause: x.cause, from: x.at, shot: x.shot });
                }
            }
            // Shove it at the point nearest the blast, so a blast under one side flips it.
            if x.push > 0.0
                && let Ok(mut f) = forces.get_mut(v)
            {
                let away = (vpos.0 - x.at).normalize_or(Vec3::Y);
                let impulse = (away + Vec3::Y * PUSH_LIFT).normalize() * x.push * falloff(d) * VEHICLE_PUSH_MASS;
                f.apply_linear_impulse_at_point(impulse, nearest);
            }
        }
        if x.wreck > 0
            && let Some(rubble) = rubble.as_deref_mut()
        {
            let wrecked = wreck(rubble, &mut block_health.0, x.at, x.radius, x.wreck);
            if wrecked > 0 {
                let by = players_ids.get(x.attacker).map(|id| peer_name(id.0)).unwrap_or_default();
                log.push(timeline.tick(), GameEvent::StructureDamaged { by, blocks: wrecked, at: v3(x.at) });
            }
        }
        // Tiny splashes (the Wasp's rounds, sixteen a second) don't get a fireball and a bang each:
        // the rounds' impact flashes show them.
        if x.radius >= SMALLEST_SHOWN_BLAST {
            let msg = Exploded { at: x.at, radius: x.radius };
            if let Err(e) = sender.send::<_, ReliableChannel>(&msg, &server, &NetworkTarget::All) {
                warn!("Failed to send Exploded: {e:?}");
            }
        }
    }
}

/// Damage the destructible blocks near a blast at `at`; destroy those worn down to nothing, and
/// anything that was resting only on them. Returns how many blocks were destroyed.
pub fn wreck(rubble: &mut Rubble, health: &mut [u16], at: Vec3, radius: f32, power: u16) -> u32 {
    let blocks = shared::movement::level_blocks();
    let mut fallen = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if !b.destructible() || rubble.is_destroyed(i) {
            continue;
        }
        let a = b.aabb();
        let amount = weapon::splash_at(radius, power, at.distance(at.clamp(a.min, a.max)));
        if amount == 0 {
            continue;
        }
        health[i] = health[i].saturating_sub(amount);
        if health[i] == 0 {
            rubble.destroy(i);
            fallen.push(i);
        }
    }
    let mut count = fallen.len() as u32;
    // Whatever stood on a destroyed block comes down too, unless something else holds it up.
    let overlaps = |a: &shared::level::Aabb, b: &shared::level::Aabb| {
        a.min.x < b.max.x - 0.05 && a.max.x > b.min.x + 0.05 && a.min.z < b.max.z - 0.05 && a.max.z > b.min.z + 0.05
    };
    while let Some(gone) = fallen.pop() {
        let below = blocks[gone].aabb();
        for (i, b) in blocks.iter().enumerate() {
            let a = b.aabb();
            if !b.destructible() || rubble.is_destroyed(i) || (a.min.y - below.max.y).abs() > 0.05 || !overlaps(&a, &below) {
                continue;
            }
            let held = blocks.iter().enumerate().any(|(j, s)| {
                let sa = s.aabb();
                !rubble.is_destroyed(j) && (sa.max.y - a.min.y).abs() < 0.05 && overlaps(&sa, &a)
            });
            if !held {
                rubble.destroy(i);
                health[i] = 0;
                fallen.push(i);
                count += 1;
            }
        }
    }
    count
}

type Victim<'a> = (
    Entity,
    &'a PlayerId,
    &'a mut Health,
    &'a mut Score,
    &'a Team,
    Option<&'a Seated>,
    &'a Position,
    Has<SpawnShield>,
    &'a Class,
);

/// Apply all queued damage: hurt and kill players, damage and destroy vehicles (killing whoever
/// is inside), and tell everyone involved.
fn resolve_damage(
    mut queue: ResMut<DamageQueue>,
    mut players: Query<Victim>,
    mut vehicles: Query<(&mut VehicleHealth, &av::Position, &Vehicle)>,
    mut matches: Query<&mut MatchState>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut awards: ResMut<crate::score::Awards>,
    mut assists: ResMut<crate::score::Assists>,
    points: Query<(&ControlPoint, &PointState)>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    // Whether a spot is on a point this team holds (kills there are "defence").
    let held_by = |at: Vec3, team: Team| {
        points.iter().any(|(cp, state)| state.owner == Some(team) && shared::conquest::in_zone(&cp.def(), at))
    };
    let mut pending: Vec<Damage> = std::mem::take(&mut queue.0);
    // No damage between rounds.
    if matches.iter().next().is_some_and(|m| !m.live()) {
        return;
    }
    // In the order it happened (kills from a vehicle's destruction are added at the end).
    let mut next = 0;
    while let Some(&d) = pending.get(next) {
        next += 1;
        let attacker_peer = players.get(d.attacker).ok().map(|q| q.1.0);
        let attacker_team = players.get(d.attacker).ok().map(|q| *q.4);
        let attacker_pos = players.get(d.attacker).ok().map(|q| q.6.0);
        let attacker_class = players.get(d.attacker).ok().map(|q| *q.8);
        // "world" for damage with no player behind it (dev API commands, or a disconnected attacker).
        let attacker_name = attacker_peer.map_or_else(|| "world".to_string(), peer_name);
        match d.target {
            DamageTarget::Vehicle(vehicle) => {
                // No friendly fire: a vehicle carrying the attacker's teammates is safe from them.
                // Unless the attacker is aboard it themselves (a crash, or their own shell's
                // splash): then it's their vehicle hurting itself, whoever else is riding.
                let attacker_aboard =
                    players.get(d.attacker).ok().and_then(|q| q.5).is_some_and(|s| s.vehicle == vehicle);
                let friendly_aboard = players.iter().any(|(e, _, _, _, team, seated, ..)| {
                    e != d.attacker && seated.is_some_and(|s| s.vehicle == vehicle) && Some(*team) == attacker_team
                });
                if friendly_aboard && !attacker_aboard {
                    continue;
                }
                let Ok((mut hp, pos, &kind)) = vehicles.get_mut(vehicle) else {
                    continue;
                };
                // Already destroyed (this tick: it's only despawned once the tick's commands run).
                if hp.0 == 0 {
                    continue;
                }
                hp.0 = hp.0.saturating_sub(d.amount);
                let destroyed = hp.0 == 0;
                debug!("Vehicle {vehicle:?} took {} ({} left)", d.amount, hp.0);
                log.push(tick, GameEvent::VehicleHit {
                    attacker: attacker_name.clone(),
                    vehicle: vehicle.to_bits(),
                    damage: d.amount,
                    hull_left: hp.0,
                });
                if let Some(peer) = attacker_peer {
                    let confirm = HitConfirmed { damage: d.amount, headshot: false, kill: destroyed };
                    send_reliable(&mut sender, &server, &confirm, NetworkTarget::Single(peer));
                }
                if destroyed {
                    let at = pos.0;
                    info!("Vehicle {vehicle:?} destroyed");
                    log.push(tick, GameEvent::VehicleDestroyed { vehicle: vehicle.to_bits(), kind, by: attacker_name.clone(), cause: d.cause });
                    commands.entity(vehicle).despawn();
                    send_reliable(&mut sender, &server, &Exploded { at, radius: 6.0 }, NetworkTarget::All);
                    // Points for destroying one with the enemy in it.
                    let enemy_aboard = players.iter().any(|(_, _, _, _, team, seated, ..)| {
                        seated.is_some_and(|s| s.vehicle == vehicle) && attacker_team.is_some_and(|t| t != *team)
                    });
                    if enemy_aboard && !attacker_aboard {
                        awards.0.push((d.attacker, ScoreReason::VehicleDestroyed));
                    }
                    // Everyone inside goes with it.
                    for (occupant, _, _, _, _, seated, ..) in &players {
                        if seated.is_some_and(|s| s.vehicle == vehicle) {
                            pending.push(Damage {
                                attacker: d.attacker,
                                target: DamageTarget::Player(occupant),
                                amount: u16::MAX,
                                // (A crash kills its crew as a crash, not as an explosion.)
                                cause: if d.cause == KillCause::Crash { KillCause::Crash } else { KillCause::Explosion },
                                from: at,
                                shot: d.shot,
                            });
                        }
                    }
                }
            }
            DamageTarget::Player(victim) => {
                let Ok((_, victim_id, mut health, mut score, victim_team, seated, victim_pos, shielded, victim_class)) =
                    players.get_mut(victim)
                else {
                    continue;
                };
                // Just respawned: protected for a moment (from everyone but yourself).
                if shielded && d.attacker != victim {
                    continue;
                }
                let victim_at = victim_pos.0;
                // No friendly fire (you can still hurt yourself).
                if d.attacker != victim && attacker_team == Some(*victim_team) {
                    continue;
                }
                let victim_team = *victim_team;
                let victim_class = *victim_class;
                // Several hits can land on the same tick; only the ones before death count.
                if !health.is_alive() {
                    continue;
                }
                let victim_peer = victim_id.0;
                // Riding some vehicles gives partial cover (the Wasp's fairing): less damage, except when
                // the vehicle itself is destroyed with you in it.
                let cover = seated
                    .and_then(|s| vehicles.get(s.vehicle).ok())
                    .map_or(1.0, |(_, _, kind)| kind.spec().rider_damage);
                let amount = if d.amount == u16::MAX { d.amount } else { ((d.amount as f32 * cover).round() as u16).max(1) };
                health.hp = health.hp.saturating_sub(amount);
                let kill = health.hp == 0;
                if d.attacker != victim {
                    assists.hurt(victim, d.attacker, amount, tick.0);
                }
                if kill {
                    health.respawn_in = RESPAWN_TICKS;
                    score.deaths += 1;
                    // Every death costs the team a ticket.
                    if let Ok(mut m) = matches.single_mut() {
                        m.lose_tickets(victim_team, 1);
                    }
                    if seated.is_some() {
                        commands.entity(victim).remove::<Seated>();
                    } else if !shared::terrain::is_swimming(victim_at) {
                        // Whatever they were carrying is up for grabs.
                        crate::supplies::drop_pouch(&mut commands, victim_at);
                    }
                }
                log.push(tick, GameEvent::PlayerHit {
                    attacker: attacker_name.clone(),
                    victim: peer_name(victim_peer),
                    damage: d.amount,
                    cause: d.cause,
                    hp_left: health.hp,
                });
                if kill {
                    log.push(tick, GameEvent::PlayerKilled {
                        killer: attacker_name.clone(),
                        victim: peer_name(victim_peer),
                        cause: d.cause,
                        // How far apart they were (0 when there's no attacker, e.g. a crash).
                        distance: attacker_pos.map_or(0.0, |a| (a.distance(victim_at) * 10.0).round() / 10.0),
                        at: v3(victim_at),
                        from: attacker_pos.map(v3),
                        weapon: d.shot,
                        killer_class: attacker_class.filter(|_| d.attacker != victim),
                        victim_class,
                        victim_team,
                    });
                }
                send_reliable(&mut sender, &server, &Damaged { from: d.from }, NetworkTarget::Single(victim_peer));
                let Some(killer) = attacker_peer else {
                    continue; // The attacker disconnected.
                };
                debug!("{killer:?} hit {victim_peer:?} for {} ({:?})", d.amount, d.cause);
                if d.attacker != victim {
                    let confirm = HitConfirmed { damage: d.amount, headshot: d.cause == KillCause::Headshot, kill };
                    send_reliable(&mut sender, &server, &confirm, NetworkTarget::Single(killer));
                }
                if kill {
                    if d.attacker != victim
                        && let Ok((_, _, _, mut killer_score, ..)) = players.get_mut(d.attacker)
                    {
                        killer_score.kills += 1;
                        awards.0.push((d.attacker, ScoreReason::Kill));
                        // On a point their team holds (the killer, or the one they stopped).
                        if let (Some(team), Some(from)) = (attacker_team, attacker_pos)
                            && (held_by(victim_at, team) || held_by(from, team))
                        {
                            awards.0.push((d.attacker, ScoreReason::Defence));
                        }
                    }
                    for helper in assists.on_kill(victim, d.attacker, tick.0) {
                        awards.0.push((helper, ScoreReason::Assist));
                    }
                    info!("{killer:?} eliminated {victim_peer:?} ({:?})", d.cause);
                    let feed = KillFeed { killer, victim: victim_peer, cause: d.cause, from: d.from };
                    send_reliable(&mut sender, &server, &feed, NetworkTarget::All);
                }
            }
        }
    }
}

fn send_reliable<M: lightyear::prelude::Message>(
    sender: &mut ServerMultiMessageSender,
    server: &Endpoint,
    msg: &M,
    target: NetworkTarget,
) {
    if let Err(e) = sender.send::<M, ReliableChannel>(msg, server, &target) {
        warn!("Failed to send {}: {e:?}", core::any::type_name::<M>());
    }
}

type Respawnable<'a> = (
    Entity,
    &'a PlayerId,
    &'a Team,
    &'a ActionState<PlayerInput>,
    &'a mut Class,
    &'a mut Gadget,
    &'a mut Health,
    &'a mut Position,
    &'a mut Velocity,
    &'a mut Look,
    &'a mut Weapon,
    &'a mut Loadout,
    &'a mut PositionHistory,
);

fn respawn_players(
    mut players: Query<Respawnable>,
    points: Query<(&ControlPoint, &PointState)>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    let spawnable = crate::conquest::spawnable(&points);
    // Who's alive where, for spawning out of the enemy's sight.
    let living: Vec<(Team, Vec3)> = players.iter().filter(|q| q.6.is_alive()).map(|q| (*q.2, q.7.0)).collect();
    for (player, id, team, input, mut class, mut gadget, mut health, mut pos, mut vel, mut look, mut weapon, mut loadout, mut history) in
        &mut players
    {
        if health.respawn_in == 0 {
            continue;
        }
        health.respawn_in -= 1;
        if health.respawn_in > 0 {
            continue;
        }
        // At the point they picked, if their team holds it; otherwise at their base.
        let seed = id.0.to_bits().wrapping_add(timeline.tick().0 as u64);
        let enemies: Vec<Vec3> = living.iter().filter(|(t, _)| t != team).map(|(_, p)| *p).collect();
        let spawn = crate::conquest::spawn_position(*team, input.0.spawn_at, &spawnable, seed, &enemies);
        commands.entity(player).insert(SpawnShield(SPAWN_SHIELD_TICKS));
        *health = Health::full();
        pos.0 = spawn;
        vel.0 = Vec3::ZERO;
        *look = Look { yaw: yaw_towards_center(spawn), pitch: 0.0 };
        // Respawn as the class they picked while dead, fully re-equipped.
        if let Some(c) = Class::from_choice(input.0.class_choice) {
            *class = c;
        }
        *weapon = Weapon::new(class.weapon());
        *loadout = Loadout::for_class(*class);
        *gadget = Gadget::for_class(*class);
        // Don't let lag compensation see the old body at the death location.
        history.0.clear();
        log.push(timeline.tick(), GameEvent::PlayerRespawned { peer: peer_name(id.0), pos: v3(spawn) });
    }
}

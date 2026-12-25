//! Server-side vehicle gameplay: spawning and respawning, getting in and out, posing seated
//! players, vehicle guns, running people over, and aircraft crashing.

use crate::combat::{CombatSystems, Damage, DamageQueue, DamageTarget, Projectile, ResolveDamage};
use lightyear::interpolation::prelude::InterpolationDelay;
use lightyear::prelude::server::*;
use crate::conquest::RoundRestarted;
use crate::events::{EventLog, GameEvent, peer_name, v3};
use shared::conquest::Team;
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use shared::movement::{DT, PLAYER_HALF_EXTENTS, collides_with_level};
use shared::protocol::*;
use shared::vehicle::*;

pub struct VehiclesPlugin;

impl Plugin for VehiclesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_initial_vehicles).add_systems(
            FixedUpdate,
            (
                (handle_interact, switch_seats, pose_seated_players, fire_vehicle_guns, fire_mounted_guns, drop_flares)
                    .chain()
                    .before(CombatSystems),
                (expire_exit_grace, roadkill, crash_damage, self_destruct_abandoned).chain().after(CombatSystems).before(ResolveDamage),
                // After the round flow, which raises `RoundRestarted` for one tick.
                respawn_vehicles.after(ResolveDamage).after(crate::conquest::RoundFlow),
            ),
        );
    }
}

/// A vehicle someone has used and then left empty blows itself up after this long (then respawns
/// fresh at its spawn as usual), so abandoned vehicles don't litter the map or sit waiting for the
/// enemy. Vehicles nobody has used yet wait in their base or at their spawn for as long as it takes.
pub const ABANDONED_SECS: f32 = 60.0;
/// Within this of either team's home point is "in a base".
pub const BASE_RADIUS: f32 = 45.0;
/// Within this of its own spawn spot (e.g. the neutral buggies by B and D) is "at its spawn".
const SPAWN_RADIUS: f32 = 25.0;

/// How long a vehicle has been left empty (in ticks), and whether anyone has used it yet.
#[derive(Component, Default)]
pub struct Abandoned {
    pub ticks: u32,
    pub used: bool,
}

/// Remembers whether interact was held last tick, so holding E doesn't flicker in and out.
#[derive(Component, Default)]
pub struct InteractLatch(bool);

/// For changing seats (C): whether the key was down last tick, and ticks until the next change.
#[derive(Component, Default)]
pub struct SeatSwitch {
    held: bool,
    cooldown: u16,
}

/// C moves you to the vehicle's other seat, if nobody's in it (the next free one round, with
/// more than two). Not instantly again: see [`SEAT_SWITCH_TICKS`].
fn switch_seats(
    mut players: Query<(Entity, &PlayerId, &Health, &mut Seated, &ActionState<PlayerInput>, &mut SeatSwitch)>,
    kinds: Query<&Vehicle>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
) {
    let mut taken: Vec<(Entity, Seat)> = players.iter().map(|p| (p.3.vehicle, p.3.seat)).collect();
    for (_, id, health, mut seated, input, mut switch) in &mut players {
        switch.cooldown = switch.cooldown.saturating_sub(1);
        let pressed = input.0.switch_seat && !switch.held;
        switch.held = input.0.switch_seat;
        if !pressed || switch.cooldown > 0 || !health.is_alive() {
            continue;
        }
        let Ok(kind) = kinds.get(seated.vehicle) else {
            continue;
        };
        let vehicle = seated.vehicle;
        let Some(seat) = next_seat(*kind, seated.seat, |s| taken.contains(&(vehicle, s))) else {
            continue;
        };
        taken.retain(|t| *t != (vehicle, seated.seat));
        taken.push((vehicle, seat));
        seated.seat = seat;
        switch.cooldown = SEAT_SWITCH_TICKS;
        info!("{:?} moved to {seat:?} in {vehicle:?}", id.0);
        log.push(timeline.tick(), GameEvent::EnteredVehicle { peer: peer_name(id.0), vehicle: vehicle.to_bits(), kind: *kind, seat });
    }
}

type GunCrew<'a> =
    (Entity, &'a PlayerId, &'a Team, &'a Seated, &'a ActionState<PlayerInput>, Option<&'a ControlledBy>, &'a Health);

/// A mounted gun (the buggy's, on its rear deck) is fired by whoever is in the vehicle's
/// [`Seat::Weapons`] seat, where they're looking (as far as it elevates).
fn fire_mounted_guns(
    mut vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation, &mut MountedGun)>,
    crew: Query<GunCrew>,
    links: Query<&InterpolationDelay, With<ClientOf>>,
    matches: Query<&shared::conquest::MatchState>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
    timeline: Res<LocalTimeline>,
    mut commands: Commands,
) {
    let live = matches.iter().next().is_none_or(|m| m.live());
    for (vehicle, kind, vpos, vrot, mut state) in &mut vehicles {
        let Some(gun) = kind.spec().mount else {
            continue;
        };
        let gunner = crew.iter().find(|g| g.3.vehicle == vehicle && g.3.seat == Seat::Weapons && g.6.is_alive());
        let mut next = *state;
        let fired = next.step(&gun, live && gunner.is_some_and(|g| g.4.0.fire));
        if next != *state {
            *state = next;
        }
        let Some((shooter, id, team, _, input, controlled_by, _)) = gunner.filter(|_| fired) else {
            continue;
        };
        let (shot, origin, velocity) = gun_shot_on(&gun, vpos.0, vrot.0, &input.0.look, timeline.tick().0);
        commands.spawn(Projectile {
            shooter,
            shooter_vehicle: Some(vehicle),
            team: *team,
            kind: shot,
            pos: origin,
            vel: velocity,
            ticks_left: shot.spec().lifetime_ticks,
            delay: controlled_by.and_then(|c| links.get(c.owner).ok()).copied().unwrap_or_default(),
            guided: false,
            homing: None,
        });
        // The gunner's client doesn't predict these, so it draws them from this too.
        let msg = ShotFired { shooter: id.0, kind: shot, origin, velocity };
        if let Err(e) = sender.send::<_, UnreliableChannel>(&msg, &server, &NetworkTarget::All) {
            warn!("Failed to send ShotFired: {e:?}");
        }
    }
}

/// Just got out of this vehicle: it can't run you over for a moment, so bailing out of a moving
/// buggy doesn't get you flattened by it.
#[derive(Component)]
struct ExitGrace {
    vehicle: Entity,
    ticks: u16,
}

fn expire_exit_grace(mut q: Query<(Entity, &mut ExitGrace)>, mut commands: Commands) {
    for (e, mut grace) in &mut q {
        grace.ticks = grace.ticks.saturating_sub(1);
        if grace.ticks == 0 {
            commands.entity(e).remove::<ExitGrace>();
        }
    }
}

/// A place a vehicle lives, and respawns after being destroyed.
struct Slot {
    kind: Vehicle,
    home: Vec3,
    yaw: f32,
    vehicle: Option<Entity>,
    respawn_in: f32,
}

#[derive(Resource)]
struct VehicleSlots(Vec<Slot>);

/// Spawn a vehicle. Returns its entity.
pub fn spawn_vehicle(commands: &mut Commands, kind: Vehicle, home: Vec3, yaw: f32) -> Entity {
    let mut vehicle = commands.spawn((
            Name::new(kind.spec().name),
            kind,
            VehicleHealth(kind.max_health()),
            av::RigidBody::Dynamic,
            vehicle_physics(kind),
            LastVelocity::default(),
            Abandoned::default(),
            crate::combat::PoseHistory::default(),
            av::Position(home),
            av::Rotation(Quat::from_rotation_y(yaw)),
            Replicate::to_clients(NetworkTarget::All),
            // Interpolated for everyone; the driver's client switches it to predicted.
            InterpolationTarget::to_clients(NetworkTarget::All),
        ));
    if kind == Vehicle::Bike {
        vehicle.insert(shared::vehicle::BikeState::default());
    }
    if let Some(flares) = shared::lockon::flares_for(kind) {
        vehicle.insert(flares);
    }
    if let Some(rack) = shared::vehicle::MissileRack::for_vehicle(kind) {
        vehicle.insert(rack);
    }
    if let Some(gun) = MountedGun::for_vehicle(kind) {
        vehicle.insert(gun);
    }
    vehicle.id()
}

fn spawn_initial_vehicles(mut commands: Commands, timeline: Res<LocalTimeline>, mut log: ResMut<EventLog>) {
    let slots = vehicle_spawns()
        .into_iter()
        .map(|(kind, home, yaw)| {
            let vehicle = spawn_vehicle(&mut commands, kind, home, yaw);
            log.push(timeline.tick(), GameEvent::VehicleSpawned { vehicle: vehicle.to_bits(), pos: v3(home) });
            Slot { kind, home, yaw, vehicle: Some(vehicle), respawn_in: 0.0 }
        })
        .collect();
    commands.insert_resource(VehicleSlots(slots));
}

fn respawn_vehicles(
    mut slots: ResMut<VehicleSlots>,
    alive: Query<(), With<Vehicle>>,
    restarted: Res<RoundRestarted>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    // New round: every vehicle goes back to its spawn, fresh.
    if restarted.0 {
        for slot in &mut slots.0 {
            if let Some(e) = slot.vehicle.take() {
                commands.entity(e).despawn();
            }
            slot.respawn_in = 0.0;
        }
    }
    for slot in &mut slots.0 {
        match slot.vehicle {
            Some(e) if alive.contains(e) || restarted.0 => {}
            Some(_) => {
                slot.vehicle = None;
                slot.respawn_in = VEHICLE_RESPAWN_SECS;
            }
            None => {
                slot.respawn_in -= DT;
                if slot.respawn_in <= 0.0 {
                    let vehicle = spawn_vehicle(&mut commands, slot.kind, slot.home, slot.yaw);
                    slot.vehicle = Some(vehicle);
                    info!("Vehicle respawned at {}", slot.home);
                    log.push(timeline.tick(), GameEvent::VehicleSpawned { vehicle: vehicle.to_bits(), pos: v3(slot.home) });
                }
            }
        }
    }
}

type Rider<'a> = (
    Entity,
    &'a PlayerId,
    &'a Team,
    &'a mut Position,
    &'a mut Velocity,
    &'a Health,
    Option<&'a Seated>,
    &'a ActionState<PlayerInput>,
    &'a mut InteractLatch,
);

type VehiclePose<'a> = (Entity, &'a Vehicle, &'a av::Position, &'a av::Rotation, &'a av::LinearVelocity);

/// E gets you into the nearest vehicle in reach that has nobody driving it; failing that, into a
/// free passenger seat of the nearest one (so of two Wasps parked side by side, one taken, you get
/// your own). Or out of the one you're in.
fn handle_interact(
    mut players: Query<Rider>,
    vehicles: Query<VehiclePose, With<Vehicle>>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    // (vehicle, seat, occupant's team)
    let mut taken: Vec<(Entity, Seat, Team)> =
        players.iter().filter_map(|q| q.6.map(|s| (s.vehicle, s.seat, *q.2))).collect();

    for (player, id, team, mut pos, mut vel, health, seated, input, mut latch) in &mut players {
        let pressed = input.0.interact && !latch.0;
        latch.0 = input.0.interact;
        if !pressed || !health.is_alive() {
            continue;
        }

        if let Some(seated) = seated {
            if let Ok((_, kind, vpos, vrot, vvel)) = vehicles.get(seated.vehicle) {
                pos.0 = exit_spot(*kind, vpos.0, vrot.0);
                // Bail out with the vehicle's momentum.
                vel.0 = vvel.0;
            }
            taken.retain(|t| (t.0, t.1) != (seated.vehicle, seated.seat));
            commands
                .entity(player)
                .remove::<Seated>()
                .insert(ExitGrace { vehicle: seated.vehicle, ticks: 64 });
            info!("{:?} got out of {:?}", id.0, seated.vehicle);
            log.push(timeline.tick(), GameEvent::ExitedVehicle { peer: peer_name(id.0), vehicle: seated.vehicle.to_bits() });
            continue;
        }

        // You can't climb into a vehicle the enemy is using, or one that's full (so a free one
        // parked next to a taken one is still yours).
        let enemy_aboard = |v: Entity| taken.iter().any(|t| t.0 == v && t.2 != *team);
        let free_seat =
            |v: Entity, kind: Vehicle| Seat::ALL.into_iter().find(|s| kind.has_seat(*s) && !taken.iter().any(|t| (t.0, t.1) == (v, *s)));
        let nearest = vehicles
            .iter()
            .filter(|(e, kind, ..)| !enemy_aboard(*e) && free_seat(*e, **kind).is_some())
            .filter(|(_, kind, vpos, ..)| {
                // Close enough, allowing for the vehicle's size (and not one hovering overhead).
                let h = kind.half();
                (vpos.0 - pos.0).with_y(0.0).length() < ENTER_RANGE + h.x.max(h.z) * 0.6 && (vpos.0.y - pos.0.y).abs() < h.y + 2.5
            })
            .map(|(e, kind, vpos, ..)| (e, free_seat(e, *kind) != Some(Seat::Driver), (vpos.0 - pos.0).with_y(0.0).length()))
            .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)));
        let Some((vehicle, ..)) = nearest else {
            continue;
        };
        let Ok((_, kind, ..)) = vehicles.get(vehicle) else {
            continue;
        };
        let Some(seat) = free_seat(vehicle, *kind) else {
            continue;
        };
        taken.push((vehicle, seat, *team));
        commands.entity(player).insert(Seated { vehicle, seat });
        info!("{:?} got into {vehicle:?} as {seat:?}", id.0);
        log.push(timeline.tick(), GameEvent::EnteredVehicle { peer: peer_name(id.0), vehicle: vehicle.to_bits(), kind: *kind, seat });
    }
}

/// Somewhere clear next to the vehicle: its left side, then right, then behind, then the roof.
/// (Out of an aircraft in the air, that's mid-air: you fall.)
fn exit_spot(kind: Vehicle, vpos: Vec3, vrot: Quat) -> Vec3 {
    let half = kind.half();
    let yaw = Quat::from_rotation_y(yaw_of(vrot));
    let side = half.x + PLAYER_HALF_EXTENTS.x + 0.3;
    let back = half.z + PLAYER_HALF_EXTENTS.z + 0.3;
    let feet_y = |p: Vec3| (vpos.y - half.y - 0.3).max(shared::terrain::height_at(p));
    [Vec3::new(-side, 0.0, 0.0), Vec3::new(side, 0.0, 0.0), Vec3::new(0.0, 0.0, back)]
        .into_iter()
        .map(|o| {
            let p = vpos + yaw * o;
            p.with_y(feet_y(p))
        })
        .find(|p| !collides_with_level(*p, &shared::level::NO_RUBBLE))
        .unwrap_or(vpos + Vec3::Y * (half.y + 0.05))
}

/// Seated players ride along at their seat. Runs before player simulation, so shots fired from
/// the gunner's seat start from where the vehicle is now.
fn pose_seated_players(
    mut players: Query<(Entity, &Seated, &mut Position, &mut Velocity)>,
    vehicles: Query<(&Vehicle, &av::Position, &av::Rotation, &av::LinearVelocity)>,
    mut commands: Commands,
) {
    for (player, seated, mut pos, mut vel) in &mut players {
        let Ok((kind, vpos, vrot, vvel)) = vehicles.get(seated.vehicle) else {
            commands.entity(player).remove::<Seated>();
            continue;
        };
        pos.0 = seat_feet(*kind, vpos.0, vrot.0, seated.seat);
        vel.0 = vvel.0;
    }
}

fn roadkill(
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation, &av::LinearVelocity)>,
    players: Query<(Entity, &Position, &Health, &Team, Option<&Seated>, Option<&ExitGrace>)>,
    mut damage: ResMut<DamageQueue>,
) {
    let driver_of = |vehicle: Entity| {
        players
            .iter()
            .find(|(_, _, _, _, s, _)| s.is_some_and(|s| s.vehicle == vehicle && s.seat == Seat::Driver))
            .map(|(e, _, _, team, ..)| (e, *team))
    };
    for (vehicle, kind, vpos, vrot, vvel) in &vehicles {
        if vvel.0.length() < kind.spec().roadkill_speed {
            continue;
        }
        let Some((driver, driver_team)) = driver_of(vehicle) else {
            continue;
        };
        let obstacle = Obstacle::new(kind.half(), vpos.0, vrot.0, vvel.0, Vec3::ZERO);
        for (victim, pos, health, team, seated, grace) in &players {
            let friendly = *team == driver_team;
            if seated.is_some() || !health.is_alive() || friendly || grace.is_some_and(|g| g.vehicle == vehicle) {
                continue;
            }
            let local = obstacle.to_local(pos.0 + Vec3::Y * PLAYER_HALF_EXTENTS.y);
            let reach = kind.half() + PLAYER_HALF_EXTENTS + Vec3::splat(0.25);
            if local.abs().cmplt(reach).all() {
                damage.0.push(Damage {
                    attacker: driver,
                    target: DamageTarget::Player(victim),
                    amount: u16::MAX,
                    cause: KillCause::Roadkill,
                    from: vpos.0,
                    shot: None,
                });
            }
        }
    }
}

/// The driver fires the vehicle's gun (tank cannon, gunship autocannon) with the fire button,
/// aimed where they're looking.
fn fire_vehicle_guns(
    mut vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation, &mut VehicleWeapon)>,
    drivers: Query<(Entity, &PlayerId, &Team, &Seated, &ActionState<PlayerInput>, Option<&ControlledBy>, &Health)>,
    links: Query<&InterpolationDelay, With<ClientOf>>,
    matches: Query<&shared::conquest::MatchState>,
    mut sender: ServerMultiMessageSender,
    server: Single<&Endpoint, With<Server>>,
    timeline: Res<LocalTimeline>,
    mut commands: Commands,
) {
    let live = matches.iter().next().is_none_or(|m| m.live());
    for (vehicle, kind, vpos, vrot, mut weapon) in &mut vehicles {
        let driver = drivers.iter().find(|d| d.3.vehicle == vehicle && d.3.seat == Seat::Driver && d.6.is_alive());
        let fire = live && driver.is_some_and(|d| d.4.0.fire);
        let slot = driver.map_or(0, |d| d.4.0.slot);
        // The gun swings round to where the driver's looking; with nobody driving it rests
        // pointing forward (so it's where a new driver, who gets in facing forward, expects).
        match driver {
            Some(d) => step_turret(*kind, &mut weapon, &d.4.0.look),
            None => {
                let ahead = yaw_of(vrot.0);
                let off = weapon.aim_yaw - ahead;
                let off = off - core::f32::consts::TAU * (off / core::f32::consts::TAU).round();
                if off.abs() > 0.05 || weapon.aim_pitch != 0.0 {
                    (weapon.aim_yaw, weapon.aim_pitch) = (ahead, 0.0);
                }
            }
        }
        if !step_vehicle_gun(*kind, &mut weapon, fire, slot) {
            continue;
        }
        let Some((shooter, id, team, _, _, controlled_by, _)) = driver else {
            continue;
        };
        let Some(gun) = shared::vehicle::active_gun(*kind, &weapon) else {
            continue;
        };
        let (shot, origin, velocity) = shared::vehicle::gun_shot_on(&gun, vpos.0, vrot.0, &turret_look(&weapon), timeline.tick().0);
        commands.spawn(Projectile {
            shooter,
            shooter_vehicle: Some(vehicle),
            team: *team,
            kind: shot,
            pos: origin,
            vel: velocity,
            ticks_left: shot.spec().lifetime_ticks,
            delay: controlled_by.and_then(|c| links.get(c.owner).ok()).copied().unwrap_or_default(),
            guided: false,
            homing: None,
        });
        let msg = ShotFired { shooter: id.0, kind: shot, origin, velocity };
        if let Err(e) = sender.send::<_, UnreliableChannel>(&msg, &server, &NetworkTarget::AllExceptSingle(id.0)) {
            warn!("Failed to send ShotFired: {e:?}");
        }
    }
}

/// Aircraft pilots drop flares with X (see `shared::lockon`): they break locks and divert missiles.
fn drop_flares(
    mut vehicles: Query<(Entity, &Vehicle, &mut shared::lockon::Flares)>,
    drivers: Query<(&Seated, &ActionState<PlayerInput>, &PlayerId)>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
) {
    for (vehicle, kind, mut flares) in &mut vehicles {
        let pilot = drivers.iter().find(|(s, ..)| s.vehicle == vehicle && s.seat == Seat::Driver);
        let mut next = *flares;
        if next.step(pilot.is_some_and(|(_, input, _)| input.0.flares))
            && let Some((_, _, id)) = pilot
        {
            log.push(timeline.tick(), GameEvent::FlaresDropped { peer: peer_name(id.0), kind: *kind });
        }
        flares.set_if_neq(next);
    }
}

/// Empty vehicles count down to blowing themselves up, except untouched ones waiting in a base or
/// at their spawn.
fn self_destruct_abandoned(
    mut vehicles: Query<(Entity, &av::Position, &VehicleHealth, &mut Abandoned)>,
    seats: Query<&Seated>,
    slots: Res<VehicleSlots>,
    mut damage: ResMut<DamageQueue>,
) {
    let bases: Vec<Vec3> = shared::conquest::points().iter().filter(|p| p.home.is_some()).map(|p| p.pos).collect();
    for (vehicle, pos, hull, mut abandoned) in &mut vehicles {
        let occupied = seats.iter().any(|s| s.vehicle == vehicle);
        abandoned.used |= occupied;
        let near = |at: Vec3, r: f32| (pos.0 - at).with_y(0.0).length() < r;
        let home = slots.0.iter().find(|s| s.vehicle == Some(vehicle)).map(|s| s.home);
        let waiting = !abandoned.used && (bases.iter().any(|b| near(*b, BASE_RADIUS)) || home.is_some_and(|h| near(h, SPAWN_RADIUS)));
        if occupied || waiting {
            abandoned.ticks = 0;
            continue;
        }
        abandoned.ticks += 1;
        if abandoned.ticks == (ABANDONED_SECS * shared::FIXED_TIMESTEP_HZ as f32) as u32 && hull.0 > 0 {
            // Through the normal damage path, so it explodes, logs and respawns like any wreck.
            damage.0.push(Damage {
                attacker: vehicle,
                target: DamageTarget::Vehicle(vehicle),
                amount: hull.0,
                cause: KillCause::Explosion,
                from: pos.0,
                shot: None,
            });
        }
    }
}

/// Last tick's velocity, to spot crashes.
#[derive(Component, Default)]
pub struct LastVelocity(pub Vec3);

/// Speed lost in a single tick above which an impact does damage (a hard landing, flying into
/// a wall).
const CRASH_THRESHOLD: f32 = 14.0;
const CRASH_DAMAGE_PER_MS: f32 = 60.0;

/// Aircraft only: ground vehicles bump off walls without hurting themselves.
fn crash_damage(
    mut vehicles: Query<(Entity, &Vehicle, &av::Position, &av::LinearVelocity, &mut LastVelocity)>,
    drivers: Query<(Entity, &Seated)>,
    mut damage: ResMut<DamageQueue>,
) {
    for (vehicle, kind, pos, vel, mut last) in &mut vehicles {
        let lost = (last.0 - vel.0).length();
        last.0 = vel.0;
        if !kind.is_aircraft() || lost <= CRASH_THRESHOLD {
            continue;
        }
        // Credit (or blame) the driver, so the kill feed shows who crashed.
        let driver = drivers.iter().find(|(_, s)| s.vehicle == vehicle && s.seat == Seat::Driver).map(|(e, _)| e);
        damage.0.push(Damage {
            attacker: driver.unwrap_or(vehicle),
            target: DamageTarget::Vehicle(vehicle),
            amount: ((lost - CRASH_THRESHOLD) * CRASH_DAMAGE_PER_MS) as u16,
            cause: KillCause::Crash,
            from: pos.0,
            shot: None,
        });
    }
}

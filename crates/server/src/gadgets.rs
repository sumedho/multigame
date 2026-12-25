//! Class gadgets on the server: grenades, demolition charges, repairing and rearming vehicles,
//! healing and handing out ammo. (The recon jetpack is
//! movement, so it's in `shared::movement` and predicted.)

use crate::combat::{CombatSystems, Damage, DamageQueue, DamageTarget, Explosion, Explosions, ResolveDamage};
use crate::conquest::RoundRestarted;
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use shared::classes::*;
use shared::conquest::{MatchState, Team};
use shared::level::{NO_RUBBLE, Rubble};
use shared::movement::{DT, EYE_HEIGHT};
use shared::protocol::*;
use shared::supply::{ENGINEER_REARM_TICKS, MEDIC_AMMO_TICKS};
use shared::vehicle::{MissileRack, Seated, Vehicle, VehicleHealth, VehicleWeapon};
use shared::weapon::{self, MAX_HEALTH, look_direction};

pub struct GadgetsPlugin;

impl Plugin for GadgetsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                (use_gadgets, fly_grenades, carry_charges, detonate_charges, trigger_charges)
                    .chain()
                    .after(CombatSystems)
                    .before(ResolveDamage),
                clear_on_new_round.after(crate::conquest::RoundFlow),
            ),
        );
    }
}

/// Whether G and F were held last tick (grenades, charges and detonating go on a fresh press).
#[derive(Component, Default)]
pub struct GadgetLatch {
    held: bool,
    detonate_held: bool,
    /// F was pressed this tick.
    detonate: bool,
}

#[derive(Component)]
pub struct Grenade {
    owner: Entity,
    vel: Vec3,
    fuse: u16,
}

/// A demolition charge. Stuck to the ground or a block it sits still (and works as an
/// anti-vehicle mine); stuck to a vehicle it rides along. Its owner sets it off with F.
#[derive(Component)]
pub struct Charge {
    pub owner: Entity,
    team: Team,
    placed: u32,
    /// The vehicle it's stuck to, and where on it (in the vehicle's frame).
    on_vehicle: Option<(Entity, Vec3)>,
    /// The block it's stuck to: blow that away and the charge goes with it.
    on_block: Option<usize>,
}

const THROWN_GRENADE_GRAVITY: f32 = 18.0;

type GadgetUser<'a> = (
    Entity,
    &'a Class,
    &'a mut Gadget,
    &'a mut GadgetLatch,
    &'a Position,
    &'a Look,
    &'a Team,
    &'a mut Health,
    Option<&'a Seated>,
    &'a ActionState<PlayerInput>,
    &'a mut Weapon,
    &'a PlayerId,
    &'a mut Loadout,
);

type GadgetVehicle<'a> =
    (Entity, &'a Vehicle, &'a av::Position, &'a av::Rotation, &'a mut VehicleHealth, &'a mut VehicleWeapon, Option<&'a mut MissileRack>);

fn use_gadgets(
    mut players: Query<GadgetUser>,
    mut vehicles: Query<GadgetVehicle>,
    charges: Query<(Entity, &Charge)>,
    rubble: Query<&Rubble>,
    matches: Query<&MatchState>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<crate::events::EventLog>,
    mut awards: ResMut<crate::score::Awards>,
    mut support: ResMut<crate::score::Support>,
    mut commands: Commands,
) {
    let live = matches.iter().next().is_none_or(|m| m.live());
    let tick = timeline.tick().0;
    // Snapshot for finding teammates to heal or hand ammo to, and who's in which vehicle.
    // (entity, position, team, hurt, short of ammo) for everyone alive.
    let others: Vec<(Entity, Vec3, Team, bool, bool)> = players
        .iter()
        .filter(|q| q.7.is_alive())
        .map(|q| (q.0, q.4.0, *q.6, q.7.hp < MAX_HEALTH, !q.12.all_full(q.10) && q.8.is_none()))
        .collect();
    let occupants: Vec<(Entity, Team)> = players.iter().filter_map(|q| q.8.map(|s| (s.vehicle, *q.6))).collect();
    // (who gets it, who gave it)
    let mut heals: Vec<(Entity, Entity)> = Vec::new();
    let mut ammo_for: Vec<(Entity, Entity)> = Vec::new();

    for (me, class, mut gadget, mut latch, pos, look, team, health, seated, input, ..) in &mut players {
        gadget.cooldown = gadget.cooldown.saturating_sub(1);
        let held = input.0.gadget;
        let pressed = held && !latch.held;
        latch.held = held;
        latch.detonate = input.0.detonate && !latch.detonate_held;
        latch.detonate_held = input.0.detonate;
        if !held || !live || !health.is_alive() || seated.is_some() {
            continue;
        }
        let chest = pos.0 + Vec3::Y * 1.0;
        match class {
            Class::Assault => {
                if pressed && gadget.charges > 0 && gadget.cooldown == 0 {
                    gadget.charges -= 1;
                    gadget.cooldown = GADGET_COOLDOWN;
                    let dir = look_direction(look);
                    let eye = pos.0 + Vec3::Y * EYE_HEIGHT;
                    commands.spawn((
                        Name::new("Grenade"),
                        GrenadeMarker,
                        Grenade { owner: me, vel: dir * GRENADE_THROW_SPEED + Vec3::Y * 3.0, fuse: GRENADE_FUSE_TICKS },
                        Position(eye + dir * 0.6),
                        Replicate::to_clients(NetworkTarget::All),
                        InterpolationTarget::to_clients(NetworkTarget::All),
                    ));
                }
            }
            Class::Engineer => {
                // Repair a nearby vehicle that isn't the enemy's...
                let enemy_aboard = |v: Entity| occupants.iter().any(|(ov, t)| *ov == v && t != team);
                // ...and load it with rounds while you're at it.
                let target = vehicles
                    .iter_mut()
                    .filter(|(v, kind, vpos, _, hp, gun, rack)| {
                        vpos.0.distance(chest) < SUPPORT_RANGE + kind.half().max_element() * 0.5
                            && (hp.0 < kind.max_health() || gun.needs_ammo(**kind) || rack.as_ref().is_some_and(|r| r.needs_ammo()))
                            && !enemy_aboard(*v)
                    })
                    .min_by(|a, b| a.2.0.distance(chest).total_cmp(&b.2.0.distance(chest)));
                if let Some((_, kind, _, _, mut hp, mut gun, rack)) = target {
                    let mended = REPAIR_PER_TICK.min(kind.max_health().saturating_sub(hp.0));
                    hp.0 += mended;
                    if mended > 0 && support.repaired(me, mended) {
                        awards.0.push((me, ScoreReason::Repair));
                    }
                    if tick.is_multiple_of(ENGINEER_REARM_TICKS) {
                        if let Some(mut rack) = rack.filter(|r| r.needs_ammo()) {
                            rack.rearm(1);
                        }
                        gun.rearm(*kind, 1);
                    }
                    continue;
                }
                // ...otherwise stick a charge on whatever you're looking at, or drop it at your
                // feet (at most CHARGES in the world per engineer).
                if pressed && gadget.charges > 0 && gadget.cooldown == 0 {
                    gadget.charges -= 1;
                    gadget.cooldown = GADGET_COOLDOWN;
                    let mut mine: Vec<(Entity, u32)> =
                        charges.iter().filter(|(_, c)| c.owner == me).map(|(e, c)| (e, c.placed)).collect();
                    mine.sort_by_key(|c| c.1);
                    if mine.len() >= CHARGES as usize {
                        commands.entity(mine[0].0).despawn();
                    }
                    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
                    let eye = pos.0 + Vec3::Y * EYE_HEIGHT;
                    let (at, on_vehicle, on_block) = stick_point(eye, look_direction(look), pos.0, &vehicles, rubble);
                    commands.spawn((
                        Name::new("Charge"),
                        ChargeMarker(*team),
                        Charge { owner: me, team: *team, placed: tick, on_vehicle, on_block },
                        Position(at),
                        Replicate::to_clients(NetworkTarget::All),
                        InterpolationTarget::to_clients(NetworkTarget::All),
                    ));
                }
            }
            Class::Medic => {
                // Patch up and hand ammo to the nearest teammate in reach who needs either;
                // otherwise heal yourself (more slowly). Your own ammo comes from crates.
                let mate = others
                    .iter()
                    .filter(|(e, p, t, hurt, short)| *e != me && t == team && (*hurt || *short) && p.distance(pos.0) < SUPPORT_RANGE)
                    .min_by(|a, b| a.1.distance(pos.0).total_cmp(&b.1.distance(pos.0)));
                match mate {
                    Some(&(e, _, _, hurt, short)) => {
                        if hurt && tick.is_multiple_of(HEAL_TICKS_OTHER as u32) {
                            heals.push((e, me));
                        }
                        if short && tick.is_multiple_of(MEDIC_AMMO_TICKS) {
                            ammo_for.push((e, me));
                        }
                    }
                    None if health.hp < MAX_HEALTH && tick.is_multiple_of(HEAL_TICKS_SELF as u32) => heals.push((me, me)),
                    _ => {}
                }
            }
            Class::Recon => {} // Jetpack: handled in movement.
        }
    }
    for (e, medic) in heals {
        if let Ok(mut q) = players.get_mut(e)
            && q.7.is_alive()
            && q.7.hp < MAX_HEALTH
        {
            q.7.hp += 1;
            // (Points for healing others, not yourself.)
            if medic != e && support.healed(medic, 1) {
                awards.0.push((medic, ScoreReason::Heal));
            }
        }
    }
    for (e, medic) in ammo_for {
        let Ok(mut q) = players.get_mut(e) else {
            continue;
        };
        let (weapon, loadout) = (&mut *q.10, &mut *q.12);
        if q.7.is_alive() && loadout.give_magazines(weapon, 1) {
            awards.0.push((medic, ScoreReason::Resupply));
            let peer = crate::events::peer_name(q.11.0);
            log.push(timeline.tick(), crate::events::GameEvent::Resupplied { peer, from: "medic".into() });
        }
    }
}

/// Grenades arc, bounce and explode when their fuse runs out.
fn fly_grenades(
    mut grenades: Query<(Entity, &mut Grenade, &mut Position)>,
    rubble: Query<&Rubble>,
    mut explosions: ResMut<Explosions>,
    mut commands: Commands,
) {
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    for (e, mut g, mut pos) in &mut grenades {
        g.fuse = g.fuse.saturating_sub(1);
        if g.fuse == 0 {
            explosions.0.push(Explosion {
                at: pos.0 + Vec3::Y * 0.3,
                radius: GRENADE_RADIUS,
                player_damage: GRENADE_DAMAGE,
                vehicle_damage: 120,
                attacker: g.owner,
                cause: KillCause::Grenade,
                exclude: None,
                push: GRENADE_PUSH,
                wreck: GRENADE_WRECK,
                shot: None,
            });
            commands.entity(e).despawn();
            continue;
        }
        let mut vel = g.vel;
        let (a, b) = weapon::step_projectile(&mut pos.0, &mut vel, THROWN_GRENADE_GRAVITY, DT);
        if let Some(t) = weapon::level_hit(a, b, rubble) {
            // Stop just short of what we hit and bounce: off the ground if we were falling onto
            // something below us, off a wall otherwise.
            let hit = a.lerp(b, t);
            pos.0 = a.lerp(hit, 0.9);
            let landed = vel.y < 0.0 && weapon::level_hit(hit + Vec3::Y * 0.3, hit - Vec3::Y * 0.3, rubble).is_some();
            if landed {
                vel.y = -vel.y * 0.35;
                vel.x *= 0.6;
                vel.z *= 0.6;
            } else {
                vel.x *= -0.4;
                vel.z *= -0.4;
            }
        }
        g.vel = vel;
    }
}

/// Where a charge thrown at `dir` from `eye` sticks: the first vehicle, block or bit of ground
/// within reach (just off its surface), or else at your `feet`.
fn stick_point(
    eye: Vec3,
    dir: Vec3,
    feet: Vec3,
    vehicles: &Query<GadgetVehicle>,
    rubble: &Rubble,
) -> (Vec3, Option<(Entity, Vec3)>, Option<usize>) {
    let (a, b) = (eye, eye + dir * CHARGE_REACH);
    let mut best: Option<(f32, Option<(Entity, Vec3, Quat)>)> = weapon::level_hit(a, b, rubble).map(|t| (t, None));
    for (v, kind, vpos, vrot, ..) in vehicles {
        if let Some(t) = shared::vehicle::vehicle_hit(*kind, a, b, vpos.0, vrot.0)
            && best.is_none_or(|(bt, _)| t < bt)
        {
            best = Some((t, Some((v, vpos.0, vrot.0))));
        }
    }
    let Some((t, vehicle)) = best else {
        return (feet, None, None);
    };
    let at = a.lerp(b, t) - dir * 0.08;
    if let Some((v, vpos, vrot)) = vehicle {
        return (at, Some((v, vrot.inverse() * (at - vpos))), None);
    }
    (at, None, block_at(at, rubble))
}

/// The standing block that `at` is on (touching or just off its surface), if any.
fn block_at(at: Vec3, rubble: &Rubble) -> Option<usize> {
    shared::movement::level_blocks().iter().enumerate().position(|(i, b)| {
        let a = b.aabb();
        !rubble.is_destroyed(i) && (at - at.clamp(a.min, a.max)).length() < 0.2
    })
}

/// Charges stuck to vehicles ride along with them (and are lost with them); charges stuck to a
/// block are lost when it's blown away.
fn carry_charges(
    mut charges: Query<(Entity, &Charge, &mut Position)>,
    vehicles: Query<(&av::Position, &av::Rotation, &VehicleHealth)>,
    rubble: Query<&Rubble>,
    mut commands: Commands,
) {
    let rubble = rubble.iter().next().unwrap_or(&NO_RUBBLE);
    for (e, charge, mut pos) in &mut charges {
        let lost = match (charge.on_vehicle, charge.on_block) {
            (Some((v, offset)), _) => match vehicles.get(v) {
                Ok((vpos, vrot, hp)) if hp.0 > 0 => {
                    pos.0 = vpos.0 + vrot.0 * offset;
                    false
                }
                _ => true,
            },
            (None, Some(block)) => rubble.is_destroyed(block),
            (None, None) => false,
        };
        if lost {
            commands.entity(e).despawn();
        }
    }
}

fn charge_blast(charge: &Charge, at: Vec3, exclude: Option<Entity>) -> Explosion {
    Explosion {
        at,
        radius: CHARGE_RADIUS,
        player_damage: CHARGE_PLAYER_DAMAGE,
        vehicle_damage: CHARGE_VEHICLE_DAMAGE,
        attacker: charge.owner,
        cause: KillCause::Charge,
        exclude,
        push: CHARGE_PUSH,
        wreck: CHARGE_WRECK,
        shot: None,
    }
}

/// F sets off all your armed charges (alive, in a vehicle or not).
fn detonate_charges(
    players: Query<(Entity, &Health, &GadgetLatch)>,
    charges: Query<(Entity, &Charge, &Position)>,
    timeline: Res<LocalTimeline>,
    mut explosions: ResMut<Explosions>,
    mut commands: Commands,
) {
    let tick = timeline.tick().0;
    for (me, health, latch) in &players {
        if !latch.detonate || !health.is_alive() {
            continue;
        }
        for (e, charge, pos) in &charges {
            if charge.owner == me && tick.wrapping_sub(charge.placed) >= CHARGE_ARM_TICKS {
                explosions.0.push(charge_blast(charge, pos.0, None));
                commands.entity(e).despawn();
            }
        }
    }
}

/// Charges on the ground or a wall go off when a vehicle with enemies aboard comes close.
fn trigger_charges(
    charges: Query<(Entity, &Charge, &Position)>,
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation)>,
    occupants: Query<(&Seated, &Team)>,
    mut explosions: ResMut<Explosions>,
    mut damage: ResMut<DamageQueue>,
    mut commands: Commands,
) {
    for (e, charge, pos) in &charges {
        if charge.on_vehicle.is_some() {
            continue;
        }
        let triggered = vehicles.iter().find(|(v, kind, vpos, vrot)| {
            let enemy_aboard = occupants.iter().any(|(s, t)| s.vehicle == *v && *t != charge.team);
            let local = vrot.0.inverse() * (pos.0 - vpos.0);
            let half = kind.half();
            enemy_aboard
                && local.x.abs() < half.x + CHARGE_TRIGGER_RANGE
                && local.z.abs() < half.z + CHARGE_TRIGGER_RANGE
                && local.y.abs() < half.y + 2.0
        });
        if let Some((vehicle, ..)) = triggered {
            // Full damage to the vehicle that set it off; splash for anything else nearby.
            damage.0.push(Damage {
                attacker: charge.owner,
                target: DamageTarget::Vehicle(vehicle),
                amount: CHARGE_VEHICLE_DAMAGE,
                cause: KillCause::Charge,
                from: pos.0,
                shot: None,
            });
            explosions.0.push(charge_blast(charge, pos.0 + Vec3::Y * 0.2, Some(vehicle)));
            commands.entity(e).despawn();
        }
    }
}

fn clear_on_new_round(
    restarted: Res<RoundRestarted>,
    stuff: Query<Entity, Or<(With<Grenade>, With<Charge>)>>,
    mut commands: Commands,
) {
    if restarted.0 {
        for e in &stuff {
            commands.entity(e).despawn();
        }
    }
}

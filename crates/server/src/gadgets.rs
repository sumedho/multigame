//! Class gadgets on the server: grenades, mines, repairing and healing. (The recon jetpack is
//! movement, so it's in `shared::movement` and predicted.)

use crate::combat::{CombatSystems, Damage, DamageQueue, DamageTarget, Explosion, Explosions, ResolveDamage};
use crate::conquest::RoundRestarted;
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use shared::classes::*;
use shared::conquest::{MatchState, Team};
use shared::movement::{DT, EYE_HEIGHT};
use shared::protocol::*;
use shared::vehicle::{Seated, Vehicle, VehicleHealth};
use shared::weapon::{self, MAX_HEALTH, look_direction};

pub struct GadgetsPlugin;

impl Plugin for GadgetsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((use_gadgets, fly_grenades, trigger_mines).chain().after(CombatSystems).before(ResolveDamage), clear_on_new_round),
        );
    }
}

/// Whether G was held last tick (grenades and mines go on a fresh press).
#[derive(Component, Default)]
pub struct GadgetLatch(bool);

#[derive(Component)]
pub struct Grenade {
    owner: Entity,
    vel: Vec3,
    fuse: u16,
}

#[derive(Component)]
pub struct Mine {
    owner: Entity,
    team: Team,
    placed: u32,
}

const GRENADE_GRAVITY: f32 = 18.0;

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
);

fn use_gadgets(
    mut players: Query<GadgetUser>,
    mut vehicles: Query<(Entity, &Vehicle, &av::Position, &mut VehicleHealth)>,
    mines: Query<(Entity, &Mine)>,
    matches: Query<&MatchState>,
    timeline: Res<LocalTimeline>,
    mut commands: Commands,
) {
    let live = matches.iter().next().is_none_or(|m| m.live());
    let tick = timeline.tick().0;
    // Snapshot for finding teammates to heal, and who's in which vehicle.
    let others: Vec<(Entity, Vec3, Team, u16, bool)> =
        players.iter().map(|q| (q.0, q.4.0, *q.6, q.7.hp, q.7.is_alive())).collect();
    let occupants: Vec<(Entity, Team)> = players.iter().filter_map(|q| q.8.map(|s| (s.vehicle, *q.6))).collect();
    let mut heals: Vec<Entity> = Vec::new();

    for (me, class, mut gadget, mut latch, pos, look, team, health, seated, input) in &mut players {
        gadget.cooldown = gadget.cooldown.saturating_sub(1);
        let held = input.0.gadget;
        let pressed = held && !latch.0;
        latch.0 = held;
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
                let target = vehicles
                    .iter_mut()
                    .filter(|(v, kind, vpos, hp)| {
                        vpos.0.distance(chest) < SUPPORT_RANGE + kind.half().max_element() * 0.5
                            && hp.0 < kind.max_health()
                            && !enemy_aboard(*v)
                    })
                    .min_by(|a, b| a.2.0.distance(chest).total_cmp(&b.2.0.distance(chest)));
                if let Some((_, kind, _, mut hp)) = target {
                    hp.0 = (hp.0 + REPAIR_PER_TICK).min(kind.max_health());
                    continue;
                }
                // ...otherwise plant a mine (at most MINES in the world per engineer).
                if pressed && gadget.charges > 0 && gadget.cooldown == 0 {
                    gadget.charges -= 1;
                    gadget.cooldown = GADGET_COOLDOWN;
                    let mut mine_list: Vec<(Entity, u32)> =
                        mines.iter().filter(|(_, m)| m.owner == me).map(|(e, m)| (e, m.placed)).collect();
                    mine_list.sort_by_key(|m| m.1);
                    if mine_list.len() >= MINES as usize {
                        commands.entity(mine_list[0].0).despawn();
                    }
                    commands.spawn((
                        Name::new("Mine"),
                        MineMarker(*team),
                        Mine { owner: me, team: *team, placed: tick },
                        Position(pos.0),
                        Replicate::to_clients(NetworkTarget::All),
                        InterpolationTarget::to_clients(NetworkTarget::All),
                    ));
                }
            }
            Class::Medic => {
                // Heal the nearest hurt teammate in reach, otherwise (more slowly) yourself.
                let mate = others
                    .iter()
                    .filter(|(e, p, t, hp, alive)| *e != me && *alive && t == team && *hp < MAX_HEALTH && p.distance(pos.0) < SUPPORT_RANGE)
                    .min_by(|a, b| a.1.distance(pos.0).total_cmp(&b.1.distance(pos.0)));
                match mate {
                    Some((e, ..)) if tick.is_multiple_of(HEAL_TICKS_OTHER as u32) => heals.push(*e),
                    None if health.hp < MAX_HEALTH && tick.is_multiple_of(HEAL_TICKS_SELF as u32) => heals.push(me),
                    _ => {}
                }
            }
            Class::Recon => {} // Jetpack: handled in movement.
        }
    }
    for e in heals {
        if let Ok(mut q) = players.get_mut(e)
            && q.7.is_alive()
        {
            q.7.hp = (q.7.hp + 1).min(MAX_HEALTH);
        }
    }
}

/// Grenades arc, bounce and explode when their fuse runs out.
fn fly_grenades(
    mut grenades: Query<(Entity, &mut Grenade, &mut Position)>,
    mut explosions: ResMut<Explosions>,
    mut commands: Commands,
) {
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
            });
            commands.entity(e).despawn();
            continue;
        }
        let mut vel = g.vel;
        let (a, b) = weapon::step_projectile(&mut pos.0, &mut vel, GRENADE_GRAVITY, DT);
        if let Some(t) = weapon::level_hit(a, b) {
            // Stop just short of what we hit and bounce: off the ground if we were falling onto
            // something below us, off a wall otherwise.
            let hit = a.lerp(b, t);
            pos.0 = a.lerp(hit, 0.9);
            let landed = vel.y < 0.0 && weapon::level_hit(hit + Vec3::Y * 0.3, hit - Vec3::Y * 0.3).is_some();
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

/// Mines go off when a vehicle with enemies aboard rolls over them.
fn trigger_mines(
    mines: Query<(Entity, &Mine, &Position)>,
    vehicles: Query<(Entity, &Vehicle, &av::Position, &av::Rotation)>,
    occupants: Query<(&Seated, &Team)>,
    mut explosions: ResMut<Explosions>,
    mut damage: ResMut<DamageQueue>,
    mut commands: Commands,
) {
    for (e, mine, pos) in &mines {
        let triggered = vehicles.iter().find(|(v, kind, vpos, vrot)| {
            let enemy_aboard = occupants.iter().any(|(s, t)| s.vehicle == *v && *t != mine.team);
            let local = vrot.0.inverse() * (pos.0 - vpos.0);
            let half = kind.half();
            enemy_aboard
                && local.x.abs() < half.x + MINE_TRIGGER_RANGE
                && local.z.abs() < half.z + MINE_TRIGGER_RANGE
                && local.y.abs() < half.y + 2.0
        });
        if let Some((vehicle, ..)) = triggered {
            // Full damage to the vehicle that set it off; splash for anything else nearby.
            damage.0.push(Damage {
                attacker: mine.owner,
                target: DamageTarget::Vehicle(vehicle),
                amount: MINE_VEHICLE_DAMAGE,
                cause: KillCause::Mine,
                from: pos.0,
            });
            explosions.0.push(Explosion {
                at: pos.0 + Vec3::Y * 0.2,
                radius: MINE_RADIUS,
                player_damage: MINE_PLAYER_DAMAGE,
                vehicle_damage: MINE_VEHICLE_DAMAGE,
                attacker: mine.owner,
                cause: KillCause::Mine,
                exclude: Some(vehicle),
            });
            commands.entity(e).despawn();
        }
    }
}

fn clear_on_new_round(
    restarted: Res<RoundRestarted>,
    stuff: Query<Entity, Or<(With<Grenade>, With<Mine>)>>,
    mut commands: Commands,
) {
    if restarted.0 {
        for e in &stuff {
            commands.entity(e).despawn();
        }
    }
}

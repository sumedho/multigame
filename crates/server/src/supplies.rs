//! Resupplying on the server: ammo crates, health packs, vehicle pads and dropped ammo pouches.
//! The rules and numbers are in `shared::supply`; medics handing out ammo and engineers rearming
//! vehicles are class gadgets (`gadgets.rs`).

use crate::combat::{CombatSystems, ResolveDamage};
use crate::events::{EventLog, GameEvent, peer_name};
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::*;
use shared::classes::{Class, Gadget};
use shared::conquest::{ControlPoint, POINT_COUNT, PointState, Team};
use shared::map::SupplyKind;
use shared::protocol::*;
use shared::supply::*;
use shared::vehicle::{MissileRack, Seated, Vehicle, VehicleHealth, VehicleWeapon};
use shared::weapon::MAX_HEALTH;

pub struct SuppliesPlugin;

impl Plugin for SuppliesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MedkitTimers>().add_systems(
            FixedUpdate,
            (respawn_medkits, resupply_players, resupply_vehicles, pick_up_pouches)
                .chain()
                .after(CombatSystems)
                .before(ResolveDamage),
        );
    }
}

/// Ticks until each taken health pack comes back (indexed like `supplies()`).
#[derive(Resource)]
pub struct MedkitTimers(pub Vec<u16>);

impl Default for MedkitTimers {
    fn default() -> Self {
        Self(vec![0; supplies().len()])
    }
}

/// An ammo pouch lying where someone died.
#[derive(Component)]
pub struct Pouch {
    ticks_left: u16,
}

/// Drop an ammo pouch (when someone dies on foot).
pub fn drop_pouch(commands: &mut Commands, at: Vec3) {
    commands.spawn((
        Name::new("Ammo pouch"),
        AmmoPouch,
        Pouch { ticks_left: POUCH_TICKS },
        Position(at),
        Replicate::to_clients(NetworkTarget::All),
        InterpolationTarget::to_clients(NetworkTarget::All),
    ));
}

/// Who holds each control point.
fn owners(points: &Query<(&ControlPoint, &PointState)>) -> [Option<Team>; POINT_COUNT] {
    let mut out = [None; POINT_COUNT];
    for (cp, state) in points {
        out[cp.0 as usize] = state.owner;
    }
    out
}

fn respawn_medkits(mut timers: ResMut<MedkitTimers>, mut state: Query<&mut SupplyState>) {
    let Ok(mut state) = state.single_mut() else {
        return;
    };
    for (i, t) in timers.0.iter_mut().enumerate() {
        if *t > 0 {
            *t -= 1;
            if *t == 0 {
                state.set_taken(i, false);
            }
        }
    }
}

type Taker<'a> = (
    &'a PlayerId,
    &'a Class,
    &'a Position,
    &'a Team,
    &'a mut Health,
    &'a mut Weapon,
    &'a mut Loadout,
    &'a mut Gadget,
    Option<&'a Seated>,
);

/// Ammo crates refill people standing by them (if their team holds the crate's point), and health
/// packs heal whoever walks over them hurt.
fn resupply_players(
    mut players: Query<Taker>,
    points: Query<(&ControlPoint, &PointState)>,
    mut state: Query<&mut SupplyState>,
    mut timers: ResMut<MedkitTimers>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
) {
    let Ok(mut state) = state.single_mut() else {
        return;
    };
    let tick = timeline.tick();
    let owners = owners(&points);
    for (id, class, pos, team, mut health, mut weapon, mut loadout, mut gadget, seated) in &mut players {
        if !health.is_alive() || seated.is_some() {
            continue;
        }
        for (i, s) in supplies().iter().enumerate() {
            match s.kind {
                SupplyKind::Ammo if owners[s.point] == Some(*team) && in_reach(s.pos, pos.0, CRATE_RANGE) => {
                    if tick.0.is_multiple_of(CRATE_MAG_TICKS) && loadout.give_magazines(&mut weapon, 1) {
                        log.push(tick, GameEvent::Resupplied { peer: peer_name(id.0), from: "crate".into() });
                    }
                    let most = Gadget::for_class(*class).charges;
                    if tick.0.is_multiple_of(CRATE_GADGET_TICKS) && gadget.charges < most {
                        gadget.charges += 1;
                    }
                }
                kind if kind.is_medkit()
                    && !state.is_taken(i)
                    && health.hp < MAX_HEALTH
                    && in_reach(s.pos, pos.0, MEDKIT_RANGE) =>
                {
                    health.hp = (health.hp + medkit_heal(kind)).min(MAX_HEALTH);
                    state.set_taken(i, true);
                    timers.0[i] = medkit_respawn_ticks(kind);
                    log.push(tick, GameEvent::PickedUp { peer: peer_name(id.0), item: kind.name().into() });
                }
                _ => {}
            }
        }
    }
}

/// Vehicles parked on a pad their side holds rearm and slowly repair.
fn resupply_vehicles(
    mut vehicles: Query<(Entity, &Vehicle, &av::Position, &mut VehicleHealth, &mut VehicleWeapon, Option<&mut MissileRack>)>,
    crew: Query<(&Seated, &Team)>,
    points: Query<(&ControlPoint, &PointState)>,
    timeline: Res<LocalTimeline>,
) {
    let tick = timeline.tick().0;
    let owners = owners(&points);
    for (vehicle, kind, pos, mut hp, mut weapon, rack) in &mut vehicles {
        let Some(pad) = supplies().iter().find(|s| s.kind == SupplyKind::Pad && on_pad(s.pos, *kind, pos.0)) else {
            continue;
        };
        // Not for the other side (an empty vehicle is anyone's).
        let Some(holder) = owners[pad.point] else {
            continue;
        };
        if crew.iter().any(|(s, t)| s.vehicle == vehicle && *t != holder) {
            continue;
        }
        if tick.is_multiple_of(PAD_REARM_TICKS) {
            weapon.rearm(*kind, 1);
            if let Some(mut rack) = rack.filter(|r| r.needs_ammo()) {
                rack.rearm(1);
            }
        }
        if tick.is_multiple_of(PAD_REPAIR_TICKS) && hp.0 > 0 {
            hp.0 = (hp.0 + 1).min(kind.max_health());
        }
    }
}

/// Walk over a pouch (anyone's) to take the magazines in it; they vanish after a while.
fn pick_up_pouches(
    mut pouches: Query<(Entity, &mut Pouch, &Position)>,
    mut players: Query<(&PlayerId, &Position, &Health, &mut Weapon, &mut Loadout, Option<&Seated>)>,
    timeline: Res<LocalTimeline>,
    mut log: ResMut<EventLog>,
    mut commands: Commands,
) {
    for (e, mut pouch, at) in &mut pouches {
        pouch.ticks_left = pouch.ticks_left.saturating_sub(1);
        if pouch.ticks_left == 0 {
            commands.entity(e).despawn();
            continue;
        }
        let taker = players.iter_mut().find(|(_, pos, health, weapon, loadout, seated)| {
            health.is_alive() && seated.is_none() && !loadout.all_full(weapon) && in_reach(at.0, pos.0, POUCH_RANGE)
        });
        if let Some((id, _, _, mut weapon, mut loadout, _)) = taker {
            loadout.give_magazines(&mut weapon, POUCH_MAGS);
            log.push(timeline.tick(), GameEvent::PickedUp { peer: peer_name(id.0), item: "ammo pouch".into() });
            commands.entity(e).despawn();
        }
    }
}

/// A new round: every health pack back, pouches gone.
pub fn reset(state: &mut SupplyState, timers: &mut MedkitTimers) {
    *state = SupplyState::default();
    timers.0.iter_mut().for_each(|t| *t = 0);
}

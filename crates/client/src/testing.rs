//! Debug-build-only scripted clients for automated end-to-end tests, chosen with `--script`.
//! They work with or without `--headless`.
//!
//! `--script autofire`: aim at the nearest other player (with lead) and fire.
//! `--script driver`: walk to the nearest buggy, get in, wait for a gunner (up to
//! 20s), drive around for 12s, get out.
//! `--script gunner`: walk to the nearest buggy that has a driver, get on as gunner,
//! fire forward while riding.
//! `--script attacker`: walk to within 15m of a buggy with a driver and shoot it.
//! `--script tank`: get in your base's tank, drive forward firing the cannon every 3s, get out.
//! `--script pilot`: get in your base's gunship, climb, fly forward, hover, come down, get out.
//! `--script biker`: get on your base's Wasp, fly off low, pull up to climb, level off and weave,
//! firing in bursts.
//! `--script pinger`: ping ("here", where it stands) every two seconds.
//! `--script launcher` (with `--class engineer`): bring out the launcher and keep firing, holding
//! the trigger and sweeping the aim from side to side, so the rockets weave.
//! `--script lobber` (with `--class assault`): bring out the grenade launcher, aim down its sight
//! (its range marks showing), and lob a grenade every three seconds, a little higher each time.

use crate::player::{LocalLook, LocalPlayer};
use avian3d::prelude as av;
use bevy::prelude::*;
use lightyear::prelude::client::input::InputSystems;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use shared::conquest::Team;
use shared::movement::EYE_HEIGHT;
use shared::protocol::*;
use shared::vehicle::{Seat, Seated, Vehicle, yaw_of};
use shared::weapon;

pub struct TestingPlugin;

impl Plugin for TestingPlugin {
    fn build(&self, app: &mut App) {
        let Some(role) = app.world().get_resource::<crate::Args>().and_then(|a| a.script.clone()) else {
            return;
        };
        warn!("--script {role}: this client plays a scripted test");
        if role == "menu" {
            // Fill in the start menu and deploy, like a player would.
            app.add_systems(Update, crate::menu::test_fill_and_deploy.run_if(in_state(crate::GameState::Menu)));
            return;
        }
        if role == "pinger" {
            app.add_systems(Update, test_pinger);
            return;
        }
        if role == "lobber" {
            app.insert_resource(crate::player::ScriptAim(true)).add_systems(
                FixedPreUpdate,
                test_lobber.in_set(InputSystems::WriteClientInputs).after(crate::player::InputSet),
            );
            return;
        }
        if role == "launcher" {
            app.add_systems(
                FixedPreUpdate,
                test_launcher.in_set(InputSystems::WriteClientInputs).after(crate::player::InputSet),
            );
            return;
        }
        if role == "autofire" {
            app.add_systems(
                FixedPreUpdate,
                test_autofire.in_set(InputSystems::WriteClientInputs).after(crate::player::InputSet),
            );
            return;
        }
        if !["driver", "gunner", "attacker", "tank", "pilot", "biker"].contains(&role.as_str()) {
            panic!("unknown --script {role} (expected driver, gunner, attacker, tank, pilot, autofire, launcher, lobber, pinger or menu)");
        }
        let kind = match role.as_str() {
            "tank" => Some(Vehicle::Tank),
            "pilot" => Some(Vehicle::Gunship),
            "biker" => Some(Vehicle::Bike),
            "driver" => Some(Vehicle::Buggy),
            _ => None,
        };
        app.init_resource::<crate::player::ScriptAim>().insert_resource(Script {
            gunner: role == "gunner",
            kind,
            attacker: role == "attacker",
            ticks_seated: 0,
            ticks: 0,
            done: false,
            drive_from: None,
            last_pos: Vec3::ZERO,
            recover: 0,
            unstick_dir: 1,
            last_interact: 0,
            bike_heading: None,
        })
            .add_systems(
                FixedPreUpdate,
                drive_script.in_set(InputSystems::WriteClientInputs).after(crate::player::InputSet),
            );
    }
}

#[derive(Resource)]
struct Script {
    gunner: bool,
    /// The kind of vehicle to drive (driver, tank, pilot).
    kind: Option<Vehicle>,
    attacker: bool,
    ticks_seated: u32,
    ticks: u32,
    done: bool,
    /// Seated tick when the driver set off.
    drive_from: Option<u32>,
    /// For noticing we're stuck against something.
    last_pos: Vec3,
    /// Ticks of "get unstuck" manoeuvre left.
    recover: u32,
    /// Which way to sidestep when unsticking (alternates).
    unstick_dir: i8,
    /// When we last pressed E.
    last_interact: u32,
    /// The Wasp rider's starting heading.
    bike_heading: Option<f32>,
}

fn drive_script(
    mut script: ResMut<Script>,
    mut me: Query<(&mut ActionState<PlayerInput>, &Position, Option<&Seated>), With<LocalPlayer>>,
    vehicles: Query<(Entity, &av::Position, &av::Rotation, Has<Predicted>, &Vehicle)>,
    seats: Query<&Seated>,
    mut look: ResMut<LocalLook>,
    mut sight: ResMut<crate::player::ScriptAim>,
) {
    let Ok((mut action, pos, seated)) = me.single_mut() else {
        return;
    };
    script.ticks += 1;
    // Press E once, then wait a second before pressing again: being seated (or not) takes a few
    // ticks to come back from the server, and a second press would undo the first.
    let tap = script.ticks.saturating_sub(script.last_interact) > 64;
    if tap {
        script.last_interact = script.ticks;
    }
    // Every half second, check whether we (or our vehicle) actually moved; if not, back off.
    let here = seated.and_then(|s| vehicles.get(s.vehicle).ok()).map_or(pos.0, |v| v.1.0);
    if script.ticks.is_multiple_of(32) {
        if here.distance(script.last_pos) < 0.5 && script.recover == 0 {
            script.recover = 64;
            // Sidestep the other way each time, so we don't keep sliding into the same corner.
            script.unstick_dir = -script.unstick_dir;
        }
        script.last_pos = here;
    }
    let recovering = script.recover > 0;
    script.recover = script.recover.saturating_sub(1);
    let mut input = PlayerInput { look: look.0, ..default() };

    if script.attacker {
        let has_driver = |e: Entity| seats.iter().any(|s| s.vehicle == e && s.seat == Seat::Driver);
        if let Some((_, vpos, ..)) = vehicles.iter().find(|(e, ..)| has_driver(*e)) {
            let eye = pos.0 + Vec3::Y * shared::movement::EYE_HEIGHT;
            let d = vpos.0 - eye;
            look.0 = Look { yaw: (-d.x).atan2(-d.z), pitch: (d.y / d.length()).asin() };
            input.look = look.0;
            input.forward = (d.length() > 15.0) as i8;
            // Crossing the middle of the map? The tower and its stairs are in the way (|x| < 6,
            // -5 < z < 16), so go round the south side first.
            let crosses_middle = pos.x.signum() != vpos.x.signum() && pos.x.abs() > 1.0;
            if input.forward > 0 && crosses_middle && pos.z > -9.0 {
                let w = Vec3::new(pos.x.signum() * 8.0, 0.0, -12.0) - pos.0;
                let w = if w.with_y(0.0).length() < 2.0 { Vec3::new(-pos.x.signum() * 8.0, 0.0, -12.0) - pos.0 } else { w };
                look.0 = Look { yaw: (-w.x).atan2(-w.z), pitch: 0.0 };
                input.look = look.0;
            }
            input.sprint = true;
            if recovering && input.forward > 0 {
                // Walked into something (e.g. the tower): sidestep and jump.
                input.strafe = script.unstick_dir;
                input.jump = true;
            }
            // An empty magazine reloads by itself when you pull the trigger.
            input.fire = d.length() < 25.0;
            if script.ticks.is_multiple_of(64) {
                info!("TEST attacker dist={:.1} me={:?}", d.length(), pos.0.round());
            }
        }
        action.0 = input;
        return;
    }

    match seated {
        None if !script.done => {
            let has_driver = |e: Entity| seats.iter().any(|s| s.vehicle == e && s.seat == Seat::Driver);
            let target = vehicles
                .iter()
                .filter(|(e, .., kind)| if script.gunner { has_driver(*e) } else { Some(**kind) == script.kind })
                .min_by(|a, b| a.1.0.distance(pos.0).total_cmp(&b.1.0.distance(pos.0)));
            if let Some((_, vpos, .., kind)) = target {
                let d = (vpos.0 - pos.0).with_y(0.0);
                look.0 = Look { yaw: (-d.x).atan2(-d.z), pitch: 0.0 };
                input.look = look.0;
                // Close enough to get in, allowing for the vehicle's size (as the server does).
                let reach = 2.2 + kind.half().x.max(kind.half().z) * 0.6;
                if d.length() > reach {
                    input.forward = 1;
                    input.sprint = true;
                    if recovering {
                        input.strafe = script.unstick_dir;
                        input.jump = true;
                    }
                } else {
                    input.interact = tap;
                }
            }
        }
        None => {}
        Some(seated) => {
            script.ticks_seated += 1;
            let t = script.ticks_seated;
            if t == 1 {
                info!("TEST seated as {:?} in {:?}", seated.seat, seated.vehicle);
            }
            let Ok((_, vpos, vrot, predicted, _)) = vehicles.get(seated.vehicle) else {
                return;
            };
            if t.is_multiple_of(64) {
                info!(
                    "TEST t={}s seat={:?} vehicle_pos=({:.1},{:.1},{:.1}) speed_dir_yaw={:.2} predicted={predicted}",
                    t / 64, seated.seat, vpos.x, vpos.y, vpos.z, yaw_of(vrot.0)
                );
            }
            if script.kind == Some(Vehicle::Tank) {
                // Forward, firing the cannon straight ahead every 3s; reverse out if stuck.
                look.0 = Look { yaw: yaw_of(vrot.0), pitch: 0.05 };
                input.look = look.0;
                if t < 64 * 20 {
                    input.forward = if recovering { -1 } else { 1 };
                    input.strafe = if recovering { script.unstick_dir } else { 0 };
                    input.fire = t % 192 < 8;
                } else {
                    input.interact = tap;
                }
            } else if script.kind == Some(Vehicle::Bike) {
                // Off low and fast, pull up to climb, level off, then weave, boosting now and then.
                let heading = *script.bike_heading.get_or_insert(yaw_of(vrot.0));
                let s = t as f32 / 64.0;
                let pitch = match t / 64 {
                    0..2 => 0.0,
                    2..5 => 0.35,
                    _ => 0.0,
                };
                let weave = if s > 6.0 { 0.6 * ((s - 6.0) * 0.8).sin() } else { 0.0 };
                look.0 = Look { yaw: heading + weave, pitch };
                input.look = look.0;
                input.forward = 1;
                input.jump = (t / 64) % 5 == 4;
                // Firing in bursts.
                input.fire = t > 64 && (t / 48) % 3 != 2;
            } else if script.kind == Some(Vehicle::Gunship) {
                // Climb, fly forward, hover, come down, get out; looking through the sight from
                // the climb until the descent.
                input.look = look.0;
                sight.0 = (4 * 64..15 * 64).contains(&t);
                match t / 64 {
                    0..3 => input.jump = true,
                    3..9 => input.forward = 1,
                    9..15 => {}
                    15..21 => input.sprint = true,
                    _ => input.interact = tap,
                }
            } else if script.gunner {
                look.0 = Look { yaw: yaw_of(vrot.0), pitch: -0.05 };
                input.look = look.0;
                input.fire = (t / 32).is_multiple_of(2);
                if t > 64 * 10 {
                    input.interact = tap;
                }
            } else {
                let has_gunner = seats.iter().any(|s| s.vehicle == seated.vehicle && s.seat != Seat::Driver);
                if script.drive_from.is_none() && (has_gunner || t > 64 * 20) {
                    info!("TEST setting off (gunner aboard: {has_gunner})");
                    script.drive_from = Some(t);
                }
                if let Some(from) = script.drive_from {
                    let dt = t - from;
                    if dt < 64 * 12 {
                        if recovering {
                            // Back out of whatever we drove into.
                            input.forward = -1;
                            input.strafe = 1;
                        } else {
                            // Full throttle, weaving, with a boost and a hop.
                            input.forward = 1;
                            input.strafe = if (dt / 90).is_multiple_of(2) { 1 } else { -1 };
                            input.sprint = (dt / 200) % 2 == 1;
                            input.jump = dt % 300 == 150;
                        }
                    } else {
                        input.interact = tap;
                    }
                }
            }
        }
    }
    if seated.is_none() && script.ticks_seated > 0 && !script.done {
        info!("TEST got out at ({:.1},{:.1},{:.1})", pos.x, pos.y, pos.z);
        script.done = true;
    }
    action.0 = input;
}

/// `--script autofire`, for testing hit registration: walk towards the nearest visible
/// player, aim where they're drawn (their interpolated position, which is what lag compensation
/// has to match) with lead, and fire.
fn test_autofire(
    mut me: Query<(&mut ActionState<PlayerInput>, &Position, &Weapon, &Team), With<LocalPlayer>>,
    targets: Query<(&Position, &Velocity, &Health, &Team), With<Interpolated>>,
    mut local_look: ResMut<LocalLook>,
) {
    let Ok((mut action, pos, weapon, my_team)) = me.single_mut() else {
        return;
    };
    let eye = pos.0 + Vec3::Y * EYE_HEIGHT;
    let Some((aim, vel)) = targets
        .iter()
        .filter(|(_, _, h, t)| h.is_alive() && *t != my_team)
        .map(|(p, v, ..)| (p.0 + Vec3::Y * 1.0, v.0))
        .min_by(|a, b| a.0.distance(eye).total_cmp(&b.0.distance(eye)))
    else {
        action.0 = PlayerInput { look: local_look.0, ..default() };
        return;
    };
    let dist = aim.distance(eye);
    let lead = aim + vel * (dist / weapon::PROJECTILE_SPEED);
    let d = (lead - eye).normalize_or(Vec3::NEG_Z);
    let look = Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.asin() };
    local_look.0 = look;
    action.0 = PlayerInput {
        forward: (dist > 18.0) as i8,
        fire: dist < 60.0,
        reload: weapon.ammo == 0,
        look,
        ..default()
    };
}

/// `--script launcher`: launcher out, trigger held, aim sweeping side to side. With an enemy
/// aircraft about, it locks onto that instead (holding the aim on it, firing once locked).
#[allow(clippy::type_complexity)]
fn test_launcher(
    mut me: Query<(&mut ActionState<PlayerInput>, &Position, &Team, Option<&shared::lockon::LockOn>), With<LocalPlayer>>,
    aircraft: Query<(Entity, &Vehicle, &av::Position)>,
    crews: Query<(&Seated, &Team)>,
    mut local_look: ResMut<LocalLook>,
    mut ticks: Local<u32>,
    mut base: Local<Option<f32>>,
) {
    let Ok((mut action, pos, team, lock)) = me.single_mut() else {
        return;
    };
    *ticks += 1;
    let base = *base.get_or_insert(local_look.0.yaw);
    let t = *ticks as f32 / 64.0;
    // (Keeping the class and spawn choices, so `--class` still applies.)
    let PlayerInput { class_choice, spawn_at, .. } = action.0;
    let target = aircraft.iter().find(|(v, kind, at)| {
        kind.is_aircraft() && shared::lockon::lockable(**kind, at.0) && crews.iter().any(|(s, t)| s.vehicle == *v && t != team)
    });
    let (look, fire) = match target {
        Some((_, _, at)) => {
            let d = (at.0 - (pos.0 + Vec3::Y * EYE_HEIGHT)).normalize_or(Vec3::NEG_Z);
            (Look { yaw: (-d.x).atan2(-d.z), pitch: d.y.clamp(-1.0, 1.0).asin() }, lock.is_some_and(|l| l.locked()))
        }
        None => (Look { yaw: base + 0.45 * (t * 1.1).sin(), pitch: 0.03 }, true),
    };
    local_look.0 = look;
    action.0 = PlayerInput { slot: 2, fire, look, class_choice, spawn_at, ..default() };
}

/// `--script lobber`: grenade launcher out and aimed, a grenade every three seconds (pitched up a
/// little more each time, so they land further and further out).
fn test_lobber(
    mut me: Query<&mut ActionState<PlayerInput>, With<LocalPlayer>>,
    mut local_look: ResMut<LocalLook>,
    mut ticks: Local<u32>,
) {
    let Ok(mut action) = me.single_mut() else {
        return;
    };
    *ticks += 1;
    let PlayerInput { class_choice, spawn_at, .. } = action.0;
    let shot = *ticks / 192;
    let look = Look { yaw: local_look.0.yaw, pitch: (0.06 + 0.05 * (shot % 5) as f32).min(0.4) };
    local_look.0 = look;
    action.0 = PlayerInput { slot: 2, fire: *ticks % 192 == 150, look, class_choice, spawn_at, ..default() };
}

/// `--script pinger`: a "here" ping every two seconds, for testing that pings get through.
fn test_pinger(
    time: Res<Time>,
    me: Query<&Position, With<LocalPlayer>>,
    mut senders: Query<&mut MessageSender<PingRequest>, (With<Client>, With<Connected>)>,
    mut next: Local<f32>,
) {
    let Ok(pos) = me.single() else {
        return;
    };
    if time.elapsed_secs() < *next {
        return;
    }
    *next = time.elapsed_secs() + 2.0;
    for mut sender in &mut senders {
        sender.send::<ReliableChannel>(PingRequest { kind: PingKind::Here, at: pos.0, target: None });
    }
}
